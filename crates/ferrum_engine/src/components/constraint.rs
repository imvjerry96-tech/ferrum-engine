use std::f32::consts::{PI, TAU};

use ferrum_core::{LinearColor, Name, Quat, Vec3};
use ferrum_object::Object;
use ferrum_physics::{BodyId, Drive, JointDesc, JointId, JointKind};

use crate::{ActorId, Component};

/// Holds two actors together: a door and its frame, a lamp and the ceiling, the
/// planks of a bridge. Physics has to move at least one of them, see
/// `simulate_physics` of meshes. Its own place is where the hinge, the hook or
/// the end of the rope is. From the moment that it is enabled, it holds both the
/// way they are then.
#[derive(Object)]
pub struct PhysicsConstraintComponent {
    /// What the two can still do. `hinge`: turn around the Z axis of the joint,
    /// like a door. `ball`: turn every way, like a lamp on a hook. `slider`: move
    /// along the X axis, like a drawer. `fixed`: nothing. `rope`: everything that
    /// its length allows. `spring`: the same, but it pulls and pushes them.
    #[property(category = "Joint", choices = "hinge ball slider fixed rope spring")]
    pub kind: Name,
    /// The actor that is held. Empty for the one that this is a part of.
    #[property(category = "Joint", asset = "actor")]
    pub actor1: Name,
    /// The actor that holds the other one. Empty for a place that never moves.
    #[property(category = "Joint", asset = "actor")]
    pub actor2: Name,
    /// Lets go of them if it is false. It is also false once the joint has broken.
    #[property(category = "Joint")]
    pub enabled: bool,
    /// Whether the two can bump into each other.
    #[property(category = "Joint")]
    pub collide: bool,
    /// Breaks if it has to pull harder than this, in newtons. Whatever hangs
    /// still pulls with 10 N for every kg. 0 for never.
    #[property(category = "Joint", min = 0.0)]
    pub break_force: f32,
    /// Whether the limits count.
    #[property(category = "Limits")]
    pub limited: bool,
    /// How far a hinge turns back, in degrees, or a slider goes back, in cm. The
    /// position is 0 at the beginning.
    #[property(category = "Limits")]
    pub lower_limit: f32,
    /// The same the other way. For a ball, how far it can lean, in degrees.
    #[property(category = "Limits")]
    pub upper_limit: f32,
    /// How strongly it wants to be at its target, in 1/s². With 40 it swings
    /// about once a second, with 160 twice. A spring has 40 if this is 0.
    #[property(category = "Drive", min = 0.0)]
    pub stiffness: f32,
    /// How strongly it brakes, in 1/s. A lamp comes to rest slowly with 0.2, and
    /// a door that shuts itself does not swing if this is `2 * sqrt(stiffness)`.
    #[property(category = "Drive", min = 0.0)]
    pub damping: f32,
    /// Where it wants to be, in degrees or cm.
    #[property(category = "Drive")]
    pub target: f32,
    /// Keeps a hinge turning, in degrees per second, or a slider moving, in cm
    /// per second. As steadily as `damping` says, and always if that is 0.
    #[property(category = "Drive")]
    pub speed: f32,
    /// How hard it can push for that, in N, or in N·m for a hinge. 0 for as hard
    /// as it takes.
    #[property(category = "Drive", min = 0.0)]
    pub max_force: f32,
    /// How long a rope or a spring is, in cm. 0 for as long as the way that it
    /// has to go at the beginning.
    #[property(category = "Rope", min = 0.0)]
    pub length: f32,
    /// Where a rope or a spring is tied to the first actor, in cm from its middle.
    #[property(category = "Rope")]
    pub offset: Vec3,
    /// How thick a rope or a spring looks, in cm. 0 if there is nothing to see.
    #[property(category = "Rope", min = 0.0)]
    pub thickness: f32,
    #[property(category = "Rope", asset = "material")]
    pub material: Name,
    #[property(category = "Rope")]
    pub color: LinearColor,
    #[property(category = "Rope")]
    pub visible: bool,
    /// How it holds them, from the moment that it is enabled.
    #[state]
    pub(crate) grip: Option<Grip>,
    pub(crate) tie: Option<Tie>,
    /// What is wrong with it, which is said only once.
    pub(crate) complaint: String,
}

