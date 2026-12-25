use std::{
    collections::{BTreeMap, BTreeSet},
    error, fmt,
    fmt::Write as _,
    sync::Arc,
};

use ferrum_asset::Assets;
use ferrum_core::{Rotator, Transform, Vec3};
use ferrum_object::Value;
use ron::extensions::Extensions;
use serde::{Deserialize, Deserializer, de::Error as _};

use crate::{
    ActorId, ClassRegistry, World,
    streaming::{Needs, Probe, Streaming, warm},
};

/// A level as stored on disk: plain text, so it can be reviewed, merged and
/// written by hand or by a tool without opening an editor.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelAsset {
    pub name: String,
    #[serde(default)]
    pub game_mode: GameMode,
    /// For levels that are too big to be there all at once.
    #[serde(default)]
    pub streaming: Option<Streaming>,
    #[serde(default)]
    pub actors: Vec<ActorEntry>,
}

/// Rules of the level.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct GameMode {
    /// Class spawned at the `PlayerStart` for the player. Empty for none.
    pub default_pawn: String,
    /// Anything below this height has fallen out of the world.
    pub kill_z: f32,
    /// The song at the start.
    pub music: String,
    /// Widgets that are there from the start.
    pub hud: Vec<String>,
    /// The widget that the Escape key shows.
    pub menu: String,
    /// Whether the F6 and F7 keys save the game and load it again.
    pub quick_save: bool,
}

impl Default for GameMode {
    fn default() -> Self {
        Self {
            default_pawn: String::new(),
            kill_z: -10_000.0,
            music: String::new(),
            hud: Vec::new(),
            menu: String::new(),
            quick_save: true,
        }
    }
}

impl GameMode {
    /// Everything it names, as pairs of a kind and a name.
    fn content(&self) -> BTreeSet<(&'static str, String)> {
        let widgets = self.hud.iter().chain([&self.menu]).map(|name| ("widget", name.clone()));
        widgets.chain([("sound", self.music.clone())]).filter(|(_, name)| !name.is_empty()).collect()
    }
}

type Triple = (f32, f32, f32);

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ActorEntry {
    /// A class of the game, a script such as `scripts/door.rhai`, or another
    /// level such as `levels/house.ron`, whose actors are put here.
    pub class: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub location: Triple,
    /// Pitch, yaw, roll in degrees.
    #[serde(default)]
    pub rotation: Triple,
    #[serde(default = "unit_scale")]
    pub scale: Triple,
    /// Measures its height from the landscape below, which has to come before
    /// it in the list.
    #[serde(default)]
    pub on_ground: bool,
    /// How close the player has to be for it to be there, in cm, if that is not
    /// as usual in this level. `inf` for always.
    #[serde(default)]
    pub reach: Option<f32>,
    /// Named `property` or `Component.property`, or `Actor.property` and
    /// `Actor.Component.property` for another level.
    #[serde(default, deserialize_with = "values")]
    pub properties: BTreeMap<String, Value>,
}

impl Default for ActorEntry {
    fn default() -> Self {
        Self {
            class: String::new(),
            name: String::new(),
            location: (0.0, 0.0, 0.0),
            rotation: (0.0, 0.0, 0.0),
            scale: unit_scale(),
            on_ground: false,
            reach: None,
            properties: BTreeMap::new(),
        }
    }
}

fn values<'de, D: Deserializer<'de>>(from: D) -> Result<BTreeMap<String, Value>, D::Error> {
    let found = BTreeMap::<String, ron::Value>::deserialize(from)?;
    let convert = |(name, value): (String, ron::Value)| match convert(&value) {
        Some(value) => Ok((name, value)),
        None => Err(D::Error::custom(format!("`{name}` has an unsupported value"))),
    };
    found.into_iter().map(convert).collect()
}

fn unit_scale() -> Triple {
    (1.0, 1.0, 1.0)
}

impl LevelAsset {
    pub fn parse(text: &str) -> Result<Self, LevelError> {
        let options = ron::Options::default().with_default_extension(Extensions::IMPLICIT_SOME);
        options.from_str(text).map_err(|e| LevelError(vec![format!("syntax error at {e}")]))
    }
}

