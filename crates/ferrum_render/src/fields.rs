//! Instances of everything in a scene. Things that may change every frame are
//! written anew each time. What is in a [`StillGroup`] stays on the graphics
//! card for as long as the group is there. So do copies of a [`Field`]: squares
//! are filled when the camera comes near and emptied when it leaves.

use std::{collections::HashMap, ops::Range, sync::Arc};

use bytemuck::Zeroable;
use ferrum_asset::{Blend, Field, Mesh};
use ferrum_core::{IVec2, Transform, Vec2, Vec3, ivec2, vec2};
use rayon::prelude::*;
use wgpu::*;

use crate::{
    FieldInstance, Gpu, MeshInstance, StillGroup,
    content::Content,
    culling::Candidates,
    frame::{self, Instance, Rows, flags},
    heap::Heap,
    still::Settled,
};

/// Squares that are filled in one frame, unless everything is new.
const PER_FRAME: usize = 12;
/// Rays only meet copies that are nearer than this, in cm.
pub(crate) const RAY_DISTANCE: f32 = 12_000.0;
/// Up to this share of its reach every copy has its full size. See `presence`
/// in geometry.wgsl. Rays do not know about others.
const FULL_SIZE: f32 = 0.35;

pub(crate) struct Instances {
    heap: Heap<Instance>,
    /// Room for what is written anew every frame.
    moving: Range<u32>,
    fields: HashMap<u64, Known>,
    groups: HashMap<u64, Settled>,
    /// Counts up whenever [`Instances::near`] or [`Instances::near_groups`] has
    /// a new answer.
    pub near_version: u64,
}

struct Known {
    field: Arc<Field>,
    transform: Transform,
    cast_shadow: bool,
    squares: HashMap<IVec2, Square>,
    in_use: bool,
}

struct Square {
    range: Range<u32>,
    /// Only for fields that rays can meet.
    models: Vec<Rows>,
    /// Corners of a box around the middle of every copy.
    low: Vec3,
    high: Vec3,
    near: bool,
}

impl Square {
    /// Whether rays may meet all of its copies.
    fn is_near(&self, camera: Vec3, reach: f32) -> bool {
        if self.range.is_empty() {
            return false;
        }
        let farthest = (camera - self.low).abs().max((self.high - camera).abs()).length();
        let nearest = camera.distance(camera.clamp(self.low, self.high));
        nearest < RAY_DISTANCE && farthest < reach * FULL_SIZE
    }
}

/// One copy as rays see it.
pub(crate) struct NearCopy<'a> {
    pub mesh: &'a Arc<Mesh>,
    pub model: &'a Rows,
    pub index: u32,
    pub cast_shadow: bool,
    pub flags: AccelerationStructureInstanceFlags,
}

impl Instances {
    pub fn new(device: &Device) -> Self {
        Self {
            heap: Heap::new(device, "instances", BufferUsages::empty()),
            moving: 0..0,
            fields: HashMap::new(),
            groups: HashMap::new(),
            near_version: 0,
        }
    }

    /// Finds room for a number of instances that are written anew every frame,
    /// and returns the number of the first.
    pub fn room(&mut self, gpu: &Gpu, count: u32) -> u32 {
        if self.moving.len() < count as usize {
            self.heap.remove(std::mem::take(&mut self.moving));
            self.moving = self.heap.reserve(&gpu.device, &gpu.queue, count.next_power_of_two());
        }
        self.moving.start
    }

    pub fn write(&self, queue: &Queue, instances: &[Instance]) {
        if !instances.is_empty() {
            self.heap.write(queue, self.moving.start, instances);
        }
    }

