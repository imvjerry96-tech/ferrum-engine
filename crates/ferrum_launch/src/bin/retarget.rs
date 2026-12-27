//! Moves one clip from one model onto another.
//!
//! `retarget` reads a clip out of a source model, works out which target joint
//! each of its joints corresponds to — by name, by naming convention
//! (`mixamorig:LeftArm` and `left_arm` are the same bone) or by an explicit
//! `--map` — and rewrites the keys so the target's bones end up pointing the
//! way the source's bones did. The clip lands in the target file's
//! `clips: { … }` block; the geometry is untouched.
//!
//! Usage: retarget SOURCE.ron TARGET.ron CLIP [--map SRC=TGT]… [--rename NEW] [--show] [--out PATH]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ferrum_asset::animation::ClipText;
use ferrum_asset::from_ron;
use ferrum_asset::model::ModelText;
use ferrum_asset::skeleton::Skeleton;
use ferrum_core::{Quat, Rotator};
use ferrum_launch::{clip_to_ron, clips_to_ron, splice_clips};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut positional: Vec<String> = Vec::new();
    let mut overrides: BTreeMap<String, String> = BTreeMap::new();
    let mut rename: Option<String> = None;
    let mut show = false;
    let mut out: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--map" => {
                i += 1;
                let pair = args.get(i).ok_or("--map needs SRC=TGT")?;
                let (src, dst) = pair.split_once('=').ok_or("--map needs SRC=TGT")?;
                overrides.insert(src.to_string(), dst.to_string());
            }
            "--rename" => {
                i += 1;
                rename = Some(args.get(i).ok_or("--rename needs a name")?.clone());
            }
            "--out" => {
                i += 1;
                out = Some(PathBuf::from(args.get(i).ok_or("--out needs a path")?));
            }
            "--show" => show = true,
            "--help" | "-h" => {
                usage();
                return Ok(());
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }

    if positional.len() != 3 {
        usage();
        return Err("retarget needs SOURCE.ron TARGET.ron CLIP".into());
    }

    run(
        &positional[0],
        &positional[1],
        &positional[2],
        &overrides,
        rename.as_deref(),
        show,
        out.as_deref(),
    )
    .map_err(Into::into)
}

fn usage() {
    println!("retarget SOURCE.ron TARGET.ron CLIP [--map SRC=TGT]… [--rename NEW] [--show] [--out PATH]");
    println!("\nMoves one clip onto another model, bone by bone:");
    println!("  --map SRC=TGT   pair a joint by hand (repeatable)");
    println!("  --rename NEW    land the clip under a new name");
    println!("  --show          print the clip instead of writing");
    println!("  --out PATH      write somewhere else instead of the target file");
}

fn run(
    source: &str,
    target: &str,
    clip_name: &str,
    overrides: &BTreeMap<String, String>,
    rename: Option<&str>,
    show: bool,
    out: Option<&Path>,
) -> Result<(), String> {
    let source_text = std::fs::read_to_string(source).map_err(|e| format!("{source}: {e}"))?;
    let source_model = from_ron::<ModelText>(&source_text).map_err(|e| format!("{source}: {e}"))?;
    let source_skeleton = source_model.skeleton()?;
    let clip = source_model.clips.get(clip_name).ok_or_else(|| {
        let have: Vec<&str> = source_model.clips.keys().map(|k| k.as_str()).collect();
        format!("{source} has no clip {clip_name}; it has {}", have.join(", "))
    })?;

    let target_text = std::fs::read_to_string(target).map_err(|e| format!("{target}: {e}"))?;
    let mut target_model = from_ron::<ModelText>(&target_text).map_err(|e| format!("{target}: {e}"))?;
    let target_skeleton = target_model.skeleton()?;

    let map = joint_map(clip, &target_skeleton, overrides)?;
    let moved = retarget_clip(clip, &source_skeleton, &target_skeleton, &map)?;
    let name = rename.unwrap_or(clip_name);

    // The clip has to build against the target skeleton before anything lands.
    moved.build(name, &target_skeleton)?;

    if show {
        println!("{name}: {}", clip_to_ron(&moved));
        return Ok(());
    }

    target_model.clips.insert(name.to_string(), moved);
    let written = splice_clips(&target_text, &clips_to_ron(&target_model.clips))?;
    let reread = from_ron::<ModelText>(&written).map_err(|e| format!("the written file does not parse: {e}"))?;
    if !reread.clips.contains_key(name) {
        return Err("the written file lost the clip".into());
    }
    let path = out.unwrap_or(Path::new(target));
    std::fs::write(path, written).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("moved {} joints into {name} -> {}", map.len(), path.display());
    Ok(())
}

