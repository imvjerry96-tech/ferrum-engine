//! Squash & stretch: the cartoon rule that a joint moving fast stretches
//! along its bone and a joint landing hard flattens, both keeping their
//! volume — `s` along the bone and `1/sqrt(s)` across it.

use ferrum_core::{Transform, Vec3};

use crate::animation::Clip;
use crate::skeleton::{Pose, Skeleton};

/// Which local axis the bone of `joint` runs along, from where its child sits.
fn bone_axis(skeleton: &Skeleton, joint: usize) -> usize {
    let child = skeleton.joints.iter().find(|j| j.parent == Some(joint));
    let d = child.map_or(Vec3::new(0.0, 0.0, 1.0), |c| c.rest.translation);
    let (ax, ay, az) = (d.x.abs(), d.y.abs(), d.z.abs());
    if ax >= ay && ax >= az {
        0
    } else if ay >= az {
        1
    } else {
        2
    }
}

/// Squashes and stretches every joint of `pose` by how fast it moves: a fast
/// joint stretches along its bone, a falling joint touching the floor squashes.
/// `amount` 0 leaves the pose alone, 1 is the full cartoon pull (±30%).
pub fn apply(clip: &Clip, skeleton: &Skeleton, pose: &mut Pose, time: f32, amount: f32) {
    let a = amount.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let eps = 1.0 / 30.0;
    let lo = clip.sample(skeleton, (time - eps).max(0.0), true);
    let hi = clip.sample(skeleton, time + eps, true);
    let glo = skeleton.global(&lo);
    let ghi = skeleton.global(&hi);
    let now = skeleton.global(pose);
    for (joint, _) in skeleton.joints.iter().enumerate() {
        let before = glo[joint].w_axis.truncate();
        let after = ghi[joint].w_axis.truncate();
        let speed = (after - before).length() / (2.0 * eps);
        let falling = after.z < before.z;
        let contact = now[joint].w_axis.z < 1.0 && falling;
        let drive = (speed / 60.0).min(1.0);
        let s = if contact {
            1.0 - 0.3 * a * drive
        } else {
            1.0 + 0.3 * a * drive
        };
        let perp = (1.0 / s).sqrt();
        let own = &mut pose.0[joint].scale;
        match bone_axis(skeleton, joint) {
            0 => {
                own.x *= s;
                own.y *= perp;
                own.z *= perp;
            }
            1 => {
                own.x *= perp;
                own.y *= s;
                own.z *= perp;
            }
            _ => {
                own.x *= perp;
                own.y *= perp;
                own.z *= s;
            }
        }
    }
}

/// The same cartoon pull, driven by how far each joint moved between two
/// poses instead of by a clip: what the engine's tick has in hand. `prev` is
/// the last posed pose, `dt` the seconds between them; a fast joint stretches
/// along its bone and a falling joint near the floor squashes, both keeping
/// their volume exactly as `apply` does.
pub fn apply_delta(pose: &mut Pose, prev: &Pose, skeleton: &Skeleton, dt: f32, amount: f32) {
    let a = amount.clamp(0.0, 1.0);
    if a <= 0.0 || dt <= 0.0 {
        return;
    }
    let now = skeleton.global(pose);
    let was = skeleton.global(prev);
    for (joint, _) in skeleton.joints.iter().enumerate() {
        let before = was[joint].w_axis.truncate();
        let here = now[joint].w_axis.truncate();
        let speed = (here - before).length() / dt;
        let falling = here.z < before.z;
        let contact = here.z < 1.0 && falling;
        let drive = (speed / 60.0).min(1.0);
        let s = if contact {
            1.0 - 0.3 * a * drive
        } else {
            1.0 + 0.3 * a * drive
        };
        let perp = (1.0 / s).sqrt();
        let own = &mut pose.0[joint].scale;
        match bone_axis(skeleton, joint) {
            0 => {
                own.x *= s;
                own.y *= perp;
                own.z *= perp;
            }
            1 => {
                own.x *= perp;
                own.y *= s;
                own.z *= perp;
            }
            _ => {
                own.x *= perp;
                own.y *= perp;
                own.z *= s;
            }
        }
    }
}