    pub fn bind(&self) -> BindingResource<'_> {
        self.heap.bind()
    }

    /// Finds places for new groups, and forgets those that are gone.
    pub fn update_groups(
        &mut self,
        gpu: &Gpu,
        content: &mut Content,
        groups: &[Arc<StillGroup>],
        camera: Vec3,
        candidates: &mut Candidates,
    ) {
        self.groups.values_mut().for_each(|known| known.in_use = false);
        for group in groups {
            let known = self.groups.entry(group.id()).or_insert_with(|| {
                let mut new = Settled::new(gpu, content, group);
                new.range = self.heap.insert(&gpu.device, &gpu.queue, &new.instances);
                new
            });
            known.in_use = true;
            known.take_part(candidates);
            let near = known.is_near(camera);
            self.near_version += u64::from(near != known.near);
            known.near = near;
        }
        for (_, group) in self.groups.extract_if(|_, known| !known.in_use) {
            self.near_version += u64::from(group.near);
            self.heap.remove(group.range);
        }
    }

    /// In a stable order, so that every run of the program draws the same.
    fn sorted_groups(&self) -> impl Iterator<Item = &Settled> {
        let mut groups: Vec<_> = self.groups.values().collect();
        groups.sort_by_key(|group| group.id());
        groups.into_iter()
    }

    /// Everything in groups that lets something show through.
    pub fn see_through(&self) -> impl Iterator<Item = (u32, &MeshInstance, &Instance)> {
        self.sorted_groups().flat_map(|group| {
            let one = |i: &u32| (group.range.start + i, group.item(*i), &group.instances[*i as usize]);
            group.see_through.iter().map(one)
        })
    }

    /// Everything in groups that rays can meet from a place.
    pub fn near_groups(&self, camera: Vec3) -> impl Iterator<Item = (u32, &MeshInstance, &Instance)> {
        self.sorted_groups().filter(|group| group.near).flat_map(move |group| group.near_items(camera))
    }

    /// Fills and empties squares around the camera. `all` is for the first
    /// image after a cut, which must not miss anything.
    pub fn update_fields(
        &mut self,
        gpu: &Gpu,
        content: &mut Content,
        fields: &[FieldInstance],
        camera: Vec3,
        all: bool,
        candidates: &mut Candidates,
    ) {
        self.fields.values_mut().for_each(|known| known.in_use = false);
        let mut missing = Vec::new();
        let mut near_changed = false;
        for item in fields {
            let (field, transform) = (&item.field, &item.transform);
            let known = self.fields.entry(item.id).or_insert_with(|| Known::new(item));
            if known.field.id != field.id || known.transform != *transform || known.cast_shadow != item.cast_shadow {
                near_changed |= known.squares.values().any(|square| square.near);
                known.squares.drain().for_each(|(_, square)| self.heap.remove(square.range));
                *known = Known::new(item);
            }
            known.in_use = true;

            let inverse = transform.to_matrix().inverse();
            let place = inverse.transform_point3(camera).truncate();
            let scale = transform.scale.abs().max_element().max(1e-6);
            // Copies that lean out of their square are there a little earlier.
            let margin = field.mesh.bounds.radius * 2.0 + 100.0;
            let distance = |square: IVec2| (away(place, square, field.square) - margin).max(0.0) * scale;
            for (_, square) in known.squares.extract_if(|at, _| distance(*at) > field.reach * scale * 1.2) {
                near_changed |= square.near;
                self.heap.remove(square.range);
            }
            let reach = field.reach * scale;
            let wanted = squares_around(field, place, field.reach + margin);
            let new = wanted.filter(|at| !known.squares.contains_key(at)).map(|at| (distance(at), item, at));
            missing.extend(new.filter(|(distance, ..)| *distance <= reach));
        }
        for (_, known) in self.fields.extract_if(|_, known| !known.in_use) {
            for square in known.squares.into_values() {
                near_changed |= square.near;
                self.heap.remove(square.range);
            }
        }

        missing.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
        if !all {
            missing.truncate(PER_FRAME);
        }
        // Slots and places of meshes first, because threads cannot share them.
        let starts: Vec<Instance> = missing.iter().map(|(_, item, _)| describe(gpu, content, item)).collect();
        let filled: Vec<Vec<Instance>> = missing
            .par_iter()
            .zip(&starts)
            .map(|((_, item, at), start)| {
                let copies = item.field.copies(*at);
                copies.iter().enumerate().map(|(i, copy)| start.placed(item, copy, *at, i)).collect()
            })
            .collect();
        for ((_, item, at), instances) in missing.iter().zip(filled) {
            let range = self.heap.insert(&gpu.device, &gpu.queue, &instances);
            let models = if item.field.reflected { instances.iter().map(|i| i.model).collect() } else { Vec::new() };
            let known = self.fields.get_mut(&item.id).expect("it was found above");
            let centers = || instances.iter().map(|i| i.center);
            let (low, high) =
                (centers().fold(Vec3::INFINITY, Vec3::min), centers().fold(Vec3::NEG_INFINITY, Vec3::max));
            known.squares.insert(*at, Square { range, models, low, high, near: false });
        }

        for item in fields {
            let Some(known) = self.fields.get_mut(&item.id) else { continue };
            let batches = content.mesh(gpu, &item.field.mesh).batches.clone();
            let reach = item.field.reach * item.transform.scale.abs().max_element();
            // In order, so that every run of the program draws the same.
            let mut squares: Vec<_> = known.squares.iter_mut().collect();
            squares.sort_by_key(|(at, _)| (at.y, at.x));
            for (_, square) in squares {
                candidates.add_many(square.range.clone(), &batches);
                let near = item.field.reflected && square.is_near(camera, reach);
                near_changed |= near != square.near;
                square.near = near;
            }
        }
        self.near_version += u64::from(near_changed);
    }

    /// How many triangles all copies within reach have at the highest level of detail.
    pub fn triangle_count(&self) -> u64 {
        let copies = |known: &Known| known.squares.values().map(|square| square.range.len() as u64).sum::<u64>();
        self.fields.values().map(|known| copies(known) * known.field.mesh.finest_triangle_count() as u64).sum()
    }

    /// Meshes of all copies that rays can meet.
    pub fn near_meshes(&self) -> impl Iterator<Item = &Arc<Mesh>> {
        self.fields.values().filter(|known| known.field.reflected).map(|known| &known.field.mesh)
    }

    /// Everything that rays can meet.
    pub fn near(&self) -> impl Iterator<Item = NearCopy<'_>> {
        let mut fields: Vec<_> = self.fields.iter().collect();
        fields.sort_by_key(|(id, _)| **id);
        fields.into_iter().flat_map(|(_, known)| {
            let flags = known.field.material.as_ref().map_or(AccelerationStructureInstanceFlags::empty(), |material| {
                if material.blend == Blend::Opaque {
                    AccelerationStructureInstanceFlags::FORCE_OPAQUE
                } else {
                    AccelerationStructureInstanceFlags::FORCE_NO_OPAQUE
                }
            });
            known.squares.values().filter(|square| square.near).flat_map(move |square| {
                square.models.iter().zip(square.range.clone()).map(move |(model, index)| NearCopy {
                    mesh: &known.field.mesh,
                    model,
                    index,
                    cast_shadow: known.cast_shadow,
                    flags,
                })
            })
        })
    }
}

