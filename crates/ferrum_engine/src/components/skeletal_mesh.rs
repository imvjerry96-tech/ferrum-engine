use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

use ferrum_asset::{Animator, Assets, Mesh};
use ferrum_core::{LinearColor, Mat4, Name, Quat, Reader, Rotator, Transform, Vec3, Writer, math::damp};
use ferrum_object::{Object, Pack};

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
            numbers: BTreeMap::new(),
            turns: BTreeMap::new(),
            shots: Shots::default(),
            inner: Inner::default(),
        }
    }
}

impl SkeletalMesh {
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

    fn complain(&mut self, error: &str) {
        if !std::mem::replace(&mut self.inner.complained, true) {
            ferrum_core::warn!("{error}");
        }
    }

    /// Makes the animator when there is none yet, or when a file has changed.
    fn prepare(&mut self, ctx: &Ctx) {
        let assets = ctx.world.assets();
        if self.motion.as_str().is_empty() || self.inner.animator.is_some() && self.inner.changes == assets.changes() {
            return;
        }
        self.inner.changes = assets.changes();
        let skeleton = |mesh: Arc<Mesh>| mesh.skeleton.clone().ok_or_else(|| format!("{} has no joints", self.mesh));
        let skeleton = assets.mesh(self.mesh.as_str()).and_then(skeleton);
        match skeleton.and_then(|skeleton| Ok(Animator::new(assets.motion(self.motion.as_str())?, skeleton))) {
            Ok(animator) => {
                self.inner.animator = Some(animator);
                self.inner.complained = false;
            }
            Err(error) => self.complain(&error),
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
        self.prepare(ctx);
        if let Err(error) = self.start_shots(ctx) {
            self.complain(&error);
        }
        let Some(animator) = &mut self.inner.animator else { return };
        animator.update(dt);
        let events = animator.take_events();
        self.place_feet(ctx, this, dt);

        let Some(animator) = &self.inner.animator else { return };
        let skeleton = animator.skeleton();
        self.inner.skinning = skeleton.skinning(animator.pose());
        let mut global = None;
        for child in ctx.world.component_children(this).to_vec() {
            let Some(joint) = ctx.world.component::<Socket>(child.cast()).map(|socket| socket.joint) else { continue };
            let Some(joint) = skeleton.find(joint.as_str()) else { continue };
            let global = global.get_or_insert_with(|| skeleton.global(animator.pose()));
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
