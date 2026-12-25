//! Levels that are too big to be there all at once.
//!
//! Actors that are far from the player sleep. They keep their place and
//! everything they know, but have no parts, no bodies and no sounds, and what
//! only they need is not in memory. When the player comes closer, their files
//! are loaded on other threads, and then they are built again.
//!
//! It does what Unreal's World Partition does, only without squares: every
//! actor counts for itself.

use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use ferrum_asset::{Assets, share_out};
use ferrum_core::{Name, Transform, Vec3};
use ferrum_object::Value;
use ferrum_physics::BodyKind;
use serde::Deserialize;

use crate::{
    ActorId, ClassRegistry, Fit, Solids, SpawnError, World,
    components::{Camera, PhysicsConstraintComponent},
    level::Placed,
};

/// How much of a level is there, from its file.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Streaming {
    /// How far from the player actors are there, in cm. Counts from the border
    /// of an actor.
    pub reach: f32,
}

/// Actors fall asleep only this much further away, so that nobody who walks
/// along the border wakes them again and again.
const LOSE_SIGHT: f32 = 1.2;
/// Within this part of the reach, everything has to be there. The game rather
/// stands still for a moment than let anybody fall through the ground.
const CLOSE: f32 = 0.25;
/// How long waking actors may take in one frame.
const BUDGET: Duration = Duration::from_millis(2);
/// Frames between two looks at who is near.
const PAUSE: u64 = 8;
/// Seconds between two looks for content that nobody uses any more.
const CLEANING: f64 = 5.0;

/// What a world knows about streaming.
#[derive(Default)]
pub(crate) struct Stream {
    pub settings: Option<Streaming>,
    pub is_on: bool,
    /// Waits for files, so that every run of the game is the same.
    pub waits: bool,
    /// Somebody else who looks at the world, besides the player.
    pub onlooker: Option<Vec3>,
    /// Those that should wake up.
    queue: Vec<Waiting>,
    /// Where everybody was the last time.
    eyes: Vec<Vec3>,
    /// Actors that a joint holds together, and who has to be awake with them.
    /// Once they are awake, they stay so.
    tied: HashMap<ActorId, Vec<ActorId>>,
    loading: Option<JoinHandle<()>>,
    cleaned: f64,
}

/// The lowest and the highest corner of a box.
type Extent = (Vec3, Vec3);

struct Waiting {
    id: ActorId,
    distance: f32,
    needs: Arc<Needs>,
}

/// What an actor is like, without having it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Needs {
    /// Everything that has to be loaded, as pairs of a kind and a name.
    pub content: BTreeSet<(&'static str, String)>,
    solids: BTreeSet<(String, Fit)>,
    /// The space that it fills, seen from its place and without its scale.
    extent: Option<Extent>,
    /// Falls or walks, so the ground has to be there first.
    moves: bool,
    /// The names of those that a joint of it holds.
    ties: BTreeSet<String>,
    /// Has no parts and so is nowhere in particular, like one that only counts.
    is_placeless: bool,
}

/// What is left of an actor that sleeps.
pub(crate) struct Sleep {
    pub transform: Transform,
    pub parts: Vec<SleepingPart>,
    /// Whether any part is not as it was built.
    pub is_changed: bool,
}

/// What code has done to a part.
pub(crate) struct SleepingPart {
    pub name: String,
    pub transform: Transform,
    pub values: Vec<(Name, Value)>,
}

impl Stream {
    /// Makes sure that the next look around is not left out.
    pub fn look_again(&mut self) {
        self.eyes.clear();
    }
}

impl Sleep {
    pub fn at(transform: Transform) -> Self {
        Self { transform, parts: Vec::new(), is_changed: false }
    }

    pub fn value(&self, part: &str, property: &str) -> Option<&Value> {
        let part = self.parts.iter().find(|other| other.name == part)?;
        part.values.iter().find(|(name, _)| name.as_str() == property).map(|(_, value)| value)
    }
}

/// Finds out what actors are made of, in a world that loads nothing.
pub(crate) struct Probe {
    world: World,
    known: HashMap<String, Result<Arc<Needs>, String>>,
}

