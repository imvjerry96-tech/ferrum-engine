//! Named poses on disk: one transform per joint, RON under `content/poses/`.
//! The library the hybrid workflow keeps — compose once, save, reload by name.
use std::collections::BTreeMap;

use ferrum_core::{Quat, Transform, Vec3};
use serde::{Deserialize, Serialize};

use crate::library::{from_ron, to_ron};
use crate::skeleton::{Pose, Skeleton};

/// One joint as written: translation, rotation (x, y, z, w), scale.
type Raw = (Vec<f32>, Vec<f32>, Vec<f32>);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PoseFile {
    pub joints: BTreeMap<String, Raw>,
}

/// The whole skeleton as a pose file.
pub fn write(pose: &Pose, skeleton: &Skeleton) -> Result<String, String> {
    let mut joints = BTreeMap::new();
    for (i, joint) in skeleton.joints.iter().enumerate() {
        let t = &pose.0[i];
        joints.insert(
            joint.name.clone(),
            (
                vec![t.translation.x, t.translation.y, t.translation.z],
                vec![t.rotation.x, t.rotation.y, t.rotation.z, t.rotation.w],
                vec![t.scale.x, t.scale.y, t.scale.z],
            ),
        );
    }
    to_ron(&PoseFile { joints })
}

/// A pose file as written on disk.
pub fn read(text: &str) -> Result<PoseFile, String> {
    from_ron(text)
}

/// Put every joint the file names into `base`; joints it leaves out stay put.
pub fn apply(file: &PoseFile, base: &mut Pose, skeleton: &Skeleton) -> Result<usize, String> {
    let mut moved = 0;
    for (name, (t, r, s)) in &file.joints {
        let joint = skeleton.find(name).ok_or_else(|| format!("no joint {name}"))?;
        if t.len() != 3 || r.len() != 4 || s.len() != 3 {
            return Err(format!("{name}: a joint needs 3 + 4 + 3 numbers"));
        }
        base.0[joint] = Transform {
            translation: Vec3::from([t[0], t[1], t[2]]),
            rotation: Quat::from_xyzw(r[0], r[1], r[2], r[3]),
            scale: Vec3::from([s[0], s[1], s[2]]),
        };
        moved += 1;
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrum_core::Mat4;

    fn sk() -> Skeleton {
        Skeleton::new(vec![
            ("root".to_string(), None, Transform::IDENTITY),
            ("arm".to_string(), Some(0), Transform { translation: Vec3::new(0.0, 0.0, 10.0), ..Default::default() }),
        ])
    }

    #[test]
    fn a_saved_pose_comes_back_joint_for_joint() {
        let sk = sk();
        let mut pose = sk.rest_pose();
        pose.0[1].translation = Vec3::new(1.0, 2.0, 3.0);
        let text = write(&pose, &sk).expect("writes");
        let file = read(&text).expect("reads");
        let mut back = sk.rest_pose();
        let moved = apply(&file, &mut back, &sk).expect("applies");
        assert_eq!(moved, 2, "both joints come back");
        assert_eq!(back, pose, "joint for joint");
    }

    #[test]
    fn a_file_naming_a_missing_joint_is_refused() {
        let sk = sk();
        let mut pose = sk.rest_pose();
        let mut file = read(&write(&pose, &sk).unwrap()).unwrap();
        file.joints.insert("wing".to_string(), (vec![0.0; 3], vec![0.0, 0.0, 0.0, 1.0], vec![1.0; 3]));
        let mut back = sk.rest_pose();
        assert!(apply(&file, &mut back, &sk).is_err(), "a missing joint is refused");
    }
}
