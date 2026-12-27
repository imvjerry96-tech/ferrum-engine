//! Edits the clips of a model, in place, without touching its geometry.
//!
//! `anim_edit` reads a model file, changes the keys, duration, events or
//! mirroring of one of its clips, and writes the file back with only the
//! `clips: { … }` block replaced — parts, joints and materials are left
//! exactly as they were. Keys are kept in time order, so the result still
//! passes `check_anim`.
//!
//! Usage: anim_edit FILE --clip NAME [edit…] [--show] [--out PATH]
//!   --set JOINT turn|shift|scale TIME X Y Z   add or replace a key
//!   --remove JOINT [turn|shift|scale]         drop a joint's track(s)
//!   --duration SECONDS                        change the clip length
//!   --loop true|false                         loop or play once
//!   --mirror FRACTION                         move the other side this far in
//!   --event TIME NAME                         add a named moment
//!   --rename NEW                              give the clip a new name

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ferrum_asset::animation::{ClipText, Key};
use ferrum_asset::from_ron;
use ferrum_asset::model::ModelText;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut file: Option<PathBuf> = None;
    let mut clip_name: Option<String> = None;
    let mut out: Option<PathBuf> = None;
    let mut show = false;
    // Each edit is (op, values).
    let mut edits: Vec<(String, Vec<String>)> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--clip" => {
                i += 1;
                clip_name = Some(args.get(i).ok_or("--clip needs a name")?.clone());
            }
            "--out" => {
                i += 1;
                out = Some(PathBuf::from(args.get(i).ok_or("--out needs a path")?));
            }
            "--show" => show = true,
            "--set" | "--remove" | "--duration" | "--loop" | "--mirror" | "--event" | "--rename" => {
                let op = arg.trim_start_matches('-').to_string();
                let arity = match op.as_str() {
                    "set" => 6,
                    "remove" => 2,
                    "duration" | "mirror" => 1,
                    "loop" | "rename" => 1,
                    "event" => 2,
                    _ => 0,
                };
                // --remove takes 1 or 2 values (joint, optional kind).
                let mut values = Vec::new();
                let mut taken = 0;
                while taken < arity && i + 1 < args.len() {
                    i += 1;
                    values.push(args[i].clone());
                    taken += 1;
                    // --remove's kind is optional: stop after the joint if the
                    // next token is another flag or runs out.
                    if op == "remove" && taken == 1 {
                        break;
                    }
                }
                edits.push((op, values));
            }
            "--help" | "-h" => {
                println!("anim_edit FILE --clip NAME [edit…] [--show] [--out PATH]");
                println!("\nEdits one clip of a model and writes it back, keeping the geometry.");
                println!("  --set JOINT turn|shift|scale TIME X Y Z");
                println!("  --remove JOINT [turn|shift|scale]");
                println!("  --duration SECONDS   --loop true|false   --mirror FRACTION");
                println!("  --event TIME NAME    --rename NEW        --show");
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

    let file = file.ok_or("usage: anim_edit FILE --clip NAME [edit…] [--show]")?;
    let clip_name = clip_name.ok_or("--clip NAME is needed")?;
    if edits.is_empty() && !show {
        return Err("nothing to do: give an edit or --show".into());
    }

    match edit(&file, &clip_name, &edits, show, out.as_deref()) {
        Ok(text) => println!("{}", text.trim_end()),
        Err(e) => {
            eprintln!("anim_edit: {e}");
            std::process::exit(2);
        }
    }
    Ok(())
}

fn edit(
    file: &Path,
    clip_name: &str,
    edits: &[(String, Vec<String>)],
    show: bool,
    out: Option<&Path>,
) -> Result<String, String> {
    let original = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut text = from_ron::<ModelText>(&original).map_err(|e| format!("{}: {e}", file.display()))?;

    let have: Vec<String> = text.clips.keys().cloned().collect();
    let clip = text
        .clips
        .get_mut(clip_name)
        .ok_or_else(|| format!("model has no clip {clip_name}; it has {}", have.join(", ")))?;

    for (op, values) in edits {
        apply(clip, op, values)?;
    }

    if show {
        return Ok(format!("{clip_name}: {}\n", clip_to_ron(clip)));
    }

    // Rename after the edits so the new name is what lands in the file.
    let mut new_name = None;
    for (op, values) in edits {
        if op == "rename" {
            new_name = Some(values[0].clone());
        }
    }
    let mut clips = std::mem::take(&mut text.clips);
    let edited = clips.remove(clip_name).unwrap();
    let key = new_name.unwrap_or_else(|| clip_name.to_string());
    clips.insert(key, edited);
    text.clips = clips;

    let written = splice_clips(&original, &clips_to_ron(&text.clips))?;
    // The result must parse and keep every clip.
    let reread = from_ron::<ModelText>(&written).map_err(|e| format!("the edited file does not parse: {e}"))?;
    if reread.clips.len() != text.clips.len() {
        return Err("the edited file lost a clip".into());
    }

    let target = out.unwrap_or(file);
    std::fs::write(target, &written).map_err(|e| format!("{}: {e}", target.display()))?;
    Ok(format!("{} — {} clips written to {}", file.display(), text.clips.len(), target.display()))
}

