//! The level that is being worked on, as something to look at.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::Arc,
};

use ferrum_engine::components::{SkeletalMesh, StaticMesh, Terrain};
use ferrum_engine::{
    ActorEntry, ActorId, Assets, Class, ClassRegistry, LevelAsset, Property, Transform, Value, Vec3, World,
};
use ferrum_launch::{Looks, extract};
use ferrum_render::RenderScene;

use crate::document::{Document, Entry, EntryId};

/// A world that follows a document.
pub struct Stage {
    pub world: World,
    placed: HashMap<EntryId, Placed>,
    owners: HashMap<ActorId, EntryId>,
    /// The version of the document that is shown.
    version: Option<u64>,
    looks: Looks,
    /// What actors of a class are like if nobody says anything about them.
    usual: HashMap<String, BTreeMap<String, Value>>,
}

/// What an entry has brought into the world.
struct Placed {
    entry: Arc<Entry>,
    actors: Vec<ActorId>,
    inset: Option<usize>,
    problems: Vec<String>,
}

/// Something that can be set about an entry.
#[derive(Clone)]
pub struct Field {
    pub actor: ActorId,
    /// What the actor is called in the properties of the entry.
    prefix: String,
    /// The name of the component, or nothing for the actor itself.
    pub part: String,
    path: String,
    pub property: &'static Property,
}

impl Field {
    /// What the entry calls it.
    pub fn name(&self) -> String {
        format!("{}{}", self.prefix, self.path)
    }

    /// The actor and the component it belongs to.
    pub fn owner(&self) -> (&str, &str) {
        (self.prefix.trim_end_matches('.'), &self.part)
    }
}

impl Stage {
    pub fn new(classes: ClassRegistry, assets: Arc<Assets>) -> Self {
        Self {
            world: World::with_assets(classes, assets),
            placed: HashMap::new(),
            owners: HashMap::new(),
            version: None,
            looks: Looks::default(),
            usual: HashMap::new(),
        }
    }

    pub fn assets(&self) -> &Arc<Assets> {
        self.world.assets()
    }

    /// Makes the world look like the document again.
    pub fn follow(&mut self, document: &Document) {
        if self.version == Some(document.version()) {
            return;
        }
        self.version = Some(document.version());
        let there: HashSet<_> = document.entries().iter().map(|entry| entry.id).collect();
        let gone: Vec<_> = self.placed.keys().copied().filter(|id| !there.contains(id)).collect();
        let mut has_new_ground = false;
        for id in gone {
            has_new_ground |= self.take_out(id).is_some_and(|entry| is_ground(&entry.data));
        }
        let mut waiting = Vec::new();
        for entry in document.entries() {
            if self.adjust(entry) {
                continue;
            }
            let before = self.take_out(entry.id);
            has_new_ground |= is_ground(&entry.data) || before.is_some_and(|before| is_ground(&before.data));
            waiting.push(entry.clone());
        }
        if has_new_ground {
            let waits: HashSet<_> = waiting.iter().map(|entry| entry.id).collect();
            let on_it =
                |entry: &&Arc<Entry>| (entry.data.on_ground || entry.data.is_level()) && !waits.contains(&entry.id);
            for entry in document.entries().iter().filter(on_it) {
                self.take_out(entry.id);
                waiting.push(entry.clone());
            }
        }
        self.put_in(waiting);
    }

    /// Does without spawning anew for what changes often: places, and the
    /// properties of parts. False if that is not enough.
    fn adjust(&mut self, entry: &Arc<Entry>) -> bool {
        let Some(placed) = self.placed.get_mut(&entry.id) else { return false };
        if Arc::ptr_eq(&placed.entry, entry) {
            return true;
        }
        let (old, new) = (placed.entry.data.clone(), &entry.data);
        let moved = ActorEntry { location: new.location, rotation: new.rotation, scale: new.scale, ..old.clone() };
        let is_simple = !new.is_level() && placed.actors.len() == 1;
        let settled = ActorEntry { properties: new.properties.clone(), ..moved.clone() };
        let same_ground = !is_ground(new) || old == *new;
        if settled != *new || !placed.problems.is_empty() || !same_ground {
            return false;
        }
        let changed = new.properties.iter().filter(|(path, value)| old.properties.get(*path) != Some(value));
        let changed: Vec<_> = changed.map(|(path, value)| (path.clone(), value.clone())).collect();
        let is_about_parts = old.properties.keys().all(|path| new.properties.contains_key(path))
            && changed.iter().all(|(path, _)| path.contains('.'));
        if !changed.is_empty() || old.properties.len() != new.properties.len() {
            if !is_simple || !is_about_parts {
                return false;
            }
            let actor = placed.actors[0];
            // Whatever goes wrong shows up when the actor is made anew.
            if changed.iter().any(|(path, value)| self.world.set_property(actor, path, value).is_err()) {
                return false;
            }
        }
        if moved != old {
            let Some(transform) = place(&self.world, new) else { return false };
            match (placed.inset, &placed.actors[..]) {
                (Some(inset), _) => self.world.move_inset(inset, transform),
                (None, [actor]) => self.world.teleport(*actor, transform),
                _ => return false,
            }
        }
        placed.entry = entry.clone();
        true
    }

