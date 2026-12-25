//! Joints: two bodies that hold on to each other.

use ferrum_core::{Mat3, Quat, Vec3};
use rapier3d::prelude::*;

use crate::{BodyId, PhysicsScene};

/// What two bodies can still do that are held together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JointKind {
    /// Nothing, they are like one.
    Fixed,
    /// Turn around the Z axis of the joint, like a door.
    Hinge,
    /// Turn every way around the same point, like a lamp on a hook. Limits are
    /// about how far the Z axis leans.
    Ball,
    /// Move along the X axis of the joint, like a drawer.
    Slider,
    /// Everything but getting further apart than the upper limit.
    Rope,
    /// Everything, but the drive brings them to a distance.
    Spring,
}

/// Brings a joint to a position, or keeps it moving. It is as strong as the
/// masses need it to be, so that light and heavy things move alike.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drive {
    /// Where it wants to be, in radians or cm.
    pub target: f32,
    /// How much it wants that, in 1/s². With 40, things swing about once a second.
    pub stiffness: f32,
    /// How fast it wants to be, in radians or cm per second.
    pub speed: f32,
    /// How much it wants that, in 1/s.
    pub damping: f32,
    /// In kg·cm/s² or kg·cm²/s².
    pub max_force: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointDesc {
    pub kind: JointKind,
    /// The place of the joint, as seen from the one that holds and from the one
    /// that is held.
    pub frames: [(Vec3, Quat); 2],
    /// The lowest and the highest position, in radians or cm.
    pub limits: Option<[f32; 2]>,
    pub drive: Option<Drive>,
    /// Whether the two can bump into each other.
    pub collide: bool,
}

/// Some joints need two of those that the solver knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JointId(ImpulseJointHandle, Option<ImpulseJointHandle>);

/// Bodies in joints are solved more thoroughly, or chains would stretch.
const MORE_ITERATIONS: usize = 8;

/// They also have to be slower than others to fall asleep, in m/s. A door shuts
/// ever more slowly, and a pendulum stands still at both ends of its way.
const CALM: f32 = 0.005;