fn apply(clip: &mut ClipText, op: &str, v: &[String]) -> Result<(), String> {
    let number = |s: &str| s.parse::<f32>().map_err(|_| format!("{s} is not a number"));
    match op {
        "set" => {
            if v.len() != 6 {
                return Err("--set takes JOINT KIND TIME X Y Z".into());
            }
            let (joint, kind) = (&v[0], &v[1]);
            let time = number(&v[2])?;
            let value = (number(&v[3])?, number(&v[4])?, number(&v[5])?);
            let map = match kind.as_str() {
                "turn" => &mut clip.turn,
                "shift" => &mut clip.shift,
                "scale" => &mut clip.scale,
                other => return Err(format!("{other} is not turn, shift or scale")),
            };
            set_key(map, joint, time, value);
        }
        "remove" => {
            if v.is_empty() {
                return Err("--remove takes a joint".into());
            }
            let joint = &v[0];
            match v.get(1).map(|s| s.as_str()) {
                None => {
                    clip.turn.remove(joint);
                    clip.shift.remove(joint);
                    clip.scale.remove(joint);
                }
                Some(kind) => {
                    let map = match kind {
                        "turn" => &mut clip.turn,
                        "shift" => &mut clip.shift,
                        "scale" => &mut clip.scale,
                        other => return Err(format!("{other} is not turn, shift or scale")),
                    };
                    map.remove(joint);
                }
            }
        }
        "duration" => clip.duration = number(&v[0])?,
        "loop" => clip.looping = match v[0].as_str() {
            "true" => true,
            "false" => false,
            other => return Err(format!("{other} is not true or false")),
        },
        "mirror" => clip.other_side = Some(number(&v[0])?),
        "event" => {
            if v.len() != 2 {
                return Err("--event takes TIME NAME".into());
            }
            clip.events.push((number(&v[0])?, v[1].clone()));
            clip.events.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        }
        other => return Err(format!("unknown edit {other}")),
    }
    Ok(())
}

/// Adds a key, replacing one at the same time, and keeps the times in order.
fn set_key(map: &mut BTreeMap<String, Vec<Key>>, joint: &str, time: f32, value: (f32, f32, f32)) {
    let keys = map.entry(joint.to_string()).or_default();
    match keys.iter().position(|(t, _)| (*t - time).abs() < 1e-6) {
        Some(at) => keys[at].1 = value,
        None => {
            keys.push((time, value));
            keys.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        }
    }
}

fn clip_to_ron(clip: &ClipText) -> String {
    let mut s = format!("(duration: {}", clip.duration);
    if clip.looping {
        s.push_str(", looping: true");
    }
    for (name, map) in [("shift", &clip.shift), ("turn", &clip.turn), ("scale", &clip.scale)] {
        if map.is_empty() {
            continue;
        }
        s.push_str(&format!(", {name}: {{"));
        let entries: Vec<String> = map
            .iter()
            .map(|(joint, keys)| {
                let ks: Vec<String> = keys
                    .iter()
                    .map(|(t, v)| format!("({t}, ({}, {}, {}))", v.0, v.1, v.2))
                    .collect();
                format!("\"{joint}\": [{}]", ks.join(", "))
            })
            .collect();
        s.push_str(&entries.join(", "));
        s.push_str("}");
    }
    if !clip.morph.is_empty() {
        let entries: Vec<String> = clip
            .morph
            .iter()
            .map(|(name, keys)| {
                let ks: Vec<String> = keys.iter().map(|(t, w)| format!("({t}, {w})")).collect();
                format!("\"{name}\": [{}]", ks.join(", "))
            })
            .collect();
        s.push_str(&format!(", morph: {{{}}}", entries.join(", ")));
    }
    if !clip.events.is_empty() {
        let ev: Vec<String> = clip.events.iter().map(|(t, n)| format!("({t}, \"{n}\")")).collect();
        s.push_str(&format!(", events: [{}]", ev.join(", ")));
    }
    if let Some(later) = clip.other_side {
        s.push_str(&format!(", other_side: {later}"));
    }
    s.push_str(")");
    s
}

fn clips_to_ron(clips: &BTreeMap<String, ClipText>) -> String {
    let entries: Vec<String> = clips
        .iter()
        .map(|(name, clip)| format!("    \"{name}\": {}", clip_to_ron(clip)))
        .collect();
    format!("{{\n{}\n  }}", entries.join(",\n"))
}

