use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

use ferrum_asset::{Animator, Assets, Mesh, Pose, Skeleton, apply_delta, parent_chain, pin_chain};
use ferrum_core::{LinearColor, Mat4, Name, Quat, Reader, Rotator, Transform, Vec3, Writer, math::damp};
use ferrum_object::{Handle, Object, Pack};
use crate::{ActorId, World};
use ferrum_physics::{BodyDesc, BodyId, BodyKind, JointDesc, JointId, JointKind, PhysicsScene, Shape};

use crate::{Component, ComponentId, Ctx, TickGroup};

/// How far feet look for ground above and below the place they are at, in cm.
const FOOT_REACH: f32 = 45.0;

/// A mesh with joints, moved by a motion file or a single clip.
#[derive(Object)]
pub struct SkeletalMesh {
    #[property(category = "Mesh", asset = "mesh")]
    pub mesh: Name,
    /// A motion file such as `motions/robot.ron`, or one clip such as
    /// `models/robot.glb#Walk`. Without one the mesh keeps still.
    #[property(category = "Animation", asset = "motion")]
    pub motion: Name,
    /// Takes the place of everything the model is made of. May stay empty.
    #[property(category = "Material", asset = "material")]
    pub material: Name,
    /// Multiplies the colours of the model.
    #[property(category = "Material")]
    pub tint: LinearColor,
    /// Light given off, as a multiple of the colour.
    #[property(category = "Material", min = 0.0)]
    pub emissive: f32,
    /// Hidden things still move.
    #[property(category = "Rendering")]
    pub visible: bool,
    #[property(category = "Rendering")]
    pub cast_shadow: bool,
    /// How much feet adapt to uneven ground. Needs `legs` in the motion file.
    #[property(category = "Animation", min = 0.0, max = 1.0)]
    pub feet_on_ground: f32,
    /// The joint whose chain is pinned to where it stood when the lock caught
    /// it. Empty leaves the path alone, which is the default and costs nothing.
    #[property(category = "Animation")]
    pub lock: Name,
    /// The cartoon pull on top of the motion, 0 to 1. 0 leaves the path alone.
    #[property(category = "Animation", min = 0.0, max = 1.0)]
    pub squash: f32,
    /// The joint whose chain is solved toward `reach_target`, the way the
    /// spot lock pins a foot. Empty leaves the path alone.
    #[property(category = "Animation")]
    pub reach: Name,
    /// Where the chain reaches, in the model's own space — the same space the
    /// lock catches its anchor in.
    #[property(category = "Animation")]
    pub reach_target: Vec3,
    /// How far the solved chain moves toward the target, 0 to 1. 0 leaves the
    /// path alone.
    #[property(category = "Animation", min = 0.0, max = 1.0)]
    pub reach_weight: f32,
    #[doc(hidden)]
    #[state]
    pub numbers: BTreeMap<String, f32>,
    #[doc(hidden)]
    #[state]
    pub turns: BTreeMap<String, Quat>,
    #[doc(hidden)]
    #[state]
    pub shots: Shots,
    #[doc(hidden)]
    pub inner: Inner,
}

/// Clips that were asked for one by one.
#[derive(Default)]
pub struct Shots {
    waiting: Vec<Shot>,
    /// How many there have been, and the last of them.
    count: u32,
    last: VecDeque<Shot>,
    is_held: bool,
}

#[derive(Clone, Default)]
struct Shot {
    clip: String,
    /// Empty for the whole body.
    joint: String,
    over: f32,
}

/// How many clips somebody else can miss without missing them for good.
const MOST_SHOTS: usize = 4;

impl Pack for Shots {
    fn pack(&self, out: &mut Writer) {
        out.count(u64::from(self.count));
        out.count(self.last.len() as u64);
        for shot in &self.last {
            out.text(&shot.clip);
            out.text(&shot.joint);
            out.f32(shot.over);
        }
    }

    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        let count = input.count()? as u32;
        let new = count.saturating_sub(self.count) as usize;
        self.last.clear();
        for _ in 0..input.size()?.min(MOST_SHOTS) {
            let (clip, joint) = (input.text()?.to_owned(), input.text()?.to_owned());
            self.last.push_back(Shot { clip, joint, over: input.f32()? });
        }
        if !self.is_held {
            let old = self.last.len().saturating_sub(new);
            self.waiting.extend(self.last.iter().skip(old).cloned());
        }
        self.count = count;
        Some(())
    }
}

