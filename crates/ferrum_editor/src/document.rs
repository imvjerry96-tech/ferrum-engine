//! A level while somebody works on it.
//!
//! The text is the truth. What nobody has touched is written back exactly as
//! it was, comments included, so people, tools and this editor can take turns
//! with the same file.

use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

use ferrum_engine::{ActorEntry, LevelAsset, Value, Vec3};

use ferrum_asset::ron_text::{self, Part};

/// Stays the same for as long as the document is open.
pub type EntryId = u64;

/// One actor, or one level inside of the level.
#[derive(Debug)]
pub struct Entry {
    pub id: EntryId,
    pub data: ActorEntry,
    /// The spaces and comments before it.
    before: String,
    text: String,
    /// The comma, and a comment on the same line.
    after: String,
}

/// Everything there is to undo at once.
#[derive(Clone)]
struct State {
    /// Up to and with the bracket of the list of actors.
    head: Arc<str>,
    entries: Vec<Arc<Entry>>,
    tail: Arc<str>,
    version: u64,
}

struct Step {
    what: &'static str,
    state: State,
}

pub struct Document {
    now: State,
    /// As it is on disk.
    saved: State,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// More changes of the same kind belong to the last step.
    is_open: bool,
    next_id: EntryId,
    next_version: u64,
    /// Where entries are in the list, for the version that was asked last.
    places: RefCell<(Option<u64>, HashMap<EntryId, usize>)>,
}

const MOST_STEPS: usize = 500;
const ORDER: [&str; 8] = ["class", "name", "location", "rotation", "scale", "on_ground", "reach", "properties"];
const LEVEL_ORDER: [&str; 4] = ["name", "game_mode", "streaming", "actors"];
const MODE_ORDER: [&str; 6] = ["default_pawn", "kill_z", "music", "hud", "menu", "quick_save"];
const INDENT: &str = "\n        ";

impl Entry {
    /// As it stands in the file.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The heading above it, which begins a new group: `// ---- Trees ----`.
    pub fn heading(&self) -> Option<&str> {
        self.before.lines().rev().find_map(|line| {
            let line = line.trim().strip_prefix("//")?.trim();
            let title = line.strip_prefix("--")?.strip_suffix("--")?.trim_matches('-').trim();
            (!title.is_empty()).then_some(title)
        })
    }

    /// The same one, saying something else.
    fn saying(&self, data: ActorEntry) -> Self {
        let text = rewrite(&self.text, &self.data, &data);
        Self { id: self.id, data, before: self.before.clone(), text, after: self.after.clone() }
    }

    fn says_the_same(&self, other: &Self) -> bool {
        (&self.before, &self.text, &self.after) == (&other.before, &other.text, &other.after)
    }
}

/// Numbers the way people write them.
pub fn number(value: f32, digits: i32) -> String {
    let scale = 10f64.powi(digits);
    let rounded = (f64::from(value) * scale).round() / scale + 0.0;
    format!("{rounded}")
}

fn triple((x, y, z): (f32, f32, f32), digits: i32) -> String {
    format!("({}, {}, {})", number(x, digits), number(y, digits), number(z, digits))
}

/// A value the way levels have it.
pub fn written(value: &Value) -> String {
    match value {
        Value::Float(number) => format!("{number:?}"),
        Value::Vector(Vec3 { x, y, z }) => format!("({x:?}, {y:?}, {z:?})"),
        value => value.to_string(),
    }
}

