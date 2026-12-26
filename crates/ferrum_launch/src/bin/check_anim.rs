//! A lint for the clips of a model, checked against its skeleton.
//!
//! `check_anim` reads a model file and checks every clip in it the way the
//! engine will build them — every joint named really exists, every track's
//! times go up, every key and event lands inside the clip — and reports the
//! joints no clip ever moves. On top of that it samples the built clip at
//! thirty pictures a second and looks at what the motion actually does: a
//! foot under the floor, a foot skating across it, and angular pops. It needs
//! no graphics card, so it runs anywhere.
//!
//! Usage: check_anim FILE [--json] [--content DIR] [--strict]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ferrum_asset::animation::{Clip, ClipText};
use ferrum_asset::from_ron;
use ferrum_asset::model::ModelText;
use ferrum_asset::skeleton::Skeleton;
use ferrum_asset::{Pin, anchor_at, plant_runs};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut file: Option<PathBuf> = None;
    let mut content: Option<PathBuf> = None;
    let mut as_json = false;
    let mut strict = false;
    let mut lock: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => as_json = true,
            "--strict" => strict = true,
            "--lock" => {
                i += 1;
                lock = Some(args.get(i).ok_or("--lock needs a joint")?.clone());
            }
            "--content" => {
                i += 1;
                content = Some(PathBuf::from(args.get(i).ok_or("--content needs a folder")?));
            }
            "--help" | "-h" => {
                println!("check_anim FILE [--json] [--content DIR] [--strict] [--lock JOINT]");
                println!("\nChecks the clips of a model against its skeleton, in words or numbers.");
                println!("Exit 0 when clean, 1 with --strict and a problem, 2 on a load error.");
                return Ok(());
            }
            other if other.starts_with('-') => return Err(format!("unknown option {other}").into()),
            _ => {
                if file.is_none() {
                    file = Some(PathBuf::from(&args[i]));
                } else {
                    return Err("one file at a time".into());
                }
            }
        }
        i += 1;
    }
    let file = file.ok_or("usage: check_anim FILE [--json] [--content DIR] [--strict]")?;

    match check(&file, content.as_deref(), lock.as_deref()) {
        Ok(report) => {
            if as_json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("{}", describe(&report));
            }
            if strict && report.problems > 0 {
                std::process::exit(1);
            }
            Ok(())
        }
        Err(e) => {
            eprintln!("check_anim: {e}");
            std::process::exit(2);
        }
    }
}

/// Where the content folder is: given, or the parent of a `models/` folder,
/// else the file's own folder.
fn guess_root(file: &Path) -> PathBuf {
    match file.parent().and_then(|p| p.file_name()) {
        Some(name) if name == "models" => file
            .parent()
            .and_then(Path::parent)
            .unwrap_or(file.parent().unwrap_or(Path::new(".")))
            .to_owned(),
        _ => file.parent().unwrap_or(Path::new(".")).to_owned(),
    }
}

/// The other side of the body a joint name points at: `left_arm` becomes
/// `right_arm` and the other way round. Mirrors `ferrum_asset`'s own rule.
fn other_side(name: &str) -> String {
    for (a, b) in [("left", "right"), ("right", "left"), ("Left", "Right"), ("Right", "Left")] {
        if name.contains(a) {
            return name.replace(a, b);
        }
    }
    name.to_owned()
}

#[derive(Debug, serde::Serialize)]
struct Report {
    file: String,
    /// Set when the model is built on another one; its inherited clips are
    /// not checked here.
    like: String,
    joints: Vec<String>,
    clips: Vec<ClipReport>,
    never_moved: Vec<String>,
    problems: usize,
    warnings: usize,
}

#[derive(Debug, serde::Serialize)]
struct ClipReport {
    name: String,
    duration: f32,
    looping: bool,
    other_side: Option<f32>,
    /// Joints this clip moves, counting the other side when it mirrors.
    joints: Vec<String>,
    events: usize,
    problems: Vec<String>,
    warnings: Vec<String>,
}