/// What changes while the mesh moves.
#[derive(Default)]
pub struct Inner {
    animator: Option<Animator>,
    /// The version of the content that the animator was made from.
    changes: u64,
    ground: Vec<Foot>,
    skinning: Vec<Mat4>,
    complained: bool,
    ragdoll: Option<Ragdoll>,
    /// The pose the last tick actually posed with, lock and squash included.
    posed: Option<Pose>,
    /// The mesh as the file has it.
    drawn: Option<Arc<Mesh>>,
    /// The mesh with the current morph weights blended in, when any move.
    morphed: Option<Arc<Mesh>>,
    /// The weights the blended mesh was made with.
    morph_weights: Vec<(String, f32)>,
    /// The pose before the squash of the last tick, for delta speeds.
    prev: Option<Pose>,
    /// Where a spot lock caught its joint: state, joint, anchor, chain.
    spot: Option<(String, usize, Vec3, Vec<usize>)>,
}

#[derive(Clone, Copy)]
struct Foot {
    height: f32,
    normal: Vec3,
}

impl Default for Foot {
    fn default() -> Self {
        Self { height: 0.0, normal: Vec3::Z }
    }
}

impl Default for SkeletalMesh {
    fn default() -> Self {
        Self {
            mesh: Name::new("Cube"),
            motion: Name::new(""),
            material: Name::new(""),
            tint: LinearColor::WHITE,
            emissive: 0.0,
            visible: true,
            cast_shadow: true,
            feet_on_ground: 0.0,
            lock: Name::new(""),
            squash: 0.0,
            reach: Name::new(""),
            reach_target: Vec3::ZERO,
            reach_weight: 0.0,
            numbers: BTreeMap::new(),
            turns: BTreeMap::new(),
            shots: Shots::default(),
            inner: Inner::default(),
        }
    }
}

/// One body per joint, held by ball joints, so the mesh can fall.
struct Ragdoll {
    bodies: Vec<BodyId>,
    joints: Vec<JointId>,
    skeleton: Arc<Skeleton>,
    base: Transform,
    root_base: Transform,
    root: usize,
}

impl Ragdoll {
    fn build(
        world: &mut World,
        actor: ActorId,
        this: ComponentId,
        skeleton: &Arc<Skeleton>,
        pose: &Pose,
    ) -> Result<Self, String> {
        let base = world.component_transform(this);
        // Build from the rest pose, not the animated one: the animation may
        // have the spine bent, and the ragdoll should start upright.
        let mut rest = vec![Transform::IDENTITY; skeleton.joints.len()];
        for (index, joint) in skeleton.joints.iter().enumerate() {
            rest[index] = match joint.parent {
                Some(parent) => rest[parent].then(&joint.rest),
                None => joint.rest.then(&base),
            };
        }
        let root = skeleton
            .joints
            .iter()
            .position(|joint| joint.parent.is_none())
            .unwrap_or(0);
        let mut bodies = Vec::with_capacity(skeleton.joints.len());
        let mut joints = Vec::new();
        for (index, joint) in skeleton.joints.iter().enumerate() {
            let parent = joint.parent.map(|p| &skeleton.joints[p]);
            let length = parent.map_or(80.0, |p| p.rest.translation.distance(joint.rest.translation));
            // Small spheres that only touch at the joints. Big overlapping
            // balls at build time explode and fling the body upwards.
            // Small enough that neighbouring balls cannot overlap even when
            // the limb folds straight. Overlapping balls with joints explode.
            let radius = match joint.name.as_str() {
                "head" => 6.0,
                "hips" | "chest" => 6.0,
                "root" => 7.0,
                _ if length > 60.0 => 6.0,
                _ => length * 0.15,
            }
            .clamp(4.0, 6.0);
            let place = rest[index];
            let desc = BodyDesc {
                shape: Shape::Sphere { radius },
                kind: BodyKind::Dynamic { mass_kg: Some(2.0) },
                position: place.translation,
                rotation: place.rotation,
                friction: 0.7,
                restitution: 0.0,
                owner: actor.to_bits(),
            };
            let body = world.physics.add_body(&desc);
            world.physics.set_ccd(body, true);
            bodies.push(body);
        }
        // Ragdoll parts only bump into the world, not into each other.
        const RAGDOLL: u32 = 1;
        let filter = u32::MAX & !RAGDOLL;
        for &body in &bodies {
            world.physics.set_body_collision_groups(body, RAGDOLL, filter);
            world.physics.set_body_sleeping(body, false);
        }
        let template = JointDesc {
            kind: JointKind::Ball,
            frames: [(Vec3::ZERO, Quat::IDENTITY), (Vec3::ZERO, Quat::IDENTITY)],
            limits: None,
            drive: None,
            collide: false,
        };
        for (index, joint) in skeleton.joints.iter().enumerate() {
            let Some(parent) = joint.parent else { continue };
            // The joint sits at the parent bone, not at the child bone. The
            // child anchor is that point expressed in the child body, or the
            // two origins get pulled together and the chain flies.
            let world_parent = rest[parent];
            let child_world = rest[index];
            let anchor = world_parent.relative_to(&child_world).translation;
            // Spine is fixed so the torso cannot stretch or freeze; limbs stay ball.
            let kind = if joint.name == "chest" || joint.name == "head" {
                JointKind::Fixed
            } else {
                JointKind::Ball
            };
            let ball = JointDesc {
                kind,
                frames: [(Vec3::ZERO, Quat::IDENTITY), (anchor, Quat::IDENTITY)],
                ..template.clone()
            };
            joints.push(world.physics.add_joint(Some(bodies[parent]), bodies[index], &ball));
        }
        Ok(Self { bodies, joints, skeleton: skeleton.clone(), base, root_base: pose.0[root].then(&base), root })
    }

