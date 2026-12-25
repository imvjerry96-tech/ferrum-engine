//! Things that stay as they are for a while. Everything about them is worked
//! out once and stays on the graphics card, however many they are.

use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use ferrum_asset::Blend;
use ferrum_core::Vec3;
use wgpu::AccelerationStructureInstanceFlags;

use crate::{
    Gpu, Grid, MeshInstance,
    content::Content,
    culling::Candidates,
    fields::RAY_DISTANCE,
    frame::{self, Instance, Rows, flags},
    skinning::Bent,
};

/// Meshes close to each other that neither move nor change. A group is never
/// changed either: if something happens to one of them, all go into a new one.
#[derive(Debug)]
pub struct StillGroup {
    id: u64,
    meshes: Vec<MeshInstance>,
}

impl StillGroup {
    /// Meshes with a pose do not belong here.
    pub fn new(meshes: Vec<MeshInstance>) -> Self {
        static GROUPS: AtomicU64 = AtomicU64::new(1);
        Self { id: GROUPS.fetch_add(1, Ordering::Relaxed), meshes }
    }

    pub fn meshes(&self) -> &[MeshInstance] {
        &self.meshes
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }
}

/// A group as the graphics card knows it.
pub(crate) struct Settled {
    group: Arc<StillGroup>,
    /// Places among all instances.
    pub range: Range<u32>,
    /// Which of the group's meshes each instance is.
    order: Vec<u32>,
    pub instances: Vec<Instance>,
    candidates: Candidates,
    /// Instances that let something show through.
    pub see_through: Vec<u32>,
    /// The nearest and the farthest corner of a box around all.
    low: Vec3,
    high: Vec3,
    /// The largest of them can be seen from so far away that rays need it.
    farthest: f32,
    /// Whether rays may meet anything of it now.
    pub near: bool,
    pub in_use: bool,
}

impl Settled {
    /// Leaves it to the caller to find a place for the instances.
    pub fn new(gpu: &Gpu, content: &mut Content, group: &Arc<StillGroup>) -> Self {
        let mut order: Vec<u32> = (0..group.meshes.len() as u32).collect();
        // Copies of the same mesh are looked at together.
        order.sort_by_key(|index| group.meshes[*index as usize].mesh.id);
        let mut instances = Vec::with_capacity(order.len());
        let mut candidates = Candidates::default();
        let mut see_through = Vec::new();
        let (mut low, mut high, mut farthest) = (Vec3::INFINITY, Vec3::NEG_INFINITY, 0.0_f32);
        for index in &order {
            let item = &group.meshes[*index as usize];
            let instance = describe(gpu, content, item, None, None);
            candidates.add(instances.len() as u32, &content.mesh(gpu, &item.mesh).batches);
            if is_see_through(item) {
                see_through.push(instances.len() as u32);
            }
            (low, high) = (low.min(instance.center), high.max(instance.center));
            farthest = farthest.max(ray_reach(&instance));
            instances.push(instance);
        }
        Self {
            group: group.clone(),
            range: 0..0,
            order,
            instances,
            candidates,
            see_through,
            low,
            high,
            farthest,
            near: false,
            in_use: true,
        }
    }

    pub fn id(&self) -> u64 {
        self.group.id
    }

    pub fn item(&self, instance: u32) -> &MeshInstance {
        &self.group.meshes[self.order[instance as usize] as usize]
    }

    /// Adds everything to what may be drawn in this frame.
    pub fn take_part(&self, all: &mut Candidates) {
        all.add_all(&self.candidates, self.range.start);
    }

    /// Whether rays can meet any of it.
    pub fn is_near(&self, camera: Vec3) -> bool {
        camera.distance(camera.clamp(self.low, self.high)) < self.farthest
    }