/// Every problem found in a level, not just the first.
#[derive(Debug)]
pub struct LevelError(pub Vec<String>);

impl fmt::Display for LevelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join("\n"))
    }
}

impl error::Error for LevelError {}

impl LevelError {
    /// From pairs of a place and what is wrong there. A problem that many
    /// actors have is told once.
    fn new(problems: Vec<(String, String)>) -> Self {
        let mut found: Vec<(String, Vec<String>)> = Vec::new();
        for (place, problem) in problems {
            match found.iter_mut().find(|(known, _)| *known == problem) {
                Some((_, places)) => places.push(place),
                None => found.push((problem, vec![place])),
            }
        }
        let tell = |(problem, places): (String, Vec<String>)| match &places[..] {
            [first, second, third, _, ..] => {
                format!("{first}, {second}, {third} and {} more: {problem}", places.len() - 3)
            }
            places => format!("{}: {problem}", places.join(", ")),
        };
        Self(found.into_iter().map(tell).collect())
    }
}

/// Another level that was put into this one, like a house that is used often.
#[derive(Clone, Debug)]
pub struct Inset {
    /// Comes before the names of its actors: `House/Door`.
    pub name: String,
    pub file: String,
    pub transform: Transform,
    pub(crate) on_ground: bool,
    pub(crate) reach: Option<f32>,
}

/// An actor of a level, or of one that is put into it, ready to be spawned.
#[derive(Clone)]
pub(crate) struct Placed {
    pub class: String,
    pub name: String,
    pub transform: Transform,
    /// If its height is measured from the ground: where, and the height.
    ground: Option<(Vec3, f32)>,
    pub reach: Option<f32>,
    pub properties: Vec<(String, Value)>,
    pub inset: Option<u32>,
}

/// Levels in levels in levels.
const MAX_DEPTH: usize = 8;

impl LevelAsset {
    /// The files of other levels in it, and of those in them.
    pub fn files(&self, assets: &Assets) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut waiting: Vec<_> = self.inner_files();
        while let Some(file) = waiting.pop() {
            if found.insert(file.clone())
                && let Ok(level) =
                    assets.text(&file).and_then(|text| Self::parse(&text).map_err(|error| error.to_string()))
            {
                waiting.extend(level.inner_files());
            }
        }
        found
    }

    fn inner_files(&self) -> Vec<String> {
        self.actors.iter().filter(|entry| entry.is_level()).map(|entry| entry.class.clone()).collect()
    }
}

impl ActorEntry {
    /// Its name, or else its number.
    pub fn label(&self, index: usize) -> String {
        if self.name.is_empty() { format!("actor {index}") } else { format!("`{}`", self.name) }
    }

    /// Whether it puts another level here instead of one actor.
    pub fn is_level(&self) -> bool {
        self.class.ends_with(".ron")
    }

    /// Its place, or above the ground for things that stand on it.
    pub fn transform(&self) -> Transform {
        let (pitch, yaw, roll) = self.rotation;
        Transform::new(self.location.into(), Rotator::new(pitch, yaw, roll), self.scale.into())
    }

    /// What it puts into the world: one actor, or all those of another level.
    fn unfold(&self, assets: &Assets, depth: usize) -> Result<Vec<Placed>, String> {
        let transform = self.transform();
        let properties: Vec<_> = self.properties.iter().map(|(name, value)| (name.clone(), value.clone())).collect();
        let at = transform.translation;
        if !self.is_level() {
            return Ok(vec![Placed {
                class: self.class.clone(),
                name: self.name.clone(),
                transform,
                ground: self.on_ground.then_some((at, at.z)),
                reach: self.reach,
                properties,
                inset: None,
            }]);
        }
        let file = &self.class;
        if depth >= MAX_DEPTH {
            return Err(format!("{file} contains itself"));
        }
        let level = LevelAsset::parse(&assets.text(file)?).map_err(|error| format!("{file}: {error}"))?;
        let mut inside = Vec::new();
        for (index, entry) in level.actors.iter().enumerate() {
            let problem = |error| format!("{file}: {}: {error}", entry.label(index));
            inside.extend(entry.unfold(assets, depth + 1).map_err(problem)?);
        }
        for (path, value) in properties {
            let found = path.split_once('.').and_then(|(name, property)| {
                Some((inside.iter_mut().find(|actor| actor.name == name)?, property.to_owned()))
            });
            let Some((actor, property)) = found else {
                let known: Vec<_> = inside.iter().map(|actor| actor.name.as_str()).filter(|n| !n.is_empty()).collect();
                return Err(format!("`{path}` names no actor of {file}; it has: {}", known.join(", ")));
            };
            actor.properties.retain(|(name, _)| *name != property);
            actor.properties.push((property, value));
        }
        for actor in &mut inside {
            if !actor.name.is_empty() {
                actor.name = format!("{}/{}", self.name, actor.name);
            }
            actor.transform = actor.transform.then(&transform);
            actor.ground = match actor.ground {
                Some((place, height)) => Some((transform.transform_point(place), height * transform.scale.z)),
                None => self.on_ground.then_some((at, actor.transform.translation.z)),
            };
            actor.reach = actor.reach.or(self.reach);
        }
        Ok(inside)
    }
}