    /// Poses the mesh after the bodies, and where the whole mesh should be.
    /// The root body is what the actor root follows, so the mesh stays on the
    /// body instead of sinking under a fixed actor origin.
    fn sync(&self, world: &mut World, pose: &mut Pose, skinning: &mut [Mat4]) -> Transform {
        let root = world
            .physics
            .pose(self.bodies[self.root])
            .map(|(position, rotation)| Transform::at(position).with_rotation(Rotator::from_quat(rotation)))
            .unwrap_or(self.root_base);
        let offset = root.relative_to(&self.root_base);
        let mesh_world = offset.then(&self.base);
        for (own, body) in pose.0.iter_mut().zip(&self.bodies) {
            let Some((position, rotation)) = world.physics.pose(*body) else { continue };
            let body_world = Transform::at(position).with_rotation(Rotator::from_quat(rotation));
            *own = body_world.relative_to(&mesh_world);
        }
        skinning.copy_from_slice(&self.skeleton.skinning(pose));
        mesh_world
    }
}

impl SkeletalMesh {
    /// Puts every joint of the mesh into a physics body and joins them into a
    /// ragdoll. The mesh then follows the bodies instead of the motion.
    pub fn ragdoll(&mut self, world: &mut World, actor: ActorId, this: ComponentId) -> Result<(), String> {
        if self.inner.ragdoll.is_some() {
            return Ok(());
        }
        self.prepare(world.assets());
        let Some(animator) = &self.inner.animator else {
            return Err("the mesh has no motion to ragdoll from".into());
        };
        let mesh = world.assets().mesh(self.mesh.as_str()).map_err(|e| e.to_string())?;
        let skeleton = mesh.skeleton.clone().ok_or_else(|| format!("{} has no joints", self.mesh))?;
        let ragdoll = Ragdoll::build(world, actor, this, &skeleton, animator.pose())?;
        self.inner.ragdoll = Some(ragdoll);
        Ok(())
    }

    /// Stops the ragdoll and returns the mesh to its motion.
    pub fn stand(&mut self, world: &mut World) {
        let Some(ragdoll) = self.inner.ragdoll.take() else { return };
        for joint in ragdoll.joints {
            world.physics.remove_joint(joint);
        }
        for body in ragdoll.bodies {
            world.physics.remove_body(body);
        }
    }

    /// True body height of a joint, measured on the physics body, not the
    /// drawn mesh. Used to tell a ragdoll problem from a mesh-mapping problem.
    pub fn body_z(&self, world: &World, name: &str) -> Option<f32> {
        let ragdoll = self.inner.ragdoll.as_ref()?;
        let index = ragdoll.skeleton.joints.iter().position(|j| j.name == name)?;
        let (_, position) = world.physics.pose(ragdoll.bodies[index])?;
        Some(position.z)
    }