impl Probe {
    pub fn new(classes: &ClassRegistry, assets: &Arc<Assets>) -> Self {
        let mut world = World::with_assets(classes.clone(), assets.clone());
        world.is_probe = true;
        world.solids = Arc::new(Solids::wishes(assets.clone()));
        Self { world, known: HashMap::new() }
    }

    /// What an actor needs, and also those that it can bring into the world
    /// later on.
    pub fn needs_of(&mut self, class: &str, properties: &[(String, Value)]) -> Result<Arc<Needs>, String> {
        let key = format!("{class} {properties:?}");
        if let Some(known) = self.known.get(&key) {
            return known.clone();
        }
        let needs = self.look(class, properties).map(Arc::new);
        self.known.insert(key, needs.clone());
        needs
    }

    fn look(&mut self, class: &str, properties: &[(String, Value)]) -> Result<Needs, String> {
        if class.is_empty() {
            return Ok(Needs::default());
        }
        let mut needs = self.make(class, properties)?;
        let mut seen: BTreeSet<String> = [class.to_owned()].into();
        let next = |content: &BTreeSet<(&'static str, String)>, seen: &BTreeSet<String>| {
            let mut classes = content.iter().filter(|(kind, _)| *kind == "class").map(|(_, name)| name);
            classes.find(|name| !seen.contains(*name)).cloned()
        };
        while let Some(class) = next(&needs.content, &seen) {
            if let Ok(other) = self.make(&class, &[]) {
                needs.content.extend(other.content);
                needs.solids.extend(other.solids);
            }
            seen.insert(class);
        }
        Ok(needs)
    }

    fn make(&mut self, class: &str, properties: &[(String, Value)]) -> Result<Needs, String> {
        let world = &mut self.world;
        let id = world.spawn_class(class, "", Transform::IDENTITY, properties).map_err(|error| error.to_string())?;
        let needs = world.needs_of(id, &world.solids.clone());
        world.remove_actor(id);
        Ok(needs)
    }

    /// Measures all of these. That needs the files of their models, at least
    /// until somebody has done it once.
    pub fn measure<'a>(&mut self, actors: impl Iterator<Item = &'a Placed>) {
        let mut unknown = HashMap::new();
        for actor in actors {
            let key = format!("{} {:?}", actor.class, actor.properties);
            if self.known.get(&key).is_some_and(|needs| needs.as_ref().is_ok_and(|needs| needs.extent.is_none())) {
                unknown.insert(key, actor);
            }
        }
        let needs = unknown.keys().filter_map(|key| self.known[key].as_ref().ok());
        let content = needs.flat_map(|needs| &needs.content);
        let meshes: BTreeSet<_> = content.filter(|(kind, _)| *kind == "mesh").map(|(_, name)| name).collect();
        let assets = self.world.assets().clone();
        // Not all of them may fit into memory.
        for some in meshes.into_iter().collect::<Vec<_>>().chunks(64) {
            let are_there = || some.iter().filter(|name| assets.is_loaded("mesh", name)).count();
            let before = are_there();
            share_out(usize::MAX, some, |name| drop(assets.bounds(name)));
            if are_there() > before {
                assets.forget_unused();
                assets.forget_unused();
            }
        }
        let world = &mut self.world;
        for (key, actor) in unknown {
            let id = world.spawn_class(&actor.class, "", Transform::IDENTITY, &actor.properties);
            let Ok(id) = id else { continue };
            if let Some(Ok(needs)) = self.known.get_mut(&key) {
                Arc::make_mut(needs).extent = Some(world.extent(id));
            }
            world.remove_actor(id);
        }
    }
}

/// Loads content and works out shapes, on so many threads.
pub(crate) fn warm(solids: &Solids, threads: usize, needs: &[Arc<Needs>]) {
    let content: BTreeSet<_> = needs.iter().flat_map(|needs| &needs.content).filter(|(k, _)| *k != "class").collect();
    share_out(threads, &content.into_iter().collect::<Vec<_>>(), |(kind, name)| drop(solids.assets.check(kind, name)));
    let shapes: BTreeSet<_> = needs.iter().flat_map(|needs| &needs.solids).collect();
    share_out(threads, &shapes.into_iter().collect::<Vec<_>>(), |(name, fit)| {
        drop(solids.of_model(name, *fit, Vec3::ONE));
    });
}