/// The place of a joint, as seen from the one that holds and from the one that
/// is held, and how far apart the two ends were.
pub(crate) type Grip = ((Vec3, Quat), (Vec3, Quat), f32);

/// Whom it ties together at the moment.
#[derive(Clone, Debug)]
pub(crate) struct Tie {
    /// What they were called when they were looked up.
    pub names: [Name; 2],
    pub held: ActorId,
    /// `None` for a place that never moves.
    pub holder: Option<ActorId>,
    pub joint: Option<(JointId, [Option<BodyId>; 2], JointDesc)>,
}

impl Default for PhysicsConstraintComponent {
    fn default() -> Self {
        Self {
            kind: "hinge".into(),
            actor1: Name::default(),
            actor2: Name::default(),
            enabled: true,
            collide: false,
            break_force: 0.0,
            limited: false,
            lower_limit: -90.0,
            upper_limit: 90.0,
            stiffness: 0.0,
            damping: 0.0,
            target: 0.0,
            speed: 0.0,
            max_force: 0.0,
            length: 0.0,
            offset: Vec3::ZERO,
            thickness: 2.0,
            material: Name::default(),
            color: LinearColor::new(0.25, 0.17, 0.1),
            visible: true,
            grip: None,
            tie: None,
            complaint: String::new(),
        }
    }
}

impl Component for PhysicsConstraintComponent {}

const KINDS: [(&str, JointKind); 6] = [
    ("hinge", JointKind::Hinge),
    ("ball", JointKind::Ball),
    ("slider", JointKind::Slider),
    ("fixed", JointKind::Fixed),
    ("rope", JointKind::Rope),
    ("spring", JointKind::Spring),
];

/// Brakes so much that nothing changes the speed any more.
const STEADY: f32 = 1e4;

impl PhysicsConstraintComponent {
    pub fn joint_kind(&self) -> JointKind {
        let kind = self.kind.as_str();
        // Names keep the spelling that somebody has used first.
        let known = KINDS.iter().find(|(name, _)| name.eq_ignore_ascii_case(kind));
        known.map_or(JointKind::Hinge, |(_, kind)| *kind)
    }

    /// Whether it goes from one place to another instead of being at one.
    pub fn is_line(&self) -> bool {
        matches!(self.joint_kind(), JointKind::Rope | JointKind::Spring)
    }

    /// Whether its position is an angle.
    pub(crate) fn turns(&self) -> bool {
        matches!(self.joint_kind(), JointKind::Hinge | JointKind::Ball)
    }

    /// The length of a rope or a spring.
    pub(crate) fn reach(&self, first: f32, scale: f32) -> f32 {
        if self.length > 0.0 { self.length * scale } else { first }
    }

    pub(crate) fn desc(&self, grip: &Grip, scale: f32) -> JointDesc {
        let kind = self.joint_kind();
        let (unit, force) = if self.turns() { (PI / 180.0, 1e4) } else { (scale, 100.0) };
        let length = self.reach(grip.2, scale);
        let limits = match kind {
            JointKind::Rope => Some([0.0, length]),
            JointKind::Spring => None,
            _ => self.limited.then_some([self.lower_limit * unit, self.upper_limit * unit]),
        };
        let is_spring = kind == JointKind::Spring;
        let stiffness = if is_spring && self.stiffness == 0.0 { 40.0 } else { self.stiffness };
        let is_driven = stiffness > 0.0 || self.damping > 0.0 || self.speed != 0.0;
        let drive = is_driven.then_some(Drive {
            target: if is_spring { length } else { self.target * unit },
            stiffness,
            speed: self.speed * unit,
            damping: if self.speed != 0.0 && self.damping == 0.0 { STEADY } else { self.damping },
            max_force: if self.max_force > 0.0 { self.max_force * force } else { f32::MAX },
        });
        JointDesc { kind, frames: [grip.0, grip.1], limits, drive, collide: self.collide }
    }

    /// What a rope or a spring looks like between its ends: points on its middle.
    pub fn shape(&self, ends: [Vec3; 2], length: f32) -> Vec<Vec3> {
        match self.joint_kind() {
            JointKind::Rope => sag(ends, length, 14),
            JointKind::Spring => coil(ends, length, self.thickness * 2.5),
            _ => Vec::new(),
        }
    }
}

