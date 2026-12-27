//! Writing clips back into model files, in place.
//!
//! A model file's `clips: { … }` block can be rewritten without touching the
//! geometry around it. Every tool that edits animation in place writes through
//! these helpers.

use std::collections::BTreeMap;

use ferrum_asset::animation::ClipText;

pub fn clip_to_ron(clip: &ClipText) -> String {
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

pub fn clips_to_ron(clips: &BTreeMap<String, ClipText>) -> String {
    let entries: Vec<String> = clips
        .iter()
        .map(|(name, clip)| format!("    \"{name}\": {}", clip_to_ron(clip)))
        .collect();
    format!("{{\n{}\n  }}", entries.join(",\n"))
}

/// Replaces the `clips: { … }` block of `text` with `clips_ron`, leaving the
/// rest of the file exactly as it was.
pub fn splice_clips(text: &str, clips_ron: &str) -> Result<String, String> {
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
    use ferrum_asset::from_ron;
    use ferrum_asset::model::ModelText;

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

}
