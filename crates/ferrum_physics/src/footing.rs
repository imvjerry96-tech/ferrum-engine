//! Where somebody could stand. Path finding asks for this every few
//! centimetres, so what is around is looked up once for many questions.

use ferrum_core::{Vec2, Vec3};
use rapier3d::{
    parry::bounding_volume::BoundingVolume,
    parry::query::{ShapeCastOptions, ShapeCastStatus, cast_shapes, contact, intersection_test},
    prelude::*,
};

use crate::{CHARACTER, PUPPET, PhysicsScene, Shape};

/// So many surfaces above each other are found within one thing.
const MOST_LAYERS: usize = 24;

/// An upright capsule that is tried out in many places.
#[derive(Clone)]
pub struct Figure {
    shape: SharedShape,
    radius: f32,
    half_height: f32,
}

impl Figure {
    pub fn new(radius: f32, half_height: f32) -> Self {
        Self { shape: Shape::Capsule { radius, half_height }.build().0, radius, half_height }
    }

    fn corners(&self, middle: Vec3) -> (Vec3, Vec3) {
        let half = Vec3::new(self.radius, self.radius, self.half_height);
        (middle - half, middle + half)
    }
}

/// A surface below some point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Floor {
    pub height: f32,
    /// How level it is: 1 is flat, 0 is upright.
    pub level: f32,
    /// It belongs to the ground, which has no thickness and no sides.
    pub is_ground: bool,
}

/// Whether a figure has room somewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    Free,
    /// Only things that can be pushed away are there.
    Loose,
    Taken,
}

/// What a figure meets on its way down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Landing {
    /// It is stuck in something from the beginning.
    Stuck,
    /// The height of its middle when it touches something, where that is, and
    /// how level it is there.
    Touches {
        height: f32,
        point: Vec3,
        level: f32,
    },
    Nothing,
}

struct Part<'a> {
    collider: &'a Collider,
    low: Vec3,
    high: Vec3,
    is_loose: bool,
}

impl Part<'_> {
    fn meets(&self, low: Vec3, high: Vec3) -> bool {
        self.low.cmple(high).all() && self.high.cmpge(low).all()
    }
}

/// Everything solid in one part of the world that does not go anywhere. Neither
/// characters nor things that move at the moment belong to it.
pub struct Surroundings<'a> {
    parts: Vec<Part<'a>>,
}

/// Another character close by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Passer {
    pub owner: u64,
    pub position: Vec3,
    pub velocity: Vec3,
    pub radius: f32,
}

impl PhysicsScene {
    /// What stands between two corners.
    pub fn surroundings(&self, low: Vec3, high: Vec3) -> Surroundings<'_> {
        let filter = QueryFilter::default().exclude_sensors();
        let near = self.world.intersect_aabb_conservative(Aabb::new(low, high), filter);
        let part = |(_, collider): (ColliderHandle, _)| {
            let collider: &Collider = collider;
            let handle = collider.parent().filter(|body| self.stands(*body))?;
            let body = &self.world.bodies[handle];
            let is_loose = body.is_dynamic() || body.user_data == PUPPET;
            let bounds = collider.compute_aabb();
            Some(Part { collider, low: bounds.mins, high: bounds.maxs, is_loose })
        };
        Surroundings { parts: near.filter_map(part).collect() }
    }

    /// The characters within reach, except for one of them.
    pub fn passers(&self, place: Vec3, reach: f32, except: u64) -> Vec<Passer> {
        let filter = QueryFilter::default().exclude_sensors();
        let near = Aabb::new(place - Vec3::splat(reach), place + Vec3::splat(reach));
        let passer = |(_, collider): (ColliderHandle, &Collider)| {
            let owner = collider.user_data as u64;
            let body = self.world.bodies.get(collider.parent()?)?;
            let radius = collider.shape().as_capsule()?.radius;
            let position = body.translation();
            let is_near = owner != except && position.distance(place) <= reach + radius;
            let velocity = body.linvel();
            (is_near && body.user_data == CHARACTER).then_some(Passer { owner, position, velocity, radius })
        };
        let mut passers: Vec<_> = self.world.intersect_aabb_conservative(near, filter).filter_map(passer).collect();
        passers.sort_by_key(|passer| passer.owner);
        passers
    }
}

