//! Joints that move the points of a mesh.

use ferrum_core::{Mat4, Quat, Transform, Vec3};

#[derive(Clone, Debug)]
pub struct Joint {
    pub name: String,
    /// Always a joint further up in the list.
    pub parent: Option<usize>,
    /// Seen from the parent, when nothing moves.
    pub rest: Transform,
    /// Takes a point of the mesh at rest into the space of this joint.
    pub inverse_bind: Mat4,
}

#[derive(Clone, Debug, Default)]
pub struct Skeleton {
    pub joints: Vec<Joint>,
}

/// Where every joint is, seen from its parent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose(pub Vec<Transform>);

impl Skeleton {
    /// Joints from names, parents and places. The mesh is expected to be
    /// modelled around the joints at rest.
    pub fn new(joints: Vec<(String, Option<usize>, Transform)>) -> Self {
        let mut skeleton = Self {
            joints: joints
                .into_iter()
                .map(|(name, parent, rest)| Joint { name, parent, rest, inverse_bind: Mat4::IDENTITY })
                .collect(),
        };
        let global = skeleton.global(&skeleton.rest_pose());
        for (joint, global) in skeleton.joints.iter_mut().zip(global) {
            joint.inverse_bind = global.inverse();
        }
        skeleton
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|joint| joint.name.eq_ignore_ascii_case(name))
    }

    pub fn rest_pose(&self) -> Pose {
        Pose(self.joints.iter().map(|joint| joint.rest).collect())
    }

    /// Where every joint is, seen from the model.
    pub fn global(&self, pose: &Pose) -> Vec<Mat4> {
        let mut global: Vec<Mat4> = Vec::with_capacity(self.joints.len());
        for (joint, local) in self.joints.iter().zip(&pose.0) {
            let local = local.to_matrix();
            global.push(joint.parent.map_or(local, |parent| global[parent] * local));
        }
        global
    }

    /// What moves the points of the mesh from rest into the pose.
    pub fn skinning(&self, pose: &Pose) -> Vec<Mat4> {
        self.global(pose).iter().zip(&self.joints).map(|(global, joint)| *global * joint.inverse_bind).collect()
    }

    /// Which way a joint is turned, seen from the model.
    pub fn global_rotation(&self, pose: &Pose, joint: usize) -> Quat {
        let mut turn = pose.0[joint].rotation;
        let mut above = self.joints[joint].parent;
        while let Some(joint) = above {
            turn = pose.0[joint].rotation * turn;
            above = self.joints[joint].parent;
        }
        turn
    }

    /// Turns a joint in the space of the model, together with all below it.
    pub fn turn(&self, pose: &mut Pose, joint: usize, turn: Quat) {
        let global = self.global_rotation(pose, joint);
        let own = &mut pose.0[joint].rotation;
        *own = (*own * (global.inverse() * turn * global)).normalize();
    }

    /// Bends a limb of three joints so that its end gets to `target`, or as
    /// close as its length allows. The limb keeps bending the way it does.
    pub fn reach(&self, pose: &mut Pose, [root, middle, end]: [usize; 3], target: Vec3) {
        let global = self.global(pose);
        let [a, b, c] = [root, middle, end].map(|joint| global[joint].w_axis.truncate());
        let (upper, lower) = (a.distance(b), b.distance(c));
        if upper < 1e-3 || lower < 1e-3 {
            return;
        }
        let reach = a.distance(target).clamp((upper - lower).abs() + 1e-3, upper + lower - 1e-3);
        // Law of cosines: how far the middle joint opens for this distance.
        let corner = |x: f32, y: f32, opposite: f32| {
            ((x * x + y * y - opposite * opposite) / (2.0 * x * y)).clamp(-1.0, 1.0).acos()
        };
        let (now, then) = ((a - b).angle_between(c - b), corner(upper, lower, reach));
        let straight = (b - a).cross(c - a);
        let axis = if straight.length() > 1e-3 * upper * lower {
            straight.normalize()
        } else {
            // A stretched limb gives no hint, so it bends like a knee does.
            self.global_rotation(pose, middle) * Vec3::Y
        };
        self.turn(pose, middle, Quat::from_axis_angle(axis, now - then));
        let end_now = self.global(pose)[end].w_axis.truncate();
        self.turn(pose, root, Quat::from_rotation_arc((end_now - a).normalize(), (target - a).normalize_or(-Vec3::Z)));
    }

    /// The joint and everything that hangs on it.
    pub fn branch(&self, root: usize) -> Vec<bool> {
        let mut inside = vec![false; self.joints.len()];
        for i in 0..self.joints.len() {
            inside[i] = i == root || self.joints[i].parent.is_some_and(|parent| inside[parent]);
        }
        inside
    }
}

impl Pose {
    /// Moves a part of the way towards another pose.
    pub fn blend(&mut self, other: &Pose, amount: f32) {
        for (own, other) in self.0.iter_mut().zip(&other.0) {
            *own = mix(own, other, amount);
        }
    }