/// Changes the text of an entry only where it says something else now.
fn rewrite(text: &str, old: &ActorEntry, new: &ActorEntry) -> String {
    let mut text = text.to_owned();
    let mut put = |key: &str, is_new: bool, value: Option<String>| match value.filter(|_| is_new) {
        Some(value) => text = ron_text::set(&text, key, &value, &ORDER),
        None if is_new => text = ron_text::remove(&text, key),
        None => {}
    };
    let usual = ActorEntry::default();
    put("class", old.class != new.class, Some(format!("{:?}", new.class)));
    put("name", old.name != new.name, (!new.name.is_empty()).then(|| format!("{:?}", new.name)));
    let place = |value, usual, digits| (value != usual).then(|| triple(value, digits));
    put("location", old.location != new.location, place(new.location, usual.location, 2));
    put("rotation", old.rotation != new.rotation, place(new.rotation, usual.rotation, 2));
    put("scale", old.scale != new.scale, place(new.scale, usual.scale, 3));
    put("on_ground", old.on_ground != new.on_ground, new.on_ground.then(|| "true".to_owned()));
    put("reach", old.reach != new.reach, new.reach.map(|reach| number(reach, 1)));
    if old.properties != new.properties {
        let mut map = ron_text::get(&text, "properties").unwrap_or("{}").to_owned();
        for name in old.properties.keys().filter(|name| !new.properties.contains_key(*name)) {
            map = ron_text::remove(&map, &format!("{name:?}"));
        }
        for (name, value) in new.properties.iter().filter(|(name, value)| old.properties.get(*name) != Some(value)) {
            map = ron_text::set(&map, &format!("{name:?}"), &written(value), &[]);
        }
        let mut put = |value: Option<String>| match value {
            Some(value) => text = ron_text::set(&text, "properties", &value, &ORDER),
            None => text = ron_text::remove(&text, "properties"),
        };
        put((!new.properties.is_empty()).then_some(map));
    }
    text
}

/// What stands before the entries of a level, the entries, and the rest.
type Split = (Arc<str>, Vec<Arc<Entry>>, Arc<str>);

fn split(text: &str, mut id: impl FnMut() -> EntryId) -> Result<Split, String> {
    let level = LevelAsset::parse(text).map_err(|error| error.to_string())?;
    let mut text = text.to_owned();
    if ron_text::get(&text, "actors").is_none() {
        text = ron_text::set(&text, "actors", "[\n    ]", &LEVEL_ORDER);
    }
    let parts = ron_text::parts(&text);
    let is_actors = |part: &&Part| part.key.clone().is_some_and(|key| &text[key] == "actors");
    let list = parts.iter().find(is_actors).ok_or("the level has no actors")?.value.clone();
    let items = ron_text::parts(&text[list.clone()]);
    if items.len() != level.actors.len() {
        return Err("the list of actors is written in an unusual way".to_owned());
    }
    let first = list.start + 1;
    let mut entries = Vec::new();
    let mut from = first;
    for (item, data) in items.into_iter().zip(level.actors) {
        let (start, end) = (list.start + item.start(), list.start + item.value.end);
        let comma = list.start + item.end();
        let line = comma + text[comma..].find('\n').unwrap_or(0);
        let rest = text[comma..line].trim();
        let after = if rest.starts_with("//") { line } else { comma };
        entries.push(Arc::new(Entry {
            id: id(),
            data,
            before: text[from..start].to_owned(),
            text: text[start..end].to_owned(),
            after: text[end..after].to_owned(),
        }));
        from = after;
    }
    Ok((text[..first].into(), entries, text[from..].into()))
}