    fn take_out(&mut self, id: EntryId) -> Option<Arc<Entry>> {
        let placed = self.placed.remove(&id)?;
        self.world.remove_actors(&placed.actors);
        for actor in &placed.actors {
            self.owners.remove(actor);
        }
        Some(placed.entry)
    }

    fn put_in(&mut self, mut entries: Vec<Arc<Entry>>) {
        // What stands on the ground needs one.
        entries.sort_by_key(|entry| !is_ground(&entry.data));
        let found = self.world.add_entries(&entries.iter().map(|entry| &entry.data).collect::<Vec<_>>());
        for (entry, (actors, problems)) in entries.into_iter().zip(found) {
            let inset = actors.first().and_then(|actor| self.world.inset_of(*actor));
            self.owners.extend(actors.iter().map(|actor| (*actor, entry.id)));
            self.placed.insert(entry.id, Placed { entry, actors, inset, problems });
        }
    }

    /// Takes in files that have changed on disk.
    pub fn files_changed(&mut self, files: &[String], document: &Document) {
        self.usual.clear();
        self.world.files_changed();
        let files: BTreeSet<_> = files.iter().map(String::as_str).collect();
        let assets = self.assets().clone();
        let is_about = |entry: &ActorEntry| {
            let level = LevelAsset { actors: vec![entry.clone()], ..EMPTY_LEVEL };
            entry.is_level() && level.files(&assets).iter().any(|file| files.contains(file.as_str()))
        };
        let again = self.placed.values().filter(|placed| !placed.problems.is_empty() || is_about(&placed.entry.data));
        for id in again.map(|placed| placed.entry.id).collect::<Vec<_>>() {
            self.take_out(id);
        }
        self.version = None;
        self.follow(document);
    }

    /// Lets fire burn and water flow.
    pub fn show(&mut self, dt: f32) {
        self.world.show(dt);
    }

    /// The level as the renderer needs it, with a line around some entries.
    pub fn scene(&mut self, chosen: &[EntryId]) -> RenderScene {
        self.looks.outlined = chosen.iter().flat_map(|id| self.actors_of(*id)).copied().collect();
        extract(&self.world, &mut self.looks)
    }

    /// Whom the meshes of the last scene belong to, see [`Looks::owners`].
    pub fn owners(&self) -> Vec<ActorId> {
        self.looks.owners()
    }

    /// Whether there is anything to see of an actor.
    pub fn is_visible(&self, actor: ActorId) -> bool {
        self.world.components_of(actor).iter().any(|part| {
            let part = *part;
            self.world.component::<StaticMesh>(part.cast()).is_some()
                || self.world.component::<SkeletalMesh>(part.cast()).is_some()
                || self.world.component::<Terrain>(part.cast()).is_some()
        })
    }

    pub fn entry_of(&self, actor: ActorId) -> Option<EntryId> {
        self.owners.get(&actor).copied()
    }

    pub fn actors_of(&self, id: EntryId) -> &[ActorId] {
        self.placed.get(&id).map_or(&[], |placed| &placed.actors)
    }

    pub fn problems_of(&self, id: EntryId) -> &[String] {
        self.placed.get(&id).map_or(&[], |placed| &placed.problems)
    }

    /// Entries with mistakes in them.
    pub fn problems(&self) -> impl Iterator<Item = (&Arc<Entry>, &str)> {
        let all = self.placed.values();
        all.flat_map(|placed| placed.problems.iter().map(|problem| (&placed.entry, problem.as_str())))
    }

    /// Where an entry is, no matter what its height is measured from.
    pub fn place_of(&self, data: &ActorEntry) -> Transform {
        place(&self.world, data).unwrap_or_else(|| data.transform())
    }

