//! The level on the workbench, and everything one can do with it.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Instant, SystemTime},
};

use ferrum_core::{Rotator, Transform, Vec3};
use ferrum_engine::{ActorEntry, ActorId, Assets, Value};
use ferrum_launch::Game;
use ferrum_render::RenderScene;

use crate::{
    content::{Catalog, Item},
    document::{Document, EntryId},
    pick::{Ray, Touch, touch},
    stage::{Stage, around},
    texts::tr,
};

/// What a new level begins with: light, air and a floor to stand on.
const NEW_LEVEL: &str = r#"(
    name: "New level",
    actors: [
        (class: "PlayerStart", location: (-400, 0, 100)),

        // ---- Light and air ----
        (class: "DirectionalLight", name: "Sun", rotation: (-42, 35, 0), properties: {"Light.color": (1.0, 0.95, 0.88)}),
        (class: "SkyAtmosphere", name: "Sky"),
        (class: "PostProcessVolume", name: "Look"),

        // ---- Ground ----
        (class: "StaticMeshActor", name: "Floor", location: (0, 0, -50), scale: (40, 40, 1), properties: {"Mesh.tint": (0.45, 0.46, 0.48)}),
    ],
)
"#;

/// Things that the editor as a whole has to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    New,
    Open(String),
    Save,
    SaveAs,
    /// From the start, or from where the camera is.
    Play {
        here: bool,
    },
    Stop,
    /// Brings what is chosen into view.
    Focus,
    Copy,
    Cut,
    /// Asks the system for what was copied.
    Paste,
    Rename(EntryId),
    /// Shows where a file is.
    Locate(String),
    /// Shows a file as text.
    Read(String),
    /// Opens a file with whatever the system uses for it.
    OpenOutside(String),
    Listen(String),
    Quit,
}

/// The name of an entry, or else what it is.
pub fn label(data: &ActorEntry) -> &str {
    if data.name.is_empty() { short_class(&data.class) } else { &data.name }
}

/// `prefabs/door.ron` becomes `door`.
pub fn short_class(class: &str) -> &str {
    let name = class.rsplit('/').next().unwrap_or(class);
    name.split('.').next().unwrap_or(name)
}

pub struct Work {
    pub game: Game,
    pub stage: Stage,
    pub document: Document,
    /// Its path in the content folder. Empty until it has a name.
    pub file: String,
    /// The one that was chosen last comes last.
    pub chosen: Vec<EntryId>,
    pub catalog: Catalog,
    /// As it was drawn last, with [`Stage::owners`].
    pub scene: RenderScene,
    pub orders: Vec<Order>,
    /// Files that cannot be used since they were changed, and why.
    pub broken: BTreeMap<String, String>,
    /// To be put into the middle of the view.
    pub wishes: Vec<Item>,
    /// When the file was written, as far as is known here.
    version: Option<SystemTime>,
    last_look: Instant,
}

impl Work {
    pub fn open(game: Game, assets: Arc<Assets>, file: &str) -> Result<Self, String> {
        let text = assets.read_text(file)?;
        let mut work = Self::with_text(game, assets, &text).map_err(|error| format!("{file}: {error}"))?;
        work.version = work.stage.assets().version(file);
        work.file = file.to_owned();
        Ok(work)
    }

    /// Everybody that others can refer to by name, also those in insets.
    pub fn names(&self) -> Vec<String> {
        let world = &self.stage.world;
        let names = self.document.entries().iter().flat_map(|entry| {
            let inside = |actor: &ActorId| Some(world.actor_name(*actor)).filter(|name| name.contains('/'));
            let inside = self.stage.actors_of(entry.id).iter().filter_map(inside).map(str::to_owned);
            let own = (!entry.data.is_level()).then(|| entry.data.name.clone());
            own.into_iter().chain(inside).collect::<Vec<_>>()
        });
        let mut names: Vec<_> = names.filter(|name| !name.is_empty()).collect();
        names.sort();
        names
    }