impl Known {
    fn new(item: &FieldInstance) -> Self {
        Self {
            field: item.field.clone(),
            transform: item.transform,
            cast_shadow: item.cast_shadow,
            squares: HashMap::new(),
            in_use: true,
        }
    }
}

/// What all copies in a field have in common.
fn describe(gpu: &Gpu, content: &mut Content, item: &FieldInstance) -> Instance {
    let field = &item.field;
    let first_slot = content.slots(gpu, &field.mesh, field.material.as_ref());
    let uploaded = content.mesh(gpu, &field.mesh);
    let shadow = if item.cast_shadow && field.cast_shadow { flags::CASTS_SHADOW } else { 0 };
    Instance {
        roughness: 0.6,
        flags: shadow,
        first_slot,
        first_vertex: uploaded.vertices.start,
        ray_error: field.mesh.proxy_error,
        reach: if field.reach.is_finite() { field.reach * item.transform.scale.abs().max_element() } else { 0.0 },
        ..Instance::zeroed()
    }
}

impl Instance {
    fn placed(&self, item: &FieldInstance, copy: &ferrum_asset::Placed, square: IVec2, number: usize) -> Self {
        let own = &copy.place;
        let whole = item.transform.to_matrix() * own.to_matrix();
        let model = [whole.row(0), whole.row(1), whole.row(2)];
        let scale = item.transform.scale.abs().max_element() * own.scale.abs().max_element();
        let bounds = &item.field.mesh.bounds;
        let place = ferrum_asset::formula::hash(square.x, square.y, number as u32 ^ item.id as u32);
        let mirrored = whole.determinant() < 0.0;
        Self {
            model,
            previous: model,
            normal: frame::normal_matrix(&model),
            color: copy.tint,
            flags: self.flags | if mirrored { flags::MIRRORED } else { 0 },
            seed: ferrum_asset::formula::unit(place),
            center: whole.transform_point3(bounds.center),
            radius: bounds.radius * scale,
            scale,
            ..*self
        }
    }
}

/// From a point to the nearest place in a square.
fn away(p: Vec2, square: IVec2, side: f32) -> f32 {
    let low = square.as_vec2() * side;
    p.distance(p.clamp(low, low + side))
}

/// All squares of a field that a circle touches, and a few more.
fn squares_around(field: &Field, p: Vec2, radius: f32) -> impl Iterator<Item = IVec2> + use<> {
    let [from, to] = field.squares;
    let cut = |x: Vec2| x.clamp(from.as_vec2(), to.as_vec2()).as_ivec2();
    let radius = vec2(radius, radius) / field.square;
    let (low, high) = (cut((p / field.square - radius).floor()), cut((p / field.square + radius).ceil()));
    (low.y..high.y).flat_map(move |y| (low.x..high.x).map(move |x| ivec2(x, y)))
}

#[cfg(test)]
mod tests {
    use ferrum_asset::{Placed, shape};
    use ferrum_core::Vec3;

    use super::*;

    #[test]
    fn squares_around_a_place_are_found() {
        let mesh = shape("Cube").unwrap();
        let mut field = Field::new(mesh, 100.0, [ivec2(-3, -3), ivec2(3, 3)], |at| {
            vec![Placed { place: Transform::at(at.as_vec2().extend(0.0) * 100.0), tint: Vec3::ONE }]
        });
        field.reach = 160.0;
        let around = |p: Vec2| -> Vec<IVec2> {
            squares_around(&field, p, field.reach).filter(|at| away(p, *at, 100.0) <= 160.0).collect()
        };
        let found = around(vec2(50.0, 50.0));
        // Three by three, and one more on each side but not the corners.
        assert_eq!(found.len(), 21);
        assert!(found.contains(&ivec2(2, 0)) && !found.contains(&ivec2(2, 2)));
        assert!(around(vec2(5000.0, 0.0)).is_empty(), "too far away");
        assert_eq!(squares_around(&field, Vec2::ZERO, f32::INFINITY).count(), 36, "all of them");
        assert_eq!(away(vec2(50.0, 50.0), ivec2(0, 0), 100.0), 0.0);
    }
}