impl World {
    /// If the level has `streaming`, only what is near the player is there.
    pub fn from_level(level: &LevelAsset, classes: ClassRegistry, assets: Arc<Assets>) -> Result<Self, LevelError> {
        Self::build_level(level, classes, assets, level.streaming.is_some())
    }

    /// The same for editors and other tools: everything is there.
    pub fn from_whole_level(
        level: &LevelAsset,
        classes: ClassRegistry,
        assets: Arc<Assets>,
    ) -> Result<Self, LevelError> {
        Self::build_level(level, classes, assets, false)
    }

    fn build_level(
        level: &LevelAsset,
        classes: ClassRegistry,
        assets: Arc<Assets>,
        streams: bool,
    ) -> Result<Self, LevelError> {
        let mut problems = Vec::new();
        let mut waiting = Vec::new();
        for (index, entry) in level.actors.iter().enumerate() {
            match entry.unfold(&assets, 0) {
                Ok(actors) => waiting.push((entry, entry.label(index), actors)),
                Err(problem) => problems.push((entry.label(index), problem)),
            }
        }
        let mut world = Self::with_assets(classes, assets.clone());
        let mut probe = Probe::new(&world.classes, &assets);
        let pawn = &level.game_mode.default_pawn;
        let mut near = vec![Arc::new(Needs::of(level.game_mode.content()))];
        near.extend(probe.needs_of(pawn, &[]));
        let actors = || waiting.iter().flat_map(|(.., actors)| actors);
        // Mistakes will show up again when the actor is spawned.
        actors().for_each(|actor| drop(probe.needs_of(&actor.class, &actor.properties)));
        if streams {
            probe.measure(actors());
        }
        let start = actors().find(|actor| actor.class == "PlayerStart");
        let start = start.map_or(Vec3::ZERO, |actor| actor.transform.translation);
        let usual = level.streaming.as_ref().map_or(f32::INFINITY, |streaming| streaming.reach);
        for actor in actors() {
            let Ok(needs) = probe.needs_of(&actor.class, &actor.properties) else { continue };
            // Heights above the ground are not known yet, so they do not count.
            let eye = start.with_z(actor.transform.translation.z);
            if !streams || needs.distance(&[eye], &actor.transform) <= actor.reach.unwrap_or(usual) {
                near.push(needs);
            }
        }
        warm(&world.solids, usize::MAX, &near);

        world.game_mode = level.game_mode.clone();
        world.music.song = level.game_mode.music.as_str().into();
        world.level_name = level.name.clone();
        world.level_files = level.files(&assets);
        world.stream.settings = level.streaming.clone();
        world.stream.is_on = streams;
        for (entry, label, actors) in waiting {
            let placed = world.put(entry, label, actors, &mut probe, &mut problems);
            world.placed.extend(placed);
        }
        for (index, id) in world.placed.clone().into_iter().enumerate() {
            // Every computer builds the level in the same order.
            let share = &mut world.actors.get_mut(id).expect("just added").share;
            (share.number, share.is_placed) = (index as u32 + 1, true);
            world.forget_touches(id);
        }
        if streams {
            world.find_ties();
        }
        for (kind, name) in level.game_mode.content() {
            if let Err(error) = world.assets().check(kind, &name) {
                problems.push(("game_mode".to_owned(), error));
            }
        }
        if !pawn.is_empty()
            && let Err(error) = world.classes.create(world.assets(), pawn)
        {
            problems.push(("game_mode: default_pawn".to_owned(), error.to_string()));
        }
        if problems.is_empty() { Ok(world) } else { Err(LevelError::new(problems)) }
    }