    /// The box around everything of an entry, in the world.
    pub fn bounds_of(&self, id: EntryId) -> Option<(Vec3, Vec3)> {
        let boxes = self.actors_of(id).iter().filter_map(|actor| {
            let ((min, max), place) = (self.world.actor_bounds(*actor)?, self.world.actor_transform(*actor));
            let corners = (0..8).map(|corner| {
                let pick = |axis: usize| if corner >> axis & 1 == 0 { min[axis] } else { max[axis] };
                place.transform_point(Vec3::new(pick(0), pick(1), pick(2)))
            });
            corners.map(|corner| (corner, corner)).reduce(around)
        });
        boxes.reduce(around)
    }

    /// What an entry calls one of its actors: nothing if it is the only one,
    /// and `Door.` for one that comes from another level. None if it has no name.
    fn prefix(&self, entry: &ActorEntry, actor: ActorId) -> Option<String> {
        if !entry.is_level() {
            return Some(String::new());
        }
        let name = self.world.actor_name(actor).strip_prefix(&entry.name)?.strip_prefix('/')?;
        Some(format!("{name}."))
    }

    /// Everything that can be set about an entry.
    pub fn fields(&self, id: EntryId) -> Vec<Field> {
        let Some(placed) = self.placed.get(&id) else { return Vec::new() };
        let mut fields = Vec::new();
        for actor in &placed.actors {
            let Some(prefix) = self.prefix(&placed.entry.data, *actor) else { continue };
            let mut add = |part: &str, class: Option<&'static Class>| {
                let properties = class.map_or(&[][..], |class| class.properties).iter();
                fields.extend(properties.map(|property| {
                    let own = if part.is_empty() { String::new() } else { format!("{part}.") };
                    let path = format!("{own}{}", property.name);
                    Field { actor: *actor, prefix: prefix.clone(), part: part.to_owned(), path, property }
                }));
            };
            add("", self.world.class_of(*actor));
            for part in self.world.components_of(*actor) {
                add(self.world.component_name(*part), self.world.component_class(*part));
            }
        }
        fields
    }

    pub fn value(&self, field: &Field) -> Option<Value> {
        self.world.property(field.actor, &field.path)
    }

    /// Which entry says what an actor is made of, and with which property.
    pub fn material_of(&self, actor: ActorId) -> Option<(EntryId, String)> {
        let id = self.entry_of(actor)?;
        let prefix = self.prefix(&self.placed.get(&id)?.entry.data, actor)?;
        let parts = self.world.components_of(actor).iter();
        let mut parts = parts.filter(|part| self.world.component_property(**part, "material").is_some());
        Some((id, format!("{prefix}{}.material", self.world.component_name(*parts.next()?))))
    }

    /// Everything that can be set about actors of this class, with the usual
    /// values.
    pub fn usual(&mut self, class: &str) -> &BTreeMap<String, Value> {
        if !self.usual.contains_key(class) {
            let mut world = World::with_assets(self.world.classes().clone(), self.assets().clone());
            let actor = world.spawn_class(class, "", Transform::IDENTITY, &[]);
            let values = actor.map(|actor| {
                let paths = world.property_paths(actor).into_iter();
                paths.filter_map(|path| Some((path.clone(), world.property(actor, &path)?))).collect()
            });
            self.usual.insert(class.to_owned(), values.unwrap_or_default());
        }
        &self.usual[class]
    }
}

const EMPTY_LEVEL: LevelAsset = LevelAsset {
    name: String::new(),
    game_mode: ferrum_engine::GameMode {
        default_pawn: String::new(),
        kill_z: 0.0,
        music: String::new(),
        hud: Vec::new(),
        menu: String::new(),
        quick_save: true,
    },
    streaming: None,
    actors: Vec::new(),
};