impl Document {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut next_id = 0;
        let (head, entries, tail) = split(text, || {
            next_id += 1;
            next_id
        })?;
        let now = State { head, entries, tail, version: 0 };
        Ok(Self {
            saved: now.clone(),
            now,
            undo: Vec::new(),
            redo: Vec::new(),
            is_open: false,
            next_id,
            next_version: 1,
            places: RefCell::default(),
        })
    }

    pub fn text(&self) -> String {
        let mut text = self.now.head.to_string();
        for entry in &self.now.entries {
            text.extend([&entry.before[..], &entry.text, &entry.after]);
        }
        text + &self.now.tail[..]
    }

    pub fn entries(&self) -> &[Arc<Entry>] {
        &self.now.entries
    }

    pub fn get(&self, id: EntryId) -> Option<&Arc<Entry>> {
        let mut places = self.places.borrow_mut();
        if places.0 != Some(self.now.version) {
            let all = self.now.entries.iter().enumerate().map(|(place, entry)| (entry.id, place));
            *places = (Some(self.now.version), all.collect());
        }
        self.now.entries.get(*places.1.get(&id)?)
    }

    pub fn find(&self, name: &str) -> Option<&Arc<Entry>> {
        self.now.entries.iter().find(|entry| entry.data.name == name)
    }

    /// Another one after every change.
    pub fn version(&self) -> u64 {
        self.now.version
    }

    pub fn is_changed(&self) -> bool {
        self.now.version != self.saved.version
    }

    pub fn was_saved(&mut self) {
        self.saved = self.now.clone();
        self.pause();
    }

    /// The level without its actors.
    pub fn settings(&self) -> LevelAsset {
        let text = [&self.now.head[..], &self.now.tail].concat();
        LevelAsset::parse(&text).expect("it was checked before")
    }

    pub fn set_settings(&mut self, what: &'static str, new: &LevelAsset) {
        let old = self.settings();
        let mut text = [&self.now.head[..], &self.now.tail].concat();
        if old.name != new.name {
            text = ron_text::set(&text, "name", &format!("{:?}", new.name), &LEVEL_ORDER);
        }
        let (was, is) = (&old.game_mode, &new.game_mode);
        if was != is {
            let mut mode = ron_text::get(&text, "game_mode").unwrap_or("()").to_owned();
            let mut put = |key: &str, is_new: bool, value: Option<String>| match value.filter(|_| is_new) {
                Some(value) => mode = ron_text::set(&mode, key, &value, &MODE_ORDER),
                None if is_new => mode = ron_text::remove(&mode, key),
                None => {}
            };
            let named = |name: &String| (!name.is_empty()).then(|| format!("{name:?}"));
            put("default_pawn", was.default_pawn != is.default_pawn, named(&is.default_pawn));
            put("kill_z", was.kill_z != is.kill_z, Some(format!("{:?}", is.kill_z)));
            put("music", was.music != is.music, named(&is.music));
            put("hud", was.hud != is.hud, (!is.hud.is_empty()).then(|| format!("{:?}", is.hud)));
            put("menu", was.menu != is.menu, named(&is.menu));
            let is_off = (!is.quick_save).then(|| "false".to_owned());
            put("quick_save", was.quick_save != is.quick_save, is_off);
            text = ron_text::set(&text, "game_mode", &mode, &LEVEL_ORDER);
        }
        let reach = |level: &LevelAsset| level.streaming.as_ref().map(|streaming| streaming.reach);
        if reach(&old) != reach(new) {
            text = match reach(new) {
                Some(reach) => {
                    ron_text::set(&text, "streaming", &format!("(reach: {})", number(reach, 1)), &LEVEL_ORDER)
                }
                None => ron_text::remove(&text, "streaming"),
            };
        }
        if let Ok((head, _, tail)) = split(&text, || 0) {
            self.remember(what);
            (self.now.head, self.now.tail) = (head, tail);
        }
    }

    /// To be called before every change. Changes of the same kind are undone
    /// together until [`Document::pause`].
    fn remember(&mut self, what: &'static str) {
        if !self.is_open || self.undo.last().is_none_or(|step| step.what != what) {
            self.undo.push(Step { what, state: self.now.clone() });
            if self.undo.len() > MOST_STEPS {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.is_open = true;
        }
        self.now.version = self.new_version();
    }

    fn new_version(&mut self) -> u64 {
        self.next_version += 1;
        self.next_version
    }

    fn new_id(&mut self) -> EntryId {
        self.next_id += 1;
        self.next_id
    }

    /// The next change is a step of its own.
    pub fn pause(&mut self) {
        self.is_open = false;
    }

    /// Takes back what was done since the last pause, for good.
    pub fn abandon(&mut self) {
        if self.is_open
            && let Some(step) = self.undo.pop()
        {
            self.now = step.state;
        }
        self.pause();
    }

    /// Tells what was undone.
    pub fn undo(&mut self) -> Option<&'static str> {
        let Step { what, state } = self.undo.pop()?;
        let state = std::mem::replace(&mut self.now, state);
        self.redo.push(Step { what, state });
        self.pause();
        Some(what)
    }

    pub fn redo(&mut self) -> Option<&'static str> {
        let Step { what, state } = self.redo.pop()?;
        let state = std::mem::replace(&mut self.now, state);
        self.undo.push(Step { what, state });
        self.pause();
        Some(what)
    }

    /// What there is to undo and to redo next.
    pub fn next_steps(&self) -> [Option<&'static str>; 2] {
        [&self.undo, &self.redo].map(|steps| steps.last().map(|step| step.what))
    }

    /// Changes some entries. `what` tells people what it is good for.
    pub fn change(
        &mut self,
        what: &'static str,
        ids: &[EntryId],
        mut change: impl FnMut(EntryId, &mut ActorEntry),
    ) -> bool {
        let ids: HashSet<_> = ids.iter().copied().collect();
        let mut changed = Vec::new();
        for (index, entry) in self.now.entries.iter().enumerate().filter(|(_, entry)| ids.contains(&entry.id)) {
            let mut data = entry.data.clone();
            change(entry.id, &mut data);
            if data != entry.data {
                changed.push((index, Arc::new(entry.saying(data))));
            }
        }
        if changed.is_empty() {
            return false;
        }
        self.remember(what);
        for (index, entry) in changed {
            self.now.entries[index] = entry;
        }
        true
    }

    /// Adds an entry behind another one, or at the end.
    pub fn insert(&mut self, what: &'static str, data: ActorEntry, behind: Option<EntryId>) -> EntryId {
        self.remember(what);
        let id = self.new_id();
        let entries = &mut self.now.entries;
        let place = behind.and_then(|id| entries.iter().position(|entry| entry.id == id));
        let index = place.map_or(entries.len(), |index| index + 1);
        let neighbour = index.checked_sub(1).map(|index| entries[index].clone());
        let before = neighbour.as_ref().and_then(|entry| entry.before.rfind('\n').map(|line| &entry.before[line..]));
        let before = before.filter(|space| space.trim().is_empty()).unwrap_or(INDENT).to_owned();
        if let Some(entry) = neighbour.filter(|entry| !entry.after.starts_with(',')) {
            entries[index - 1] = Arc::new(Entry {
                id: entry.id,
                data: entry.data.clone(),
                before: entry.before.clone(),
                text: entry.text.clone(),
                after: format!(",{}", entry.after),
            });
        }
        if entries.is_empty() && !self.now.tail.starts_with(char::is_whitespace) {
            self.now.tail = format!("\n    {}", self.now.tail).into();
        }
        let text = rewrite("()", &ActorEntry::default(), &data);
        entries.insert(index, Arc::new(Entry { id, data, before, text, after: ",".to_owned() }));
        id
    }

    pub fn remove(&mut self, what: &'static str, ids: &[EntryId]) {
        let ids: HashSet<_> = ids.iter().copied().collect();
        if !self.now.entries.iter().any(|entry| ids.contains(&entry.id)) {
            return;
        }
        self.remember(what);
        // The heading of a group goes only with its last member.
        let mut heading: Option<String> = None;
        let mut kept = Vec::with_capacity(self.now.entries.len());
        for entry in &self.now.entries {
            let has_heading = entry.heading().is_some();
            if has_heading {
                heading = None;
            }
            if ids.contains(&entry.id) {
                if has_heading {
                    let line = entry.before.rfind("--").map_or(0, |i| i + 2);
                    heading = Some(entry.before[..line].to_owned());
                }
                continue;
            }
            kept.push(match heading.take() {
                None => entry.clone(),
                Some(heading) => Arc::new(Entry {
                    id: entry.id,
                    data: entry.data.clone(),
                    before: heading + &entry.before[..],
                    text: entry.text.clone(),
                    after: entry.after.clone(),
                }),
            });
        }
        self.now.entries = kept;
    }

    /// A name that nobody has yet, for a copy of something: `Crate7`.
    pub fn free_name(&self, like: &str) -> String {
        let used: HashSet<_> = self.now.entries.iter().map(|entry| entry.data.name.as_str()).collect();
        if !used.contains(like) {
            return like.to_owned();
        }
        let stem = like.trim_end_matches(|c: char| c.is_ascii_digit());
        let names = (2..).map(|number| format!("{stem}{number}"));
        names.into_iter().find(|name| !used.contains(name.as_str())).expect("numbers go on forever")
    }

    /// Takes in what somebody else has written to the file since it was read.
    /// Changes that were made here stay, unless the other side has changed the
    /// same entry: its names are returned then.
    pub fn take_in(&mut self, text: &str) -> Result<Vec<String>, String> {
        let mut next_id = self.next_id;
        let (head, theirs, tail) = split(text, || {
            next_id += 1;
            next_id
        })?;
        self.next_id = next_id;

        // Who is who: by name, or else by what it says, or else by its class.
        let base = &self.saved.entries;
        let mut waiting: HashMap<(&str, String), Vec<usize>> = HashMap::new();
        let keys = |entry: &Entry| match entry.data.name.as_str() {
            "" => [("text", entry.text.clone()), ("class", entry.data.class.clone())],
            name => [("name", name.to_owned()), ("name", name.to_owned())],
        };
        for (index, entry) in base.iter().enumerate().rev() {
            for key in keys(entry) {
                waiting.entry(key).or_default().push(index);
            }
        }
        let mut taken = HashSet::new();
        let mut partners = vec![None; theirs.len()];
        for round in 0..2 {
            for (entry, partner) in theirs.iter().zip(&mut partners).filter(|(_, partner)| partner.is_none()) {
                let Some(found) = waiting.get_mut(&keys(entry)[round]) else { continue };
                while let Some(index) = found.pop() {
                    if taken.insert(index) {
                        *partner = Some(base[index].clone());
                        break;
                    }
                }
            }
        }

        let mine: HashMap<_, _> = self.now.entries.iter().map(|entry| (entry.id, entry)).collect();
        let (mut entries, mut saved, mut clashes) = (Vec::new(), Vec::new(), Vec::new());
        for (entry, partner) in theirs.into_iter().zip(partners) {
            let Some(before) = partner else {
                saved.push(entry.clone());
                entries.push(entry);
                continue;
            };
            let is_same = entry.says_the_same(&before);
            let theirs = if is_same {
                before.clone()
            } else {
                let entry = Arc::into_inner(entry).expect("nobody else has it yet");
                Arc::new(Entry { id: before.id, ..entry })
            };
            saved.push(theirs.clone());
            match mine.get(&before.id) {
                None if is_same => {}
                Some(own) if is_same => entries.push((*own).clone()),
                own => {
                    if own.is_none_or(|own| !own.says_the_same(&before)) {
                        clashes.push(theirs.data.label(0));
                    }
                    entries.push(theirs);
                }
            }
        }
        // What was added here follows whom it followed before.
        let known: BTreeSet<_> = base.iter().map(|entry| entry.id).collect();
        for (index, entry) in self.now.entries.iter().enumerate().filter(|(_, entry)| !known.contains(&entry.id)) {
            let previous = index.checked_sub(1).map(|index| self.now.entries[index].id);
            let place = previous.and_then(|id| entries.iter().position(|entry| entry.id == id));
            entries.insert(place.map_or(entries.len(), |place| place + 1), entry.clone());
        }

        let keep = |now: &Arc<str>, before: &Arc<str>, new: &Arc<str>| if new == before { now } else { new }.clone();
        let (now, before) = (&self.now, &self.saved);
        let state = State {
            head: keep(&now.head, &before.head, &head),
            tail: keep(&now.tail, &before.tail, &tail),
            entries,
            version: 0,
        };
        self.pause();
        self.remember("file");
        self.saved = State { head, entries: saved, tail, version: self.now.version };
        self.now = State { version: self.now.version, ..state };
        if self.text() != text {
            self.now.version = self.new_version();
        }
        self.pause();
        Ok(clashes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVEL: &str = r#"// A small level.
(
    name: "Yard",
    game_mode: (default_pawn: "Robot"), // who plays
    actors: [
        (class: "PlayerStart", location: (-1700, -260, 100)),

        // ---- Light, air ----
        (class: "DirectionalLight", name: "Sun", rotation: (-38, 35, 0), properties: {
            "Light.intensity": 10.0, "Light.color": (1.0, 0.94, 0.86),
        }), // from the west
        // Blue.
        (class: "SkyAtmosphere", name: "Sky"),

        // ---- Things ----
        (class: "StaticMeshActor", name: "Crate1", scale: (2, 2, 2)),
        (class: "StaticMeshActor", name: "Crate2")
    ],
)
"#;

    fn open() -> Document {
        Document::parse(LEVEL).unwrap()
    }

    fn id(document: &Document, name: &str) -> EntryId {
        document.find(name).unwrap().id
    }

    #[test]
    fn a_level_that_nobody_changes_stays_the_same_to_the_letter() {
        let document = open();
        assert_eq!(document.text(), LEVEL);
        let names: Vec<_> = document.entries().iter().map(|entry| entry.data.name.as_str()).collect();
        assert_eq!(names, ["", "Sun", "Sky", "Crate1", "Crate2"]);
        let headings: Vec<_> = document.entries().iter().map(|entry| entry.heading()).collect();
        assert_eq!(headings, [None, Some("Light, air"), None, Some("Things"), None]);
        for empty in ["(name: \"A\")", "(name: \"A\", actors: [])"] {
            let mut document = Document::parse(empty).unwrap();
            assert_eq!(document.settings().name, "A");
            document.insert("add", ActorEntry { class: "PlayerStart".to_owned(), ..Default::default() }, None);
            let level = LevelAsset::parse(&document.text()).unwrap();
            assert_eq!((level.actors.len(), level.actors[0].class.as_str()), (1, "PlayerStart"));
        }
    }

    #[test]
    fn changes_touch_only_what_they_are_about() {
        let mut document = open();
        let (sun, first) = (id(&document, "Sun"), document.entries()[0].id);
        document.change("change", &[sun], |_, sun| {
            sun.rotation.1 = 40.25;
            sun.properties.insert("Light.intensity".to_owned(), Value::Float(8.5));
            sun.properties.insert("Light.source_angle".to_owned(), Value::Float(1.0));
            sun.properties.remove("Light.color");
        });
        document.change("change", &[first], |_, start| start.location = (0.0, 0.0, 0.0));
        let expected = LEVEL
            .replace("(-38, 35, 0)", "(-38, 40.25, 0)")
            .replace("10.0, \"Light.color\": (1.0, 0.94, 0.86),", "8.5,\n            \"Light.source_angle\": 1.0,")
            .replace(", location: (-1700, -260, 100)", "");
        assert_eq!(document.text(), expected);

        let mut settings = document.settings();
        settings.game_mode.kill_z = -500.0;
        settings.game_mode.default_pawn.clear();
        settings.name = "Garden".to_owned();
        document.set_settings("settings", &settings);
        let expected = expected.replace("Yard", "Garden").replace("default_pawn: \"Robot\"", "kill_z: -500.0");
        assert_eq!(document.text(), expected);
    }

    #[test]
    fn whatever_is_done_can_be_undone() {
        let mut document = open();
        let crates = [id(&document, "Crate1"), id(&document, "Crate2")];
        for step in 1..=3 {
            document.change("move", &crates, |_, entry| entry.location.0 = step as f32);
        }
        document.pause();
        document.change("move", &crates, |_, entry| entry.location.0 = 9.0);
        assert!(document.text().contains("name: \"Crate2\", location: (9, 0, 0))"), "{}", document.text());
        assert!(document.is_changed() && !document.change("move", &crates, |_, _| ()));
        assert_eq!(document.undo(), Some("move"));
        assert_eq!(document.get(crates[0]).unwrap().data.location.0, 3.0);
        assert_eq!(document.undo(), Some("move"));
        assert!(document.text() == LEVEL && !document.is_changed());
        assert_eq!((document.undo(), document.redo(), document.redo()), (None, Some("move"), Some("move")));
        assert_eq!((document.get(crates[0]).unwrap().data.location.0, document.redo()), (9.0, None));
        document.was_saved();
        document.change("move", &crates, |_, entry| entry.location.0 = 1.0);
        document.abandon();
        assert!(!document.is_changed() && document.next_steps() == [Some("move"), None]);
    }

    #[test]
    fn entries_come_and_go_with_what_was_written_about_them() {
        let mut document = open();
        let (sun, sky, first) = (id(&document, "Sun"), id(&document, "Sky"), id(&document, "Crate1"));
        let copy = document.get(first).unwrap().data.clone();
        assert_eq!((document.free_name("Crate1"), document.free_name("Ball")), ("Crate3".into(), "Ball".into()));
        let name = document.free_name(&copy.name);
        document.insert("copy", ActorEntry { name, ..copy.clone() }, None);
        document.insert("copy", ActorEntry { name: "Crate0".to_owned(), ..copy }, Some(sky));
        let expected = LEVEL
            .replace(
                "\"Crate2\")",
                "\"Crate2\"),\n        (class: \"StaticMeshActor\", name: \"Crate3\", scale: (2, 2, 2)),",
            )
            .replace(
                "\"Sky\"),",
                "\"Sky\"),\n        (class: \"StaticMeshActor\", name: \"Crate0\", scale: (2, 2, 2)),",
            );
        assert_eq!(document.text(), expected);

        let mut document = open();
        document.remove("delete", &[sun]);
        let text = document.text();
        assert!(
            text.contains("// ---- Light, air ----\n        // Blue.\n        (class: \"SkyAtmosphere\""),
            "{text}"
        );
        document.remove("delete", &[sky]);
        let text = document.text();
        assert!(!text.contains("Light, air") && text.contains("// ---- Things ----"), "{text}");
        document.remove("delete", &document.entries().iter().map(|entry| entry.id).collect::<Vec<_>>());
        assert_eq!(LevelAsset::parse(&document.text()).unwrap().actors.len(), 0);
    }

    #[test]
    fn two_can_work_on_the_same_level() {
        let mut document = open();
        let [sun, sky, crate1, crate2] = ["Sun", "Sky", "Crate1", "Crate2"].map(|name| id(&document, name));
        document.change("move", &[crate1], |_, entry| entry.location.2 = 50.0);
        document.remove("delete", &[sky]);
        document.insert("add", ActorEntry { name: "Mine".to_owned(), ..Default::default() }, Some(crate1));
        let theirs = LEVEL
            .replace("-1700", "-1600")
            .replace("(2, 2, 2)", "(3, 3, 3)")
            .replace("10.0", "12.0")
            .replace("name: \"Crate2\")", "name: \"Crate2\"),\n        (class: \"PointLight\", name: \"Theirs\")");
        let clashes = document.take_in(&theirs).unwrap();
        assert_eq!(clashes, ["`Crate1`"]);
        let names: Vec<_> = document.entries().iter().map(|entry| entry.data.name.as_str()).collect();
        assert_eq!(names, ["", "Sun", "Crate1", "Mine", "Crate2", "Theirs"]);
        assert_eq!([sun, crate1, crate2], ["Sun", "Crate1", "Crate2"].map(|name| id(&document, name)));
        let crate1 = &document.get(crate1).unwrap().data;
        assert_eq!((crate1.location.2, crate1.scale.0, document.entries()[0].data.location.0), (0.0, 3.0, -1600.0));
        assert!(document.is_changed());
        document.undo();
        assert!(document.find("Mine").is_some() && document.find("Theirs").is_none());

        let mut document = open();
        assert!(document.take_in(&theirs).unwrap().is_empty() && !document.is_changed());
        assert_eq!(document.text(), theirs);
        assert!(document.take_in("(name: ").is_err());
    }
}