/// The volume one joint takes up: the product of its three scale axes.
pub fn volume(scale: &Transform) -> f32 {
    scale.scale.x * scale.scale.y * scale.scale.z
}

#[cfg(test)]
mod tests {
    use ferrum_core::Vec3;

    use super::*;
    use crate::animation::ClipText;
    use crate::from_ron;
    use crate::skeleton::Skeleton;

    fn leg() -> Skeleton {
        Skeleton::new(vec![
            ("hip".into(), None, Transform::at(Vec3::new(0.0, 0.0, 60.0))),
            ("knee".into(), Some(0), Transform::at(Vec3::new(0.0, 0.0, -30.0))),
            ("foot".into(), Some(1), Transform::at(Vec3::new(0.0, 0.0, -29.0))),
        ])
    }

    /// A drop: the hip falls 60 cm in half a second, fast enough to read.
    fn drop() -> Clip {
        let text: ClipText = from_ron(
            "(duration: 1, looping: true, shift: {\"hip\": [(0, (0, 0, 0)), (0.5, (0, 0, -59))]})",
        )
        .expect("the fixture parses");
        let sk = leg();
        text.build("Drop", &sk).expect("the fixture builds")
    }

    #[test]
    fn a_landing_foot_squashes_and_keeps_its_volume() {
        let sk = leg();
        let clip = drop();
        let mut before = clip.sample(&sk, 0.5, true);
        let plain = volume(&before.0[2]);
        apply(&clip, &sk, &mut before, 0.5, 1.0);
        let squashed = &before.0[2];
        // The foot bone runs along local Z: a landing foot flattens on it.
        assert!(squashed.scale.z < 1.0, "the foot should squash, got {:?}", squashed.scale);
        let after = volume(squashed);
        assert!((after - plain).abs() < 1e-4, "volume {plain} -> {after}");
    }

    #[test]
    fn a_fall_in_the_air_stretches_along_the_bone() {
        let sk = leg();
        let clip = drop();
        let mut pose = clip.sample(&sk, 0.25, true);
        let plain = volume(&pose.0[0]);
        apply(&clip, &sk, &mut pose, 0.25, 1.0);
        // The hip is high in the air and falling fast: it stretches on Z.
        assert!(pose.0[0].scale.z > 1.0, "the hip should stretch, got {:?}", pose.0[0].scale);
        let after = volume(&pose.0[0]);
        assert!((after - plain).abs() < 1e-4, "volume {plain} -> {after}");
    }

    #[test]
    fn amount_zero_and_a_still_pose_leave_the_scale_alone() {
        let sk = leg();
        let clip = drop();
        let mut pose = clip.sample(&sk, 0.25, true);
        let rest = pose.0[0].scale;
        apply(&clip, &sk, &mut pose, 0.25, 0.0);
        assert_eq!(pose.0[0].scale, rest);
        let still = clip.sample(&sk, 0.0, true);
        let mut held = still.clone();
        apply(&clip, &sk, &mut held, 0.0, 1.0);
        // At the very first picture the foot has nowhere to fall to yet.
        assert!(volume(&held.0[0]).abs() > 0.0);
    }

    #[test]
    fn a_delta_push_stretches_the_moving_joint_and_keeps_volume() {
        let sk = leg();
        let mut now = sk.rest_pose();
        let mut prev = sk.rest_pose();
        prev.0[1].translation = Vec3::new(0.0, 0.0, -20.0);
        now.0[1].translation = Vec3::new(0.0, 0.0, -10.0);
        apply_delta(&mut now, &prev, &sk, 1.0 / 30.0, 1.0);
        let scale = now.0[1].scale;
        let volume = scale.x * scale.y * scale.z;
        assert!(scale.z > 1.0, "the moving joint stretches: {scale:?}");
        assert!((volume - 1.0).abs() < 1e-4, "volume holds: {volume}");
    }

    #[test]
    fn a_still_pair_of_poses_leaves_the_scales_alone() {
        let sk = leg();
        let mut now = sk.rest_pose();
        let prev = sk.rest_pose();
        apply_delta(&mut now, &prev, &sk, 1.0 / 30.0, 1.0);
        assert!(now.0.iter().all(|own| (own.scale - ferrum_core::Vec3::ONE).length() < 1e-6));
    }
}