    /// Spawns what an entry of a level stands for. Problems come with the name
    /// of the actor that has them.
    fn put(
        &mut self,
        entry: &ActorEntry,
        label: String,
        actors: Vec<Placed>,
        probe: &mut Probe,
        problems: &mut Vec<(String, String)>,
    ) -> Vec<ActorId> {
        let mut spawned = Vec::new();
        let inset = entry.is_level().then(|| {
            let on_ground = entry.on_ground;
            let mut transform = entry.transform();
            let height = on_ground.then(|| self.ground_at(transform.translation.x, transform.translation.y));
            transform.translation.z += height.flatten().map_or(0.0, |(height, _)| height);
            let (name, file) = (entry.name.clone(), entry.class.clone());
            self.insets.push(Inset { name, file, transform, on_ground, reach: entry.reach });
            self.insets.len() as u32 - 1
        });
        if entry.is_level() && entry.name.is_empty() {
            problems.push((label, "a level that is put into another one needs a name".to_owned()));
            return spawned;
        }
        for actor in actors {
            let label = match (&inset, actor.name.as_str()) {
                (None, _) => label.clone(),
                (Some(_), "") => format!("{label}: a {}", actor.class),
                (Some(_), name) => format!("`{name}`"),
            };
            if !actor.name.is_empty() && self.find_actor(&actor.name).is_some() {
                problems.push((label, "the name is already used".to_owned()));
                continue;
            }
            match self.spawn_placed(Placed { inset, ..actor }, probe) {
                Ok(id) => spawned.push(id),
                Err(problem) => problems.push((label, problem)),
            }
        }
        spawned
    }

    /// Adds entries to a level that is there as a whole, for editors. Returns
    /// the actors and the problems of each, which may well have both.
    pub fn add_entries(&mut self, entries: &[&ActorEntry]) -> Vec<(Vec<ActorId>, Vec<String>)> {
        let assets = self.assets().clone();
        let mut probe = Probe::new(&self.classes, &assets);
        let unfolded: Vec<_> = entries.iter().map(|entry| entry.unfold(&assets, 0)).collect();
        let actors = unfolded.iter().flatten().flatten();
        let needs = actors.filter_map(|actor| probe.needs_of(&actor.class, &actor.properties).ok());
        warm(&self.solids, usize::MAX, &needs.collect::<Vec<_>>());
        let put = |(entry, actors): (&&ActorEntry, Result<Vec<Placed>, String>)| {
            let mut problems = Vec::new();
            match actors {
                Err(problem) => (Vec::new(), vec![problem]),
                Ok(actors) => {
                    let spawned = self.put(entry, String::new(), actors, &mut probe, &mut problems);
                    let tell = |(place, problem): (String, String)| match place.trim_start_matches(": ") {
                        "" => problem,
                        place => format!("{place}: {problem}"),
                    };
                    (spawned, problems.into_iter().map(tell).collect())
                }
            }
        };
        entries.iter().zip(unfolded).map(put).collect()
    }

    /// Takes actors away at once, without letting them know.
    pub fn remove_actors(&mut self, actors: &[ActorId]) {
        actors.iter().for_each(|id| self.remove_actor(*id));
    }

    /// All content that a level names, as pairs of a kind and a name. Mistakes
    /// in the level are left out.
    pub fn content_of_level(
        level: &LevelAsset,
        classes: &ClassRegistry,
        assets: &Arc<Assets>,
    ) -> BTreeSet<(&'static str, String)> {
        let mut probe = Probe::new(classes, assets);
        let mut content = level.game_mode.content();
        let mut look = |class: &str, properties: &[(String, Value)]| {
            content.extend(probe.needs_of(class, properties).unwrap_or_default().content.iter().cloned());
        };
        look(&level.game_mode.default_pawn, &[]);
        for entry in &level.actors {
            for actor in entry.unfold(assets, 0).unwrap_or_default() {
                look(&actor.class, &actor.properties);
            }
        }
        content
    }

