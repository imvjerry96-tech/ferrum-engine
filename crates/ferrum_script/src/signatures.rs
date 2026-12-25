//! Turns what Rhai knows about functions into something to read.

use std::collections::BTreeMap;

/// One line for everything that scripts can use: `Actor.location: Vec3`,
/// `Actor.send(string, any) -> any`, `nearest(any, Vec3) -> any`.
pub(crate) fn tidy(signatures: Vec<String>) -> Vec<String> {
    let mut functions = Vec::new();
    // The kind of value, and whether it can also be changed.
    let mut properties: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for text in signatures {
        let Some((name, rest)) = text.split_once('(') else { continue };
        let (parameters, result) = rest.rsplit_once(") -> ").unwrap_or((rest.trim_end_matches(')'), "()"));
        let mut kinds: Vec<String> =
            split(parameters).iter().map(|text| kind(text.split_once(": ").map_or(text, |(_, kind)| kind))).collect();
        let is_word = |name: &str| name.chars().all(|letter| letter.is_alphanumeric() || letter == '_');
        if let Some((access, name)) = name.split_once('$') {
            if is_word(name) {
                let owner = kinds.remove(0);
                let entry = properties.entry(format!("{owner}.{name}")).or_default();
                match access {
                    "get" => entry.0 = kind(result),
                    _ => entry.1 = true,
                }
            }
        } else if is_word(name) {
            let is_method = kinds.first().is_some_and(|kind| METHODS.contains(&kind.as_str()));
            let owner = if is_method { format!("{}.", kinds.remove(0)) } else { String::new() };
            let result = match kind(result).as_str() {
                "nothing" => String::new(),
                kind => format!(" -> {kind}"),
            };
            functions.push(format!("{owner}{name}({}){result}", kinds.join(", ")));
        }
    }
    functions.extend(properties.into_iter().map(|(name, (kind, can_change))| match can_change {
        true => format!("{name}: {kind}"),
        false => format!("{name}: {kind}, only to read"),
    }));
    functions.sort();
    functions.dedup();
    functions
}

/// These are written before the function: `door.send("open")`.
const METHODS: &[&str] = &["Actor", "Part", "Sound", "Timer"];

/// Splits at the commas that are not inside of brackets.
fn split(parameters: &str) -> Vec<&str> {
    let (mut parts, mut start, mut depth) = (Vec::new(), 0, 0);
    for (at, letter) in parameters.char_indices() {
        match letter {
            '<' | '(' => depth += 1,
            '>' | ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(parameters[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(parameters[start..].trim());
    parts.retain(|part| !part.is_empty());
    parts
}

fn kind(text: &str) -> String {
    let text = text.trim_start_matches("&mut ").trim();
    let (outer, inner) = text.split_once('<').unwrap_or((text, ""));
    let outer = outer.rsplit("::").next().unwrap_or(outer);
    match outer {
        "Result" => split(inner).first().map_or_else(String::new, |inner| kind(inner)),
        "Dynamic" => "any".to_owned(),
        "String" | "ImmutableString" | "SmartString" | "string" => "string".to_owned(),
        "Vec" | "array" => "array".to_owned(),
        "BTreeMap" | "map" => "map".to_owned(),
        "Someone" => "Actor".to_owned(),
        "Playing" => "Sound".to_owned(),
        "Alarm" => "Timer".to_owned(),
        "Marked" => "Property".to_owned(),
        "f32" | "f64" => "float".to_owned(),
        "i32" | "i64" => "int".to_owned(),
        "()" | "" => "nothing".to_owned(),
        other => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_can_be_read() {
        let result = |inner: &str| format!("core::result::Result<{inner},alloc::boxed::Box<a::EvalAltResult>>");
        let tidied = tidy(vec![
            format!("get$reach(_: &mut Actor) -> {}", result("f64")),
            format!("set$reach(_: &mut Actor, _: types::dynamic::Dynamic) -> {}", result("()")),
            "get$up(_: &mut Vec3) -> Vec3".to_owned(),
            "+(_: Vec3, _: Vec3) -> Vec3".to_owned(),
            format!("index$get$(_: &mut Part, _: string) -> {}", result("a::Dynamic")),
            format!("send(_: Actor, _: string, _: types::dynamic::Dynamic) -> {}", result("a::Dynamic")),
            format!("actors() -> {}", result("alloc::vec::Vec<a::Dynamic>")),
            format!("quit() -> {}", result("()")),
            format!("view() -> {}", result("alloc::BTreeMap<a::SmartString<b::C>,a::Dynamic>")),
        ]);
        assert_eq!(
            tidied,
            [
                "Actor.reach: float",
                "Actor.send(string, any) -> any",
                "Vec3.up: Vec3, only to read",
                "actors() -> array",
                "quit()",
                "view() -> map",
            ]
        );
    }
}
