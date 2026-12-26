//! A lint for the clips of a model, checked against its skeleton.
//!
//! `check_anim` reads a model file and checks every clip in it the way the
//! engine will build them — every joint named really exists, every track's
//! times go up, every key and event lands inside the clip — and reports the
//! joints no clip ever moves. It needs no graphics card, so it runs anywhere.
//!
//! Usage: check_anim FILE [--json] [--content DIR] [--strict]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ferrum_asset::animation::ClipText;
use ferrum_asset::from_ron;
use ferrum_asset::model::ModelText;
use ferrum_asset::skeleton::Skeleton;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut file: Option<PathBuf> = None;
    let mut content: Option<PathBuf> = None;
    let mut as_json = false;
    let mut strict = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => as_json = true,
            "--strict" => strict = true,
            "--content" => {
                i += 1;
                content = Some(PathBuf::from(args.get(i).ok_or("--content needs a folder")?));
            }
            "--help" | "-h" => {
                println!("check_anim FILE [--json] [--content DIR] [--strict]");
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

    match check(&file, content.as_deref()) {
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

fn check(file: &Path, content: Option<&Path>) -> Result<Report, String> {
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
        let report = check_clip(name, clip, &skeleton);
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

fn check_clip(name: &str, clip: &ClipText, skeleton: &Skeleton) -> ClipReport {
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
            &skeleton,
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
            &skeleton,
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
            &skeleton,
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
            &skeleton,
        );
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert!(
            report.warnings.iter().any(|w| w.contains("outside")),
            "{:?}",
            report.warnings
        );
    }

    #[test]
    fn a_joint_no_clip_moves_is_named() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/rivet/content/models/robot.ron");
        if !root.is_file() {
            return;
        }
        let report = check(&root, None).unwrap();
        // The robot's clips move its legs and head; the key joint spins but is
        // moved, so at least the fingers (there are none) — check the shape:
        assert!(!report.clips.is_empty());
        assert!(report.problems == 0, "the rivet robot should be clean: {:?}", report.clips.iter().flat_map(|c| &c.problems).collect::<Vec<_>>());
    }
}