    /// The same, but by a different amount for every joint.
    pub fn blend_masked(&mut self, other: &Pose, amount: impl Fn(usize) -> f32) {
        for (i, (own, other)) in self.0.iter_mut().zip(&other.0).enumerate() {
            *own = mix(own, other, amount(i));
        }
    }

    /// Adds what `other` changes compared to `reference`.
    pub fn add(&mut self, other: &Pose, reference: &Pose, amount: f32) {
        for ((own, other), reference) in self.0.iter_mut().zip(&other.0).zip(&reference.0) {
            let turn = reference.rotation.inverse() * other.rotation;
            own.rotation = (own.rotation * ferrum_core::Quat::IDENTITY.slerp(turn, amount)).normalize();
            own.translation += (other.translation - reference.translation) * amount;
            own.scale += (other.scale - reference.scale) * amount;
        }
    }
}

pub fn mix(a: &Transform, b: &Transform, t: f32) -> Transform {
    Transform {
        translation: a.translation.lerp(b.translation, t),
        rotation: a.rotation.slerp(b.rotation, t).normalize(),
        scale: a.scale.lerp(b.scale, t),
    }
}

#[cfg(test)]
mod tests {
    use ferrum_core::{Rotator, Vec3, vec3};

    use super::*;

    fn arm() -> Skeleton {
        Skeleton::new(vec![
            ("shoulder".to_owned(), None, Transform::at(vec3(0.0, 0.0, 100.0))),
            ("elbow".to_owned(), Some(0), Transform::at(vec3(30.0, 0.0, 0.0))),
            ("hand".to_owned(), Some(1), Transform::at(vec3(25.0, 0.0, 0.0))),
        ])
    }

    #[test]
    fn a_skeleton_at_rest_moves_nothing() {
        let arm = arm();
        for matrix in arm.skinning(&arm.rest_pose()) {
            assert!(matrix.abs_diff_eq(Mat4::IDENTITY, 1e-4));
        }
    }

    #[test]
    fn turning_a_joint_carries_everything_below_it() {
        let arm = arm();
        let mut pose = arm.rest_pose();
        pose.0[0].rotation = Rotator::new(90.0, 0.0, 0.0).to_quat();
        let hand = arm.global(&pose)[2].transform_point3(Vec3::ZERO);
        assert!(hand.distance(vec3(0.0, 0.0, 155.0)) < 1e-3, "{hand}");
        // A point of the mesh that lies on the elbow at rest follows it.
        let elbow = arm.skinning(&pose)[1].transform_point3(vec3(30.0, 0.0, 100.0));
        assert!(elbow.distance(vec3(0.0, 0.0, 130.0)) < 1e-3, "{elbow}");
        assert_eq!(arm.branch(1), [false, true, true]);
    }

    #[test]
    fn limbs_reach_for_a_place() {
        let leg = Skeleton::new(vec![
            ("hip".to_owned(), None, Transform::at(vec3(0.0, 0.0, 80.0))),
            ("knee".to_owned(), Some(0), Transform::at(vec3(0.0, 0.0, -40.0))),
            ("foot".to_owned(), Some(1), Transform::at(vec3(0.0, 0.0, -35.0))),
        ]);
        let mut pose = leg.rest_pose();
        for target in [vec3(10.0, 0.0, 30.0), vec3(25.0, 12.0, 25.0), vec3(-20.0, -5.0, 40.0)] {
            leg.reach(&mut pose, [0, 1, 2], target);
            let global = leg.global(&pose);
            let (knee, foot) = (global[1].w_axis.truncate(), global[2].w_axis.truncate());
            assert!(foot.distance(target) < 0.05, "{foot} instead of {target}");
            assert!((knee.distance(vec3(0.0, 0.0, 80.0)) - 40.0).abs() < 0.01, "bones keep their length");
            // Knees point forwards.
            let line = (target - vec3(0.0, 0.0, 80.0)).normalize();
            let bend = knee - vec3(0.0, 0.0, 80.0) - line * line.dot(knee - vec3(0.0, 0.0, 80.0));
            assert!(bend.x > 5.0, "{bend}");
        }
        leg.reach(&mut pose, [0, 1, 2], vec3(200.0, 0.0, 80.0));
        let foot = leg.global(&pose)[2].w_axis.truncate();
        assert!(foot.distance(vec3(75.0, 0.0, 80.0)) < 0.5, "stretched towards what is too far away: {foot}");
    }

    #[test]
    fn blending_halfway_turns_halfway() {
        let arm = arm();
        let mut turned = arm.rest_pose();
        turned.0[1].rotation = Rotator::from_yaw(80.0).to_quat();
        let mut pose = arm.rest_pose();
        pose.blend(&turned, 0.5);
        assert!((pose.0[1].rotator().yaw - 40.0).abs() < 1e-2);
        // Adding the same change to a pose that is already turned.
        pose.add(&turned, &arm.rest_pose(), 0.5);
        assert!((pose.0[1].rotator().yaw - 80.0).abs() < 1e-2);
    }
}
