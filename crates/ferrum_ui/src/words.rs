//! Texts with gaps for values, such as `{embers} of {total}`.

use std::collections::{BTreeMap, HashMap};

use ferrum_asset::widget::{Datum, Span};

use crate::fonts::Part;

/// Values by name.
pub type Data = BTreeMap<String, Datum>;

/// Fills the gaps of a text:
///
/// - `{name}` is a value, `{name:0.0}` with one digit after the point,
///   `{name:%}` in percent and `{name:m:ss}` in minutes and seconds,
/// - `{name|ember|embers}` is the first for one and the second for any other
///   number,
/// - `{players[i].name}` is the value `players.0.name` in the first of
///   repeated boxes,
/// - `{{` is a brace.
pub fn fill(text: &str, index: usize, look_up: &mut impl FnMut(&str) -> Option<Datum>) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(['{', '}']) {
        out.push_str(&rest[..start]);
        let brace = &rest[start..start + 1];
        rest = &rest[start + 1..];
        if let Some(after) = rest.strip_prefix(brace) {
            out.push_str(brace);
            rest = after;
            continue;
        }
        let end = if brace == "{" { rest.find('}') } else { None };
        let Some(end) = end else { return Err(format!("a brace is missing in `{text}`")) };
        let (gap, after) = (&rest[..end], &rest[end + 1..]);
        rest = after;
        let (name, forms) = gap.split_once('|').map_or((gap, None), |(name, forms)| (name, forms.split_once('|')));
        let (name, format) = name.split_once(':').unwrap_or((name, ""));
        let name = name.trim().replace("[i]", &format!(".{index}"));
        let value = look_up(&name).ok_or_else(|| format!("`{name}` has no value"))?;
        match forms {
            Some((one, many)) => out.push_str(if value.number() == 1.0 { one } else { many }),
            None => out.push_str(&show(&value, format)?),
        }
    }
    out.push_str(rest);
    Ok(out)
}

fn show(value: &Datum, format: &str) -> Result<String, String> {
    let number = value.number();
    Ok(match format {
        "" => match value {
            Datum::Text(text) => text.clone(),
            // Whole numbers without a point, others with what matters.
            _ if number.fract() == 0.0 => format!("{number:.0}"),
            _ => format!("{number:.2}").trim_end_matches('0').to_owned(),
        },
        "%" => format!("{:.0}%", number * 100.0),
        "m:ss" => format!("{}:{:02}", (number / 60.0).floor(), (number.max(0.0) % 60.0).floor()),
        _ => match format.strip_prefix('0').map(|rest| rest.strip_prefix('.').unwrap_or(rest)) {
            Some(digits) if digits.bytes().all(|c| c == b'0') => format!("{number:.*}", digits.len()),
            _ => return Err(format!("`{format}` is no way to show a number; there are: 0, 0.0, 0.00, % and m:ss")),
        },
    })
}

/// Takes a text with marks like `<name>part</>` apart.
pub fn parts(text: &str, spans: &BTreeMap<String, Span>) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut open: Vec<&Span> = Vec::new();
    let mut push = |text: &str, span: Option<&Span>| match parts.last_mut() {
        _ if text.is_empty() => {}
        Some(last) if last.span.as_ref() == span => last.text.push_str(text),
        _ => parts.push(Part { text: text.to_owned(), span: span.cloned() }),
    };
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        push(&rest[..start], open.last().copied());
        rest = &rest[start..];
        let mark = rest.find('>').map(|end| &rest[1..end]);
        match mark {
            Some("/") if !open.is_empty() => {
                open.pop();
                rest = &rest[3..];
            }
            Some(name) if spans.contains_key(name) => {
                open.push(&spans[name]);
                rest = &rest[name.len() + 2..];
            }
            // Not a mark, just a sign.
            _ => {
                push("<", open.last().copied());
                rest = &rest[1..];
            }
        }
    }
    push(rest, open.last().copied());
    parts
}

/// Remembers which problems were reported, to tell each only once.
#[derive(Default)]
pub struct Reports(HashMap<String, ()>);

impl Reports {
    pub fn tell(&mut self, problem: String) {
        if self.0.insert(problem.clone(), ()).is_none() {
            ferrum_core::warn!("{problem}");
        }
    }
}

#[cfg(test)]
mod tests {
    use ferrum_asset::widget::Paint;

    use super::*;

    fn filled(text: &str) -> Result<String, String> {
        let data = Data::from([
            ("embers".to_owned(), Datum::Number(3.0)),
            ("lamps".to_owned(), Datum::Number(1.0)),
            ("time".to_owned(), Datum::Number(83.7)),
            ("players.0.name".to_owned(), Datum::from("Rivet")),
            ("players.1.name".to_owned(), Datum::from("Mai")),
        ]);
        fill(text, 1, &mut |name| data.get(name).cloned())
    }

    #[test]
    fn gaps_are_filled_with_values() {
        assert_eq!(filled("{embers} of 6").unwrap(), "3 of 6");
        assert_eq!(filled("{time} {time:0} {time:0.00} {time:m:ss}").unwrap(), "83.7 84 83.70 1:23");
        assert_eq!(filled("{embers:%}").unwrap(), "300%");
        assert_eq!(filled("{embers|ember|embers}, {lamps|lamp|lamps}").unwrap(), "embers, lamp");
        assert_eq!(filled("{players[i].name}").unwrap(), "Mai");
        assert_eq!(filled("{{plain}}").unwrap(), "{plain}");
        assert_eq!(filled("{ember}").unwrap_err(), "`ember` has no value");
        assert!(filled("{embers").unwrap_err().contains("brace"));
        assert!(filled("{embers:x}").unwrap_err().contains("0.00"));
    }

    #[test]
    fn marks_change_the_look_of_a_part() {
        let gold = Span { color: Some(Paint([1.0, 0.8, 0.2, 1.0])), ..Span::default() };
        let spans = BTreeMap::from([("gold".to_owned(), gold.clone())]);
        let split = |text| parts(text, &spans).into_iter().map(|p| (p.text, p.span.is_some())).collect::<Vec<_>>();
        let plain = |text: &str, gold| (text.to_owned(), gold);
        assert_eq!(
            split("Take <gold>six</> embers"),
            [plain("Take ", false), plain("six", true), plain(" embers", false)]
        );
        assert_eq!(split("a < b and <i>c</>"), [plain("a < b and <i>c</>", false)], "unknown marks are just text");
    }
}