    fn spawn_placed(&mut self, mut actor: Placed, probe: &mut Probe) -> Result<ActorId, String> {
        if let Some((place, height)) = actor.ground {
            let Some((ground, _)) = self.ground_at(place.x, place.y) else {
                let (x, y) = (place.x, place.y);
                return Err(format!("on_ground needs a TerrainActor earlier in the list with ground at ({x}, {y})"));
            };
            actor.transform.translation.z = ground + height;
        }
        let (on_ground, inset) = (actor.ground.is_some(), actor.inset);
        let id = self.spawn_or_rest(&actor, probe)?;
        let record = self.actors.get_mut(id).expect("just added");
        (record.on_ground, record.inset) = (on_ground, inset);
        Ok(id)
    }

    /// Writes the level back to text. Only properties that differ from the
    /// class defaults are stored, so changing a default reaches old levels.
    pub fn save_level(&self) -> String {
        let mut out = format!("(\n    name: {:?},\n", self.level_name);
        let mode = &self.game_mode;
        let _ = write!(out, "    game_mode: (default_pawn: {:?}, kill_z: {:?}", mode.default_pawn, mode.kill_z);
        if !mode.music.is_empty() {
            let _ = write!(out, ", music: {:?}", mode.music);
        }
        if !mode.hud.is_empty() {
            let _ = write!(out, ", hud: {:?}", mode.hud);
        }
        if !mode.menu.is_empty() {
            let _ = write!(out, ", menu: {:?}", mode.menu);
        }
        if !mode.quick_save {
            out.push_str(", quick_save: false");
        }
        out.push_str("),\n");
        if let Some(streaming) = &self.stream.settings {
            let _ = writeln!(out, "    streaming: (reach: {:?}),", streaming.reach);
        }
        out.push_str("    actors: [\n");
        let mut defaults = World::with_assets(self.classes.clone(), self.assets().clone());
        let mut written = BTreeSet::new();
        for (id, record) in self.actors.iter().filter(|(_, r)| !r.transient && !r.doomed) {
            // An inset is one entry, at the place of its first actor.
            if let Some(number) = record.inset {
                if written.insert(number) {
                    self.save_inset(&mut out, number, &mut defaults);
                }
                continue;
            }
            let class = record.class.name;
            let Ok(reference) = defaults.spawn_class(class, "", Transform::IDENTITY, &[]) else { continue };
            let _ = write!(out, "        (class: {class:?}, name: {:?}", record.name);
            self.save_place(&mut out, self.actor_transform(id), record.on_ground, record.reach);
            save_properties(&mut out, self.differences(id, &defaults, reference, ""));
            defaults.remove_actor(reference);
        }
        out.push_str("    ],\n)\n");
        out
    }

    fn save_inset(&self, out: &mut String, number: u32, defaults: &mut World) {
        let inset = &self.insets[number as usize];
        let _ = write!(out, "        (class: {:?}, name: {:?}", inset.file, inset.name);
        self.save_place(out, inset.transform, inset.on_ground, inset.reach);
        // What the level says differently from the file of the inset.
        let entry = ActorEntry { class: inset.file.clone(), name: inset.name.clone(), ..ActorEntry::default() };
        let mut changed = Vec::new();
        for actor in entry.unfold(self.assets(), 0).unwrap_or_default() {
            let Some(id) = self.names.get(&actor.name).copied().filter(|id| self.is_alive(*id)) else { continue };
            let Ok(reference) = defaults.spawn_class(&actor.class, "", Transform::IDENTITY, &actor.properties) else {
                continue;
            };
            let short = actor.name.strip_prefix(&format!("{}/", inset.name)).unwrap_or(&actor.name);
            changed.extend(self.differences(id, defaults, reference, &format!("{short}.")));
            defaults.remove_actor(reference);
        }
        save_properties(out, changed);
    }

