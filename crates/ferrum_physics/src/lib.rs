//! Collision queries and rigid bodies: the role Unreal's Chaos plays.
//!
//! The solver is rapier. This crate wraps it in Unreal's terms (centimetres,
//! Z up, line traces and sweeps) and is the only one that knows rapier exists,
//! so the solver can be replaced without touching gameplay code.

mod footing;
mod joint;
mod watch;

use std::{
    collections::BTreeSet,
    fmt,
    sync::{Arc, OnceLock},
};

use ferrum_core::{Quat, Vec3};
use rapier3d::{
    parry::{
        query::{ShapeCastOptions, ShapeCastStatus, contact},
        shape::{HeightField, HeightFieldCellStatus, HeightFieldFlags},
        utils::Array2,
    },
    prelude::*,
};
use rayon::{ThreadPool, ThreadPoolBuilder};

pub use footing::{Figure, Floor, Landing, Passer, Room, Surroundings};
pub use joint::{Drive, JointDesc, JointId, JointKind};
use watch::Watch;

/// Gravity in cm/s², Unreal's default.
pub const DEFAULT_GRAVITY_Z: f32 = -980.0;

/// kg per cm³ used when a body does not state its mass: a 1 m crate weighs 100 kg.
const DEFAULT_DENSITY: f32 = 1.0e-4;

/// What a body is made of. Capsules and cylinders stand along Z.
#[derive(Clone, Debug)]
pub enum Shape {
    Box {
        half_extent: Vec3,
    },
    Sphere {
        radius: f32,
    },
    /// `half_height` includes the rounded caps, as in Unreal.
    Capsule {
        radius: f32,
        half_height: f32,
    },
    Cylinder {
        radius: f32,
        half_height: f32,
    },
    Solid(Solid),
    /// Several shapes that belong together, each at its own place.
    Group(Vec<(Vec3, Quat, Shape)>),
}

/// A shape made from points. Copies share the same data.
#[derive(Clone)]
pub struct Solid {
    shape: SharedShape,
    /// Turns the shape the way it was asked for.
    turn: Quat,
}

impl From<SharedShape> for Solid {
    fn from(shape: SharedShape) -> Self {
        Self { shape, turn: Quat::IDENTITY }
    }
}

impl Solid {
    /// The tightest shape without dents around some points.
    pub fn hull(points: &[Vec3]) -> Option<Self> {
        SharedShape::convex_hull(points).map(Self::from)
    }

    /// Exactly these triangles, seen from both sides. There is no inside, so
    /// this is not for things that physics moves around.
    pub fn triangles(points: Vec<Vec3>, triangles: Vec<[u32; 3]>) -> Option<Self> {
        let flags = TriMeshFlags::FIX_INTERNAL_EDGES_TWO_SIDED
            | TriMeshFlags::DELETE_DEGENERATE_TRIANGLES
            | TriMeshFlags::DELETE_DUPLICATE_TRIANGLES;
        SharedShape::trimesh_with_flags(points, triangles, flags).ok().map(Self::from)
    }

    /// Ground around the origin with a height at every point of a grid, row by
    /// row along X. `size` is how far it reaches along X and Y. `holes` says
    /// for every square between four points whether it is missing; it may be
    /// empty. Squares are split between their second and third corner.
    pub fn ground(heights: &[f32], count: [usize; 2], size: [f32; 2], holes: &[bool]) -> Option<Self> {
        let [nx, ny] = count;
        if nx < 2 || ny < 2 || heights.len() != nx * ny {
            return None;
        }
        // The solver has Y up. Turned a quarter around X, its rows run against ours.
        let columns = (0..nx).flat_map(|x| (0..ny).rev().map(move |y| heights[y * nx + x]));
        let grid = Array2::new(ny, nx, columns.collect());
        let mut field =
            HeightField::with_flags(grid, Vec3::new(size[0], 1.0, size[1]), HeightFieldFlags::FIX_INTERNAL_EDGES);
        for y in 0..ny - 1 {
            for x in 0..nx - 1 {
                let mut status = HeightFieldCellStatus::ZIGZAG_SUBDIVISION;
                if holes.get(y * (nx - 1) + x) == Some(&true) {
                    status |= HeightFieldCellStatus::CELL_REMOVED;
                }
                field.set_cell_status(ny - 2 - y, x, status);
            }
        }
        Some(Self { shape: SharedShape::new(field), turn: Quat::from_rotation_x(std::f32::consts::FRAC_PI_2) })
    }

    /// Whether anybody else has the same data, like a body.
    pub fn is_shared(&self) -> bool {
        std::sync::Arc::strong_count(&self.shape.0) > 1
    }

    pub fn scaled(&self, scale: Vec3) -> Option<Self> {
        if scale == Vec3::ONE {
            return Some(self.clone());
        }
        if let Some(mesh) = self.shape.as_trimesh() {
            return Some(SharedShape::new(mesh.clone().scaled(scale)).into());
        }
        if let Some(field) = self.shape.as_heightfield() {
            let scaled = field.clone().scaled(Vec3::new(scale.x, scale.z, scale.y));
            return Some(Self { shape: SharedShape::new(scaled), turn: self.turn });
        }
        self.shape.as_convex_polyhedron()?.clone().scaled(scale).map(|hull| SharedShape::new(hull).into())
    }
}

impl fmt::Debug for Solid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Solid({:?})", self.shape.shape_type())
    }
}

