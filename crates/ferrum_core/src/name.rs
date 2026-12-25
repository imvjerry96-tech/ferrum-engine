use std::{
    collections::HashMap,
    fmt,
    sync::{LazyLock, RwLock},
};

/// Interned, case-insensitive identifier (`FName`). Comparing two names is one
/// integer comparison.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Name(u32);

#[derive(Default)]
struct Table {
    ids: HashMap<String, u32>,
    text: Vec<&'static str>,
}

static TABLE: LazyLock<RwLock<Table>> = LazyLock::new(Default::default);

impl Name {
    pub fn new(text: &str) -> Self {
        let key = text.to_lowercase();
        if let Some(&id) = TABLE.read().unwrap().ids.get(&key) {
            return Self(id);
        }
        let mut table = TABLE.write().unwrap();
        // Another thread may have added it between the two locks.
        if let Some(&id) = table.ids.get(&key) {
            return Self(id);
        }
        let id = table.text.len() as u32;
        table.text.push(Box::leak(text.to_owned().into_boxed_str()));
        table.ids.insert(key, id);
        Self(id)
    }

    /// The spelling used when the name was first created.
    pub fn as_str(self) -> &'static str {
        TABLE.read().unwrap().text[self.0 as usize]
    }
}

/// The empty name, which stands for nothing.
impl Default for Name {
    fn default() -> Self {
        Self::new("")
    }
}

impl From<&str> for Name {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.as_str())
    }
}

/// The one that somebody may have meant who has written `name`, if there is any
/// that looks like it.
pub fn most_like<'a>(name: &str, known: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let near = known.into_iter().map(|other| (distance(name, other), other)).min()?;
    (near.0 * 3 <= near.1.chars().count()).then_some(near.1)
}

/// How many letters have to change to make one word from another.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (corner + usize::from(x != *y)).min(above + 1).min(row[j] + 1);
            corner = above;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_compared_letter_by_letter() {
        assert_eq!(distance("play_sound", "play_sound"), 0);
        assert_eq!(distance("play_suond", "play_sound"), 2);
        assert_eq!(distance("", "abc"), 3);
        assert_eq!(most_like("play_suond", ["stop_sound", "play_sound", "play_music"]), Some("play_sound"));
        assert_eq!(most_like("Dor", ["Door", "Frame"]), Some("Door"));
        assert_eq!(most_like("Dor", ["Frame", "Crate"]), None, "nothing looks like it");
    }

    #[test]
    fn names_ignore_case_and_keep_the_first_spelling() {
        let a = Name::new("NameTest_Pelvis");
        assert_eq!(a, Name::new("nametest_pelvis"));
        assert_ne!(a, Name::new("NameTest_Spine"));
        assert_eq!(Name::new("NAMETEST_PELVIS").as_str(), "NameTest_Pelvis");
    }
}
