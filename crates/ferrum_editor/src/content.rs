//! What a game is made of, and what becomes of it in a level.

use std::{
    collections::{BTreeMap, HashMap},
    time::{Duration, Instant, SystemTime},
};

pub use ferrum_asset::Kind;
use ferrum_asset::{SHAPES, ron_text};
use ferrum_engine::{ActorEntry, Assets, ClassRegistry, Value};

use crate::{
    icons::{self, Icon},
    overlay::icon_of,
};

pub fn icon_of_kind(kind: Kind) -> Icon {
    match kind {
        Kind::Level => icons::LEVEL,
        Kind::Model | Kind::Shape => icons::MODEL,
        Kind::Script => icons::SCRIPT,
        Kind::Effect => icons::EFFECT,
        Kind::Sound => icons::SOUND,
        Kind::Music => icons::MUSIC,
        Kind::Material => icons::MATERIAL,
        Kind::Terrain => icons::TERRAIN,
        Kind::Motion | Kind::Pose => icons::MOTION,
        Kind::Widget => icons::WIDGET,
        Kind::Painting | Kind::Picture => icons::PICTURE,
        Kind::Font => icons::FONT,
        Kind::Text => icons::TEXT,
        Kind::Class => icons::PERSON,
    }
}

/// A file, or something that is built in.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Item {
    pub kind: Kind,
    pub name: String,
}

impl Item {
    /// Without folders and endings.
    pub fn title(&self) -> &str {
        let file = self.name.rsplit('/').next().unwrap_or_default();
        file.rsplit_once('.').map_or(file, |(title, _)| title)
    }

    pub fn icon(&self) -> Icon {
        match self.kind {
            Kind::Class => icon_of(&ActorEntry { class: self.name.clone(), ..ActorEntry::default() }),
            kind => icon_of_kind(kind),
        }
    }

    /// What becomes of it in a level, if anything does.
    pub fn entry(&self, assets: &Assets) -> Option<ActorEntry> {
        let with = |class: &str, property: &str| ActorEntry {
            class: class.to_owned(),
            properties: BTreeMap::from([(property.to_owned(), Value::Text(self.name.clone()))]),
            ..ActorEntry::default()
        };
        let mut entry = match self.kind {
            // Lamps like these hang above things and shine down.
            Kind::Class if self.name == "SpotLight" => {
                ActorEntry { class: self.name.clone(), rotation: (-90.0, 0.0, 0.0), ..Default::default() }
            }
            Kind::Class | Kind::Script | Kind::Level => {
                ActorEntry { class: self.name.clone(), ..ActorEntry::default() }
            }
            Kind::Model | Kind::Shape => with("StaticMeshActor", "Mesh.mesh"),
            Kind::Effect => with("ParticleActor", "Particles.effect"),
            Kind::Sound | Kind::Music => with("AmbientSound", "Sound.sound"),
            Kind::Terrain => with("TerrainActor", "Terrain.terrain"),
            Kind::Widget => with("LabelActor", "Label.widget"),
            Kind::Motion => {
                let mut entry = with("SkeletalMeshActor", "Mesh.motion");
                let text = assets.read_text(&self.name).ok()?;
                let model = ron_text::get(&text, "model")?.trim_matches('"');
                entry.properties.insert("Mesh.mesh".to_owned(), Value::Text(model.to_owned()));
                entry
            }
            Kind::Material | Kind::Painting | Kind::Picture | Kind::Font | Kind::Text | Kind::Pose => return None,
        };
        let title = self.title();
        // `street_lamp` becomes `StreetLamp`.
        let words = title.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
        entry.name = words.map(|word| word[..1].to_uppercase() + &word[1..]).collect();
        Some(entry)
    }
}

/// Everything there is to put into a level, always up to date.
#[derive(Default)]
pub struct Catalog {
    items: Vec<Item>,
    known: HashMap<String, (Option<SystemTime>, Kind)>,
    next_look: Option<Instant>,
}