    pub fn end_play(&mut self, physics: &mut PhysicsScene) {
        if let Some(ragdoll) = self.inner.ragdoll.take() {
            for joint in ragdoll.joints {
                physics.remove_joint(joint);
            }
            for body in ragdoll.bodies {
                physics.remove_body(body);
            }
        }
    }

    /// True while this mesh is a set of falling bodies.
    pub fn ragdolling(&self) -> bool {
        self.inner.ragdoll.is_some()
    }

    /// The pose the mesh is at right now, for a ragdoll.
    pub fn pose(&self) -> Option<&Pose> {
        self.inner.animator.as_ref().map(|animator| animator.pose())
    }

    /// The model the mesh draws.
    pub fn mesh_name(&self) -> String {
        self.mesh.to_string()
    }

    pub fn new(mesh: &str, motion: &str) -> Self {
        Self { mesh: mesh.into(), motion: motion.into(), ..Self::default() }
    }

    /// Changes a number that the motion file asks for.
    pub fn set(&mut self, name: &str, value: f32) {
        match self.numbers.get_mut(name) {
            Some(own) => *own = value,
            None => drop(self.numbers.insert(name.to_owned(), value)),
        }
    }

    /// Plays one of the model's clips on top of the motion: on a joint and all
    /// below it, or on the whole body. Fades in and out over some seconds.
    pub fn play(&mut self, clip: &str, joint: Option<&str>, over: f32) {
        if self.shots.is_held {
            return;
        }
        let shot = Shot { clip: clip.to_owned(), joint: joint.unwrap_or_default().to_owned(), over };
        self.shots.waiting.push(shot.clone());
        self.shots.last.push_back(shot);
        self.shots.count += 1;
        if self.shots.last.len() > MOST_SHOTS {
            self.shots.last.pop_front();
        }
    }

    /// Keeps a joint turned further than the clips do, as seen from the model.
    pub fn turn(&mut self, joint: &str, turn: Rotator) {
        let turn = turn.to_quat();
        match self.turns.get_mut(joint) {
            Some(own) => *own = turn,
            None => drop(self.turns.insert(joint.to_owned(), turn)),
        }
    }

    /// Moves where the reach joint's chain solves to, in the model's own
    /// space. A script drives this every frame to aim a hand at a moving
    /// thing; the chain follows on the next tick.
    pub fn reach_to(&mut self, target: Vec3) {
        self.reach_target = target;
    }

    /// The state that the motion is in.
    pub fn state(&self) -> &str {
        self.inner.animator.as_ref().map_or("", Animator::state)
    }

    /// Where a joint is, seen from the model.
    pub fn joint(&self, name: &str) -> Option<Transform> {
        let animator = self.inner.animator.as_ref()?;
        let joint = animator.skeleton().find(name)?;
        let (scale, rotation, translation) =
            animator.skeleton().global(animator.pose())[joint].to_scale_rotation_translation();
        Some(Transform { translation, rotation, scale })
    }

    /// One matrix per joint for the renderer. Empty while nothing moves.
    pub fn skinning(&self) -> &[Mat4] {
        &self.inner.skinning
    }

    /// The pose the last tick posed with, lock and squash included.
    pub fn posed(&self) -> Option<&Pose> {
        self.inner.posed.as_ref()
    }

    /// The mesh the morph weights bent, when they did. None leaves the
    /// asset's mesh to the draw.
    pub fn drawn(&self) -> Option<Arc<Mesh>> {
        self.inner.morphed.clone()
    }

    fn complain(&mut self, error: &str) {
        if !std::mem::replace(&mut self.inner.complained, true) {
            ferrum_core::warn!("{error}");
        }
    }