impl Needs {
    pub fn of(content: BTreeSet<(&'static str, String)>) -> Self {
        Self { content, ..Self::default() }
    }

    /// From the nearest eye to the border of the space that it fills.
    pub fn distance(&self, eyes: &[Vec3], transform: &Transform) -> f32 {
        let (low, high) = self.extent.unwrap_or_default();
        let (a, b) = (low * transform.scale, high * transform.scale);
        let turn = transform.rotation.inverse();
        let distance = |eye: &Vec3| {
            let place = turn * (*eye - transform.translation);
            place.distance(place.clamp(a.min(b), a.max(b)))
        };
        eyes.iter().map(distance).fold(f32::INFINITY, f32::min)
    }

    fn are_there(&self, solids: &Solids) -> bool {
        self.content.iter().all(|(kind, name)| solids.assets.is_loaded(kind, name))
            && self.solids.iter().all(|(name, fit)| solids.has(name, *fit))
    }
}

impl World {
    /// Whether actors that are far from the player are asleep.
    pub fn is_streaming(&self) -> bool {
        self.stream.is_on
    }

    /// For recordings and tests: the game waits for files, so that it is the
    /// same every time. In a window it goes on without them.
    pub fn wait_for_files(&mut self, waits: bool) {
        self.stream.waits = waits;
    }

    /// Waits until everything is there that has to be, now that somebody may
    /// have moved the player.
    pub fn catch_up(&mut self) {
        let waits = std::mem::replace(&mut self.stream.waits, true);
        self.update_streaming();
        self.stream.waits = waits;
    }

    /// Keeps the neighbourhood of a place awake, besides that of the player.
    pub fn look_at_place(&mut self, place: Option<Vec3>) {
        self.stream.onlooker = place;
    }

    pub fn is_asleep(&self, id: ActorId) -> bool {
        self.actors.get(id).is_some_and(|record| record.sleep.is_some())
    }

    /// Makes sure that an actor is there with all its parts, however far away
    /// the player is. It falls asleep again a moment later.
    pub fn wake_up(&mut self, id: ActorId) {
        let Some(sleep) = self.actors.get_mut(id).and_then(|record| record.sleep.take()) else { return };
        // Nobody but the world itself does this, so it is fine at guests as well.
        let is_applying = std::mem::replace(&mut self.company.is_applying, true);
        let mut result = self.build_parts(id, sleep.transform);
        for part in &sleep.parts {
            let Some(component) = self.component_named(id, &part.name) else { continue };
            if component != self.root_component(id) && self.relative_transform(component) != part.transform {
                self.set_relative_transform(component, part.transform);
            }
            for (name, value) in &part.values {
                if self.component_property(component, name.as_str()).as_ref() != Some(value) {
                    result = result.and(self.set_component_property(component, name.as_str(), value));
                }
            }
        }
        let result = result.and_then(|()| self.finish_build(id));
        self.company.is_applying = is_applying;
        if let Err(error) = result {
            ferrum_core::warn!("{}: {error}", self.actor_name(id));
            self.remove_actor(id);
        } else if self.is_playing() {
            self.start_actor(id);
        }
        for other in self.stream.tied.get(&id).cloned().unwrap_or_default() {
            self.wake_up(other);
        }
    }

    /// From now on, whoever sees one of the two sees both.
    pub(crate) fn stay_together(&mut self, actor: ActorId, other: ActorId) {
        if !self.stream.is_on {
            return;
        }
        for (one, two) in [(actor, other), (other, actor)] {
            let tied = self.stream.tied.entry(one).or_default();
            if !tied.contains(&two) {
                tied.push(two);
            }
        }
        for (one, two) in [(actor, other), (other, actor)] {
            if !self.is_asleep(one) {
                self.wake_up(two);
            }
        }
    }