/// Which target joint every joint of the clip lands on: an explicit `--map`
/// wins, then the name as it is, then the name folded down to what naming
/// conventions usually share.
fn joint_map(
    clip: &ClipText,
    target: &Skeleton,
    overrides: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let mut names: Vec<&str> = Vec::new();
    for map in [&clip.turn, &clip.shift, &clip.scale] {
        for name in map.keys() {
            if !names.contains(&name.as_str()) {
                names.push(name);
            }
        }
    }

    let mut map = BTreeMap::new();
    let mut missing = Vec::new();
    for name in names {
        let resolved = match overrides.iter().find(|(from, _)| from.eq_ignore_ascii_case(name)) {
            Some((_, to)) => {
                if target.find(to).is_none() {
                    return Err(format!("--map {name}={to}: the target has no joint {to}"));
                }
                to.clone()
            }
            None => match target.find(name) {
                Some(index) => target.joints[index].name.clone(),
                None => {
                    let wanted = fold(name);
                    let hits: Vec<&str> = target
                        .joints
                        .iter()
                        .filter(|joint| fold(&joint.name) == wanted)
                        .map(|joint| joint.name.as_str())
                        .collect();
                    match hits.len() {
                        1 => hits[0].to_string(),
                        0 => {
                            missing.push(name.to_string());
                            continue;
                        }
                        _ => {
                            return Err(format!(
                                "joint {name} matches several target joints ({}); use --map {name}=NAME",
                                hits.join(", ")
                            ))
                        }
                    }
                }
            },
        };
        map.insert(name.to_string(), resolved);
    }

    if !missing.is_empty() {
        return Err(format!(
            "the target has no joint for {}; add --map SOURCE=TARGET",
            missing.join(", ")
        ));
    }
    Ok(map)
}