    /// Makes the animator when there is none yet, or when a file has changed.
    fn prepare(&mut self, assets: &Assets) {
        if self.motion.as_str().is_empty() || self.inner.animator.is_some() && self.inner.changes == assets.changes() {
            return;
        }
        self.inner.changes = assets.changes();
        let found = assets.mesh(self.mesh.as_str()).ok();
        self.inner.drawn = found.clone();
        let skeleton = found.and_then(|mesh| mesh.skeleton.clone());
        let motion = assets.motion(self.motion.as_str()).ok();
        let has_motion = motion.is_some();
        match motion.zip(skeleton).map(|(motion, skeleton)| Animator::new(motion, skeleton)) {
            Some(animator) => {
                self.inner.animator = Some(animator);
                self.inner.complained = false;
            }
            None => {
                let error = if has_motion {
                    format!("{} has no joints", self.mesh)
                } else {
                    format!("the motion {} was not found", self.motion)
                };
                self.complain(&error);
            }
        }
    }

    fn sync_ragdoll(&mut self, ctx: &mut Ctx, this: ComponentId) {
        let Self { inner, .. } = self;
        let Some(ragdoll) = inner.ragdoll.as_ref() else { return };
        let Some(animator) = &mut inner.animator else { return };
        let pose = animator.pose_mut();
        let mesh_world = ragdoll.sync(ctx.world, pose, &mut inner.skinning);
        let parent = ctx.world.component_parent(this);
        let parent_world = ctx.world.component_transform(parent);
        ctx.world.set_relative_transform(this, mesh_world.relative_to(&parent_world));
        let skeleton = ragdoll.skeleton.clone();
        for child in ctx.world.component_children(this).to_vec() {
            let Some(socket) = ctx.world.component::<Socket>(child.cast()).map(|s| s.joint.clone()) else { continue };
            let Some(joint) = skeleton.joints.iter().position(|j| j.name == socket.to_string()) else { continue };
            let global = skeleton.global(pose);
            let (scale, rotation, translation) = global[joint].to_scale_rotation_translation();
            ctx.world.set_relative_transform(child, Transform { translation, rotation, scale });
        }
    }

    fn start_shots(&mut self, ctx: &Ctx) -> Result<(), String> {
        let Some(animator) = &mut self.inner.animator else { return Ok(()) };
        for shot in self.shots.waiting.drain(..) {
            let found = match animator.motion().clip(&shot.clip) {
                Some(clip) => clip.clone(),
                None => ctx.world.assets().clip(&shot.clip)?,
            };
            animator.play(found, Some(shot.joint.as_str()).filter(|joint| !joint.is_empty()), shot.over)?;
        }
        for (name, value) in &self.numbers {
            animator.set(name, *value)?;
        }
        self.turns.iter().try_for_each(|(joint, turn)| animator.turn(joint, *turn))
    }

    /// Puts every foot on the ground below it, and lowers the hips as far as
    /// the lowest foot needs.
    fn place_feet(&mut self, ctx: &Ctx, this: ComponentId, dt: f32) {
        let Some(animator) = &mut self.inner.animator else { return };
        let (legs, skeleton) = (animator.legs().to_vec(), animator.skeleton().clone());
        if legs.is_empty() || self.feet_on_ground <= 0.0 && self.inner.ground.iter().all(|foot| foot.height.abs() < 0.1)
        {
            self.inner.ground.clear();
            return;
        }
        let place = ctx.world.component_transform(this);
        let global = skeleton.global(animator.pose());
        let first = self.inner.ground.is_empty();
        self.inner.ground.resize(legs.len(), Foot::default());
        for (leg, ground) in legs.iter().zip(&mut self.inner.ground) {
            let foot = place.transform_point(global[leg[2]].w_axis.truncate()).with_z(place.translation.z);
            let (from, to) = (foot + Vec3::Z * FOOT_REACH, foot - Vec3::Z * FOOT_REACH);
            let hit = ctx.world.physics.line_trace(from, to, Some(ctx.actor.to_bits()));
            let found = hit.filter(|hit| !hit.started_inside && hit.normal.z > 0.5);
            let below =
                found.map_or_else(Foot::default, |hit| Foot { height: hit.point.z - foot.z, normal: hit.normal });
            let target = Foot { height: below.height * self.feet_on_ground, normal: below.normal };
            let speed = if first { f32::INFINITY } else { 18.0 };
            ground.height = damp(ground.height, target.height, speed, dt.max(1e-3));
            ground.normal = damp(ground.normal, target.normal, speed, dt.max(1e-3)).normalize_or(Vec3::Z);
        }

        let scale = place.scale.z.max(1e-3);
        let lowest = self.inner.ground.iter().map(|foot| foot.height).fold(f32::INFINITY, f32::min) / scale;
        let pose = animator.pose_mut();
        for (_, own) in skeleton.joints.iter().zip(&mut pose.0).filter(|(joint, _)| joint.parent.is_none()) {
            own.translation.z += lowest;
        }
        for (leg, ground) in legs.iter().zip(&self.inner.ground) {
            let (_, turned, at) = global[leg[2]].to_scale_rotation_translation();
            skeleton.reach(pose, *leg, at + Vec3::Z * ground.height / scale);
            // Soles lie flat on slopes.
            let up = place.rotation.inverse() * ground.normal;
            let tilt = Quat::IDENTITY.slerp(Quat::from_rotation_arc(Vec3::Z, up), self.feet_on_ground);
            let now = skeleton.global_rotation(pose, leg[2]);
            skeleton.turn(pose, leg[2], tilt * turned * now.inverse());
        }
    }
}

