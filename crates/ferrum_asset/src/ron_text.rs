//! Changes single values in a text in the RON format and leaves everything
//! else as somebody wrote it: the order, the line breaks and the comments.
//!
//! All functions take the text of one struct, list or map, brackets included.

use std::ops::Range;

/// Something between two commas.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// With the quotes, if it has any.
    pub key: Option<Range<usize>>,
    pub value: Range<usize>,
    /// Where the comma after it is.
    pub comma: Option<usize>,
}

impl Part {
    pub fn start(&self) -> usize {
        self.key.as_ref().unwrap_or(&self.value).start
    }

    /// Behind the comma, if there is one.
    pub fn end(&self) -> usize {
        self.comma.map_or(self.value.end, |comma| comma + 1)
    }

    fn is(&self, text: &str, key: &str) -> bool {
        self.key.as_ref().is_some_and(|range| &text[range.clone()] == key)
    }
}

/// Behind what begins at `at`: a comment, a text in quotes, or a single letter.
fn step(text: &str, at: usize) -> usize {
    let rest = &text[at..];
    let find = |from: usize, end: &str| rest[from..].find(end).map_or(text.len(), |i| at + from + i + end.len());
    if rest.starts_with("//") {
        return at + rest.find('\n').unwrap_or(rest.len());
    }
    if rest.starts_with("/*") {
        // They can stand in each other.
        let (mut depth, mut i) = (0, 0);
        while i < rest.len() {
            let (change, width) = match &rest.as_bytes()[i..] {
                [b'/', b'*', ..] => (1, 2),
                [b'*', b'/', ..] => (-1, 2),
                _ => (0, 1),
            };
            (depth, i) = (depth + change, i + width);
            if depth == 0 {
                break;
            }
        }
        return at + i;
    }
    if rest.starts_with('"') {
        let mut letters = rest.char_indices().skip(1);
        while let Some((i, letter)) = letters.next() {
            match letter {
                '\\' => drop(letters.next()),
                '"' => return at + i + 1,
                _ => {}
            }
        }
        return text.len();
    }
    if let Some(letter) = rest.strip_prefix('\'') {
        return find(if letter.starts_with('\\') { 3 } else { 1 }, "'");
    }
    let hashes = rest.strip_prefix('r').map_or(0, |rest| rest.len() - rest.trim_start_matches('#').len());
    let in_word = text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
    if !in_word && rest.starts_with('r') && rest[1 + hashes..].starts_with('"') {
        return find(2 + hashes, &format!("\"{}", "#".repeat(hashes)));
    }
    at + rest.chars().next().map_or(0, char::len_utf8)
}

fn is_space(text: &str, at: usize) -> bool {
    let rest = &text[at..];
    rest.starts_with(char::is_whitespace) || rest.starts_with("//") || rest.starts_with("/*")
}

/// The next thing that is neither a space nor a comment.
pub fn skip(text: &str, mut at: usize) -> usize {
    while at < text.len() && is_space(text, at) {
        at = step(text, at);
    }
    at
}

/// What stands between the brackets. Nothing if it is not something with
/// brackets, or if they do not match.
pub fn inside(text: &str) -> Option<Range<usize>> {
    let mut at = skip(text, 0);
    while text[at..].starts_with("#!") {
        at = skip(text, at + text[at..].find(']')? + 1);
    }
    let open = at + text[at..].find(['(', '[', '{'])?;
    if !text[at..open].chars().all(|c| c.is_alphanumeric() || c == '_' || c.is_whitespace()) {
        return None;
    }
    let (mut depth, mut at) = (0, open);
    while at < text.len() {
        let next = step(text, at);
        match text.as_bytes()[at] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some(open + 1..at);
        }
        at = next;
    }
    None
}

/// Everything between the commas of a struct, a list or a map.
pub fn parts(text: &str) -> Vec<Part> {
    let Some(inside) = inside(text) else { return Vec::new() };
    let mut found = Vec::new();
    let mut at = skip(text, inside.start);
    while at < inside.end {
        let (mut start, mut end, mut key, mut depth) = (at, at, None, 0);
        while at < inside.end {
            let next = step(text, at);
            match text.as_bytes()[at] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                b',' if depth == 0 => break,
                b':' if depth == 0 && key.is_none() => {
                    key = Some(start..end);
                    at = skip(text, next);
                    (start, end) = (at, at);
                    continue;
                }
                _ => {}
            }
            if !is_space(text, at) {
                end = next;
            }
            at = next;
        }
        let comma = (at < inside.end).then_some(at);
        if end > start || key.is_some() {
            found.push(Part { key, value: start..end, comma });
        }
        at = skip(text, comma.map_or(inside.end, |comma| comma + 1));
    }
    found
}

/// What belongs to a key, as it is written.
pub fn get<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    parts(text).into_iter().find(|part| part.is(text, key)).map(|part| &text[part.value])
}