/// Replaces the `clips: { … }` block of `text` with `clips_ron`, leaving the
/// rest of the file exactly as it was.
fn splice_clips(text: &str, clips_ron: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut cursor = 0;
    let mut colon = None;
    while cursor < text.len() {
        let Some(found) = text[cursor..].find("clips") else { break };
        let at = cursor + found;
        let before_ok = at == 0 || !bytes[at - 1].is_ascii_alphanumeric();
        let mut j = at + 5;
        while j < text.len() && (bytes[j] as char).is_whitespace() {
            j += 1;
        }
        if before_ok && j < text.len() && bytes[j] == b':' {
            colon = Some(j);
            break;
        }
        cursor = at + 5;
    }
    let colon = colon.ok_or("the file has no clips field")?;

    let mut k = colon + 1;
    while k < text.len() && (bytes[k] as char).is_whitespace() {
        k += 1;
    }
    if k >= text.len() || bytes[k] != b'{' {
        return Err("the clips field is not a { … } map".into());
    }

    let mut depth = 0i32;
    let mut in_string = false;
    let mut end = k;
    while end < text.len() {
        let c = bytes[end] as char;
        if in_string {
            if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
        } else if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                end += 1;
                break;
            }
        }
        end += 1;
    }
    if depth != 0 {
        return Err("the clips field has unbalanced braces".into());
    }

    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..k]);
    out.push_str(clips_ron);
    out.push_str(&text[end..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_added_in_time_order() {
        let mut map: BTreeMap<String, Vec<Key>> = BTreeMap::new();
        set_key(&mut map, "hips", 1.0, (0.0, 0.0, 0.0));
        set_key(&mut map, "hips", 0.0, (1.0, 0.0, 0.0));
        set_key(&mut map, "hips", 1.0, (2.0, 0.0, 0.0)); // replaces the 1.0 key
        let keys = &map["hips"];
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0], (0.0, (1.0, 0.0, 0.0)));
        assert_eq!(keys[1], (1.0, (2.0, 0.0, 0.0)));
    }

    #[test]
    fn a_clip_round_trips_through_its_ron() {
        let text = "(duration: 2.0, looping: true, turn: {\"hips\": [(0, (0, 0, 0)), (1.0, (0, 0, 90))]}, events: [(0.5, \"step\")], other_side: 0.5)";
        let clip: ClipText = from_ron(text).unwrap();
        let back: ClipText = from_ron(&clip_to_ron(&clip)).unwrap();
        assert_eq!(back.duration, clip.duration);
        assert_eq!(back.looping, clip.looping);
        assert_eq!(back.other_side, clip.other_side);
        assert_eq!(back.turn["hips"], clip.turn["hips"]);
        assert_eq!(back.events, clip.events);
    }

    #[test]
    fn morph_curves_survive_a_write_back() {
        let text = "(duration: 1.0, morph: {\"smile\": [(0, 0), (1, 1)]})";
        let clip: ClipText = from_ron(text).unwrap();
        let back: ClipText = from_ron(&clip_to_ron(&clip)).unwrap();
        assert_eq!(back.morph["smile"], vec![(0.0, 0.0), (1.0, 1.0)]);
    }

    #[test]
    fn the_clips_block_is_replaced_and_the_rest_kept() {
        let original = "(joints: [(name: \"root\")],\n  parts: [],\n  clips: {\"A\": (duration: 1.0)}\n)\n";
        let clips: BTreeMap<String, ClipText> = from_ron("{\"B\": (duration: 2.0)}").unwrap();
        let spliced = splice_clips(original, &clips_to_ron(&clips)).unwrap();
        assert!(spliced.contains("\"B\""), "{spliced}");
        assert!(!spliced.contains("\"A\""), "{spliced}");
        // The geometry lines survive untouched.
        assert!(spliced.contains("(name: \"root\")"), "{spliced}");
        let reread: ModelText = from_ron(&spliced).unwrap();
        assert!(reread.clips.contains_key("B"));
    }

    #[test]
    fn a_full_edit_keeps_every_clip() {
        let original = "(joints: [(name: \"root\"), (name: \"knee\", parent: \"root\")],\n  clips: {\n    \"Walk\": (duration: 1.0, turn: {\"root\": [(0, (0, 0, 0))]}),\n    \"Idle\": (duration: 2.0)\n  }\n)\n";
        let mut text = from_ron::<ModelText>(original).unwrap();
        let edits = vec![
            ("set".to_string(), vec!["root".to_string(), "turn".into(), "0.5".into(), "0".into(), "0".into(), "45".into()]),
            ("event".to_string(), vec!["0.25".into(), "step".into()]),
        ];
        let clip = text.clips.get_mut("Walk").unwrap();
        for (op, values) in &edits {
            apply(clip, op, values).unwrap();
        }
        let written = splice_clips(original, &clips_to_ron(&text.clips)).unwrap();
        let reread = from_ron::<ModelText>(&written).unwrap();
        assert_eq!(reread.clips.len(), 2);
        let walk = &reread.clips["Walk"];
        assert_eq!(walk.turn["root"].len(), 2);
        assert_eq!(walk.events.len(), 1);
    }
}