impl Component for SkeletalMesh {
    fn bounds(&self, assets: &Assets) -> Option<(Vec3, Vec3)> {
        assets.bounds(self.mesh.as_str()).ok().map(|bounds| (bounds.min, bounds.max))
    }

    fn tick_group(&self) -> Option<TickGroup> {
        Some(TickGroup::PostPhysics)
    }

    fn is_show(&self) -> bool {
        true
    }

    fn tick(&mut self, ctx: &mut Ctx, this: ComponentId, dt: f32) {
        self.prepare(ctx.world.assets());
        if self.inner.ragdoll.is_some() {
            self.sync_ragdoll(ctx, this);
            return;
        }
        if let Err(error) = self.start_shots(ctx) {
            self.complain(&error);
        }
        let Some(animator) = &mut self.inner.animator else { return };
        animator.update(dt);
        let events = animator.take_events();
        // Morph weights bent into a new mesh only when they actually move.
        let wanted: Vec<(String, f32)> = animator
            .morph_weights()
            .iter()
            .filter(|(_, weight)| weight.abs() > 1e-4)
            .cloned()
            .collect();
        if wanted != self.inner.morph_weights {
            self.inner.morph_weights = wanted.clone();
            self.inner.morphed = self.inner.drawn.as_ref().and_then(|mesh| {
                if wanted.is_empty() || mesh.morphs.is_empty() {
                    return None;
                }
                let mut weights = vec![0.0; mesh.morphs.len()];
                let mut any = false;
                for (name, weight) in &wanted {
                    if let Some(index) = mesh.morphs.iter().position(|m| &m.name == name) {
                        weights[index] = *weight;
                        any = true;
                    }
                }
                any.then(|| Arc::new(mesh.morphed(&weights)))
            });
        }
        self.place_feet(ctx, this, dt);

        let Some(animator) = &self.inner.animator else { return };
        let skeleton = animator.skeleton();
        let mut posed = animator.pose().clone();
        let lock = self.lock.as_str();
        if !lock.is_empty() {
            let state = animator.state().to_string();
            let stale = self.inner.spot.as_ref().map_or(true, |(seen, ..)| *seen != state);
            if stale {
                if let Some(joint) = skeleton.find(lock) {
                    let anchor = skeleton.global(&posed)[joint].w_axis.truncate();
                    let chain = parent_chain(skeleton, joint);
                    self.inner.spot = Some((state, joint, anchor, chain));
                }
            }
            if let Some((_, _, anchor, chain)) = &self.inner.spot {
                pin_chain(skeleton, &mut posed, chain, *anchor, 1.0);
            }
        }
        let reach = self.reach.as_str();
        if !reach.is_empty() && self.reach_weight > 0.0 {
            if let Some(joint) = skeleton.find(reach) {
                let chain = parent_chain(skeleton, joint);
                pin_chain(skeleton, &mut posed, &chain, self.reach_target, self.reach_weight);
            }
        }
        if self.squash > 0.0 {
            if let Some(prev) = &self.inner.prev {
                apply_delta(&mut posed, prev, skeleton, dt.max(1e-4), self.squash);
            }
        }
        self.inner.prev = Some(posed.clone());
        self.inner.skinning = skeleton.skinning(&posed);
        self.inner.posed = Some(posed.clone());
        let mut global = None;
        for child in ctx.world.component_children(this).to_vec() {
            let Some(joint) = ctx.world.component::<Socket>(child.cast()).map(|socket| socket.joint) else { continue };
            let Some(joint) = skeleton.find(joint.as_str()) else { continue };
            let global = global.get_or_insert_with(|| skeleton.global(&posed));
            let (scale, rotation, translation) = global[joint].to_scale_rotation_translation();
            ctx.world.set_relative_transform(child, Transform { translation, rotation, scale });
        }
        // The actor hears of them when this component can be reached again.
        ctx.world.moments.extend(events.into_iter().map(|event| (ctx.actor, event)));
    }