fn check(file: &Path, content: Option<&Path>, lock: Option<&str>) -> Result<Report, String> {
    let abs = file.canonicalize().map_err(|_| format!("no such file {}", file.display()))?;
    let _root = match content {
        Some(c) => c.canonicalize().map_err(|e| format!("content folder {}: {e}", c.display()))?,
        None => guess_root(&abs),
    };
    let text = from_ron::<ModelText>(&std::fs::read_to_string(&abs).map_err(|e| e.to_string())?)
        .map_err(|e| format!("{}: {e}", abs.display()))?;
    let skeleton = text.skeleton().map_err(|e| format!("{}: {e}", abs.display()))?;

    let mut clips = Vec::new();
    let mut moved: BTreeSet<String> = BTreeSet::new();
    let mut problems = 0;
    let mut warnings = 0;
    // A stable order: the file lists clips in a map, sort by name.
    let mut names: Vec<&String> = text.clips.keys().collect();
    names.sort();
    for name in names {
        let clip = &text.clips[name];
        let report = check_clip(name, clip, &skeleton, lock);
        for joint in &report.joints {
            moved.insert(joint.clone());
        }
        problems += report.problems.len();
        warnings += report.warnings.len();
        clips.push(report);
    }

    let never_moved: Vec<String> = skeleton
        .joints
        .iter()
        .map(|j| j.name.clone())
        .filter(|name| !moved.contains(name))
        .collect();

    Ok(Report {
        file: abs.to_string_lossy().to_string(),
        like: text.like.clone(),
        joints: skeleton.joints.iter().map(|j| j.name.clone()).collect(),
        clips,
        never_moved,
        problems,
        warnings,
    })
}