    /// A door without its hinge would fall over, so those of the level that are
    /// tied to each other are never awake alone.
    pub(crate) fn find_ties(&mut self) {
        let tied = self.actors.iter().flat_map(|(id, record)| record.needs.ties.iter().map(move |name| (id, name)));
        let tied: Vec<_> = tied.filter_map(|(id, name)| Some((id, self.find_beside(id, name)?))).collect();
        for (joint, other) in tied {
            self.stay_together(joint, other);
        }
    }

    /// How close the player has to be for an actor to be there, in cm.
    pub fn reach(&self, id: ActorId) -> Option<f32> {
        self.actors.get(id).map(|record| record.reach.unwrap_or(self.usual_reach()))
    }

    /// Whether it does not matter where the player is, such as for the sun or for
    /// one that only counts something.
    pub fn is_present_everywhere(&self, id: ActorId) -> bool {
        let Some(record) = self.actors.get(id) else { return false };
        let is_placeless = match record.sleep {
            Some(_) => record.needs.is_placeless,
            None => record.components.len() == 1 && self.component_class(record.root).is_some_and(is_bare),
        };
        record.reach.is_none() && (is_placeless || record.behavior.as_ref().is_some_and(|actor| actor.is_everywhere()))
    }

    /// Infinity for always, `None` for as usual in this level.
    pub fn set_reach(&mut self, id: ActorId, reach: Option<f32>) {
        if let Some(record) = self.actors.get_mut(id) {
            record.reach = reach;
        }
    }

    fn usual_reach(&self) -> f32 {
        self.stream.settings.as_ref().map_or(f32::INFINITY, |streaming| streaming.reach)
    }

    /// Spawns an actor of the level. If it is far away, it sleeps at first.
    pub(crate) fn spawn_or_rest(&mut self, actor: &Placed, probe: &mut Probe) -> Result<ActorId, String> {
        let text = |error: SpawnError| error.to_string();
        let new = self.classes.create(self.assets(), &actor.class).map_err(text)?;
        let needs = probe.needs_of(&actor.class, &actor.properties)?;
        let is_everywhere = new.is_everywhere() || needs.is_placeless;
        let reach = actor.reach.unwrap_or(if is_everywhere { f32::INFINITY } else { self.usual_reach() });
        let is_near = !self.stream.is_on || needs.distance(&self.eyes(), &actor.transform) <= reach;
        let id = if is_near {
            self.spawn_class(&actor.class, &actor.name, actor.transform, &actor.properties).map_err(text)?
        } else {
            // Mistakes should not wait until the player gets there.
            for (kind, name) in &needs.content {
                match *kind {
                    "class" => drop(self.classes.create(self.assets(), name).map_err(text)?),
                    kind => self.assets().find_kind(kind, name)?,
                }
            }
            self.add_asleep(new, actor).map_err(text)?
        };
        let record = self.actors.get_mut(id).expect("just added");
        (record.reach, record.needs) = (actor.reach, needs);
        Ok(id)
    }

    /// Where the player is, and from where the world is seen.
    pub(crate) fn eyes(&self) -> Vec<Vec3> {
        // Only the host has to look after everybody.
        let pawns = if self.is_guest() { self.player.pawn.into_iter().collect() } else { self.pawns() };
        let mut eyes: Vec<_> = pawns.iter().map(|pawn| self.actor_transform(*pawn).translation).collect();
        if self.player.pawn.is_none() {
            eyes.push(self.player_start(self.player.id).0.translation);
        }
        let has_camera = self.components_of_type::<Camera>().next().is_some();
        eyes.extend(has_camera.then(|| self.camera_view().location));
        eyes.extend(self.stream.onlooker);
        eyes
    }

    /// Wakes who is near, and puts to sleep who is far away.
    pub(crate) fn update_streaming(&mut self) {
        if !self.stream.is_on {
            return;
        }
        let eyes = self.eyes();
        let limit = self.usual_reach() * CLOSE;
        let has_jumped =
            eyes.iter().any(|eye| !self.stream.eyes.iter().any(|before| before.distance(*eye) < limit * 0.5));
        if self.frame() % PAUSE == 1 || has_jumped || self.stream.waits {
            self.look_around(&eyes);
            self.stream.eyes = eyes;
        }
        if !self.stream.queue.is_empty() {
            self.wake_next(if has_jumped || self.stream.waits { f32::INFINITY } else { limit });
        }
        if self.time() - self.stream.cleaned > CLEANING {
            self.stream.cleaned = self.time();
            self.solids.forget_unused();
            self.assets().forget_unused();
        }
    }