    fn teleported(&mut self) {
        self.inner.ground.clear();
    }

    fn hold(&mut self, is_held: bool) {
        self.shots.is_held = is_held;
    }
}

/// Attached to a [`SkeletalMesh`], follows one of its joints and carries along
/// whatever is attached to it: a lamp in a hand, a hat on a head.
#[derive(Object)]
pub struct Socket {
    #[property(category = "Socket")]
    pub joint: Name,
}

impl Default for Socket {
    fn default() -> Self {
        Self { joint: Name::new("") }
    }
}

impl Socket {
    pub fn new(joint: &str) -> Self {
        Self { joint: joint.into() }
    }
}

impl Component for Socket {}

impl World {
    /// Drops one plain body, to test the floor without a ragdoll.
    pub fn drop_probe(&mut self, x: f32, y: f32, z: f32) -> BodyId {
        let desc = BodyDesc {
            shape: Shape::Sphere { radius: 12.0 },
            kind: BodyKind::Dynamic { mass_kg: Some(8.0) },
            position: Vec3::new(x, y, z),
            rotation: Quat::IDENTITY,
            friction: 0.7,
            restitution: 0.0,
            owner: 0,
        };
        let body = self.physics.add_body(&desc);
        self.physics.set_ccd(body, true);
        body
    }

    /// Sets restitution on every collider, used by tests to find a bouncy floor.
    pub fn set_restitution(&mut self, value: f32) {
        self.physics.set_restitution(value);
    }

    /// Puts every joint of this mesh into a physics body and joins them.
    /// a ragdoll. The mesh then follows the bodies instead of the motion.
    pub fn ragdoll(&mut self, actor: ActorId, body: Handle<SkeletalMesh>) -> Result<(), String> {
        let (pose, name) = {
            let Some(part) = self.component::<SkeletalMesh>(body.cast()) else {
                return Err("the actor has no mesh".into());
            };
            (part.pose().cloned().ok_or("the mesh has no motion")?, part.mesh_name())
        };
        let skeleton = self
            .assets()
            .mesh(&name)
            .map_err(|e| e.to_string())?
            .skeleton
            .clone()
            .ok_or_else(|| format!("{name} has no joints"))?;
        let ragdoll = Ragdoll::build(self, actor, body.cast(), &skeleton, &pose)?;
        if let Some(part) = self.component_mut(body) {
            part.inner.ragdoll = Some(ragdoll);
        }
        Ok(())
    }