    /// Gives an entry another name. Joints and others that refer to it go on
    /// doing so.
    pub fn rename(&mut self, id: EntryId, name: &str) {
        let Some(entry) = self.document.get(id) else { return };
        let before = entry.data.name.clone();
        let is_used = !name.is_empty() && self.document.find(name).is_some();
        let name = if is_used { self.document.free_name(name) } else { name.to_owned() };
        let mut ids = vec![id];
        let mut links = BTreeSet::new();
        if !before.is_empty() && !name.is_empty() {
            for entry in self.document.entries() {
                let means_it = |(path, value): &(&String, &Value)| {
                    let is_link = || {
                        let (part, property) = path.rsplit_once('.')?;
                        let world = &self.stage.world;
                        let actor = *self.stage.actors_of(entry.id).first()?;
                        let class = world.component_class(world.component_named(actor, part)?)?;
                        Some(class.property(property)?.asset == "actor")
                    };
                    matches!(value, Value::Text(text) if *text == before) && is_link() == Some(true)
                };
                for (path, _) in entry.data.properties.iter().filter(means_it) {
                    links.insert(path.clone());
                    ids.push(entry.id);
                }
            }
        }
        self.document.change("Rename", &ids, |other, entry| {
            if other == id {
                entry.name.clone_from(&name);
            }
            for (_, value) in entry.properties.iter_mut().filter(|(path, _)| links.contains(*path)) {
                if *value == Value::Text(before.clone()) {
                    *value = Value::Text(name.clone());
                }
            }
        });
    }

    /// A level that has no file yet.
    pub fn new(game: Game, assets: Arc<Assets>) -> Self {
        Self::with_text(game, assets, NEW_LEVEL).expect("this level is always the same")
    }

    fn with_text(game: Game, assets: Arc<Assets>, text: &str) -> Result<Self, String> {
        Ok(Self {
            game,
            stage: Stage::new(game.classes(), assets),
            document: Document::parse(text)?,
            file: String::new(),
            chosen: Vec::new(),
            catalog: Catalog::default(),
            scene: RenderScene::default(),
            orders: Vec::new(),
            broken: BTreeMap::new(),
            wishes: Vec::new(),
            version: None,
            last_look: Instant::now(),
        })
    }

    pub fn assets(&self) -> &Arc<Assets> {
        self.stage.assets()
    }

    pub fn order(&mut self, order: Order) {
        self.orders.push(order);
    }

    fn path_of(&self, file: &str) -> Result<PathBuf, String> {
        let folder = self.assets().folder().ok_or("this content cannot be changed")?;
        Ok(folder.join(file))
    }

    /// Writes the level into its file.
    pub fn save(&mut self) -> Result<(), String> {
        self.write(&self.file, &self.document.text())?;
        self.version = self.assets().version(&self.file);
        self.document.was_saved();
        self.catalog.look_again();
        Ok(())
    }

    /// Writes a file of the game. Whoever reads it at the same time gets either
    /// the old one or the new one, but never half of it.
    pub fn write(&self, file: &str, text: &str) -> Result<(), String> {
        let path = self.path_of(file)?;
        let failed = |error| format!("{}: {error}", path.display());
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let draft = path.with_file_name(format!(".{name}.new"));
        fs::write(&draft, text).and_then(|()| fs::rename(&draft, &path)).map_err(failed)
    }

    /// Takes in what others have changed on disk. Returns the names of files
    /// that were in use.
    pub fn keep_up(&mut self) -> Vec<String> {
        let assets = self.assets().clone();
        self.catalog.keep_up(&assets, self.stage.world.classes());
        if self.last_look.elapsed().as_secs_f32() < 0.4 {
            return Vec::new();
        }
        self.last_look = Instant::now();
        let version = assets.version(&self.file);
        if !self.file.is_empty() && version.is_some() && version != self.version {
            self.version = version;
            match assets.read_text(&self.file).and_then(|text| self.document.take_in(&text)) {
                Ok(clashes) if clashes.is_empty() => ferrum_core::note!("{} {}", tr("Taken in from disk:"), self.file),
                Ok(clashes) => {
                    let names = clashes.join(", ");
                    ferrum_core::warn!("{} {names}", tr("Changed here and on disk, the file wins:"));
                }
                Err(error) => ferrum_core::warn!("{}: {error}", self.file),
            }
        }
        let changed = assets.refresh();
        if !changed.is_empty() {
            ferrum_core::note!("{} {}", tr("Changed on disk:"), changed.join(", "));
            self.stage.files_changed(&changed, &self.document);
            let mut again: BTreeSet<_> = std::mem::take(&mut self.broken).into_keys().collect();
            again.extend(changed.iter().cloned());
            let check = |file: String| {
                Some((ferrum_launch::check_file(&assets, self.stage.world.classes(), &file).err()?, file))
            };
            self.broken = again.into_iter().filter_map(check).map(|(problem, file)| (file, problem)).collect();
        }
        changed
    }