    /// Everything that rays can meet from there, with its number.
    pub fn near_items(&self, camera: Vec3) -> impl Iterator<Item = (u32, &MeshInstance, &Instance)> {
        let near = move |(_, instance): &(usize, &Instance)| {
            // It stays there until the camera has moved on a little.
            instance.center.distance(camera) < ray_reach(instance) * 1.2
        };
        let items = self.instances.iter().enumerate().filter(near);
        items.map(|(i, instance)| (self.range.start + i as u32, self.item(i as u32), instance))
    }
}

/// From how far away rays have to know about something: large things matter
/// from further away.
pub(crate) fn ray_reach(instance: &Instance) -> f32 {
    RAY_DISTANCE.max(instance.radius * 60.0) + instance.radius
}

pub(crate) fn is_see_through(item: &MeshInstance) -> bool {
    let is_clear = |material: &Arc<ferrum_asset::Material>| material.blend == Blend::Translucent;
    match &item.material {
        Some(material) => is_clear(material),
        None => item.mesh.materials.iter().any(is_clear),
    }
}

/// How rays have to look at an instance: which of them, and whether they need
/// to ask what it is made of at every point.
pub(crate) fn ray_mask(item: &MeshInstance) -> (u8, AccelerationStructureInstanceFlags) {
    // Bit 1: shadow rays, bit 2: all others. See rays.wgsl.
    let mask = if item.cast_shadow { 3 } else { 2 };
    let flags = match &item.material {
        None => AccelerationStructureInstanceFlags::empty(),
        Some(material) if material.blend == Blend::Opaque => AccelerationStructureInstanceFlags::FORCE_OPAQUE,
        Some(_) => AccelerationStructureInstanceFlags::FORCE_NO_OPAQUE,
    };
    (mask, flags)
}

/// Describes a mesh the way shaders want it, and puts it on the graphics card if
/// it is new. `previous` is where it was in the last frame.
pub(crate) fn describe(
    gpu: &Gpu,
    content: &mut Content,
    item: &MeshInstance,
    bent: Option<&Bent>,
    previous: Option<&Rows>,
) -> Instance {
    let first_slot = content.slots(gpu, &item.mesh, item.material.as_ref());
    let uploaded = content.mesh(gpu, &item.mesh);
    let transform = &item.transform;
    let model = frame::rows(transform);
    let scale = transform.scale.abs();
    let largest = scale.max_element();
    let mut flags = 0;
    for (flag, is_set) in [
        (flags::GRID_WORLD, item.grid == Grid::World),
        (flags::GRID_OBJECT, item.grid == Grid::Object),
        (flags::MOVES, item.moves),
        (flags::CASTS_SHADOW, item.cast_shadow),
        (flags::MIRRORED, transform.scale.x * transform.scale.y * transform.scale.z < 0.0),
        (flags::DEFORMED, bent.is_some()),
        (flags::UNEVEN_SCALE, scale.min_element() < largest * 0.99),
    ] {
        flags |= if is_set { flag } else { 0 };
    }
    let bounds = &item.mesh.bounds;
    Instance {
        model,
        previous: *previous.unwrap_or(&model),
        normal: frame::normal_matrix(&model),
        color: item.color,
        emissive: item.emissive,
        metallic: item.metallic,
        roughness: item.roughness,
        flags,
        first_slot,
        first_vertex: uploaded.vertices.start,
        first_skin: bent.map_or(0, |b| b.first_skin),
        first_joint: bent.map_or(0, |b| b.first_joint),
        previous_joint: bent.map_or(0, |b| b.previous_joint),
        center: bent.map_or_else(|| transform.to_matrix().transform_point3(bounds.center), |b| b.center),
        radius: bent.map_or(bounds.radius * largest, |b| b.radius),
        scale: largest,
        ray_error: item.mesh.proxy_error,
        seed: seed(item.id),
        reach: 0.0,
    }
}

/// A number from 0 to 1 that makes each thing a little different.
fn seed(id: u64) -> f32 {
    // SplitMix64 by Sebastiano Vigna.
    let mut x = id.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}