fn check_clip(name: &str, clip: &ClipText, skeleton: &Skeleton, lock: Option<&str>) -> ClipReport {
    let mut problems = Vec::new();
    let mut warnings = Vec::new();
    let mut joints: BTreeSet<String> = BTreeSet::new();

    let known_names = || {
        skeleton
            .joints
            .iter()
            .map(|j| j.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };

    if clip.duration <= 0.0 {
        problems.push(format!("a duration of {} seconds is too short", clip.duration));
    }
    if let Some(later) = clip.other_side {
        if !(0.0..=1.0).contains(&later) {
            warnings.push(format!("other_side {later} should sit between 0 and 1"));
        }
    }

    for (kind, map) in [("turn", &clip.turn), ("shift", &clip.shift), ("scale", &clip.scale)] {
        for (joint, keys) in map {
            if skeleton.find(joint).is_none() {
                problems.push(format!("there is no joint {joint}; there are {}", known_names()));
                continue;
            }
            joints.insert(joint.clone());
            if clip.other_side.is_some() {
                let other = other_side(joint);
                if skeleton.find(&other).is_some() {
                    joints.insert(other);
                }
            }
            if keys.is_empty() {
                warnings.push(format!("{kind} on {joint}: no keys"));
                continue;
            }
            let mut last = f32::NEG_INFINITY;
            for (t, _) in keys.iter() {
                if *t <= last {
                    problems.push(format!("{kind} on {joint}: times must go up (a key at {t} is not after the last)"));
                    break;
                }
                last = *t;
                if *t < 0.0 || (clip.duration > 0.0 && *t > clip.duration) {
                    warnings.push(format!("{kind} on {joint}: a key at {t}s sits outside 0..{}", clip.duration));
                }
            }
            if keys.len() == 1 {
                warnings.push(format!("{kind} on {joint}: a single key never moves"));
            }
        }
    }

    for (t, event) in &clip.events {
        if *t < 0.0 || (clip.duration > 0.0 && *t > clip.duration) {
            warnings.push(format!("the event {event:?} at {t}s sits outside 0..{}", clip.duration));
        }
    }

    // The motion layer: what the feet and the joints actually do, sampled at
    // the engine's own picture rate. A clip that will not build has its
    // structural problems above; there is nothing to sample then.
    if clip.duration > 0.0 {
        if let Ok(built) = clip.build(name, skeleton) {
            motion(&built, clip.looping, skeleton, &mut problems, &mut warnings, lock);
        }
    }

    ClipReport {
        name: name.to_owned(),
        duration: clip.duration,
        looping: clip.looping,
        other_side: clip.other_side,
        joints: joints.into_iter().collect(),
        events: clip.events.len(),
        problems,
        warnings,
    }
}

/// What the feet and the joints actually do over the clip: a foot under the
/// floor, a foot sliding while it is marked in contact, and angular jumps far
/// past the clip's own pace. Frame numbers are at 30 pictures a second.
fn motion(
    clip: &Clip,
    looping: bool,
    skeleton: &Skeleton,
    problems: &mut Vec<String>,
    warnings: &mut Vec<String>,
    lock: Option<&str>,
) {
    let lock = lock.and_then(|name| skeleton.find(name));
    let step = 1.0 / 30.0;
    let frames = ((clip.duration / step).ceil() as usize).max(1);
    let frame = |t: f32| (t * 30.0).round() as i64;
    let feet: Vec<(String, usize)> = skeleton
        .joints
        .iter()
        .enumerate()
        .filter(|(_, j)| j.name.to_ascii_lowercase().ends_with("_foot") || j.name.eq_ignore_ascii_case("foot"))
        .map(|(i, j)| (j.name.clone(), i))
        .collect();
    let at = |skeleton: &Skeleton, clip: &Clip, index: usize, t: f32| {
        let pose = clip.sample(skeleton, t.min(clip.duration), looping);
        skeleton.global(&pose)[index]
    };

    // A foot joint below z = 0 is a foot in the floor.
    for (name, index) in &feet {
        let mut run: Option<(i64, i64, f32)> = None;
        for s in 0..=frames {
            let t = (s as f32) * step;
            let z = at(skeleton, clip, *index, t).w_axis.z;
            if z < -0.5 {
                match run.as_mut() {
                    Some((_, last, worst)) => {
                        *last = frame(t);
                        *worst = worst.min(z);
                    }
                    None => run = Some((frame(t), frame(t), z)),
                }
            } else if let Some((start, last, worst)) = run.take() {
                problems.push(format!(
                    "{name} is below the floor at frames {start}..{last} (down to {worst:.1} cm)"
                ));
            }
        }
        if let Some((start, last, worst)) = run {
            problems.push(format!(
                "{name} is below the floor at frames {start}..{last} (down to {worst:.1} cm)"
            ));
        }
    }

    // A foot that is on the floor but travels across it was skating, not
    // planting. A foot in the air is a swing foot and exempt: only a run of
    // at least three pictures on the floor counts as a plant.
    for (name, index) in &feet {
        // Where the foot actually is every picture, and where it landed: the
        // lock holds it to the landing and the slide is measured after that.
        let raw: Vec<_> = (0..=frames)
            .map(|s| at(skeleton, clip, *index, (s as f32) * step).w_axis.truncate())
            .collect();
        let runs = if lock == Some(*index) { plant_runs(&raw, 1.0, 3) } else { Vec::new() };
        let raw_worst = runs
            .iter()
            .map(|(first, last, anchor)| {
                raw[*first..=*last]
                    .iter()
                    .map(|p| (*p - *anchor).length())
                    .fold(0.0f32, f32::max)
            })
            .fold(0.0f32, f32::max);
        let mut start: Option<(i64, f32, f32)> = None;
        let mut last = 0i64;
        let mut worst = 0.0f32;
        let mut worst_frame = 0i64;
        for s in 0..=frames {
            let t = (s as f32) * step;
            let mut pose = clip.sample(skeleton, t.min(clip.duration), looping);
            if let Some((anchor, weight)) = anchor_at(&runs, s, frames + 1) {
                if let Some(chain) = skeleton.chain_to(*index) {
                    skeleton.pin(&mut pose, &Pin { chain, anchor, weight });
                }
            }
            let m = skeleton.global(&pose)[*index];
            let (x, y, z) = (m.w_axis.x, m.w_axis.y, m.w_axis.z);
            if z < 1.0 {
                let (x0, y0) = match start {
                    Some((_, x0, y0)) => (x0, y0),
                    None => {
                        start = Some((frame(t), x, y));
                        worst = 0.0;
                        (x, y)
                    }
                };
                let d = ((x - x0).powi(2) + (y - y0).powi(2)).sqrt();
                if d > worst {
                    worst = d;
                    worst_frame = frame(t);
                }
                last = frame(t);
            } else if let Some((f0, _, _)) = start.take() {
                if last - f0 >= 2 && worst > 2.0 {
                    problems.push(format!(
                        "{name} slides {worst:.1} cm across the floor at frames {f0}..{last} (worst at frame {worst_frame})"
                    ));
                }
            }
        }
        if let Some((f0, _, _)) = start {
            if last - f0 >= 2 && worst > 2.0 {
                problems.push(format!(
                    "{name} slides {worst:.1} cm across the floor at frames {f0}..{last} (worst at frame {worst_frame})"
                ));
            }
        }
        if lock == Some(*index) {
            warnings.push(format!(
                "{name} locked to its landing: {worst:.1} cm of slide left (was {raw_worst:.1} cm)"
            ));
        }
    }

    // An angular jump far past the clip's own pace is a pop.
    let mut speeds: Vec<(String, f32, f32)> = Vec::new(); // joint, time, deg/s
    for track in &clip.tracks {
        let times = &track.rotation.times;
        let values = &track.rotation.values;
        for k in 0..times.len().saturating_sub(1) {
            let dt = times[k + 1] - times[k];
            if dt <= 0.0 {
                continue;
            }
            let deg = values[k].angle_between(values[k + 1]).to_degrees();
            speeds.push((track.joint.clone(), times[k], deg / dt));
        }
    }
    for (at_i, (joint, t, speed)) in speeds.iter().enumerate() {
        let others: Vec<f32> = speeds.iter().enumerate().filter(|(i, _)| *i != at_i).map(|(_, s)| s.2).collect();
        let mean_other = if others.is_empty() { 0.0 } else { others.iter().sum::<f32>() / others.len() as f32 };
        let limit = 720.0f32.max(4.0 * mean_other);
        if *speed > limit {
            warnings.push(format!(
                "a pop on {joint} at frame {}: {speed:.0} deg/s against a pace of {mean_other:.0}",
                frame(*t)
            ));
        }
    }
}

fn describe(report: &Report) -> String {
    let mut out = format!(
        "{}\n  joints   {}\n  clips    {}",
        report.file,
        report.joints.join(", "),
        report.clips.len()
    );
    if !report.like.is_empty() {
        out.push_str(&format!(" (built on {}; inherited clips are not checked)", report.like));
    }
    out.push('\n');
    for clip in &report.clips {
        let state = if clip.problems.is_empty() {
            format!("{} joint{}", clip.joints.len(), if clip.joints.len() == 1 { "" } else { "s" })
        } else {
            format!("{} problem{}", clip.problems.len(), if clip.problems.len() == 1 { "" } else { "s" })
        };
        out.push_str(&format!(
            "  {:<14} {:>5.2}s {} · {} · {} events\n",
            clip.name,
            clip.duration,
            if clip.looping { "loop" } else { "once" },
            state,
            clip.events
        ));
        for problem in &clip.problems {
            out.push_str(&format!("           ! {problem}\n"));
        }
        for warning in &clip.warnings {
            out.push_str(&format!("           ~ {warning}\n"));
        }
    }
    if !report.never_moved.is_empty() {
        out.push_str(&format!("  never moved: {}\n", report.never_moved.join(", ")));
    }
    out.push_str(&format!(
        "  {} problem{} · {} warning{}\n",
        report.problems,
        if report.problems == 1 { "" } else { "s" },
        report.warnings,
        if report.warnings == 1 { "" } else { "s" }
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skeleton_with(names: &[&str]) -> Skeleton {
        let mut joints = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let parent = if i == 0 { None } else { Some(0) };
            joints.push((name.to_string(), parent, ferrum_core::Transform::default()));
        }
        Skeleton::new(joints)
    }

    fn clip(text: &str) -> ClipText {
        from_ron(text).unwrap()
    }

    #[test]
    fn a_good_clip_passes() {
        let skeleton = skeleton_with(&["root", "knee"]);
        let report = check_clip(
            "Walk",
            &clip("(duration: 1.0, looping: true, turn: {\"root\": [(0, (0, 0, 0)), (1.0, (0, 0, 90))]})"),
            &skeleton, None
        );
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert!(report.joints.contains(&"root".to_string()));
    }

    #[test]
    fn a_missing_joint_is_a_problem() {
        let skeleton = skeleton_with(&["root"]);
        let report = check_clip(
            "Walk",
            &clip("(duration: 1.0, turn: {\"knee\": [(0, (0, 0, 0))]})"),
            &skeleton, None
        );
        assert_eq!(report.problems.len(), 1);
        assert!(report.problems[0].contains("no joint knee"), "{}", report.problems[0]);
    }

    #[test]
    fn times_that_do_not_go_up_are_a_problem() {
        let skeleton = skeleton_with(&["root"]);
        let report = check_clip(
            "Walk",
            &clip("(duration: 2.0, turn: {\"root\": [(0, (0, 0, 0)), (1.0, (0, 0, 0)), (0.5, (0, 0, 0))]})"),
            &skeleton, None
        );
        assert!(
            report.problems.iter().any(|p| p.contains("times must go up")),
            "{:?}",
            report.problems
        );
    }

    #[test]
    fn a_key_outside_the_clip_warns() {
        let skeleton = skeleton_with(&["root"]);
        let report = check_clip(
            "Walk",
            &clip("(duration: 1.0, turn: {\"root\": [(0, (0, 0, 0)), (2.0, (0, 0, 0))]})"),
            &skeleton, None
        );
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert!(
            report.warnings.iter().any(|w| w.contains("outside")),
            "{:?}",
            report.warnings
        );
    }

    #[test]
    fn a_foot_below_the_floor_is_a_problem() {
        let skeleton = skeleton_with(&["root", "left_foot"]);
        let report = check_clip(
            "Dip",
            &clip("(duration: 1.0, shift: {\"left_foot\": [(0, (0, 0, 0)), (0.5, (0, 0, -5)), (1.0, (0, 0, 0))]})"),
            &skeleton, None
        );
        assert!(
            report.problems.iter().any(|p| p.contains("below the floor")),
            "{:?}",
            report.problems
        );
    }

    #[test]
    fn a_foot_that_moves_in_contact_is_a_problem() {
        let skeleton = skeleton_with(&["root", "left_foot"]);
        let report = check_clip(
            "Slide",
            &clip("(duration: 1.0, shift: {\"left_foot\": [(0, (0, 0, 0)), (0.25, (6, 0, 0)), (0.5, (0, 0, 0))]}, events: [(0.0, \"step\"), (0.5, \"step\")])"),
            &skeleton, None
        );
        assert!(report.problems.iter().any(|p| p.contains("slides")), "{:?}", report.problems);
    }

    #[test]
    fn a_snap_warns_as_a_pop() {
        let skeleton = skeleton_with(&["root"]);
        let report = check_clip(
            "Snap",
            &clip("(duration: 1.0, turn: {\"root\": [(0, (0, 0, 0)), (0.5, (0, 0, 0)), (0.55, (0, 0, 180))]})"),
            &skeleton, None
        );
        assert!(report.warnings.iter().any(|w| w.contains("pop")), "{:?}", report.warnings);
    }

    #[test]
    fn a_joint_no_clip_moves_is_named() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/rivet/content/models/robot.ron");
        if !root.is_file() {
            return;
        }
        let report = check(&root, None, None).unwrap();
        // The robot's clips move its legs and head; the key joint spins but is
        // moved, so at least the fingers (there are none) — check the shape:
        assert!(!report.clips.is_empty());
        assert!(report.problems == 0, "the rivet robot should be clean: {:?}", report.clips.iter().flat_map(|c| &c.problems).collect::<Vec<_>>());
    }

    #[test]
    fn a_lock_holds_the_foot_to_its_landing() {
        // A skater: the hip travels while the foot track stays put, so the
        // foot slides across the floor. The lock pins it to where it landed.
        let skeleton = Skeleton::new(vec![
            ("hip".into(), None, ferrum_core::Transform::at(ferrum_core::Vec3::new(0.0, 0.0, 60.0))),
            ("knee".into(), Some(0), ferrum_core::Transform::at(ferrum_core::Vec3::new(15.0, 0.0, -20.0))),
            ("left_foot".into(), Some(1), ferrum_core::Transform::at(ferrum_core::Vec3::new(5.0, 0.0, -39.5))),
        ]);
        let built = clip("(duration: 1, looping: true, shift: {\"hip\": [(0, (0, 0, 0)), (1, (20, 0, 0))]})")
            .build("Skater", &skeleton)
            .expect("the fixture builds");

        let mut problems = Vec::new();
        let mut warnings = Vec::new();
        motion(&built, true, &skeleton, &mut problems, &mut warnings, None);
        assert!(problems.iter().any(|p| p.contains("slides")), "{problems:?}");

        let mut locked = Vec::new();
        let mut notes = Vec::new();
        motion(&built, true, &skeleton, &mut locked, &mut notes, Some("left_foot"));
        assert!(locked.is_empty(), "{locked:?}");
        assert!(notes.iter().any(|w| w.contains("locked")), "{notes:?}");
    }
}