impl Shape {
    /// The rapier shape, plus the rotation that stands it along Z.
    fn build(self) -> (SharedShape, Pose) {
        match self {
            Self::Box { half_extent: h } => (SharedShape::cuboid(h.x, h.y, h.z), Pose::identity()),
            Self::Sphere { radius } => (SharedShape::ball(radius), Pose::identity()),
            Self::Capsule { radius, half_height } => {
                (SharedShape::capsule_z((half_height - radius).max(0.0), radius), Pose::identity())
            }
            Self::Cylinder { radius, half_height } => (
                SharedShape::cylinder(half_height, radius),
                Pose::from_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)),
            ),
            Self::Solid(Solid { shape, turn }) => (shape, Pose::from_rotation(turn)),
            group @ Self::Group(_) => {
                let parts = group.parts().into_iter().map(|(shape, pose)| (pose, shape));
                (SharedShape::compound(parts.collect()), Pose::identity())
            }
        }
    }

    /// Every single shape in it, with its place.
    fn parts(self) -> Vec<(SharedShape, Pose)> {
        let Self::Group(members) = self else { return vec![self.build()] };
        let placed = members.into_iter().flat_map(|(position, rotation, shape)| {
            let pose = Pose::from_parts(position, rotation);
            shape.parts().into_iter().map(move |(shape, own)| (shape, pose * own))
        });
        placed.collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BodyKind {
    /// Never moves on its own.
    Static,
    /// Moved by gameplay code; pushes dynamic bodies but is never pushed.
    Kinematic,
    /// The same, but it goes where it wants to. Whoever looks for a way does
    /// not count on it to stay where it is.
    Character,
    /// Simulated. `None` derives the mass from the volume.
    Dynamic { mass_kg: Option<f32> },
    /// Reports overlaps and blocks nothing.
    Trigger,
    /// Stands in for a dynamic body that another computer simulates. Gameplay
    /// code moves it, but whoever touches it takes it for a dynamic one.
    Puppet { mass_kg: Option<f32> },
}

impl BodyKind {
    /// What stands in for this one while another computer simulates it.
    pub fn as_puppet(self) -> Self {
        match self {
            Self::Dynamic { mass_kg } => Self::Puppet { mass_kg },
            other => other,
        }
    }

    /// Whether it goes wherever gameplay code wants to have it.
    pub fn is_moved_by_code(self) -> bool {
        matches!(self, Self::Kinematic | Self::Character | Self::Puppet { .. })
    }
}

/// Marks bodies that only stand in for dynamic ones.
const PUPPET: u128 = 1;
/// Marks bodies that walk around on their own.
const CHARACTER: u128 = 2;
/// Marks the colliders of characters that others can pass through. The rest of
/// the number is the owner.
const YIELDS: u128 = 1 << 64;

/// Whom a question to the scene leaves out.
#[derive(Clone, Copy, Debug, Default)]
pub struct Except {
    pub owner: Option<u64>,
    /// All characters that yield, see [`PhysicsScene::set_yielding`].
    pub yielding: bool,
}

impl From<Option<u64>> for Except {
    fn from(owner: Option<u64>) -> Self {
        Self { owner, yielding: false }
    }
}

impl Except {
    fn covers(&self, collider: &Collider) -> bool {
        Some(collider.user_data as u64) == self.owner || self.yielding && collider.user_data & YIELDS != 0
    }
}

fn walks_around(body: &RigidBody) -> bool {
    body.user_data == CHARACTER
}

#[derive(Clone, Debug)]
pub struct BodyDesc {
    pub shape: Shape,
    pub kind: BodyKind,
    pub position: Vec3,
    pub rotation: Quat,
    pub friction: f32,
    pub restitution: f32,
    /// Returned with every hit and overlap. The engine stores the actor here.
    pub owner: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BodyId(RigidBodyHandle);

/// Result of a line trace or a sweep.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub body: BodyId,
    pub owner: u64,
    /// Distance travelled before contact.
    pub distance: f32,
    /// Centre of the swept shape at contact, or the hit point for a trace.
    pub location: Vec3,
    /// Contact point on the surface that was hit.
    pub point: Vec3,
    /// Surface normal, pointing back at whatever was moving.
    pub normal: Vec3,
    pub is_dynamic: bool,
    /// The shape already overlapped the body before moving.
    pub started_inside: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlapEvent {
    pub trigger: u64,
    pub other: u64,
    pub began: bool,
}

/// How physics moves a body: in cm and radians per second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    pub velocity: Vec3,
    pub spin: Vec3,
    pub is_awake: bool,
}

pub struct PhysicsScene {
    world: PhysicsWorld,
    watch: Watch,
    /// Owners of triggers, and who is in them.
    touching: BTreeSet<(u64, u64)>,
    /// See [`PhysicsScene::add_joint`].
    ground: Option<BodyId>,
}

/// Threads that do nothing but physics, for all scenes. Others may be busy with
/// long work, and a frame must never wait for that. What comes out does not
/// depend on their number.
pub fn threads() -> Option<Arc<ThreadPool>> {
    static THREADS: OnceLock<Option<Arc<ThreadPool>>> = OnceLock::new();
    let start = || {
        let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
        let threads =
            ThreadPoolBuilder::new().num_threads((cores / 2).clamp(1, 12)).thread_name(|i| format!("physics {i}"));
        threads.build().ok().map(Arc::new)
    };
    THREADS.get_or_init(start).clone()
}

impl Default for PhysicsScene {
    fn default() -> Self {
        Self::new(DEFAULT_GRAVITY_Z)
    }
}

impl PhysicsScene {
    pub fn new(gravity_z: f32) -> Self {
        let mut world = PhysicsWorld::new();
        world.gravity = Vec3::new(0.0, 0.0, gravity_z);
        // The solver's tolerances assume metres unless told otherwise.
        world.integration_parameters.length_unit = 100.0;
        // A ragdoll is many bodies resting on each other and the floor.
        // More iterations keep them from sinking and being pushed back out.
        world.integration_parameters.num_solver_iterations = 16;
        world.physics_pipeline.set_thread_pool(threads());
        Self { world, watch: Watch::default(), touching: BTreeSet::new(), ground: None }
    }

    pub fn add_body(&mut self, desc: &BodyDesc) -> BodyId {
        let builder = match desc.kind {
            BodyKind::Static | BodyKind::Trigger => RigidBodyBuilder::fixed(),
            BodyKind::Kinematic => RigidBodyBuilder::kinematic_position_based(),
            BodyKind::Character => RigidBodyBuilder::kinematic_position_based().user_data(CHARACTER),
            BodyKind::Puppet { .. } => RigidBodyBuilder::kinematic_position_based().user_data(PUPPET),
            BodyKind::Dynamic { .. } => RigidBodyBuilder::dynamic(),
        };
        let body = self.world.insert_body(builder.pose(Pose::from_parts(desc.position, desc.rotation)));
        let parts = desc.shape.clone().parts();
        let share = 1.0 / parts.len().max(1) as f32;
        for (shape, local) in parts {
            let collider = ColliderBuilder::new(shape)
                .position(local)
                .friction(desc.friction)
                .restitution(desc.restitution)
                .user_data(u128::from(desc.owner));
            let collider = match desc.kind {
                BodyKind::Dynamic { mass_kg: Some(mass) } | BodyKind::Puppet { mass_kg: Some(mass) } => {
                    collider.mass(mass * share)
                }
                BodyKind::Dynamic { mass_kg: None } | BodyKind::Puppet { mass_kg: None } => {
                    collider.density(DEFAULT_DENSITY)
                }
                BodyKind::Trigger => collider
                    .sensor(true)
                    .active_events(ActiveEvents::COLLISION_EVENTS)
                    .active_collision_types(ActiveCollisionTypes::all()),
                BodyKind::Static | BodyKind::Kinematic | BodyKind::Character => collider,
            };
            self.world.insert_collider(collider, Some(body));
        }
        self.update_queries(body);
        self.watch_body(body);
        BodyId(body)
    }

    /// Turns sleeping on or off, so ragdoll parts do not freeze stretched.
    pub fn set_body_sleeping(&mut self, body: BodyId, sleeping: bool) {
        if let Some(body) = self.world.bodies.get_mut(body.0) {
            if sleeping { body.sleep(); } else { body.wake_up(true); }
        }
    }

    /// Puts a body's colliders in their own collision group so ragdoll parts
    /// cannot bump into each other and explode.
    pub fn set_body_collision_groups(&mut self, body: BodyId, memberships: u32, filter: u32) {
        use rapier3d::geometry::{Group, InteractionGroups, InteractionTestMode};
        let groups = InteractionGroups::new(
            Group::from_bits_truncate(memberships),
            Group::from_bits_truncate(filter),
            InteractionTestMode::And,
        );
        for (_, collider) in self.world.colliders.iter_mut() {
            if collider.parent() == Some(body.0) {
                collider.set_collision_groups(groups);
            }
        }
    }

    /// Sets restitution on every collider, used by tests to find a bouncy floor.
    pub fn set_restitution(&mut self, value: f32) {
        for (_, collider) in self.world.colliders.iter_mut() {
            collider.set_restitution(value);
        }
    }

    /// Turns on continuous collision detection, so fast bodies cannot pass
    /// through the floor and come out the other side.
    pub fn set_ccd(&mut self, id: BodyId, enabled: bool) {
        if let Some(body) = self.world.bodies.get_mut(id.0) {
            body.enable_ccd(enabled);
        }
    }

    pub fn remove_body(&mut self, id: BodyId) {
        self.unwatch_body(id.0);
        self.world.remove_body(id.0);
    }

    /// Lets traces and sweeps see a body that was just added or teleported.
    /// Normally they learn about it during the next step.
    fn update_queries(&mut self, body: RigidBodyHandle) {
        let world = &mut self.world;
        let body = &world.bodies[body];
        for &collider in body.colliders() {
            let shape = &mut world.colliders[collider];
            if let Some(offset) = shape.position_wrt_parent() {
                shape.set_position(*body.position() * *offset);
            }
            let aabb = shape.compute_aabb();
            world.broad_phase.set_aabb(&world.integration_parameters, collider, aabb);
        }
    }

    /// Returns who has come into triggers and who has left them. However many
    /// shapes somebody is made of, that is told once.
    pub fn step(&mut self, dt: f32) -> Vec<OverlapEvent> {
        self.world.integration_parameters.dt = dt;
        self.world.step();
        self.watch_movements();
        let now = self.find_touching();
        let before = std::mem::replace(&mut self.touching, now);
        let event = |began| move |&(trigger, other): &(u64, u64)| OverlapEvent { trigger, other, began };
        let ended = before.difference(&self.touching).map(event(false));
        ended.chain(self.touching.difference(&before).map(event(true))).collect()
    }

    fn find_touching(&self) -> BTreeSet<(u64, u64)> {
        let pairs = self.world.intersection_pairs().filter(|(.., is_real)| *is_real);
        let owners = pairs.filter_map(|(_, a, _, b, _)| {
            let (trigger, other) = if a.is_sensor() { (a, b) } else { (b, a) };
            (trigger.is_sensor() && !other.is_sensor()).then_some((trigger.user_data as u64, other.user_data as u64))
        });
        owners.collect()
    }

    /// Owners of triggers, and who was in them after the last step.
    pub fn touching(&self) -> impl Iterator<Item = (u64, u64)> {
        self.touching.iter().copied()
    }

    /// Those who are said to be in triggers already have been told so.
    pub fn set_touching(&mut self, pairs: impl IntoIterator<Item = (u64, u64)>) {
        self.touching = pairs.into_iter().collect();
    }

    /// Pushes a dynamic body the way a wave or an explosion would.
    pub fn apply_impulse(&mut self, id: BodyId, impulse: Vec3) {
        if let Some(body) = self.world.bodies.get_mut(id.0) {
            body.apply_impulse(impulse, true);
        }
    }

    /// Which way a body points.
    pub fn rotation(&self, id: BodyId) -> Quat {
        self.world.bodies.get(id.0).map_or(Quat::IDENTITY, |body| *body.rotation())
    }

    /// Points a body, the way a steering wheel would.
    pub fn set_rotation(&mut self, id: BodyId, rotation: Quat) {
        if let Some(body) = self.world.bodies.get_mut(id.0) {
            body.set_rotation(rotation, true);
        }
    }

    /// How fast a body turns around its up axis.
    pub fn spin(&self, id: BodyId) -> f32 {
        self.world.bodies.get(id.0).map_or(0.0, |body| body.angvel().z)
    }

    /// Turns a body around its up axis, the way a steering wheel would.
    pub fn set_spin(&mut self, id: BodyId, spin: f32) {
        if let Some(body) = self.world.bodies.get_mut(id.0) {
            let mut ang = body.angvel();
            ang.z = spin;
            body.set_angvel(ang, true);
        }
    }

    /// Slows a dynamic body the way water drags.
    pub fn set_linear_damping(&mut self, id: BodyId, damping: f32) {
        if let Some(body) = self.world.bodies.get_mut(id.0) {
            body.set_linear_damping(damping);
        }
    }

    pub fn pose(&self, id: BodyId) -> Option<(Vec3, Quat)> {
        self.world.bodies.get(id.0).map(|b| (b.translation(), *b.rotation()))
    }

    pub fn is_awake(&self, id: BodyId) -> bool {
        self.world.bodies.get(id.0).is_some_and(|b| b.is_dynamic() && !b.is_sleeping())
    }

    /// Moves a kinematic body during the next step, so it pushes what it meets.
    pub fn move_kinematic(&mut self, id: BodyId, position: Vec3, rotation: Quat) {
        if let Some(body) = self.world.bodies.get_mut(id.0) {
            body.set_next_kinematic_position(Pose::from_parts(position, rotation));
        }
    }

    /// Moves a body at once, pushing nothing.
    pub fn teleport(&mut self, id: BodyId, position: Vec3, rotation: Quat) {
        // Something that never moves has gone from one place and come to another.
        let is_fixed = self.world.bodies.get(id.0).is_some_and(|body| body.is_fixed());
        if is_fixed {
            self.unwatch_body(id.0);
        }
        if let Some(body) = self.world.bodies.get_mut(id.0) {
            body.set_position(Pose::from_parts(position, rotation), true);
            self.update_queries(id.0);
        }
        if is_fixed {
            self.watch_body(id.0);
        }
    }

    /// Puts something that nothing is pushed by, such as a trigger, where it
    /// belongs, if it is not there yet.
    pub fn follow(&mut self, id: BodyId, position: Vec3, rotation: Quat) {
        let is_there = self
            .pose(id)
            .is_none_or(|(at, turned)| at.distance_squared(position) < 1e-4 && 1.0 - turned.dot(rotation).abs() < 1e-6);
        if !is_there {
            self.teleport(id, position, rotation);
        }
    }

    pub fn velocity(&self, id: BodyId) -> Vec3 {
        self.world.bodies.get(id.0).map_or(Vec3::ZERO, |b| b.linvel())
    }

    pub fn set_velocity(&mut self, id: BodyId, velocity: Vec3) {
        if let Some(body) = self.world.bodies.get_mut(id.0) {
            body.set_linvel(velocity, true);
        }
    }

    /// `None` for bodies that physics does not move.
    pub fn motion(&self, id: BodyId) -> Option<Motion> {
        let body = self.world.bodies.get(id.0).filter(|body| body.is_dynamic())?;
        Some(Motion { velocity: body.linvel(), spin: body.angvel(), is_awake: !body.is_sleeping() })
    }

    /// Finds out who touches whom without moving anybody. Bodies that touch for
    /// the first time wake each other up, so this has to come before they are
    /// put to sleep with [`PhysicsScene::set_motion`].
    pub fn find_contacts(&mut self) {
        self.world.detect_collisions(&(), &());
    }

    pub fn set_motion(&mut self, id: BodyId, motion: Motion) {
        let Some(body) = self.world.bodies.get_mut(id.0).filter(|body| body.is_dynamic()) else { return };
        if motion.is_awake {
            body.set_linvel(motion.velocity, true);
            body.set_angvel(motion.spin, true);
        } else {
            body.sleep();
        }
    }

    pub fn velocity_at(&self, id: BodyId, point: Vec3) -> Vec3 {
        self.world.bodies.get(id.0).map_or(Vec3::ZERO, |b| b.velocity_at_point(point))
    }

    pub fn mass(&self, id: BodyId) -> f32 {
        self.world.bodies.get(id.0).map_or(0.0, |b| b.mass())
    }

    /// `impulse` is in kg·cm/s.
    pub fn add_impulse_at(&mut self, id: BodyId, impulse: Vec3, point: Vec3) {
        if let Some(body) = self.world.bodies.get_mut(id.0) {
            body.apply_impulse_at_point(impulse, point, true);
        }
    }

    /// First blocking hit on the segment, ignoring triggers and `ignore_owner`.
    pub fn line_trace(&self, start: Vec3, end: Vec3, ignore_owner: Option<u64>) -> Option<Hit> {
        let delta = end - start;
        let length = delta.length();
        if length < 1e-6 {
            return None;
        }
        let direction = delta / length;
        let keep = |_: ColliderHandle, c: &Collider| Some(c.user_data as u64) != ignore_owner;
        let filter = QueryFilter::default().exclude_sensors().predicate(&keep);
        let cast = |from: Vec3| self.world.cast_ray_and_get_normal(&Ray::new(from, direction), length, true, filter);
        // A ray right through a corner may slip between the triangles that meet
        // there. A second one a hair beside it finds what the first one missed.
        let side = direction.any_orthonormal_vector();
        let beside = cast(start + (side * 0.6 + direction.cross(side) * 0.8) * 0.01);
        let (handle, hit) = match (cast(start), beside) {
            (Some(hit), Some(other)) if other.1.time_of_impact < hit.1.time_of_impact - 1.0 => other,
            (Some(hit), _) => hit,
            (None, other) => other?,
        };
        let point = start + direction * hit.time_of_impact;
        let started_inside = hit.time_of_impact <= 0.0;
        Some(self.make_hit(handle, hit.time_of_impact, point, point, hit.normal, started_inside))
    }

    /// Lets a character pass through others that yield as well. They have to
    /// take care of each other in some other way.
    pub fn set_yielding(&mut self, id: BodyId, yields: bool) {
        let Some(body) = self.world.bodies.get(id.0) else { return };
        for collider in body.colliders().to_vec() {
            let owner = u128::from(self.world.colliders[collider].user_data as u64);
            let data = if yields { owner | YIELDS } else { owner };
            // Whatever is touched is looked at again in the next step.
            if self.world.colliders[collider].user_data != data {
                self.world.colliders[collider].user_data = data;
            }
        }
    }

    /// Moves `shape` from `start` by `delta` and returns the first blocking hit.
    pub fn sweep(&self, shape: Shape, start: Vec3, delta: Vec3, except: impl Into<Except>) -> Option<Hit> {
        let length = delta.length();
        if length < 1e-6 {
            return None;
        }
        let direction = delta / length;
        let (built, local) = shape.build();
        let pose = Pose::from_translation(start) * local;
        let except = except.into();
        let keep = |_: ColliderHandle, collider: &Collider| !except.covers(collider);
        let filter = QueryFilter::default().exclude_sensors().predicate(&keep);
        let options = ShapeCastOptions::with_max_time_of_impact(length);
        let (handle, hit) = self.world.cast_shape(&pose, direction, &*built, options, filter)?;
        let started_inside = hit.status == ShapeCastStatus::PenetratingOrWithinTargetDist;
        let location = start + direction * hit.time_of_impact;
        Some(self.make_hit(handle, hit.time_of_impact, location, hit.witness1, hit.normal1, started_inside))
    }

    /// The move that takes `shape` out of the body it overlaps the most.
    pub fn push_out(&self, shape: Shape, position: Vec3, except: impl Into<Except>) -> Option<Vec3> {
        let (built, local) = shape.build();
        let pose = Pose::from_translation(position) * local;
        let except = except.into();
        let keep = |_: ColliderHandle, collider: &Collider| !except.covers(collider);
        let filter = QueryFilter::default().exclude_sensors().predicate(&keep);
        self.world
            .intersect_shape(pose, &*built, filter)
            .filter_map(|(_, other)| {
                let touching = contact(other.position(), other.shape(), &pose, &*built, 0.0).ok()??;
                (touching.dist < 0.0).then(|| touching.normal1 * -touching.dist)
            })
            .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
    }

    fn make_hit(
        &self,
        handle: ColliderHandle,
        distance: f32,
        location: Vec3,
        point: Vec3,
        normal: Vec3,
        started_inside: bool,
    ) -> Hit {
        let collider = &self.world.colliders[handle];
        let body = collider.parent().expect("every collider belongs to a body");
        let is_dynamic = self.world.bodies[body].is_dynamic() || self.world.bodies[body].user_data == PUPPET;
        Hit {
            body: BodyId(body),
            owner: collider.user_data as u64,
            distance,
            location,
            point,
            normal,
            is_dynamic,
            started_inside,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn body(shape: Shape, kind: BodyKind, position: Vec3, owner: u64) -> BodyDesc {
        BodyDesc { shape, kind, position, rotation: Quat::IDENTITY, friction: 0.7, restitution: 0.0, owner }
    }

    fn cube(half: f32) -> Shape {
        Shape::Box { half_extent: Vec3::splat(half) }
    }

    /// A 20 m floor whose top is at z = 0.
    fn scene_with_floor() -> PhysicsScene {
        let mut scene = PhysicsScene::default();
        let floor = Shape::Box { half_extent: Vec3::new(1000.0, 1000.0, 50.0) };
        scene.add_body(&body(floor, BodyKind::Static, Vec3::new(0.0, 0.0, -50.0), 1));
        scene
    }

    #[test]
    fn a_dropped_crate_comes_to_rest_on_the_floor() {
        let mut scene = scene_with_floor();
        let id = scene.add_body(&body(cube(50.0), BodyKind::Dynamic { mass_kg: None }, Vec3::new(0.0, 0.0, 300.0), 2));
        for _ in 0..180 {
            scene.step(DT);
        }
        let (position, _) = scene.pose(id).unwrap();
        assert!((position.z - 50.0).abs() < 1.0, "rests at {position}");
        assert!(scene.velocity(id).length() < 1.0);
        assert!((scene.mass(id) - 100.0).abs() < 0.5, "mass {}", scene.mass(id));
    }

    /// Replays and games over a network rely on this.
    #[test]
    fn the_number_of_threads_changes_nothing() {
        let run = |threads: usize| {
            let mut scene = scene_with_floor();
            let pool = ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
            scene.world.physics_pipeline.set_thread_pool(Some(Arc::new(pool)));
            scene.add_body(&body(cube(150.0), BodyKind::Trigger, Vec3::Z * 60.0, 2));
            let crates: Vec<_> = (0..400_u32)
                .map(|i| {
                    let layer =
                        Vec3::new((i % 7) as f32 * 45.0, (i / 7 % 7) as f32 * 45.0, (i / 49) as f32 * 70.0 + 80.0);
                    // A little crooked, so that they do not just stand on each other.
                    let lean = Quat::from_rotation_x(i as f32 * 0.37);
                    let desc = body(cube(20.0), BodyKind::Dynamic { mass_kg: None }, layer - 140.0, 10 + u64::from(i));
                    scene.add_body(&BodyDesc { rotation: lean, ..desc })
                })
                .collect();
            let overlaps: Vec<_> = (0..200).flat_map(|_| scene.step(DT)).collect();
            (crates.iter().map(|id| scene.pose(*id).unwrap()).collect::<Vec<_>>(), overlaps)
        };
        let (alone, overlaps) = run(1);
        assert!(overlaps.len() > 100, "{} times something was in the way", overlaps.len());
        assert!(alone.iter().all(|(place, _)| place.is_finite()));
        assert_eq!((alone, overlaps), run(8));
    }

    #[test]
    fn queries_report_distance_point_and_normal() {
        let scene = scene_with_floor();
        let trace = scene.line_trace(Vec3::new(10.0, 0.0, 500.0), Vec3::new(10.0, 0.0, -500.0), None).unwrap();
        assert!((trace.distance - 500.0).abs() < 0.01 && trace.normal.distance(Vec3::Z) < 1e-3, "{trace:?}");
        assert_eq!(trace.owner, 1);

        let capsule = Shape::Capsule { radius: 42.0, half_height: 96.0 };
        let sweep = scene.sweep(capsule, Vec3::new(0.0, 0.0, 200.0), Vec3::new(0.0, 0.0, -300.0), None).unwrap();
        assert!((sweep.distance - 104.0).abs() < 0.05, "{sweep:?}");
        assert!((sweep.location.z - 96.0).abs() < 0.05 && sweep.point.z.abs() < 0.05, "{sweep:?}");
        assert!(sweep.normal.distance(Vec3::Z) < 1e-2 && !sweep.started_inside, "{sweep:?}");

        assert!(scene.line_trace(Vec3::Z * 500.0, Vec3::Z * -500.0, Some(1)).is_none(), "owner is ignored");
    }

    #[test]
    fn overlapping_shapes_are_pushed_out_along_the_shortest_way() {
        let scene = scene_with_floor();
        let push = scene.push_out(Shape::Sphere { radius: 20.0 }, Vec3::new(0.0, 0.0, 15.0), None).unwrap();
        assert!(push.distance(Vec3::new(0.0, 0.0, 5.0)) < 0.01, "{push}");
        assert!(scene.push_out(Shape::Sphere { radius: 20.0 }, Vec3::new(0.0, 0.0, 30.0), None).is_none());
    }

    /// Two steps up, one metre deep and 30 cm high each, as loose triangles.
    fn stairs() -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut points = Vec::new();
        for (x, z) in [(0.0, 0.0), (0.0, 30.0), (100.0, 30.0), (100.0, 60.0), (200.0, 60.0)] {
            points.extend([Vec3::new(x, -100.0, z), Vec3::new(x, 100.0, z)]);
        }
        let quads = (0..4).map(|i| i * 2);
        (points, quads.flat_map(|a| [[a, a + 2, a + 1], [a + 1, a + 2, a + 3]]).collect())
    }

    #[test]
    fn triangles_stop_things_and_a_hull_bridges_their_dents() {
        let (points, triangles) = stairs();
        let hull = Solid::hull(&points).unwrap();
        for (solid, expected) in [(Solid::triangles(points, triangles).unwrap(), 30.0), (hull, 45.0)] {
            let mut scene = PhysicsScene::default();
            scene.add_body(&body(Shape::Solid(solid.clone()), BodyKind::Static, Vec3::ZERO, 1));
            let down = |scene: &PhysicsScene, x: f32| {
                scene.line_trace(Vec3::new(x, 0.0, 500.0), Vec3::new(x, 0.0, -500.0), None).unwrap().point.z
            };
            assert!((down(&scene, 50.0) - expected).abs() < 0.01, "{solid:?}: {}", down(&scene, 50.0));

            // Twice as large, next to the first one.
            let large = solid.scaled(Vec3::splat(2.0)).unwrap();
            scene.add_body(&body(Shape::Solid(large), BodyKind::Static, Vec3::new(1000.0, 0.0, 0.0), 2));
            assert!((down(&scene, 1100.0) - expected * 2.0).abs() < 0.01);

            let ball = body(Shape::Sphere { radius: 20.0 }, BodyKind::Dynamic { mass_kg: None }, Vec3::ZERO, 3);
            let ball = scene.add_body(&BodyDesc { position: Vec3::new(150.0, 0.0, 200.0), ..ball });
            (0..90).for_each(|_| drop(scene.step(DT)));
            let height = scene.pose(ball).unwrap().0.z;
            assert!((height - 80.0).abs() < 2.0 || expected > 40.0, "the ball lies on the upper step: {height}");
        }
    }

    #[test]
    fn ground_has_the_heights_it_was_given() {
        // 4 by 3 points, two metres apart, rising along X and with a bump.
        let mut heights: Vec<f32> = (0..12).map(|i| (i % 4) as f32 * 50.0).collect();
        heights[6] = 300.0; // x = 2, y = 1
        let mut holes = vec![false; 6];
        holes[0] = true; // between x = 0 and 1, y = 0 and 1
        let ground = Solid::ground(&heights, [4, 3], [600.0, 400.0], &holes).unwrap();
        let mut scene = PhysicsScene::default();
        let shift = Vec3::new(1000.0, 0.0, 20.0);
        let trunk = Shape::Capsule { radius: 10.0, half_height: 100.0 };
        let group = vec![
            (Vec3::ZERO, Quat::IDENTITY, Shape::Solid(ground.clone())),
            (Vec3::new(250.0, 150.0, 200.0), Quat::IDENTITY, trunk),
        ];
        scene.add_body(&body(Shape::Group(group), BodyKind::Static, shift, 1));
        let down = |scene: &PhysicsScene, x: f32, y: f32| {
            let from = shift + Vec3::new(x, y, 1000.0);
            scene.line_trace(from, from - Vec3::Z * 2000.0, None).map(|hit| (hit.point.z - shift.z, hit.normal))
        };
        let (height, normal) = down(&scene, 201.0, -199.0).unwrap();
        assert!((height - 125.0).abs() < 2.0 && normal.z > 0.6 && normal.x < -0.1, "{height} {normal}");
        assert!((down(&scene, 100.0, 0.0).unwrap().0 - 300.0).abs() < 0.1, "the bump is where it was put");
        // Squares are split from (x + 1, y) to (x, y + 1), so the bump only
        // reaches the middle of two of the four squares around it.
        for (x, y, expected) in [(0.0, -100.0, 75.0), (200.0, -100.0, 225.0), (0.0, 100.0, 175.0)] {
            let height = down(&scene, x, y).unwrap().0;
            assert!((height - expected).abs() < 0.1, "{height} at {x}, {y}");
        }
        assert!(down(&scene, -200.0, -100.0).is_none(), "a hole is open");
        assert!((down(&scene, 250.0, 150.0).unwrap().0 - 300.0).abs() < 0.1, "the trunk stands on the same body");

        let capsule = Shape::Capsule { radius: 42.0, half_height: 96.0 };
        let sweep = scene.sweep(capsule, shift + Vec3::new(200.0, -100.0, 600.0), Vec3::Z * -900.0, None).unwrap();
        // Capsules touch slopes with their side.
        assert!((sweep.location.z - shift.z - 331.0).abs() < 8.0, "{sweep:?}");
        let double = ground.scaled(Vec3::new(1.0, 1.0, 2.0)).unwrap();
        scene.add_body(&body(Shape::Solid(double), BodyKind::Static, shift - Vec3::X * 1000.0, 2));
        assert!((down(&scene, -899.5, 0.5).unwrap().0 - 600.0).abs() < 4.0);
    }

    #[test]
    fn rays_do_not_slip_through_corners_of_the_ground() {
        let heights: Vec<f32> = (0..81).map(|i| ((i * 7919) % 97) as f32).collect();
        let ground = Solid::ground(&heights, [9, 9], [800.0, 800.0], &[]).unwrap();
        let mut scene = PhysicsScene::default();
        scene.add_body(&body(Shape::Solid(ground), BodyKind::Static, Vec3::ZERO, 1));
        for i in 0..33 * 33 {
            let at = Vec3::new((i % 33) as f32 * 24.0 - 384.0, (i / 33) as f32 * 24.0 - 384.0, 0.0);
            let corner = Vec3::new((at.x / 100.0).round() * 100.0, (at.y / 100.0).round() * 100.0, 0.0);
            for place in [at, corner] {
                let place = place.clamp(Vec3::splat(-399.0), Vec3::splat(399.0));
                let hit = scene.line_trace(place + Vec3::Z * 500.0, place - Vec3::Z * 500.0, None);
                assert!(hit.is_some(), "nothing below {place}");
            }
        }
    }

    #[test]
    fn queries_follow_teleported_and_removed_bodies_at_once() {
        let mut scene = PhysicsScene::default();
        let id = scene.add_body(&body(cube(50.0), BodyKind::Dynamic { mass_kg: None }, Vec3::ZERO, 2));
        let trace =
            |scene: &PhysicsScene, x: f32| scene.line_trace(Vec3::new(x, 0.0, 200.0), Vec3::new(x, 0.0, -200.0), None);
        assert!(trace(&scene, 0.0).is_some());
        scene.teleport(id, Vec3::new(500.0, 0.0, 0.0), Quat::IDENTITY);
        assert!(trace(&scene, 0.0).is_none() && trace(&scene, 500.0).is_some());
        scene.remove_body(id);
        assert!(trace(&scene, 500.0).is_none());
        scene.step(DT);
    }

    #[test]
    fn triggers_report_enter_and_leave_but_block_nothing() {
        let mut scene = scene_with_floor();
        scene.add_body(&body(cube(50.0), BodyKind::Trigger, Vec3::new(0.0, 0.0, 300.0), 7));
        scene.add_body(&body(cube(10.0), BodyKind::Dynamic { mass_kg: None }, Vec3::new(0.0, 0.0, 500.0), 8));
        let events: Vec<_> = (0..180).flat_map(|_| scene.step(DT)).collect();
        assert_eq!(
            events,
            [OverlapEvent { trigger: 7, other: 8, began: true }, OverlapEvent { trigger: 7, other: 8, began: false },]
        );
        assert!(scene.line_trace(Vec3::Z * 500.0, Vec3::Z * 200.0, None).is_none());
    }

    #[test]
    fn a_trigger_counts_everybody_once() {
        let mut scene = PhysicsScene::new(0.0);
        scene.add_body(&body(cube(100.0), BodyKind::Trigger, Vec3::ZERO, 7));
        // Two balls that belong together, one of which goes in first.
        let ball = |x: f32| (Vec3::X * x, Quat::IDENTITY, Shape::Sphere { radius: 10.0 });
        let dumbbell = Shape::Group(vec![ball(-40.0), ball(40.0)]);
        let kind = BodyKind::Dynamic { mass_kg: None };
        let id = scene.add_body(&body(dumbbell, kind, Vec3::X * -300.0, 8));
        scene.set_motion(id, Motion { velocity: Vec3::X * 300.0, spin: Vec3::ZERO, is_awake: true });
        let count = |scene: &mut PhysicsScene, steps: usize| {
            let events: Vec<_> = (0..steps).flat_map(|_| scene.step(DT)).collect();
            events.iter().map(|event| (event.other, event.began)).collect::<Vec<_>>()
        };
        assert_eq!(count(&mut scene, 60), [(8, true)]);
        assert_eq!(scene.touching().collect::<Vec<_>>(), [(7, 8)]);
        let motion = scene.motion(id).unwrap();
        assert!((motion.velocity.x - 300.0).abs() < 1.0 && motion.is_awake, "{motion:?}");

        // The same, going on from here: nobody is told again.
        let (place, rotation) = scene.pose(id).unwrap();
        let mut later = PhysicsScene::new(0.0);
        later.add_body(&body(cube(100.0), BodyKind::Trigger, Vec3::ZERO, 7));
        let copy = Shape::Group(vec![ball(-40.0), ball(40.0)]);
        let id = later.add_body(&BodyDesc { rotation, ..body(copy, kind, place, 8) });
        later.set_motion(id, motion);
        later.set_touching(scene.touching());
        assert_eq!(count(&mut later, 60), [(8, false)]);
        // Whoever is taken away has left.
        later.teleport(id, Vec3::ZERO, Quat::IDENTITY);
        assert_eq!(count(&mut later, 2), [(8, true)]);
        later.remove_body(id);
        assert_eq!(count(&mut later, 2), [(8, false)]);
    }

    #[test]
    fn a_pile_is_relied_on_from_the_beginning() {
        let mut scene = PhysicsScene::default();
        let floor = Shape::Box { half_extent: Vec3::new(2000.0, 2000.0, 50.0) };
        scene.add_body(&body(floor, BodyKind::Static, Vec3::Z * -50.0, 1));
        let kind = BodyKind::Dynamic { mass_kg: None };
        let pile = [50.0, 151.0, 252.0].map(|z| scene.add_body(&body(cube(50.0), kind, Vec3::Z * z, 2)));
        scene.step(DT);
        scene.take_stock();
        let beginning = scene.moment();
        let corner = Vec2::splat(100.0);
        (0..240).for_each(|_| drop(scene.step(DT)));
        assert!(!scene.has_changed(-corner, corner, beginning), "it only settles");

        // Now it falls over, which matters there and nowhere else.
        scene.set_velocity(pile[2], Vec3::X * 400.0);
        (0..240).for_each(|_| drop(scene.step(DT)));
        assert!(scene.has_changed(-corner, corner, beginning));
        let far = Vec2::new(0.0, 700.0);
        assert!(!scene.has_changed(far - corner, far + corner, beginning));
    }
}