/// Gives a key another value. A new key goes behind those that come before it
/// in `order`, or to the end if it is not in there.
pub fn set(text: &str, key: &str, value: &str, order: &[&str]) -> String {
    let parts = parts(text);
    if let Some(part) = parts.iter().find(|part| part.is(text, key)) {
        return replace(text, part.value.clone(), value);
    }
    let Some(inside) = inside(text) else { return text.to_owned() };
    let rank = |key: &str| order.iter().position(|known| *known == key);
    let is_before = |part: &Part| match (rank(key), part.key.clone().and_then(|range| rank(&text[range]))) {
        (Some(own), Some(other)) => other < own,
        _ => true,
    };
    let Some(index) = parts.iter().rposition(is_before) else {
        let rest = if parts.is_empty() { "" } else { ", " };
        return replace(text, inside.start..inside.start, &format!("{key}: {value}{rest}"));
    };
    let part = &parts[index];
    // Things that stand below each other continue that way.
    let gap = &text[index.checked_sub(1).map_or(inside.start, |i| parts[i].end())..part.start()];
    let line = &text[text[..part.start()].rfind('\n').map_or(0, |i| i + 1)..part.start()];
    let has_line = gap.contains('\n') && line.trim().is_empty();
    let gap = if has_line { format!("\n{line}") } else { " ".to_owned() };
    match part.comma {
        Some(comma) => replace(text, comma + 1..comma + 1, &format!("{gap}{key}: {value},")),
        None => replace(text, part.value.end..part.value.end, &format!(",{gap}{key}: {value}")),
    }
}

/// Takes a key and its value out.
pub fn remove(text: &str, key: &str) -> String {
    let parts = parts(text);
    let Some(index) = parts.iter().position(|part| part.is(text, key)) else { return text.to_owned() };
    let (mut start, mut end) = (parts[index].start(), parts[index].end());
    let before = index.checked_sub(1).and_then(|i| parts[i].comma);
    if let (None, Some(comma)) = (parts[index].comma, before)
        && text[comma + 1..start].trim().is_empty()
    {
        return replace(text, comma..end, "");
    }
    let line = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let is_first = text[line..start].trim().is_empty() && line > 0;
    let is_last = text[end..].trim_start_matches(' ').starts_with('\n');
    if is_last {
        // The whole line, or the space before it.
        start = if is_first { line - 1 } else { text[..start].trim_end_matches(' ').len() };
    } else {
        end = text.len() - text[end..].trim_start_matches(' ').len();
    }
    replace(text, start..end, "")
}

fn replace(text: &str, range: Range<usize>, by: &str) -> String {
    [&text[..range.start], by, &text[range.end..]].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAMP: &str = r##"(
    class: "Lamp", // the "big", one
    name: 'x', text: r#"no ", end"#, /* a /* nested, */ note */ size: (1, [2, 3], {"a": 4}),
    last: Some(5.5)
)"##;

    #[test]
    fn finds_values_between_comments_and_quotes() {
        assert_eq!(get(LAMP, "class"), Some("\"Lamp\""));
        assert_eq!(get(LAMP, "name"), Some("'x'"));
        assert_eq!(get(LAMP, "text"), Some("r#\"no \", end\"#"));
        assert_eq!(get(LAMP, "size"), Some("(1, [2, 3], {\"a\": 4})"));
        assert_eq!(get(LAMP, "last"), Some("Some(5.5)"));
        assert_eq!(get(LAMP, "big"), None);
        let list = "[(a: 1), // one\n (a: \"\\\"]\"),]";
        let items: Vec<_> = parts(list).into_iter().map(|part| &list[part.value]).collect();
        assert_eq!(items, ["(a: 1)", "(a: \"\\\"]\")"]);
        assert_eq!(get("#![enable(implicit_some)]\nLevel(a: 1)", "a"), Some("1"));
        assert!(parts("(a: 1").is_empty() && parts("7").is_empty() && parts("()").is_empty());
    }

    #[test]
    fn a_change_leaves_the_rest_alone() {
        let changed = set(LAMP, "size", "3", &[]);
        assert_eq!(changed, LAMP.replace("(1, [2, 3], {\"a\": 4})", "3"));
        let order = ["class", "name", "place", "size"];
        assert_eq!(set("(class: 1, size: 2)", "place", "9", &order), "(class: 1, place: 9, size: 2)");
        assert_eq!(set("(size: 2)", "class", "9", &order), "(class: 9, size: 2)");
        assert_eq!(set("()", "class", "9", &order), "(class: 9)");
        assert_eq!(set("{\"a\": 1}", "\"b\"", "2", &[]), "{\"a\": 1, \"b\": 2}");
        let below = "(\n    a: 1, // one\n    b: 2,\n)";
        assert_eq!(set(below, "c", "3", &[]), "(\n    a: 1, // one\n    b: 2,\n    c: 3,\n)");
        assert_eq!(set("{\n    a: 1, b: 2,\n}", "c", "3", &[]), "{\n    a: 1, b: 2, c: 3,\n}");
    }

    #[test]
    fn what_is_taken_out_leaves_no_gap() {
        assert_eq!(remove("(a: 1, b: 2, c: 3)", "a"), "(b: 2, c: 3)");
        assert_eq!(remove("(a: 1, b: 2, c: 3)", "b"), "(a: 1, c: 3)");
        assert_eq!(remove("(a: 1, b: 2, c: 3)", "c"), "(a: 1, b: 2)");
        assert_eq!(remove("(a: 1)", "a"), "()");
        assert_eq!(remove("(a: 1)", "b"), "(a: 1)");
        assert_eq!(remove("(\n    a: 1,\n    b: 2,\n    c: 3,\n)", "b"), "(\n    a: 1,\n    c: 3,\n)");
        assert_eq!(remove("{\n    a: 1, b: 2,\n    c: 3,\n}", "b"), "{\n    a: 1,\n    c: 3,\n}");
    }
}