impl JointDesc {
    /// How far the joint is from where it began: the angle of a hinge, how much
    /// a ball leans, the way of a slider, or how far a rope or a spring reaches.
    /// In radians or cm.
    pub fn position(&self, holder: (Vec3, Quat), held: (Vec3, Quat)) -> f32 {
        let place = |(point, turn): (Vec3, Quat), frame: (Vec3, Quat)| (point + turn * frame.0, turn * frame.1);
        let (a, b) = (place(holder, self.frames[0]), place(held, self.frames[1]));
        match self.kind {
            JointKind::Fixed => 0.0,
            JointKind::Hinge => {
                let turn = a.1.inverse() * b.1;
                let half = turn.z.atan2(turn.w);
                (half * 2.0 + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
            }
            JointKind::Ball => (a.1 * Vec3::Z).angle_between(b.1 * Vec3::Z),
            JointKind::Slider => (b.0 - a.0).dot(a.1 * Vec3::X),
            JointKind::Rope | JointKind::Spring => a.0.distance(b.0),
        }
    }

    /// As the solver wants to have it, whose hinges turn around X. `load` tells
    /// how much there is to move along an axis or around it, as seen from the
    /// joint.
    fn build(&self, load: impl Fn(Vec3, bool) -> f32) -> (GenericJoint, Option<GenericJoint>) {
        let upright = Quat::from_mat3(&Mat3::from_cols(Vec3::Z, Vec3::X, Vec3::Y));
        let turn = if matches!(self.kind, JointKind::Hinge | JointKind::Ball) { upright } else { Quat::IDENTITY };
        let new = |locked: JointAxesMask| {
            let mut joint = GenericJoint::new(locked);
            let [a, b] = self.frames.map(|(point, rotation)| Pose::from_parts(point, rotation * turn));
            joint.set_local_frame1(a).set_local_frame2(b).set_contacts_enabled(self.collide);
            joint
        };
        let drive = |joint: &mut GenericJoint, axis: JointAxis| {
            let Some(drive) = self.drive else { return };
            let load = match axis {
                JointAxis::AngX => load(Vec3::Z, true),
                JointAxis::AngY => load(Vec3::X, true),
                JointAxis::AngZ => load(Vec3::Y, true),
                _ => load(Vec3::X, false),
            };
            joint.set_motor_model(axis, MotorModel::ForceBased);
            joint.set_motor(axis, drive.target, drive.speed, drive.stiffness * load, drive.damping * load);
            joint.set_motor_max_force(axis, drive.max_force);
        };
        let turns = [JointAxis::AngX, JointAxis::AngY, JointAxis::AngZ];
        match self.kind {
            JointKind::Fixed => (new(JointAxesMask::LOCKED_FIXED_AXES), None),
            JointKind::Hinge | JointKind::Slider => {
                let (locked, axis) = match self.kind {
                    JointKind::Hinge => (JointAxesMask::LOCKED_REVOLUTE_AXES, JointAxis::AngX),
                    _ => (JointAxesMask::LOCKED_PRISMATIC_AXES, JointAxis::LinX),
                };
                let mut joint = new(locked);
                self.limits.map(|limits| joint.set_limits(axis, limits));
                drive(&mut joint, axis);
                (joint, None)
            }
            JointKind::Ball => {
                let mut joint = new(JointAxesMask::LOCKED_SPHERICAL_AXES);
                let mut other = None;
                if let Some([_, most]) = self.limits {
                    // Together, the two axes make a cone, but then the solver
                    // has no drives for them.
                    joint.coupled_axes = JointAxesMask::ANG_Y | JointAxesMask::ANG_Z;
                    joint.set_limits(JointAxis::AngY, [0.0, most]);
                    other = self.drive.map(|_| new(JointAxesMask::empty()));
                }
                turns.iter().for_each(|axis| drive(other.as_mut().unwrap_or(&mut joint), *axis));
                (joint, other)
            }
            JointKind::Rope | JointKind::Spring => {
                let mut joint = new(JointAxesMask::empty());
                joint.coupled_axes = JointAxesMask::LIN_AXES;
                match self.kind {
                    JointKind::Rope => {
                        let length = self.limits.map_or(0.0, |limits| limits[1]);
                        joint.set_limits(JointAxis::LinX, [0.0, length.max(0.01)]);
                    }
                    _ => drive(&mut joint, JointAxis::LinX),
                }
                (joint, None)
            }
        }
    }
}

impl PhysicsScene {
    /// Lets `holder` hold somebody else. `None` stands for a place that never
    /// moves. Joints are gone as soon as one of the bodies is.
    pub fn add_joint(&mut self, holder: Option<BodyId>, held: BodyId, desc: &JointDesc) -> JointId {
        let holder = holder.unwrap_or_else(|| self.ground());
        for id in [holder, held] {
            if let Some(body) = self.world.bodies.get_mut(id.0).filter(|body| body.is_dynamic()) {
                body.set_additional_solver_iterations(MORE_ITERATIONS);
                body.activation_mut().normalized_linear_threshold = CALM;
            }
        }
        for id in [holder, held] {
            let world = &mut self.world;
            if let Some(body) = world.bodies.get_mut(id.0) {
                body.recompute_mass_properties_from_colliders(&world.colliders);
            }
        }
        let (joint, other) = desc.build(|axis, turns| {
            let ease = [holder, held].into_iter().zip(&desc.frames).map(|(id, (point, turn))| {
                let Some(body) = self.world.bodies.get(id.0).filter(|body| body.is_dynamic()) else { return 0.0 };
                let mass = &body.mass_properties().local_mprops;
                let axis = *turn * axis;
                let load = if turns {
                    let arm = (*point - mass.local_com).cross(axis).length_squared();
                    axis.dot(mass.reconstruct_inertia_matrix() * axis) + mass.mass() * arm
                } else {
                    mass.mass()
                };
                1.0 / load.max(1e-6)
            });
            1.0 / ease.sum::<f32>().max(1e-12)
        });
        let mut add = |joint| self.world.insert_impulse_joint(holder.0, held.0, joint);
        JointId(add(joint), other.map(add))
    }

    pub fn remove_joint(&mut self, id: JointId) {
        for joint in [Some(id.0), id.1].into_iter().flatten() {
            self.world.remove_impulse_joint(joint);
        }
    }

    pub fn has_joint(&self, id: JointId) -> bool {
        self.world.impulse_joints.contains(id.0)
    }