    fn look_around(&mut self, eyes: &[Vec3]) {
        let usual = self.usual_reach();
        let pawns = self.pawns();
        let (mut near, mut far) = (Vec::new(), Vec::new());
        for (id, record) in self.actors.iter() {
            if record.doomed || pawns.contains(&id) || self.is_present_everywhere(id) {
                continue;
            }
            if record.sleep.is_none() && self.stream.tied.contains_key(&id) {
                continue;
            }
            let reach = record.reach.unwrap_or(usual);
            let transform = match &record.sleep {
                Some(sleep) => sleep.transform,
                None => self.component_transform(record.root),
            };
            let distance = record.needs.distance(eyes, &transform);
            match &record.sleep {
                Some(_) if distance <= reach => near.push(Waiting { id, distance, needs: record.needs.clone() }),
                None if distance > reach * LOSE_SIGHT => far.push((id, reach)),
                _ => {}
            }
        }
        // Those that fall or walk come after the ground they stand on.
        near.sort_by(|a, b| (a.needs.moves, a.distance).partial_cmp(&(b.needs.moves, b.distance)).unwrap());
        self.stream.queue = near;
        for (id, reach) in far {
            // It may have grown, or never have been measured.
            let extent = self.extent(id);
            let needs = Needs { extent: Some(extent), ..Needs::default() };
            if needs.distance(eyes, &self.actor_transform(id)) > reach * LOSE_SIGHT {
                self.put_to_sleep(id, extent);
            }
        }
    }

    /// Whoever is closer than the limit cannot wait.
    fn wake_next(&mut self, limit: f32) {
        let queue = std::mem::take(&mut self.stream.queue);
        let solids = self.solids.clone();
        let urgent: Vec<_> = queue.iter().filter(|w| w.distance <= limit).map(|w| w.needs.clone()).collect();
        if !urgent.iter().all(|needs| needs.are_there(&solids)) {
            warm(&solids, usize::MAX, &urgent);
        }
        let started = Instant::now();
        let mut wanted = Vec::new();
        let mut is_ground_missing = false;
        for waiting in queue {
            let is_ready = waiting.distance <= limit
                || started.elapsed() < BUDGET
                    && !(waiting.needs.moves && is_ground_missing)
                    && waiting.needs.are_there(&solids);
            if is_ready {
                self.wake_up(waiting.id);
                continue;
            }
            is_ground_missing |= !waiting.needs.moves;
            wanted.push(waiting.needs.clone());
            self.stream.queue.push(waiting);
        }
        wanted.retain(|needs| !needs.are_there(&solids));
        let is_busy = self.stream.loading.as_ref().is_some_and(|loading| !loading.is_finished());
        if !is_busy && !wanted.is_empty() {
            // Most of the processor belongs to the game.
            let threads = thread::available_parallelism().map_or(1, usize::from).div_ceil(4);
            self.stream.loading = Some(thread::spawn(move || warm(&solids, threads, &wanted)));
        }
    }

    /// Takes an actor apart, but remembers what it was like.
    fn put_to_sleep(&mut self, id: ActorId, extent: Extent) {
        let transform = self.actor_transform(id);
        let parts = self.components_of(id).iter().filter_map(|id| self.components.get(*id));
        let parts = parts.map(|part| {
            let object = part.object.as_ref();
            let values = object.iter().flat_map(|object| {
                let properties = object.class().properties.iter();
                properties.map(|property| (property.name.into(), (property.get)(object.as_any(), property.name)))
            });
            SleepingPart { name: part.name.clone(), transform: part.relative, values: values.collect() }
        });
        let parts = parts.collect();
        let is_changed = self.is_any_part_changed(id);
        let mut needs = self.needs_of(id, &Solids::wishes(self.assets().clone()));
        needs.extent = Some(extent);
        let Some(record) = self.actors.get_mut(id) else { return };
        // What it can spawn is only known from before.
        needs.content.extend(record.needs.content.iter().cloned());
        needs.solids.extend(record.needs.solids.iter().cloned());
        record.needs = Arc::new(needs);
        record.sleep = Some(Sleep { transform, parts, is_changed });
        record.is_built = false;
        let components = std::mem::take(&mut record.components);
        self.remove_components(components);
    }