/// A joint name folded down to its letters and digits: `mixamorig:LeftArm` and
/// `left_arm` both fold to `leftarm`.
fn fold(name: &str) -> String {
    let lowered = name.to_lowercase();
    let stripped = lowered.strip_prefix("mixamorig:").unwrap_or(&lowered);
    stripped.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The clip on the target: every turn key re-expressed so the bone ends up
/// pointing the way it did on the source, shift and scale carried over as they
/// are (they are offsets, not orientations).
fn retarget_clip(
    clip: &ClipText,
    source: &Skeleton,
    target: &Skeleton,
    map: &BTreeMap<String, String>,
) -> Result<ClipText, String> {
    let mut moved = ClipText {
        duration: clip.duration,
        looping: clip.looping,
        turn: BTreeMap::new(),
        shift: BTreeMap::new(),
        scale: BTreeMap::new(),
        events: clip.events.clone(),
        morph: clip.morph.clone(),
        other_side: clip.other_side,
    };

    for (joint, keys) in &clip.turn {
        let to = map.get(joint).ok_or_else(|| format!("no target joint for {joint}"))?;
        let from = source
            .find(joint)
            .ok_or_else(|| format!("the clip names {joint}, which the source skeleton does not have"))?;
        let index = target.find(to).ok_or_else(|| format!("the target has no joint {to}"))?;
        // The clip bakes rest * key; keep rest * key' equal to it, so the bone
        // ends up pointing the same way in world space.
        let rest_source = source.joints[from].rest.rotation;
        let rest_target = target.joints[index].rest.rotation;
        let align = rest_target.conjugate() * rest_source;
        // Rigs that already share a convention carry their keys over untouched —
        // a quat round trip would only add noise.
        let turned: Vec<(f32, (f32, f32, f32))> = if align.dot(Quat::IDENTITY).abs() > 1.0 - 1e-6 {
            keys.clone()
        } else {
            keys.iter()
                .map(|(time, value)| {
                    let key = Rotator::new(value.0, value.1, value.2).to_quat();
                    let turned = Rotator::from_quat(align * key);
                    (*time, (turned.pitch, turned.yaw, turned.roll))
                })
                .collect()
        };
        moved.turn.insert(to.clone(), turned);
    }

    for (joint, keys) in &clip.shift {
        let to = map.get(joint).ok_or_else(|| format!("no target joint for {joint}"))?;
        moved.shift.insert(to.clone(), keys.clone());
    }
    for (joint, keys) in &clip.scale {
        let to = map.get(joint).ok_or_else(|| format!("no target joint for {joint}"))?;
        moved.scale.insert(to.clone(), keys.clone());
    }

    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrum_core::{Transform, Vec3};

    fn rig(elbow: Rotator) -> Skeleton {
        Skeleton::new(vec![
            (
                "hips".to_string(),
                None,
                Transform::new(Vec3::ZERO, Rotator::ZERO, Vec3::ONE),
            ),
            (
                "elbow".to_string(),
                Some(0),
                Transform::new(Vec3::new(30.0, 0.0, 0.0), elbow, Vec3::ONE),
            ),
        ])
    }

    fn wave() -> ClipText {
        ClipText {
            duration: 1.0,
            looping: false,
            turn: BTreeMap::from([(
                "elbow".to_string(),
                vec![(0.0, (0.0, 0.0, 0.0)), (1.0, (0.0, 45.0, 0.0))],
            )]),
            shift: BTreeMap::new(),
            scale: BTreeMap::new(),
            events: Vec::new(),
            morph: BTreeMap::new(),
            other_side: None,
        }
    }

    #[test]
    fn a_bone_points_the_same_way_on_both_rigs() {
        let source = rig(Rotator::ZERO);
        let target = rig(Rotator::from_yaw(90.0));
        let clip = wave();
        let map = joint_map(&clip, &target, &BTreeMap::new()).unwrap();
        let moved = retarget_clip(&clip, &source, &target, &map).unwrap();

        // The target's rest already holds 90°, so the key gives 45° back.
        let last = &moved.turn["elbow"][1];
        assert!((last.1 .1 + 45.0).abs() < 1e-3, "{:?}", last.1);

        // Half a second in, both bones point the same way in world space.
        let from = clip.build("wave", &source).unwrap().sample(&source, 0.5, false);
        let to = moved.build("wave", &target).unwrap().sample(&target, 0.5, false);
        let a = source.global_rotation(&from, 1);
        let b = target.global_rotation(&to, 1);
        assert!(a.dot(b).abs() > 0.9999, "{a:?} vs {b:?}");
    }

    #[test]
    fn the_chain_stays_aligned_when_the_parent_is_keyed_too() {
        let place = |turn: Rotator| {
            Skeleton::new(vec![
                (
                    "hips".to_string(),
                    None,
                    Transform::new(Vec3::ZERO, turn, Vec3::ONE),
                ),
                (
                    "elbow".to_string(),
                    Some(0),
                    Transform::new(Vec3::new(30.0, 0.0, 0.0), Rotator::ZERO, Vec3::ONE),
                ),
            ])
        };
        let source = place(Rotator::from_yaw(30.0));
        let target = place(Rotator::from_yaw(-60.0));
        let clip = ClipText {
            duration: 1.0,
            looping: false,
            turn: BTreeMap::from([
                ("hips".to_string(), vec![(0.0, (0.0, 0.0, 0.0)), (1.0, (0.0, 10.0, 0.0))]),
                ("elbow".to_string(), vec![(0.0, (0.0, 0.0, 0.0)), (1.0, (0.0, 20.0, 0.0))]),
            ]),
            shift: BTreeMap::new(),
            scale: BTreeMap::new(),
            events: Vec::new(),
            morph: BTreeMap::new(),
            other_side: None,
        };
        let map = joint_map(&clip, &target, &BTreeMap::new()).unwrap();
        let moved = retarget_clip(&clip, &source, &target, &map).unwrap();

        let from = clip.build("wave", &source).unwrap().sample(&source, 1.0, false);
        let to = moved.build("wave", &target).unwrap().sample(&target, 1.0, false);
        for joint in [0, 1] {
            let a = source.global_rotation(&from, joint);
            let b = target.global_rotation(&to, joint);
            assert!(a.dot(b).abs() > 0.9999, "joint {joint}: {a:?} vs {b:?}");
        }
    }

    #[test]
    fn mixamo_names_match_by_convention() {
        let target = Skeleton::new(vec![
            ("root".to_string(), None, Transform::IDENTITY),
            ("left_arm".to_string(), Some(0), Transform::IDENTITY),
            ("right_arm".to_string(), Some(0), Transform::IDENTITY),
        ]);
        let clip = ClipText {
            duration: 1.0,
            looping: false,
            turn: BTreeMap::from([
                ("mixamorig:LeftArm".to_string(), vec![(0.0, (0.0, 0.0, 0.0))]),
                ("mixamorig:RightArm".to_string(), vec![(0.0, (0.0, 0.0, 0.0))]),
            ]),
            shift: BTreeMap::new(),
            scale: BTreeMap::new(),
            events: Vec::new(),
            morph: BTreeMap::new(),
            other_side: None,
        };
        let map = joint_map(&clip, &target, &BTreeMap::new()).unwrap();
        assert_eq!(map["mixamorig:LeftArm"], "left_arm");
        assert_eq!(map["mixamorig:RightArm"], "right_arm");
    }

    #[test]
    fn a_hand_map_wins_and_a_missing_bone_is_named() {
        let target = rig(Rotator::ZERO);
        let clip = ClipText {
            duration: 1.0,
            looping: false,
            turn: BTreeMap::from([("bendy".to_string(), vec![(0.0, (0.0, 0.0, 0.0))])]),
            shift: BTreeMap::new(),
            scale: BTreeMap::new(),
            events: Vec::new(),
            morph: BTreeMap::new(),
            other_side: None,
        };
        let mut overrides = BTreeMap::new();
        overrides.insert("bendy".to_string(), "elbow".to_string());
        let map = joint_map(&clip, &target, &overrides).unwrap();
        assert_eq!(map["bendy"], "elbow");

        let nowhere = ClipText {
            turn: BTreeMap::from([("nowhere".to_string(), vec![(0.0, (0.0, 0.0, 0.0))])]),
            ..clip.clone()
        };
        let err = joint_map(&nowhere, &target, &BTreeMap::new()).unwrap_err();
        assert!(err.contains("nowhere"), "{err}");
        assert!(err.contains("--map"), "{err}");
    }

    #[test]
    fn the_moved_clip_survives_its_ron() {
        let source = rig(Rotator::ZERO);
        let target = rig(Rotator::from_yaw(90.0));
        let clip = ClipText {
            duration: 2.0,
            looping: true,
            turn: BTreeMap::from([("elbow".to_string(), vec![(0.0, (0.0, 0.0, 45.0))])]),
            shift: BTreeMap::from([("elbow".to_string(), vec![(0.0, (1.0, 2.0, 3.0))])]),
            scale: BTreeMap::new(),
            events: vec![(0.5, "hit".to_string())],
            morph: BTreeMap::from([("smile".to_string(), vec![(0.0, 0.0), (1.0, 1.0)])]),
            other_side: Some(0.5),
        };
        let map = joint_map(&clip, &target, &BTreeMap::new()).unwrap();
        let moved = retarget_clip(&clip, &source, &target, &map).unwrap();
        let back: ClipText = from_ron(&clip_to_ron(&moved)).unwrap();
        assert_eq!(back.duration, 2.0);
        assert!(back.looping);
        assert_eq!(back.turn["elbow"], moved.turn["elbow"]);
        assert_eq!(back.shift["elbow"], vec![(0.0, (1.0, 2.0, 3.0))]);
        assert_eq!(back.morph["smile"], vec![(0.0, 0.0), (1.0, 1.0)]);
        assert_eq!(back.events, vec![(0.5, "hit".to_string())]);
        assert_eq!(back.other_side, Some(0.5));
    }

    #[test]
    fn a_mapped_clip_carries_its_shape_keys_across_rigs() {
        let source = rig(Rotator::ZERO);
        // A target where the elbow is called something else entirely.
        let target = Skeleton::new(vec![
            ("hips".to_string(), None, Transform::new(Vec3::ZERO, Rotator::ZERO, Vec3::ONE)),
            (
                "hand".to_string(),
                Some(0),
                Transform::new(Vec3::new(30.0, 0.0, 0.0), Rotator::from_yaw(90.0), Vec3::ONE),
            ),
        ]);
        let clip = ClipText {
            duration: 1.0,
            looping: false,
            turn: BTreeMap::from([("elbow".to_string(), vec![(0.0, (0.0, 0.0, 0.0)), (1.0, (0.0, 45.0, 0.0))])]),
            shift: BTreeMap::new(),
            scale: BTreeMap::new(),
            events: Vec::new(),
            morph: BTreeMap::from([("squash".to_string(), vec![(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)])]),
            other_side: None,
        };
        let mut overrides = BTreeMap::new();
        overrides.insert("elbow".to_string(), "hand".to_string());
        let map = joint_map(&clip, &target, &overrides).unwrap();
        let moved = retarget_clip(&clip, &source, &target, &map).unwrap();
        // The joint track landed on the target's name…
        assert!(moved.turn.contains_key("hand"), "the turn track moved: {:?}", moved.turn.keys());
        // …and the shape key rode along, name and curve intact.
        assert_eq!(moved.morph["squash"], vec![(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]);
        let back: ClipText = from_ron(&clip_to_ron(&moved)).unwrap();
        assert_eq!(back.morph["squash"], vec![(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]);
        assert!(back.turn.contains_key("hand"), "the mapped name survives the write");
    }
}