    /// How hard a joint had to pull during the last step, in kg·cm/s².
    pub fn joint_force(&self, id: JointId) -> f32 {
        let Some(joint) = self.world.impulse_joints.get(id.0) else { return 0.0 };
        let data = &joint.data;
        let part = |axis: usize| {
            let is_in = |mask: JointAxesMask| mask.bits() & 1 << axis != 0;
            let limit = if is_in(data.limit_axes) { data.limits[axis].impulse } else { 0.0 };
            let motor = if is_in(data.motor_axes) { data.motors[axis].impulse } else { 0.0 };
            let lock = if is_in(data.locked_axes) { joint.impulses[axis] } else { 0.0 };
            lock + limit + motor
        };
        // The solver goes in small steps and only remembers the last one.
        let steps = self.world.integration_parameters.num_solver_iterations + MORE_ITERATIONS;
        let force = Vec3::new(part(0), part(1), part(2)).length() * steps as f32;
        force / self.world.integration_parameters.dt.max(1e-6)
    }

    /// Holds whatever is tied to a place.
    fn ground(&mut self) -> BodyId {
        if let Some(ground) = self.ground {
            return ground;
        }
        let ground = BodyId(self.world.insert_body(RigidBodyBuilder::fixed()));
        self.ground = Some(ground);
        ground
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BodyDesc, BodyKind, Shape};

    const DT: f32 = 1.0 / 60.0;

    fn thing(half_extent: Vec3, position: Vec3, mass: f32) -> BodyDesc {
        BodyDesc {
            shape: Shape::Box { half_extent },
            kind: BodyKind::Dynamic { mass_kg: Some(mass) },
            position,
            rotation: Quat::IDENTITY,
            friction: 0.7,
            restitution: 0.0,
            owner: 1,
        }
    }

    /// A joint at a place in the world.
    fn joint(kind: JointKind, place: (Vec3, Quat), held: Vec3) -> JointDesc {
        let frames = [place, (place.0 - held, place.1)];
        JointDesc { kind, frames, limits: None, drive: None, collide: false }
    }

    fn position(scene: &PhysicsScene, desc: &JointDesc, held: BodyId) -> f32 {
        desc.position((Vec3::ZERO, Quat::IDENTITY), scene.pose(held).unwrap())
    }

    fn run(scene: &mut PhysicsScene, seconds: f32) {
        for _ in 0..(seconds / DT) as usize {
            scene.step(DT);
        }
    }

    #[test]
    fn a_pendulum_swings_as_long_as_it_should() {
        let mut scene = PhysicsScene::default();
        let ball = Vec3::new(20.0, 0.0, -199.0);
        let id = scene.add_body(&thing(Vec3::splat(5.0), ball, 5.0));
        let desc = joint(JointKind::Ball, (Vec3::ZERO, Quat::IDENTITY), ball);
        scene.add_joint(None, id, &desc);
        // From one side to the other and back: 2π√(l/g).
        let mut passes = Vec::new();
        let mut before = ball.x;
        for frame in 0..600 {
            scene.step(DT);
            let place = scene.pose(id).unwrap().0;
            assert!((place.length() - 200.0).abs() < 1.0, "{place}");
            if before < 0.0 && place.x >= 0.0 {
                passes.push(frame as f32 * DT);
            }
            before = place.x;
        }
        let period = (passes[passes.len() - 1] - passes[0]) / (passes.len() - 1) as f32;
        let expected = std::f32::consts::TAU * (200.0_f32 / 980.0).sqrt();
        assert!((period / expected - 1.0).abs() < 0.03, "{period} s instead of {expected} s");
    }

    #[test]
    fn a_door_turns_around_its_hinge_until_it_reaches_the_limit() {
        let mut scene = PhysicsScene::default();
        let middle = Vec3::new(50.0, 0.0, 100.0);
        let door = scene.add_body(&thing(Vec3::new(50.0, 3.0, 100.0), middle, 30.0));
        let desc = joint(JointKind::Hinge, (Vec3::ZERO, Quat::IDENTITY), middle);
        let desc = JointDesc { limits: Some([-0.5, 1.5]), ..desc };
        scene.add_joint(None, door, &desc);
        for (push, limit) in [(1.0, 1.5), (-1.0, -0.5)] {
            for _ in 0..180 {
                let (place, turn) = scene.pose(door).unwrap();
                scene.add_impulse_at(door, turn * Vec3::Y * push * 100.0, place + turn * Vec3::X * 40.0);
                scene.step(DT);
            }
            let angle = position(&scene, &desc, door);
            assert!((angle - limit).abs() < 0.03, "{angle} instead of {limit}");
            let (place, turn) = scene.pose(door).unwrap();
            let hinge = place + turn * -middle;
            assert!(hinge.length() < 0.5, "it hangs {hinge} from its hinge");
            assert!((turn * Vec3::Z).angle_between(Vec3::Z) < 0.01, "it stands upright");
        }
    }