/// The points of a rope that hangs between two places: a catenary, whose parts
/// all have the same length.
fn sag([a, b]: [Vec3; 2], length: f32, parts: usize) -> Vec<Vec3> {
    if length <= a.distance(b) * 1.0005 {
        return vec![a, b];
    }
    let along = (b - a).with_z(0.0);
    // It hangs nearly straight down if both ends are above each other.
    let across = f64::from(along.length().max(length * 0.004));
    let direction = along.normalize_or(Vec3::X);
    let (rise, length) = (f64::from(b.z - a.z), f64::from(length));
    // How much longer it is than wide: sinh(x) / x, solved by Newton's method.
    let ratio = (length * length - rise * rise).max(0.0).sqrt() / across;
    let mut x = if ratio < 3.0 { (6.0 * (ratio - 1.0)).max(1e-9).sqrt() } else { (2.0 * ratio).ln() * 1.3 };
    for _ in 0..30 {
        x -= (x.sinh() - ratio * x) / (x.cosh() - ratio);
    }
    let bend = across / (2.0 * x);
    let lowest = across / 2.0 - bend * (rise / (2.0 * bend * x.sinh())).asinh();
    let first = (lowest / bend).sinh();
    let height = |s: f64| bend * ((s - lowest) / bend).cosh();
    let points = (0..=parts).map(|i| {
        let way = length * i as f64 / parts as f64;
        let s = lowest + bend * (way / bend - first).asinh();
        a + direction * (s * f64::from(along.length()) / across) as f32 + Vec3::Z * (height(s) - height(0.0)) as f32
    });
    let points: Vec<_> = points.collect();
    if points.iter().all(|point| point.is_finite()) { points } else { vec![a, b] }
}

/// The points of a spring, which has one turn for every so many cm of its length.
fn coil([a, b]: [Vec3; 2], length: f32, radius: f32) -> Vec<Vec3> {
    const POINTS: usize = 10;
    let turns = (length / (radius * 1.8).max(1.0)).clamp(3.0, 14.0).round();
    let Some(axis) = (b - a).try_normalize() else { return vec![a, b] };
    let (side, other) = axis.any_orthonormal_pair();
    let count = turns as usize * POINTS;
    let turn = |i: usize| {
        let part = i as f32 / count as f32;
        // Thin at both ends, where it is tied.
        let width = radius * (part * 8.0).min((1.0 - part) * 8.0).min(1.0);
        let (sin, cos) = (part * turns * TAU).sin_cos();
        a.lerp(b, part) + (side * cos + other * sin) * width
    };
    (0..=count).map(turn).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rope_hangs_as_long_as_it_is() {
        let length = |points: &[Vec3]| points.windows(2).map(|pair| pair[0].distance(pair[1])).sum::<f32>();
        for b in [Vec3::new(300.0, 0.0, 0.0), Vec3::new(100.0, 200.0, -80.0), Vec3::new(0.0, 0.0, -100.0), Vec3::ZERO] {
            for slack in [1.001, 1.1, 2.0, 5.0] {
                let wanted = b.length().max(100.0) * slack;
                let points = sag([Vec3::ZERO, b], wanted, 200);
                assert!(points[0].length() < 0.01 && points[200].distance(b) < 0.1, "{b}: ends at {}", points[200]);
                let error = (length(&points) / wanted - 1.0).abs();
                assert!(error < 0.01, "{b}, {slack}: {} instead of {wanted}", length(&points));
                let lowest = points.iter().map(|point| point.z).fold(0.0, f32::min);
                assert!(slack < 1.05 || lowest < b.z.min(0.0) - 4.0, "{b}, {slack}: it does not sag, {lowest}");
            }
        }
        let tight = sag([Vec3::ZERO, Vec3::X * 100.0], 90.0, 4);
        assert_eq!(tight, [Vec3::ZERO, Vec3::X * 100.0], "stretched, it is straight");
    }

    #[test]
    fn a_spring_goes_from_one_end_to_the_other() {
        let points = coil([Vec3::ZERO, Vec3::Z * -120.0], 100.0, 5.0);
        assert!(points[0].length() < 0.01 && points.last().unwrap().distance(Vec3::Z * -120.0) < 0.01);
        assert!(points.iter().all(|point| point.with_z(0.0).length() < 5.01));
    }
}