    /// Everything about an actor's place that is not as usual.
    fn save_place(&self, out: &mut String, mut transform: Transform, on_ground: bool, reach: Option<f32>) {
        let at = transform.translation;
        if let Some((height, _)) = on_ground.then(|| self.ground_at(at.x, at.y)).flatten() {
            out.push_str(", on_ground: true");
            transform.translation.z -= height;
        }
        if let Some(reach) = reach {
            let _ = write!(out, ", reach: {reach:?}");
        }
        let mut triple = |label: &str, value: Vec3, default: Vec3| {
            if value.distance(default) > 1e-4 {
                let v = value.to_array().map(|x| (x * 1e3).round() / 1e3 + 0.0);
                let _ = write!(out, ", {label}: ({:?}, {:?}, {:?})", v[0], v[1], v[2]);
            }
        };
        let r = transform.rotator();
        triple("location", transform.translation, Vec3::ZERO);
        triple("rotation", Vec3::new(r.pitch, r.yaw, r.roll), Vec3::ZERO);
        triple("scale", transform.scale, Vec3::ONE);
    }

    /// Properties of an actor that are not the same as those of another one.
    fn differences(&self, id: ActorId, others: &World, other: ActorId, prefix: &str) -> Vec<String> {
        let values = self.values_of(id).into_iter();
        let changed = values.filter(|(path, value)| others.property(other, path).as_ref() != Some(value));
        changed.map(|(path, value)| format!("{:?}: {value}", format!("{prefix}{path}"))).collect()
    }

    /// Every property of an actor and its components, as `property` or
    /// `Component.property`.
    pub fn property_paths(&self, id: ActorId) -> Vec<String> {
        let Some(record) = self.actors.get(id) else { return Vec::new() };
        let own = record.class.properties.iter().map(|p| p.name.to_owned());
        let parts = record.components.iter().filter_map(|id| self.components.get(*id)).flat_map(|component| {
            let properties = component.object.as_ref().map_or(&[][..], |o| o.class().properties);
            properties.iter().map(|p| format!("{}.{}", component.name, p.name))
        });
        own.chain(parts).collect()
    }

    /// Other levels that were put into this one.
    pub fn insets(&self) -> &[Inset] {
        &self.insets
    }

    /// The number of the inset that an actor belongs to.
    pub fn inset_of(&self, id: ActorId) -> Option<usize> {
        self.actors.get(id)?.inset.map(|number| number as usize)
    }

    /// Moves an inset with all its actors.
    pub fn move_inset(&mut self, number: usize, transform: Transform) {
        let Some(inset) = self.insets.get_mut(number) else { return };
        let before = std::mem::replace(&mut inset.transform, transform);
        let actors = self.actors.iter().filter(|(_, record)| record.inset == Some(number as u32));
        for id in actors.map(|(id, _)| id).collect::<Vec<_>>() {
            let moved = self.actor_transform(id).relative_to(&before).then(&transform);
            self.teleport(id, moved);
        }
    }

    /// Whether the level was made from this file, besides its own.
    pub fn contains_level(&self, file: &str) -> bool {
        self.level_files.contains(file)
    }
}

fn save_properties(out: &mut String, changed: Vec<String>) {
    if !changed.is_empty() {
        let _ = write!(out, ", properties: {{{}}}", changed.join(", "));
    }
    out.push_str("),\n");
}

fn convert(value: &ron::Value) -> Option<Value> {
    Some(match value {
        ron::Value::Bool(v) => Value::Bool(*v),
        ron::Value::String(v) => Value::Text(v.clone()),
        ron::Value::Number(v) => number(*v),
        ron::Value::Seq(items) => {
            let [x, y, z] = items.as_slice() else { return None };
            let axis = |v: &ron::Value| match v {
                ron::Value::Number(n) => Some(n.into_f64() as f32),
                _ => None,
            };
            Value::Vector(Vec3::new(axis(x)?, axis(y)?, axis(z)?))
        }
        _ => return None,
    })
}

fn number(value: ron::Number) -> Value {
    match value {
        ron::Number::F32(_) | ron::Number::F64(_) => Value::Float(value.into_f64()),
        // Integers are at most 64 bits wide here, and exact in f64 up to 2^53.
        _ => Value::Int(value.into_f64() as i64),
    }
}