    #[test]
    fn a_drive_turns_a_wheel_and_shuts_a_door() {
        let mut scene = PhysicsScene::new(0.0);
        let id = scene.add_body(&thing(Vec3::new(50.0, 5.0, 50.0), Vec3::ZERO, 40.0));
        let axis = (Vec3::ZERO, Quat::from_rotation_x(1.0));
        let wheel = JointDesc { frames: [axis, axis], ..joint(JointKind::Hinge, axis, Vec3::ZERO) };
        let speed = Drive { speed: 2.0, damping: 1e4, max_force: f32::MAX, ..Drive::default() };
        let turning = scene.add_joint(None, id, &JointDesc { drive: Some(speed), ..wheel });
        run(&mut scene, 1.0);
        let spin = scene.motion(id).unwrap().spin;
        assert!(spin.distance(axis.1 * Vec3::Z * 2.0) < 0.02, "{spin}");
        assert!((position(&scene, &wheel, id) - 2.0).abs() < 0.05, "{}", position(&scene, &wheel, id));

        scene.remove_joint(turning);
        assert!(!scene.has_joint(turning));
        let shut = Drive { stiffness: 40.0, damping: 12.0, max_force: f32::MAX, ..Drive::default() };
        scene.add_joint(None, id, &JointDesc { drive: Some(shut), ..wheel });
        run(&mut scene, 3.0);
        assert!(position(&scene, &wheel, id).abs() < 0.01, "{}", position(&scene, &wheel, id));
    }

    /// However far its middle is from the hinge, a door moves the way that the
    /// numbers say.
    #[test]
    fn a_drive_knows_how_heavy_a_door_is_to_turn() {
        let mut scene = PhysicsScene::default();
        let middle = Vec3::new(50.0, 0.0, 100.0);
        let door = scene.add_body(&thing(Vec3::new(50.0, 3.0, 100.0), middle, 30.0));
        let desc = joint(JointKind::Hinge, (Vec3::ZERO, Quat::IDENTITY), middle);
        let drive = Drive { target: 1.0, stiffness: 25.0, damping: 10.0, max_force: f32::MAX, speed: 0.0 };
        scene.add_joint(None, door, &JointDesc { drive: Some(drive), ..desc });
        for frame in 1..=180 {
            scene.step(DT);
            let time = frame as f32 * DT;
            // Critically damped, so it never goes too far.
            let expected = 1.0 - (1.0 + 5.0 * time) * (-5.0 * time).exp();
            let angle = position(&scene, &desc, door);
            assert!((angle - expected).abs() < 0.03, "{angle} instead of {expected} after {time} s");
        }
        assert!((position(&scene, &desc, door) - 1.0).abs() < 0.002);
    }

    #[test]
    fn a_ball_leans_as_far_as_it_may() {
        let mut scene = PhysicsScene::default();
        // Standing on its joint, it wants to fall over.
        let middle = Vec3::Z * 50.0;
        let id = scene.add_body(&BodyDesc {
            rotation: Quat::from_rotation_y(0.05),
            ..thing(Vec3::new(5.0, 5.0, 50.0), Quat::from_rotation_y(0.05) * middle, 10.0)
        });
        let desc = JointDesc {
            limits: Some([0.0, 0.5]),
            frames: [(Vec3::ZERO, Quat::IDENTITY), (-middle, Quat::IDENTITY)],
            ..joint(JointKind::Ball, (Vec3::ZERO, Quat::IDENTITY), middle)
        };
        let friction = Drive { damping: 1.0, max_force: f32::MAX, ..Drive::default() };
        let id_of_joint = scene.add_joint(None, id, &JointDesc { drive: Some(friction), ..desc });
        run(&mut scene, 4.0);
        let lean = position(&scene, &desc, id);
        assert!((lean - 0.5).abs() < 0.03, "{lean}");
        assert!(scene.velocity(id).length() < 1.0, "it has come to rest");
        scene.remove_joint(id_of_joint);
        assert_eq!(scene.world.impulse_joints().count(), 0);
    }