pub fn around(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> (Vec3, Vec3) {
    (a.0.min(b.0), a.1.max(b.1))
}

fn is_ground(entry: &ActorEntry) -> bool {
    entry.class == "TerrainActor"
}

/// Nothing if there should be ground, but is none.
fn place(world: &World, entry: &ActorEntry) -> Option<Transform> {
    let mut transform = entry.transform();
    if entry.on_ground {
        let at = transform.translation;
        transform.translation.z += world.ground_at(at.x, at.y)?.0;
    }
    Some(transform)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVEL: &str = r#"(name: "Hill", actors: [
        (class: "StaticMeshActor", name: "Post", location: (300, 20, 50), on_ground: true),
        (class: "TerrainActor", name: "Land", location: (0, 0, 50), properties: {"Terrain.terrain": "hill.ron"}),
        (class: "hut.ron", name: "Hut", location: (0, 0, 1000), scale: (2, 2, 2)),
        (class: "Rocket", name: "Wrong"),
    ])"#;

    fn stage() -> (Stage, Document) {
        let files = [
            ("hill.ron", "(size: (40, 40), formulas: \"hill.txt\", layers: [(material: \"grass.ron\")])"),
            ("hill.txt", "height = 3 + 0.1 * x"),
            ("grass.ron", "(mapping: World(size: 100))"),
            (
                "hut.ron",
                "(name: \"Hut\", actors: [(class: \"StaticMeshActor\", name: \"Roof\", location: (0, 0, 100))])",
            ),
        ];
        let mut stage = Stage::new(ClassRegistry::default(), Arc::new(Assets::from_texts(&files)));
        let document = Document::parse(LEVEL).unwrap();
        stage.follow(&document);
        (stage, document)
    }

    #[test]
    fn the_world_follows_the_document() {
        let (mut stage, mut document) = stage();
        let id = |document: &Document, name: &str| document.find(name).unwrap().id;
        let [post, land, hut, wrong] = ["Post", "Land", "Hut", "Wrong"].map(|name| id(&document, name));
        let place = |stage: &Stage, id| stage.world.actor_transform(stage.actors_of(id)[0]);
        assert!((place(&stage, post).translation.z - 430.0).abs() < 1.0, "{:?}", place(&stage, post));
        assert!(stage.problems_of(wrong)[0].contains("Rocket"), "{:?}", stage.problems_of(wrong));
        assert_eq!((stage.problems().count(), stage.actors_of(wrong).len()), (1, 0));

        // Moving does not make new actors.
        let actors = [post, hut].map(|id| stage.actors_of(id)[0]);
        document.change("move", &[post, hut], |_, entry| entry.location.0 += 100.0);
        document.change("color", &[post], |_, entry| {
            entry.properties.insert("Mesh.roughness".to_owned(), Value::Float(0.25));
        });
        stage.follow(&document);
        assert_eq!(actors, [post, hut].map(|id| stage.actors_of(id)[0]));
        assert!((place(&stage, post).translation.z - 440.0).abs() < 1.0);
        assert_eq!(place(&stage, hut).translation, Vec3::new(100.0, 0.0, 1200.0));
        assert_eq!(stage.world.property(actors[0], "Mesh.roughness"), Some(Value::Float(0.25)));
        assert_eq!(stage.entry_of(actors[1]), Some(hut));
        assert_eq!(stage.bounds_of(hut), Some((Vec3::new(0.0, -100.0, 1100.0), Vec3::new(200.0, 100.0, 1300.0))));

        // Everything comes back with the usual values.
        document.change("reset", &[post], |_, entry| entry.properties.clear());
        document.change("fix", &[wrong], |_, entry| entry.class = "PointLight".to_owned());
        document.change("raise", &[land], |_, entry| entry.location.2 += 100.0);
        stage.follow(&document);
        assert_eq!(stage.world.property(stage.actors_of(post)[0], "Mesh.roughness"), Some(Value::Float(0.6)));
        assert!((place(&stage, post).translation.z - 540.0).abs() < 1.0, "it stands on the ground");
        assert_eq!((stage.problems().count(), stage.actors_of(wrong).len()), (0, 1));
        assert_eq!(stage.usual("StaticMeshActor")["Mesh.mesh"], Value::Text("Cube".to_owned()));

        document.remove("delete", &[hut, land]);
        stage.follow(&document);
        assert_eq!(stage.world.actor_count(), 1, "nobody knows where the post is without its ground");
        assert!(stage.problems_of(post)[0].contains("TerrainActor"));
        document.undo();
        stage.follow(&document);
        assert!(stage.problems().next().is_none() && stage.world.actor_count() == 4);
    }

    #[test]
    fn chosen_things_are_outlined() {
        let (mut stage, document) = stage();
        let (post, land) = (document.find("Post").unwrap().id, document.find("Land").unwrap().id);
        let scene = stage.scene(&[post]);
        assert_eq!(scene.all_meshes().count(), stage.owners().len());
        let outlined: Vec<_> = scene.all_meshes().zip(stage.owners()).filter(|(mesh, _)| mesh.outlined).collect();
        assert_eq!(outlined.len(), 1);
        assert_eq!(stage.entry_of(outlined[0].1), Some(post));
        assert!(stage.scene(&[land]).all_meshes().any(|mesh| mesh.outlined));
    }
}