    // ---- Choosing ----

    pub fn is_chosen(&self, id: EntryId) -> bool {
        self.chosen.contains(&id)
    }

    /// The one that others are measured by.
    pub fn lead(&self) -> Option<EntryId> {
        self.chosen.last().copied()
    }

    /// Chooses something. With `adds`, it joins what is chosen or leaves it.
    pub fn choose(&mut self, id: Option<EntryId>, adds: bool) {
        let was_chosen = id.is_some_and(|id| self.is_chosen(id));
        if adds {
            self.chosen.retain(|chosen| Some(*chosen) != id);
        } else {
            self.chosen.clear();
        }
        if !(adds && was_chosen) {
            self.chosen.extend(id);
        }
    }

    /// Forgets what is not there any more.
    pub fn tidy(&mut self) {
        let document = &self.document;
        self.chosen.retain(|id| document.get(*id).is_some());
    }

    /// What people call it.
    pub fn label(&self, id: EntryId) -> String {
        self.document.get(id).map_or_else(String::new, |entry| label(&entry.data).to_owned())
    }

    /// The box around everything that is chosen.
    pub fn chosen_bounds(&self) -> Option<(Vec3, Vec3)> {
        let bounds = |id: &EntryId| {
            let place = || {
                let entry = self.document.get(*id)?;
                let at = self.stage.place_of(&entry.data).translation;
                Some((at - 50.0, at + 50.0))
            };
            self.stage.bounds_of(*id).filter(|(min, max)| (*max - *min).max_element() < 1e6).or_else(place)
        };
        self.chosen.iter().filter_map(bounds).reduce(around)
    }

    // ---- Changing ----

    pub fn delete(&mut self) {
        if !self.chosen.is_empty() {
            self.document.remove("Delete", &std::mem::take(&mut self.chosen));
            self.document.pause();
        }
    }

    /// Puts copies in the place of the originals, which are chosen from then on.
    pub fn duplicate(&mut self) {
        let copies = self.chosen.iter().filter_map(|id| Some((*id, self.document.get(*id)?.data.clone())));
        let mut chosen = Vec::new();
        for (id, mut data) in copies.collect::<Vec<_>>() {
            data.name = if data.name.is_empty() { String::new() } else { self.document.free_name(&data.name) };
            chosen.push(self.document.insert("Duplicate", data, Some(id)));
        }
        self.chosen = chosen;
    }

    /// Adds something and chooses it.
    pub fn add(&mut self, what: &'static str, mut data: ActorEntry) -> EntryId {
        if !data.name.is_empty() {
            data.name = self.document.free_name(&data.name);
        }
        let id = self.document.insert(what, data, None);
        self.chosen = vec![id];
        id
    }

    /// What is chosen, as it would stand in a file.
    pub fn copy(&self) -> String {
        let ids: BTreeSet<_> = self.chosen.iter().collect();
        let chosen = self.document.entries().iter().filter(|entry| ids.contains(&entry.id));
        chosen.map(|entry| format!("{},\n", entry.text())).collect()
    }

    /// Adds actors from text, such as lines of a level file.
    pub fn paste(&mut self, text: &str) -> Result<(), String> {
        let text = text.trim();
        let list = if text.starts_with('[') { text.to_owned() } else { format!("[{text}]") };
        let added = Document::parse(&format!("(name: \"\", actors: {list})"))
            .map_err(|_| tr("This text does not describe any actors.").to_owned())?;
        if added.entries().is_empty() {
            return Err(tr("This text does not describe any actors.").to_owned());
        }
        let mut chosen = Vec::new();
        for entry in added.entries() {
            let mut data = entry.data.clone();
            if !data.name.is_empty() {
                data.name = self.document.free_name(&data.name);
            }
            chosen.push(self.document.insert("Paste", data, None));
        }
        self.document.pause();
        self.chosen = chosen;
        Ok(())
    }