    #[test]
    fn a_rope_holds_and_tells_how_hard() {
        let mut scene = PhysicsScene::default();
        let id = scene.add_body(&thing(Vec3::splat(10.0), Vec3::new(0.0, 0.0, -50.0), 10.0));
        let rope = JointDesc {
            limits: Some([0.0, 150.0]),
            frames: [(Vec3::ZERO, Quat::IDENTITY), (Vec3::Z * 10.0, Quat::IDENTITY)],
            ..joint(JointKind::Rope, (Vec3::ZERO, Quat::IDENTITY), Vec3::ZERO)
        };
        let tied = scene.add_joint(None, id, &rope);
        run(&mut scene, 0.2);
        assert!(scene.joint_force(tied) < 1.0, "it falls freely");
        run(&mut scene, 4.0);
        let length = position(&scene, &rope, id);
        assert!((length - 150.0).abs() < 1.0, "{length}");
        // 10 kg pull with 98 N.
        let force = scene.joint_force(tied) / 100.0;
        assert!((force - 98.0).abs() < 3.0, "{force} N");
    }

    #[test]
    fn a_spring_gives_way_as_far_as_the_weight_says() {
        let mut scene = PhysicsScene::default();
        let id = scene.add_body(&thing(Vec3::splat(10.0), Vec3::Z * -100.0, 10.0));
        let bouncy = Drive { target: 100.0, stiffness: 40.0, damping: 3.0, max_force: f32::MAX, speed: 0.0 };
        let desc = JointDesc {
            drive: Some(bouncy),
            frames: [(Vec3::ZERO, Quat::IDENTITY); 2],
            ..joint(JointKind::Spring, (Vec3::ZERO, Quat::IDENTITY), Vec3::ZERO)
        };
        let tied = scene.add_joint(None, id, &desc);
        run(&mut scene, 8.0);
        let length = position(&scene, &desc, id);
        assert!((length - (100.0 + 980.0 / 40.0)).abs() < 0.5, "{length}");
        let force = scene.joint_force(tied) / 100.0;
        assert!((force - 98.0).abs() < 3.0, "{force} N");
    }

    #[test]
    fn a_chain_with_a_weight_does_not_stretch() {
        let mut scene = PhysicsScene::default();
        let mut above = None;
        let mut last = None;
        for i in 0..12 {
            let middle = Vec3::new(10.0 + 20.0 * i as f32, 0.0, 0.0);
            let is_weight = i == 11;
            let (half, mass) = if is_weight { (Vec3::splat(15.0), 60.0) } else { (Vec3::new(10.0, 2.0, 2.0), 1.0) };
            let id = scene.add_body(&thing(half, middle, mass));
            let frames =
                [(Vec3::X * if i == 0 { 0.0 } else { 10.0 }, Quat::IDENTITY), (Vec3::X * -10.0, Quat::IDENTITY)];
            let desc = JointDesc { frames, ..joint(JointKind::Ball, (Vec3::ZERO, Quat::IDENTITY), Vec3::ZERO) };
            scene.add_joint(above, id, &desc);
            (above, last) = (Some(id), Some(id));
        }
        let mut longest: f32 = 0.0;
        for _ in 0..600 {
            scene.step(DT);
            longest = longest.max(scene.pose(last.unwrap()).unwrap().0.length());
        }
        assert!(longest < 230.0 * 1.05, "{longest} cm instead of 230");
    }

    #[test]
    fn joints_go_with_their_bodies() {
        let mut scene = PhysicsScene::default();
        let id = scene.add_body(&thing(Vec3::splat(10.0), Vec3::ZERO, 1.0));
        let desc = joint(JointKind::Fixed, (Vec3::ZERO, Quat::IDENTITY), Vec3::ZERO);
        let tied = scene.add_joint(None, id, &desc);
        run(&mut scene, 1.0);
        assert!(scene.has_joint(tied) && scene.pose(id).unwrap().0.length() < 0.1, "it hangs in the air");
        scene.remove_body(id);
        assert!(!scene.has_joint(tied));
        scene.remove_joint(tied);
        run(&mut scene, 0.1);
    }
}