    /// Lets an actor sleep that remembers this from before. If nobody sleeps in
    /// this world, it wakes up at once.
    pub(crate) fn lay_down(&mut self, id: ActorId, sleep: Sleep) {
        if !self.is_asleep(id) {
            let extent = self.extent(id);
            self.put_to_sleep(id, extent);
        }
        if let Some(record) = self.actors.get_mut(id) {
            record.sleep = Some(sleep);
        }
        if !self.stream.is_on {
            self.wake_up(id);
        }
    }

    fn needs_of(&self, id: ActorId, wishes: &Solids) -> Needs {
        let parts = self.components_of(id);
        let mut moves = false;
        let mut ties = BTreeSet::new();
        for part in parts.iter().filter_map(|id| self.components.get(*id)?.object.as_ref()) {
            if let Some(joint) = part.as_any().downcast_ref::<PhysicsConstraintComponent>() {
                let names = [joint.actor1, joint.actor2].map(|name| name.as_str().to_owned());
                ties.extend(names.into_iter().filter(|name| !name.is_empty()));
            }
            let kind = part.collision(Vec3::ONE, wishes).map(|collision| collision.kind);
            moves |= matches!(kind, Some(BodyKind::Dynamic { .. } | BodyKind::Kinematic | BodyKind::Character));
        }
        Needs {
            content: self.content_of(id).into_iter().collect(),
            solids: wishes.take_wishes().into_iter().collect(),
            extent: None,
            moves,
            ties,
            is_placeless: parts.len() == 1 && self.component_class(parts[0]).is_some_and(is_bare),
        }
    }

    /// The box around everything that can be seen or touched of an actor, as
    /// seen from its place and without its own scale.
    pub fn actor_bounds(&self, id: ActorId) -> Option<(Vec3, Vec3)> {
        let place = self.actor_transform(id);
        let mut all: Option<Extent> = None;
        for part in self.components_of(id) {
            let object = self.components.get(*part).and_then(|part| part.object.as_ref());
            let Some((min, max)) = object.and_then(|object| object.bounds(self.assets())) else { continue };
            let transform = self.component_transform(*part).relative_to(&place);
            for corner in 0..8 {
                let pick = |axis: usize| if corner >> axis & 1 == 0 { min[axis] } else { max[axis] };
                let point = transform.transform_point(Vec3::new(pick(0), pick(1), pick(2)));
                let (low, high) = all.unwrap_or((point, point));
                all = Some((low.min(point), high.max(point)));
            }
        }
        all
    }

    /// The same with everything that it does something to, like a lamp to the
    /// walls around it.
    fn extent(&self, id: ActorId) -> Extent {
        let place = self.actor_transform(id);
        let ranges = self.components_of(id).iter().filter_map(|part| {
            let range = self.components.get(*part)?.object.as_ref()?.range();
            let middle = self.component_transform(*part).relative_to(&place).translation;
            Some((middle - range, middle + range))
        });
        let bounds = self.actor_bounds(id);
        ranges.chain(bounds).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))).unwrap_or_default()
    }

    /// The properties of an actor and its parts, also while it sleeps.
    pub(crate) fn values_of(&self, id: ActorId) -> Vec<(String, Value)> {
        let read = |path: String| Some((path.clone(), self.property(id, &path)?));
        let mut values: Vec<_> = self.property_paths(id).into_iter().filter_map(read).collect();
        let Some(record) = self.actors.get(id) else { return values };
        if let Some(sleep) = &record.sleep {
            // One that was never awake is just as the level says.
            if sleep.parts.is_empty() {
                values.extend(record.given.iter().cloned());
            }
            for part in &sleep.parts {
                values.extend(part.values.iter().map(|(name, value)| (format!("{}.{name}", part.name), value.clone())));
            }
        }
        values
    }
}

fn is_bare(class: &ferrum_object::Class) -> bool {
    class.name == "SceneComponent"
}