    pub fn undo(&mut self, redo: bool) {
        self.document.pause();
        if redo {
            self.document.redo()
        } else {
            self.document.undo()
        };
        self.tidy();
    }

    /// The first thing that a ray meets, except for these entries.
    pub fn touch(&self, ray: &Ray, except: &[EntryId]) -> Option<(EntryId, Touch)> {
        let entries: Vec<_> = self.stage.owners().iter().map(|owner| self.stage.entry_of(*owner)).collect();
        let is_wanted = |mesh: usize| entries.get(mesh).copied().flatten().is_some_and(|id| !except.contains(&id));
        let found = touch(&self.scene, ray, is_wanted)?;
        Some((entries[found.mesh]?, found))
    }

    /// Lets everything that is chosen down onto whatever is below it.
    pub fn drop_down(&mut self) {
        let mut ways = Vec::new();
        for id in &self.chosen {
            let Some(entry) = self.document.get(*id) else { continue };
            let place = self.stage.place_of(&entry.data).translation;
            let (min, max) = self.stage.bounds_of(*id).unwrap_or((place, place));
            let from = Vec3::new((min.x + max.x) * 0.5, (min.y + max.y) * 0.5, max.z);
            // From its top, so that what is stuck in the ground comes out again.
            if let Some((_, touch)) = self.touch(&Ray { from, along: Vec3::NEG_Z }, &self.chosen) {
                ways.push((*id, from.z - touch.distance - min.z));
            }
        }
        let ids: Vec<_> = ways.iter().map(|(id, _)| *id).collect();
        self.document.change("Drop to the ground", &ids, |id, entry| {
            entry.location.2 += ways.iter().find(|(other, _)| *other == id).map_or(0.0, |(_, way)| *way);
        });
        self.document.pause();
    }
}

/// Changes an entry by what it takes to get from one place in the world to
/// another. What stands on the ground stays on it.
pub fn carry(entry: &mut ActorEntry, from: Transform, to: Transform) {
    let at = to.translation;
    entry.location = (at.x, at.y, entry.location.2 + at.z - from.translation.z);
    if to.rotation != from.rotation {
        let Rotator { pitch, yaw, roll } = to.rotator();
        entry.rotation = (pitch, yaw, roll);
    }
    entry.scale = to.scale.into();
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const GAME: Game =
        Game { title: "Test", content: "", level: "", register: |_| (), bind_input: |_| (), status: |_| String::new() };

    fn work() -> Work {
        let mut work = Work::new(GAME, Arc::new(Assets::from_texts(&[])));
        work.stage.follow(&work.document);
        work.scene = work.stage.scene(&[]);
        work
    }

    #[test]
    fn things_are_copied_and_pasted_as_text() {
        let mut work = work();
        let floor = work.document.find("Floor").unwrap().id;
        work.choose(Some(floor), false);
        let text = work.copy();
        assert!(text.contains("class: \"StaticMeshActor\", name: \"Floor\""), "{text}");
        work.paste(&text).unwrap();
        assert_eq!(work.label(work.lead().unwrap()), "Floor2");
        assert_ne!(work.lead(), Some(floor));

        work.duplicate();
        work.document.pause();
        assert_eq!((work.label(work.lead().unwrap()), work.document.entries().len()), ("Floor3".to_owned(), 7));
        work.undo(false);
        work.undo(false);
        assert_eq!((work.chosen.len(), work.document.entries().len()), (0, 5));
        assert!(work.paste("some words").unwrap_err().contains("does not describe"));
        assert!(!work.document.is_changed());
    }

    #[test]
    fn things_fall_onto_what_is_below() {
        let mut work = work();
        let item = crate::content::Item { kind: crate::content::Kind::Shape, name: "Cube".to_owned() };
        let mut entry = item.entry(work.assets()).unwrap();
        entry.location = (300.0, 200.0, 700.0);
        let id = work.add("Add", entry);
        work.document.pause();
        for height in [700.0, 20.0] {
            work.document.change("Move", &[id], |_, entry| entry.location.2 = height);
            work.stage.follow(&work.document);
            work.scene = work.stage.scene(&[]);
            work.drop_down();
            assert!((work.document.get(id).unwrap().data.location.2 - 50.0).abs() < 0.01);
        }
    }
}