    /// Removes the bodies of a ragdoll, if it has one.
    pub fn stand(&mut self, body: Handle<SkeletalMesh>) {
        let (joints, bodies) = {
            let Some(part) = self.component_mut(body) else { return };
            let Some(ragdoll) = part.inner.ragdoll.take() else { return };
            (ragdoll.joints, ragdoll.bodies)
        };
        for joint in joints {
            self.physics.remove_joint(joint);
        }
        for body in bodies {
            self.physics.remove_body(body);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use crate::actors::SkeletalMeshActor;

    fn world() -> World {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/rivet/content");
        World::with_assets(Default::default(), Arc::new(Assets::from_folder(root)))
    }

    /// A robot actor in play, with the pose FX set the way the test wants them.
    fn robot(world: &mut World, lock: &str, squash: f32) -> ComponentId {
        world.begin_play();
        let actor = world.spawn(SkeletalMeshActor::default(), Transform::default());
        let comp = world.components_of(actor)[0];
        let part = world.component_mut::<SkeletalMesh>(comp.cast()).expect("the actor carries a mesh");
        part.mesh = Name::new("models/robot.ron");
        part.motion = Name::new("motions/robot.ron");
        part.lock = Name::new(lock);
        part.squash = squash;
        comp
    }

    fn skeleton(world: &World) -> Arc<Skeleton> {
        world.assets().mesh("models/robot.ron").unwrap().skeleton.clone().expect("the robot has joints")
    }

    fn foot(world: &World, world_id: ComponentId) -> Vec3 {
        let part = world.component::<SkeletalMesh>(world_id.cast()).expect("the mesh");
        let posed = part.posed().expect("the mesh posed");
        let sk = skeleton(world);
        let joint = sk.find("left_foot").expect("the foot");
        sk.global(posed)[joint].w_axis.truncate()
    }

    fn hand(world: &World, world_id: ComponentId) -> Vec3 {
        let part = world.component::<SkeletalMesh>(world_id.cast()).expect("the mesh");
        let posed = part.posed().expect("the mesh posed");
        let sk = skeleton(world);
        let joint = sk.find("left_hand").expect("the hand");
        sk.global(posed)[joint].w_axis.truncate()
    }

    #[test]
    fn a_reach_solves_the_chain_toward_its_target() {
        let mut world = world();
        let comp = robot(&mut world, "", 0.0);
        for _ in 0..6 {
            world.tick(1.0 / 30.0);
        }
        let before = hand(&world, comp);
        let target = before + Vec3::new(0.0, 0.0, 15.0);
        {
            let part = world.component_mut::<SkeletalMesh>(comp.cast()).unwrap();
            part.reach = Name::new("left_hand");
            part.reach_target = target;
            part.reach_weight = 1.0;
        }
        world.tick(1.0 / 30.0);
        let after = hand(&world, comp);
        let d_before = (before - target).length();
        let d_after = (after - target).length();
        assert!(after.z > before.z, "the hand rises toward a target above: {before:?} -> {after:?}");
        assert!(d_after < d_before, "the hand came closer: {d_before:.1} -> {d_after:.1}");
    }

    #[test]
    fn the_reach_fields_travel_to_other_machines() {
        let mesh = SkeletalMesh::default();
        let fields = mesh.class().fields;
        for name in ["lock", "squash", "reach", "reach_target", "reach_weight"] {
            let field = fields.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("{name} reflects"));
            assert!(field.travels, "{name} must travel to other machines");
        }
    }

    #[test]
    fn a_spot_lock_holds_the_foot_where_the_lock_caught_it() {
        let mut world = world();
        let comp = robot(&mut world, "left_foot", 0.0);
        world.tick(1.0 / 30.0);
        let anchor = foot(&world, comp);
        for _ in 0..20 {
            world.tick(1.0 / 30.0);
            let now = foot(&world, comp);
            assert!((now - anchor).length() < 0.5, "the foot slid to {now:?} from {anchor:?}");
        }
    }

    #[test]
    fn squash_touches_the_scales_and_a_lockless_mesh_keeps_its_scales() {
        let mut squashed = world();
        let comp = robot(&mut squashed, "", 0.6);
        for _ in 0..6 {
            squashed.tick(1.0 / 30.0);
        }
        let part = squashed.component::<SkeletalMesh>(comp.cast()).unwrap();
        let posed = part.posed().unwrap();
        assert!(posed.0.iter().any(|own| (own.scale - ferrum_core::Vec3::ONE).length() > 1e-4),
            "a moving robot under squash must show some scale");

        let mut plain = world();
        let comp = robot(&mut plain, "", 0.0);
        for _ in 0..6 {
            plain.tick(1.0 / 30.0);
        }
        let part = plain.component::<SkeletalMesh>(comp.cast()).unwrap();
        assert!(part.posed().unwrap().0.iter().all(|own| (own.scale - ferrum_core::Vec3::ONE).length() < 1e-6),
            "with the FX off the scales stay untouched");
        assert!(part.inner.spot.is_none(), "no lock, no spot");
    }

    #[test]
    fn a_lock_on_a_joint_that_is_not_there_costs_nothing() {
        let mut world = world();
        let comp = robot(&mut world, "nowhere", 0.0);
        for _ in 0..6 {
            world.tick(1.0 / 30.0);
        }
        let part = world.component::<SkeletalMesh>(comp.cast()).unwrap();
        assert!(part.posed().is_some(), "the mesh still poses");
        assert!(part.inner.spot.is_none(), "a missing joint never catches a spot");
    }
}