impl Catalog {
    /// All items, sorted by name.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Looks for new files from time to time.
    pub fn keep_up(&mut self, assets: &Assets, classes: &ClassRegistry) {
        let now = Instant::now();
        if self.next_look.is_some_and(|next| now < next) {
            return;
        }
        let mut items = Vec::new();
        for name in assets.files() {
            let version = assets.version(&name);
            let kind = match self.known.get(&name) {
                Some((known, kind)) if *known == version => *kind,
                _ => {
                    let kind = Kind::of(assets, &name);
                    self.known.insert(name.clone(), (version, kind));
                    kind
                }
            };
            items.push(Item { kind, name });
        }
        items.extend(SHAPES.map(|name| Item { kind: Kind::Shape, name: name.to_owned() }));
        items.extend(classes.classes().map(|class| Item { kind: Kind::Class, name: class.name.to_owned() }));
        items.sort_by(|a, b| a.name.cmp(&b.name));
        if items != self.items {
            self.items = items;
        }
        // Large games should not wait for this all the time.
        self.next_look = Some(now + Duration::from_secs(1).max(now.elapsed() * 50));
    }

    /// Looks again at the next opportunity.
    pub fn look_again(&mut self) {
        self.next_look = None;
    }

    pub fn find(&self, name: &str) -> Option<&Item> {
        self.items.iter().find(|item| item.name == name)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn files_are_known_by_what_is_in_them() {
        let assets = Arc::new(Assets::from_texts(&[
            ("a/hut.ron", "// A hut.\n(name: \"Hut\", actors: [])"),
            ("a/gold.ron", "(base_color: (1, 0.8, 0.2), metallic: 1)"),
            ("a/spark.ron", "(emitters: [])"),
            ("a/tall_tree.ron", "(parts: [(shape: Box, size: (1, 1, 1))])"),
            ("a/walk.ron", "(model: \"a/tall_tree.ron\", start: \"x\", states: {})"),
            ("a/wind.ron", "(layers: [])"),
            ("textures/bark.txt", "height = 1"),
            ("a/notes.txt", "nothing"),
            ("a/door.rhai", "//! A door."),
        ]));
        let mut catalog = Catalog::default();
        catalog.keep_up(&assets, &ClassRegistry::default());
        let kind = |name: &str| catalog.find(name).unwrap().kind;
        let kinds = ["a/hut.ron", "a/gold.ron", "a/spark.ron", "a/tall_tree.ron", "a/walk.ron", "a/wind.ron"].map(kind);
        assert_eq!(kinds, [Kind::Level, Kind::Material, Kind::Effect, Kind::Model, Kind::Motion, Kind::Sound]);
        assert_eq!(["textures/bark.txt", "a/notes.txt"].map(kind), [Kind::Painting, Kind::Text]);
        assert_eq!(["a/door.rhai", "Cube", "PointLight"].map(kind), [Kind::Script, Kind::Shape, Kind::Class]);

        let entry = catalog.find("a/walk.ron").unwrap().entry(&assets).unwrap();
        assert_eq!((&entry.class[..], &entry.name[..]), ("SkeletalMeshActor", "Walk"));
        assert_eq!(entry.properties["Mesh.mesh"], Value::Text("a/tall_tree.ron".to_owned()));
        assert_eq!(catalog.find("a/tall_tree.ron").unwrap().entry(&assets).unwrap().name, "TallTree");
        assert_eq!(catalog.find("a/gold.ron").unwrap().entry(&assets), None);

        let check = |file: &str| ferrum_launch::check_file(&assets, &ClassRegistry::default(), file);
        assert_eq!((check("a/hut.ron"), check("a/gold.ron")), (Ok(()), Ok(())));
        assert!(check("a/walk.ron").unwrap_err().contains("x"), "{:?}", check("a/walk.ron"));
    }
}