impl<'a> Surroundings<'a> {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// Only what is between two corners.
    pub fn within(&self, low: Vec3, high: Vec3) -> Surroundings<'a> {
        let near = self.parts.iter().filter(|part| part.meets(low, high));
        let copy = |part: &Part<'a>| Part { ..*part };
        Surroundings { parts: near.map(copy).collect() }
    }

    /// What sticks out of the floor into the room between two corners. Meshes
    /// only count if a part of them is higher than so much. The ground never
    /// does.
    pub fn sticking_out(&self, low: Vec3, high: Vec3, height: f32) -> Surroundings<'a> {
        let is_in_the_way = |part: &Part| {
            let shape = part.collider.shape();
            let Some(mesh) = shape.as_trimesh() else { return shape.as_heightfield().is_none() };
            let room = Aabb::new(low.with_z(height), high).transform_by(&part.collider.position().inverse());
            mesh.bvh().leaves(|node| node.aabb().intersects(&room)).next().is_some()
        };
        let mut near = self.within(low, high);
        near.parts.retain(is_in_the_way);
        near
    }

    /// All surfaces below a point that do not belong to loose things, the
    /// highest one first.
    pub fn floors(&self, at: Vec2, found: &mut Vec<Floor>) {
        found.clear();
        let is_below = |part: &&Part| {
            let (low, high) = (part.low.truncate(), part.high.truncate());
            !part.is_loose && low.cmple(at).all() && high.cmpge(at).all()
        };
        for part in self.parts.iter().filter(is_below) {
            let (shape, pose) = (part.collider.shape(), part.collider.position());
            let is_ground = shape.as_heightfield().is_some();
            // Each surface is looked for from just below the one before.
            let mut from = part.high.z + 1.0;
            for _ in 0..MOST_LAYERS {
                let ray = Ray::new(at.extend(from), -Vec3::Z);
                let Some(hit) = shape.cast_ray_and_get_normal(pose, &ray, from - part.low.z + 1.0, true) else { break };
                let height = from - hit.time_of_impact;
                let is_inside = shape.as_trimesh().is_some_and(|mesh| {
                    let normal = mesh.triangle(hit.subshape).scaled_normal();
                    (pose.rotation * normal).z < 0.0
                });
                if !is_inside {
                    found.push(Floor { height, level: hit.normal.z.abs(), is_ground });
                }
                if is_ground || shape.is_convex() {
                    break;
                }
                from = height - 0.5;
                if from < part.low.z {
                    break;
                }
            }
        }
        found.sort_by(|a, b| b.height.total_cmp(&a.height));
    }

    /// How level the surface at some point is, or 0 if there is none.
    pub fn level_at(&self, point: Vec3) -> f32 {
        let above = point + Vec3::Z * 2.0;
        let ray = Ray::new(above, -Vec3::Z);
        let solid = self.parts.iter().filter(|part| !part.is_loose && part.meets(point - Vec3::Z * 2.0, above));
        let hits = solid.filter_map(|part| {
            part.collider.shape().cast_ray_and_get_normal(part.collider.position(), &ray, 4.0, true)
        });
        let first = hits.min_by(|a, b| a.time_of_impact.total_cmp(&b.time_of_impact));
        first.filter(|hit| hit.time_of_impact > 0.0).map_or(0.0, |hit| hit.normal.z)
    }

    /// Whether a figure fits in with its middle here.
    pub fn room(&self, figure: &Figure, middle: Vec3) -> Room {
        let (low, high) = figure.corners(middle);
        let pose = Pose::from_translation(middle);
        let mut room = Room::Free;
        for part in self.parts.iter().filter(|part| part.meets(low, high)) {
            let (shape, place) = (part.collider.shape(), part.collider.position());
            if intersection_test(place, shape, &pose, &*figure.shape).is_ok_and(|hit| hit.intersecting) {
                if !part.is_loose {
                    return Room::Taken;
                }
                room = Room::Loose;
            }
        }
        room
    }

    /// Lets a figure down from here by at most so much.
    pub fn land(&self, figure: &Figure, middle: Vec3, by: f32) -> Landing {
        let (low, high) = figure.corners(middle);
        let pose = Pose::from_translation(middle);
        let mut first: Option<(f32, Vec3, f32)> = None;
        for part in self.parts.iter().filter(|part| !part.is_loose && part.meets(low - Vec3::Z * by, high)) {
            let place = part.collider.position();
            let reach = first.map_or(by, |(distance, ..)| distance);
            let options = ShapeCastOptions {
                compute_impact_geometry_on_penetration: false,
                ..ShapeCastOptions::with_max_time_of_impact(reach)
            };
            let shape = part.collider.shape();
            let Ok(hit) = cast_shapes(place, Vec3::ZERO, shape, &pose, -Vec3::Z, &*figure.shape, options) else {
                continue;
            };
            let Some(hit) = hit.map(|hit| hit.transform1_by(place)) else { continue };
            if hit.status == ShapeCastStatus::PenetratingOrWithinTargetDist {
                return Landing::Stuck;
            }
            if first.is_none_or(|(distance, ..)| hit.time_of_impact < distance) {
                first = Some((hit.time_of_impact, hit.witness1, hit.normal1.z));
            }
        }
        match first {
            Some((distance, point, level)) => Landing::Touches { height: middle.z - distance, point, level },
            None => Landing::Nothing,
        }
    }

    /// The way to the side that takes a figure out of what it is stuck in the
    /// most, unless it has to go up or down for that.
    pub fn way_out(&self, figure: &Figure, middle: Vec3) -> Option<Vec2> {
        let (low, high) = figure.corners(middle);
        let pose = Pose::from_translation(middle);
        let solid = self.parts.iter().filter(|part| !part.is_loose && part.meets(low, high));
        let depths = solid.filter_map(|part| {
            let touching = contact(part.collider.position(), part.collider.shape(), &pose, &*figure.shape, 0.0);
            touching.ok()?.filter(|contact| contact.dist < 0.0)
        });
        let deepest = depths.min_by(|a, b| a.dist.total_cmp(&b.dist))?;
        let side = deepest.normal1.truncate();
        (side.length() > 0.5).then(|| side.normalize() * (-deepest.dist / side.length() + 0.2))
    }
}
