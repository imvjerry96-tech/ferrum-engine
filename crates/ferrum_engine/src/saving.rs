//! Saved games: a world in the middle of a game, written down so that it can go
//! on later as if nothing had happened.
//!
//! The level itself is not in there. It begins as always, and then everybody
//! becomes what they were: actors that are not as the level has them get their
//! places, parts and fields back, others come or go, and timers, errands, music
//! and the interface go on. What is kept of an actor are the fields that are
//! marked with `#[property]`, `#[state]` or `#[saved]`. It gets them after its
//! `begin_play` has run, so whatever that prepares is there as well.
//!
//! Everything goes by name, so that a new version of the game can read what an
//! older one has written.

use std::{
    any::Any,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ptr,
};

use ferrum_core::{Link, Name, Quat, Reader, Rotator, Transform, Vec3, Writer};
use ferrum_object::{Class, Linked, Pack, Value};
use ferrum_physics::Motion;
use ferrum_ui::Data;

use crate::{
    ActorId, ComponentId, Goal, Music, SoundId, SoundPlace, SpawnError, TimerId, World,
    actor::{ActorRecord, Share},
    component::ComponentRecord,
    net::Spot,
    streaming::{Sleep, SleepingPart},
    timer::{Task, Timer},
};

/// Changes when older versions could not read it any more.
const VERSION: u8 = 1;

impl Linked for ActorRecord {
    const LINK: Link = Link::Actor;
}

impl Linked for ComponentRecord {
    const LINK: Link = Link::Part;
}

/// Structs that are written down one field after the other.
macro_rules! packed {
    ($($(#[$note:meta])* struct $name:ident { $($(#[$about:meta])* $field:ident: $ty:ty,)* })*) => {$(
        $(#[$note])*
        #[derive(Default)]
        struct $name {
            $($(#[$about])* $field: $ty,)*
        }

        impl Pack for $name {
            fn pack(&self, out: &mut Writer) {
                $(self.$field.pack(out);)*
            }

            fn unpack(&mut self, input: &mut Reader) -> Option<()> {
                $(self.$field.unpack(input)?;)*
                Some(())
            }
        }
    )*};
}

packed! {
    /// Who and what is mentioned anywhere else. The first of each has the
    /// number 1, and 0 stands for nobody.
    struct Index {
        kinds: Vec<Kind>,
        people: Vec<Who>,
        pieces: Vec<Piece>,
    }

    /// A class with the fields that it had then.
    struct Kind {
        name: String,
        fields: Vec<String>,
    }

    struct Who {
        kind: u32,
        /// Its place in the level. 0 if it did not come with that.
        number: u32,
        name: String,
    }

    /// A part of an actor.
    struct Piece {
        who: u32,
        part: usize,
        name: String,
    }

    struct Saved {
        time: f64,
        frame: u64,
        chance: u64,
        /// The last ones that generated names have got.
        numbers: BTreeMap<String, u32>,
        /// Actors of the level that are gone.
        gone: Vec<Who>,
        /// Those that have begun to play, if the level is so big that not
        /// everybody has.
        begun: Vec<u32>,
        /// Those that are not as the level has them, the oldest first.
        actors: Vec<SavedActor>,
        clocks: Vec<Clocks>,
        walks: Vec<Walk>,
        came_to: Vec<(u32, Vec3)>,
        /// Triggers, and who is in them.
        touching: Vec<(u32, u32)>,
        /// Nobody played at the computer that has saved it.
        is_empty_seat: bool,
        pawn: u32,
        view: Rotator,
        song: String,
        /// Its intensity, volume and seconds for fading.
        music: Vec3,
        last_sound: u64,
        sounds: Vec<SavedSound>,
        /// Effects still going, and short sounds still playing.
        effects: Vec<SavedEffect>,
        brief: Vec<SavedSound>,
        values: Data,
        widgets: Vec<String>,
    }

    struct SavedActor {
        who: u32,
        place: Exact,
        reach: Option<f32>,
        is_transient: bool,
        /// Properties of its parts that it has got from whoever has made it.
        given: Vec<(String, Value)>,
        /// `None` if they are as they were in the beginning.
        fields: Option<Fields>,
        parts: Vec<SavedPart>,
        /// What it remembers of its parts if it is asleep.
        asleep: Option<Vec<Dream>>,
    }

    struct SavedPart {
        number: usize,
        name: String,
        /// Its kind and what it is attached to, if it was added later on.
        added: Option<(u32, usize)>,
        place: Option<Exact>,
        fields: Option<Fields>,
        motion: Option<(Vec3, Vec3, bool)>,
    }

    struct Dream {
        name: String,
        place: Exact,
        values: Vec<(String, Value)>,
    }

    struct Fields {
        kind: u32,
        values: Vec<Packed>,
    }

    /// The timers of an actor, and how many it has ever set.
    struct Clocks {
        who: u32,
        count: u32,
        timers: Vec<Clock>,
    }

    struct Clock {
        number: u32,
        remaining: f32,
        period: Option<f32>,
        /// The message that the actor gets. `None` if it is code.
        message: Option<String>,
    }

    struct Walk {
        who: u32,
        /// `None` if it goes to somebody.
        place: Option<Vec3>,
        other: u32,
        reach: f32,
        follows: bool,
    }

    /// An effect that was set off and was still going when saved.
    struct SavedEffect {
        name: String,
        place: Vec3,
    }

    struct SavedSound {
        number: u64,
        name: String,
        place: Option<Vec3>,
        piece: u32,
        /// Its volume, pitch and variant.
        volume: f32,
        pitch: f32,
        seed: u32,
    }
}

/// A place that is not rounded.
#[derive(Clone, Copy, PartialEq)]
struct Exact(Transform);

impl Default for Exact {
    fn default() -> Self {
        Self(Transform::IDENTITY)
    }
}

impl Pack for Exact {
    fn pack(&self, out: &mut Writer) {
        let Transform { translation, rotation, scale } = self.0;
        translation.pack(out);
        rotation.to_array().iter().for_each(|number| out.f32(*number));
        scale.pack(out);
    }

    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        self.0.translation.unpack(input)?;
        self.0.rotation = Quat::from_xyzw(input.f32()?, input.f32()?, input.f32()?, input.f32()?);
        self.0.scale.unpack(input)
    }
}

/// The value of a field, with handles in it.
#[derive(Default)]
struct Packed(Writer);

impl Pack for Packed {
    fn pack(&self, out: &mut Writer) {
        out.enclose(&self.0);
    }

    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        self.0.bytes = input.block()?.to_vec();
        Some(())
    }
}

fn writer() -> Writer {
    Writer { links: Some(Vec::new()), ..Writer::default() }
}

/// Gives numbers to everybody who is mentioned.
#[derive(Default)]
struct Register {
    index: Index,
    kinds: HashMap<*const Class, u32>,
    people: HashMap<ActorId, u32>,
    pieces: HashMap<ComponentId, u32>,
    timers: HashMap<TimerId, u32>,
}

impl Register {
    fn kind(&mut self, class: &'static Class) -> u32 {
        *self.kinds.entry(ptr::from_ref(class)).or_insert_with(|| {
            let fields = class.fields.iter().map(|field| field.name.to_owned()).collect();
            self.index.kinds.push(Kind { name: class.name.to_owned(), fields });
            self.index.kinds.len() as u32
        })
    }

    fn who(&mut self, world: &World, id: ActorId) -> u32 {
        if let Some(number) = self.people.get(&id) {
            return *number;
        }
        let Some(record) = world.actors.get(id).filter(|_| world.is_worth_saving(id)) else { return 0 };
        let number = if record.share.is_placed { record.share.number } else { 0 };
        let who = Who { kind: self.kind(record.class), number, name: record.name.clone() };
        self.index.people.push(who);
        let number = self.index.people.len() as u32;
        self.people.insert(id, number);
        number
    }

    fn piece(&mut self, world: &World, id: ComponentId) -> u32 {
        if let Some(number) = self.pieces.get(&id) {
            return *number;
        }
        let Some((owner, part)) = world.part_number(id) else { return 0 };
        let who = self.who(world, owner);
        if who == 0 {
            return 0;
        }
        self.index.pieces.push(Piece { who, part, name: world.component_name(id).to_owned() });
        let number = self.index.pieces.len() as u32;
        self.pieces.insert(id, number);
        number
    }

    fn fields(&mut self, class: &'static Class, object: &dyn Any) -> Fields {
        let values = class.fields.iter().map(|field| {
            let mut out = writer();
            (field.pack)(object, field.name, &mut out);
            Packed(out)
        });
        Fields { kind: self.kind(class), values: values.collect() }
    }
}

/// Who and what the numbers stand for in the world that goes on.
#[derive(Default)]
struct Meaning {
    people: Vec<ActorId>,
    pieces: Vec<ComponentId>,
    timers: Vec<TimerId>,
}

/// The entry with this number, if the first one has the number 1.
fn entry<T>(list: &[T], number: u32) -> Option<&T> {
    list.get((number as usize).checked_sub(1)?)
}

fn nth<T: Copy + Default>(list: &[T], number: u32) -> T {
    entry(list, number).copied().unwrap_or_default()
}

impl Index {
    fn class(&self, kind: u32) -> &str {
        entry(&self.kinds, kind).map_or("", |kind| &kind.name)
    }

    fn name(&self, who: u32) -> &str {
        entry(&self.people, who).map_or("somebody", |who| &who.name)
    }
}

impl Meaning {
    fn of(&self, link: Link, number: u64) -> u64 {
        let number = number.try_into().unwrap_or(0);
        match link {
            Link::Actor => nth(&self.people, number).to_bits(),
            Link::Part => nth(&self.pieces, number).to_bits(),
            Link::Timer => nth(&self.timers, number).to_bits(),
        }
    }
}

fn read(bytes: &[u8]) -> Result<(Index, Saved), String> {
    let mut input = Reader::new(bytes);
    match input.u8() {
        Some(VERSION) => {}
        Some(other) if other > VERSION => return Err("the saved game is from a newer version".to_owned()),
        _ => return Err("this is not a saved game".to_owned()),
    }
    let (mut index, mut saved) = (Index::default(), Saved::default());
    let is_whole = index.unpack(&mut input)
        .and_then(|()| saved.unpack(&mut input))
        .is_some()
        && input.is_empty()
        && sane(&saved);
    is_whole.then_some((index, saved)).ok_or_else(|| "the saved game is damaged".to_owned())
}

/// A damaged file can hold a number that is not a place any more: a position
/// too far for the map, or a size that is not a size. Building the world from
/// those makes the map's tile maths overflow, so it is refused before anything
/// is built from it.
fn sane(saved: &Saved) -> bool {
    const FAR: f32 = 1.0e6;
    const BIG: f32 = 1.0e4;
    let near = |place: Vec3| place.x.is_finite() && place.y.is_finite() && place.z.is_finite()
        && place.x.abs() < FAR
        && place.y.abs() < FAR
        && place.z.abs() < FAR;
    let place = |place: Exact| {
        near(place.0.translation)
            && place.0.scale.x.is_finite()
            && place.0.scale.y.is_finite()
            && place.0.scale.z.is_finite()
            && place.0.scale.x > 0.0
            && place.0.scale.y > 0.0
            && place.0.scale.z > 0.0
            && place.0.scale.x.max(place.0.scale.y).max(place.0.scale.z) < BIG
            && place.0.rotation.x.is_finite()
            && place.0.rotation.y.is_finite()
            && place.0.rotation.z.is_finite()
            && place.0.rotation.w.is_finite()
    };
    saved.actors.iter().all(|actor| {
        place(actor.place)
            && actor
                .parts
                .iter()
                .all(|part| part.place.map_or(true, place))
            && actor
                .asleep
                .as_ref()
                .map_or(true, |dreams| dreams.iter().all(|dream| place(dream.place)))
    }) && saved.walks.iter().all(|walk| walk.place.map_or(true, near))
        && saved.came_to.iter().all(|(_, place)| near(*place))
        && saved.sounds.iter().all(|sound| sound.place.map_or(true, near))
}

impl World {
    // ---- Writing ----

    /// Everything about the game at this moment, for [`World::load_game`]. Pawns
    /// of other players are left out, and so is what lasts only for a moment:
    /// sounds that end by themselves and effects that were set off.
    pub fn save_game(&self) -> Vec<u8> {
        let mut register = Register::default();
        let clocks = self.save_clocks(&mut register);
        let mut all: Vec<_> = self.actors.iter().filter(|(id, _)| self.is_worth_saving(*id)).collect();
        all.sort_by_key(|(_, record)| record.nth);
        let changed = all.iter().filter(|(id, _)| self.is_news(*id));
        let actors = changed.map(|(id, record)| self.save_actor(*id, record, &mut register)).collect();
        let begun = all.iter().filter(|(_, record)| self.is_streaming() && record.playing && record.share.is_placed);
        let begun = begun.map(|(id, _)| register.who(self, *id)).collect();
        let gone = self.gone.iter().map(|(number, class, name)| Who {
            kind: register.kind(class),
            number: *number,
            name: name.clone(),
        });
        let gone = gone.collect();
        let mut pairs = |pairs: &mut dyn Iterator<Item = (u64, u64)>| {
            let pairs = pairs
                .map(|(a, b)| (register.who(self, ActorId::from_bits(a)), register.who(self, ActorId::from_bits(b))));
            pairs.filter(|(a, b)| *a > 0 && *b > 0).collect()
        };
        let touching = pairs(&mut self.physics.touching());
        let walks = self.errands().map(|(id, goal, reach, follows)| {
            let (place, other) = match goal {
                Goal::Place(place) => (Some(place), 0),
                Goal::Actor(other) => (None, register.who(self, other)),
            };
            Walk { who: register.who(self, id), place, other, reach, follows }
        });
        let walks = walks.collect();
        let came_to = self.came_to().map(|(id, place)| (register.who(self, id), place)).collect();
        let sounds = self.sounds().iter().filter(|sound| sound.is_endless() && !sound.sound.momentary).map(|sound| {
            let (place, piece) = match sound.place {
                SoundPlace::Everywhere => (None, 0),
                SoundPlace::At(place) => (Some(place), 0),
                SoundPlace::On(part) => (None, register.piece(self, part)),
            };
            let (volume, pitch, seed) = (sound.volume, sound.pitch, sound.seed);
            SavedSound {
                number: sound.id.number(),
                name: sound.name.as_str().to_owned(),
                place,
                piece,
                volume,
                pitch,
                seed,
            }
        });
        let sounds = sounds.collect();
let effects: Vec<SavedEffect> = self
            .actors
            .iter()
            .filter(|(_, record)| !record.doomed && record.effect.is_some())
            .map(|(id, record)| SavedEffect {
                name: record.effect.as_ref().map_or(String::new(), |name| name.as_str().to_owned()),
                place: self.actor_transform(id).translation,
            })
            .collect();
        let brief: Vec<SavedSound> = self
            .sounds()
            .iter()
            .filter(|sound| !sound.is_endless() && !sound.sound.momentary)
            .map(|sound| {
            let (place, piece) = match sound.place {
                SoundPlace::Everywhere => (None, 0),
                SoundPlace::At(place) => (Some(place), 0),
                SoundPlace::On(part) => (None, register.piece(self, part)),
            };
            let (volume, pitch, seed) = (sound.volume, sound.pitch, sound.seed);
            SavedSound {
                number: sound.id.number(),
                name: sound.name.as_str().to_owned(),
                place,
                piece,
                volume,
                pitch,
                seed,
            }
        }).collect();
                let (values, widgets) = self.ui.state();
        let Music { song, intensity, volume, fade } = &self.music;
        let saved = Saved {
            time: self.time,
            frame: self.frame,
            chance: self.chance,
            numbers: self.numbers.iter().map(|(name, number)| (name.clone(), *number)).collect(),
            gone,
            begun,
            actors,
            clocks,
            walks,
            came_to,
            touching,
            is_empty_seat: self.company.is_empty_seat,
            pawn: self.player.pawn.map_or(0, |pawn| register.who(self, pawn)),
            view: self.player.control_rotation,
            song: song.as_str().to_owned(),
            music: Vec3::new(*intensity, *volume, *fade),
            last_sound: self.last_sound(),
            sounds,
            effects,
            brief,
            values,
            widgets,
        };
        let mut rest = writer();
        saved.pack(&mut rest);
        rest.replace_links(|link, bits| match link {
            Link::Actor => register.who(self, ActorId::from_bits(bits)).into(),
            Link::Part => register.piece(self, ComponentId::from_bits(bits)).into(),
            Link::Timer => register.timers.get(&TimerId::from_bits(bits)).copied().unwrap_or_default().into(),
        });
        // Only now everybody is known who is mentioned.
        let mut out = Writer::default();
        out.u8(VERSION);
        register.index.pack(&mut out);
        out.raw(&rest.bytes);
        out.bytes
    }

    /// Whether an actor belongs to the game, and not only to this moment or to
    /// somebody who visits it.
    fn is_worth_saving(&self, id: ActorId) -> bool {
        let Some(record) = self.actors.get(id) else { return false };
        !(record.doomed || record.share.is_local || record.share.is_fleeting || self.is_visitor(id))
    }

    /// Whether an actor is not as the level has it.
    fn is_news(&self, id: ActorId) -> bool {
        let Some(record) = self.actors.get(id) else { return false };
        let is_part_news = || match &record.sleep {
            Some(sleep) => sleep.is_changed,
            None => self.is_any_part_changed(id),
        };
        !record.share.is_placed || self.is_changed(id) || is_part_news()
    }

    fn save_actor(&self, id: ActorId, record: &ActorRecord, register: &mut Register) -> SavedActor {
        let is_new = !record.share.is_placed;
        let behavior = record.behavior.as_deref().filter(|_| is_new || self.is_changed(id));
        let parts = record.components.iter().enumerate();
        SavedActor {
            who: register.who(self, id),
            place: Exact(self.actor_transform(id)),
            reach: record.reach,
            is_transient: record.transient,
            given: if is_new { record.given.clone() } else { Vec::new() },
            fields: behavior.map(|actor| register.fields(actor.class(), actor.as_any())),
            parts: parts.filter_map(|(number, part)| self.save_part(record, number, *part, register)).collect(),
            asleep: record.sleep.as_ref().map(|sleep| sleep.parts.iter().map(Dream::of).collect()),
        }
    }

    fn save_part(
        &self,
        owner: &ActorRecord,
        number: usize,
        id: ComponentId,
        register: &mut Register,
    ) -> Option<SavedPart> {
        let part = self.components.get(id)?;
        let object = part.object.as_deref()?;
        let motion = part.body.and_then(|(body, _)| self.physics.motion(body));
        let is_added = number >= owner.share.parts;
        if !is_added && part.touched == 0 && part.moved == 0 && motion.is_none() {
            return None;
        }
        let parent = || self.part_number(part.parent).map_or(0, |(_, number)| number);
        Some(SavedPart {
            number,
            name: part.name.clone(),
            added: is_added.then(|| (register.kind(object.class()), parent())),
            // Where the root is, is where the actor is.
            place: (number > 0 && (is_added || part.moved > 0)).then_some(Exact(part.relative)),
            fields: (is_added || part.touched > 0).then(|| register.fields(object.class(), object.as_any())),
            motion: motion.map(|motion| (motion.velocity, motion.spin, motion.is_awake)),
        })
    }

    fn save_clocks(&self, register: &mut Register) -> Vec<Clocks> {
        let mut timers: HashMap<ActorId, Vec<(TimerId, &Timer)>> = HashMap::new();
        for (id, timer) in self.timers.iter() {
            timers.entry(timer.owner).or_default().push((id, timer));
        }
        let mut owners: Vec<_> = self.timers.counts().collect();
        owners.sort_unstable();
        let mut all = Vec::new();
        let mut last = 0;
        for (owner, count) in owners {
            let who = register.who(self, owner);
            if who == 0 {
                continue;
            }
            let mut timers = timers.remove(&owner).unwrap_or_default();
            timers.sort_unstable_by_key(|(_, timer)| timer.number);
            let timers = timers.into_iter().map(|(id, timer)| {
                last += 1;
                register.timers.insert(id, last);
                let message = match &timer.task {
                    Task::Message(name) => Some(name.clone()),
                    Task::Call(_) | Task::Busy => None,
                };
                Clock { number: timer.number, remaining: timer.remaining, period: timer.period, message }
            });
            all.push(Clocks { who, count, timers: timers.collect() });
        }
        all
    }

    // ---- Reading ----

    /// Whether [`World::load_game`] can make something of this.
    pub fn check_saved_game(bytes: &[u8]) -> Result<(), String> {
        read(bytes).map(drop)
    }

    /// Goes on with a saved game, in a world with the same level that has just
    /// begun. If the bytes are damaged, nothing changes.
    pub fn load_game(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (index, saved) = read(bytes)?;
        // Those who begin to play now shall know how late it is. What was heard
        // and seen until now belongs to another beginning.
        (self.time, self.frame) = (saved.time, saved.frame);
        self.company.cues.clear();
        let people = index.people.iter().map(|who| self.find_again(who, &index).unwrap_or_default()).collect();
        let mut meaning = Meaning { people, ..Meaning::default() };
        let mut lost = Vec::new();
        for actor in &saved.actors {
            let Some(who) = entry(&index.people, actor.who) else { continue };
            if self.actors.get(nth(&meaning.people, actor.who)).is_some() {
                continue;
            }
            // What the level has no more was taken out of it on purpose.
            let made = if who.number > 0 { Err(None) } else { self.make_again(who, actor, &index).map_err(Some) };
            match made {
                Ok(id) => meaning.people[actor.who as usize - 1] = id,
                Err(problem) => lost.push((who.name.clone(), problem)),
            }
        }
        for who in &saved.begun {
            self.begin_again(nth(&meaning.people, *who));
        }
        for actor in saved.actors.iter().filter(|actor| actor.asleep.is_none()) {
            self.wake_up(nth(&meaning.people, actor.who));
        }
        self.clear_out(&meaning, &saved, &index);
        self.restore_clocks(&saved, &mut meaning, &index);
        self.restore_parts(&saved, &index, &mut meaning, &mut lost);
        for actor in &saved.actors {
            self.restore_actor(actor, &index, &meaning);
        }
        // Everybody is in place.
        self.update_joints();
        self.physics.find_contacts();
        for (id, part) in saved.actors.iter().flat_map(|actor| actor.parts.iter().map(|part| (actor.who, part))) {
            let part_id = self.find_part(nth(&meaning.people, id), part.number, &part.name);
            if let (Some((velocity, spin, is_awake)), Some(part)) = (part.motion, part_id)
                && let Some((body, _)) = self.components.get(part).and_then(|part| part.body)
            {
                self.physics.set_motion(body, Motion { velocity, spin, is_awake });
            }
        }
        let who = |number: u32| nth(&meaning.people, number);
        let walks = saved.walks.iter().map(|walk| {
            let goal = walk.place.map_or(Goal::Actor(who(walk.other)), Goal::Place);
            (who(walk.who), goal, walk.reach, walk.follows)
        });
        let came_to = saved.came_to.iter().map(|(id, place)| (who(*id), *place));
        self.restore_errands(walks.collect(), came_to.collect());
        let touching = saved.touching.iter().map(|(a, b)| (who(*a).to_bits(), who(*b).to_bits()));
        self.physics.set_touching(touching.filter(|(a, b)| *a > 0 && *b > 0));
        self.restore_sounds(&saved, &meaning);
        for effect in &saved.effects {
            self.spawn_effect(&effect.name, Transform::new(effect.place, Rotator::ZERO, Vec3::ONE));
        }
        for sound in &saved.brief {
            let place = sound.place.unwrap_or_else(|| Vec3::ZERO);
            self.play_sound(&sound.name, place);
        }
        let pawn = who(saved.pawn);
        if self.company.is_empty_seat {
            self.destroy(pawn);
        } else if !saved.is_empty_seat {
            if self.is_alive(pawn) {
                self.possess(pawn);
            }
            self.player.control_rotation = saved.view;
        }
        self.gather();
        self.ui.restore(saved.values, &saved.widgets);
        self.chance = saved.chance;
        self.numbers = saved.numbers.into_iter().collect();
        self.stream.look_again();
        self.catch_up();
        if !lost.is_empty() {
            ferrum_core::warn!("not in this version of the game any more: {}", describe(&lost));
        }
        Ok(())
    }

    /// Who is meant, if they are there.
    fn find_again(&self, who: &Who, index: &Index) -> Option<ActorId> {
        let class = index.class(who.kind);
        let is_it =
            |id: &ActorId| self.actor_name(*id) == who.name && self.actor_class(*id) == class && !self.is_visitor(*id);
        entry(&self.placed, who.number).copied().filter(is_it).or_else(|| self.find_actor(&who.name).filter(is_it))
    }

    /// Makes an actor that did not come with the level.
    fn make_again(&mut self, who: &Who, saved: &SavedActor, index: &Index) -> Result<ActorId, SpawnError> {
        let mut actor = self.classes.create(self.assets(), index.class(who.kind))?;
        if let Some(fields) = &saved.fields {
            // What it is made of may depend on them. Whom they mean is said
            // later on, when everybody is there.
            for (field, bytes) in matching(fields, actor.class(), index) {
                let field = &actor.class().fields[field];
                (field.unpack)(actor.as_any_mut(), field.name, &mut Reader::new(bytes));
            }
        }
        self.construct(who.name.clone(), actor, saved.place.0, &saved.given, Share::default())
    }

    /// Whoever had begun to play must not do so again when the player gets
    /// there. What only stands around does not have to wake up for that.
    fn begin_again(&mut self, id: ActorId) {
        let Some(record) = self.actors.get_mut(id).filter(|record| !record.playing) else { return };
        if record.behavior.as_ref().is_some_and(|actor| actor.ticks()) {
            self.wake_up(id);
        } else {
            record.playing = true;
        }
    }

    /// Takes away whoever is not in the saved game, without telling them. Other
    /// players may stay.
    fn clear_out(&mut self, meaning: &Meaning, saved: &Saved, index: &Index) {
        let known: HashSet<_> = meaning.people.iter().copied().collect();
        let mut leaving: BTreeSet<_> = saved.gone.iter().filter_map(|who| self.find_again(who, index)).collect();
        let newcomer = self.player.pawn.filter(|_| saved.is_empty_seat);
        let is_extra = |id: &ActorId, record: &ActorRecord| {
            let may_stay = known.contains(id) || self.is_visitor(*id) || newcomer == Some(*id);
            !record.share.is_placed && !may_stay
        };
        leaving.extend(self.actors.iter().filter(|(id, record)| is_extra(id, record)).map(|(id, _)| id));
        leaving.into_iter().for_each(|id| self.remove_actor(id));
        // Nobody else was about to leave.
        for id in std::mem::take(&mut self.leaving) {
            if let Some(record) = self.actors.get_mut(id) {
                record.doomed = false;
            }
        }
        // Somebody who has just left may have had the same name, or a visitor.
        for (id, record) in meaning.people.iter().filter_map(|id| Some((*id, self.actors.get(*id)?))) {
            self.names.insert(record.name.clone(), id);
        }
    }

    /// `begin_play` has set some timers already. Those keep their code.
    fn restore_clocks(&mut self, saved: &Saved, meaning: &mut Meaning, index: &Index) {
        let clocks: HashMap<_, _> =
            saved.clocks.iter().map(|clocks| (nth(&meaning.people, clocks.who), clocks)).collect();
        let is_over = |timer: &Timer| {
            let clocks = clocks.get(&timer.owner);
            !clocks.is_some_and(|clocks| clocks.timers.iter().any(|clock| clock.number == timer.number))
        };
        self.timers.retain(|timer| !is_over(timer));
        for clocks in &saved.clocks {
            let owner = nth(&meaning.people, clocks.who);
            let is_there = self.actors.get(owner).is_some();
            for clock in &clocks.timers {
                let Clock { number, remaining, period, message } = clock;
                let task = message.clone().map(Task::Message);
                let id = match self.timers.find(owner, *number) {
                    Some(id) => {
                        let timer = self.timers.get_mut(id).expect("just found");
                        (timer.remaining, timer.period) = (*remaining, *period);
                        timer.task = task.unwrap_or_else(|| std::mem::replace(&mut timer.task, Task::Busy));
                        id
                    }
                    None if !is_there => TimerId::default(),
                    None => match task {
                        Some(task) => {
                            let (remaining, period) = (*remaining, *period);
                            self.timers.insert(Timer { owner, number: *number, remaining, period, task })
                        }
                        None => {
                            let name = index.name(clocks.who);
                            ferrum_core::warn!(
                                "{name}: a timer is lost, because code cannot be saved unless `begin_play` sets it \
                                 again; `send_later` can always be saved"
                            );
                            TimerId::default()
                        }
                    },
                };
                meaning.timers.push(id);
            }
            if is_there {
                self.timers.set_count(owner, clocks.count);
            }
        }
    }

    fn find_part(&self, id: ActorId, number: usize, name: &str) -> Option<ComponentId> {
        let there = self.components_of(id).get(number).copied().filter(|part| self.component_name(*part) == name);
        there.or_else(|| self.component_named(id, name))
    }

    /// Adds what actors have got later on, and finds the parts that others mean.
    fn restore_parts(
        &mut self,
        saved: &Saved,
        index: &Index,
        meaning: &mut Meaning,
        lost: &mut Vec<(String, Option<SpawnError>)>,
    ) {
        for actor in &saved.actors {
            let id = nth(&meaning.people, actor.who);
            let is_there = self.actors.get(id).is_some();
            for part in actor.parts.iter().filter(|_| is_there) {
                let Some((kind, parent)) = part.added.filter(|_| self.find_part(id, part.number, &part.name).is_none())
                else {
                    continue;
                };
                let parent = self.components_of(id).get(parent).copied();
                let place = part.place.unwrap_or_default().0;
                if let Err(problem) = self.add_component_of(id, index.class(kind), &part.name, parent, place, &[]) {
                    lost.push((format!("{}.{}", self.actor_name(id), part.name), Some(problem)));
                }
            }
        }
        let find = |piece: &Piece| self.find_part(nth(&meaning.people, piece.who), piece.part, &piece.name);
        meaning.pieces = index.pieces.iter().map(|piece| find(piece).unwrap_or_default()).collect();
    }

    fn restore_actor(&mut self, saved: &SavedActor, index: &Index, meaning: &Meaning) {
        let id = nth(&meaning.people, saved.who);
        let Some(record) = self.actors.get_mut(id) else { return };
        (record.reach, record.transient) = (saved.reach, saved.is_transient);
        if let Some(dreams) = &saved.asleep {
            let sleep =
                Sleep { transform: saved.place.0, parts: dreams.iter().map(Dream::back).collect(), is_changed: true };
            self.lay_down(id, sleep);
        } else {
            let mut has_moved = self.actor_transform(id) != saved.place.0;
            for part in &saved.parts {
                if let (Some(part), Some(Exact(place))) = (self.find_part(id, part.number, &part.name), part.place)
                    && self.relative_transform(part) != place
                {
                    self.set_relative_transform(part, place);
                    has_moved = true;
                }
            }
            if has_moved {
                self.teleport(id, saved.place.0);
            }
        }
        // What was done once is not done again.
        self.hold(id, true);
        if let Some(fields) = &saved.fields {
            self.restore_fields(id, None, fields, index, meaning);
        }
        for part in &saved.parts {
            let number = self.find_part(id, part.number, &part.name).and_then(|part| self.part_number(part));
            if let (Some(fields), Some((_, number))) = (&part.fields, number) {
                self.restore_fields(id, Some(number), fields, index, meaning);
            }
        }
        self.hold(id, false);
    }

    fn restore_fields(&mut self, id: ActorId, part: Option<usize>, saved: &Fields, index: &Index, meaning: &Meaning) {
        let class = match part {
            None => self.class_of(id),
            Some(part) => self.components_of(id).get(part).and_then(|part| self.component_class(*part)),
        };
        let guide = |link, number| meaning.of(link, number);
        for (field, bytes) in class.into_iter().flat_map(|class| matching(saved, class, index)) {
            let spot = part.map_or(Spot::Own(field), |part| Spot::Of(part, field));
            let mut now = writer();
            let is_plain = self.pack_spot(id, spot, &mut now) && now.links.as_ref().is_some_and(Vec::is_empty);
            if is_plain && now.bytes == bytes {
                continue;
            }
            if self.unpack(id, spot, &mut Reader::with_guide(bytes, &guide)).is_none() {
                let field = class.map_or("", |class| class.fields[field].name);
                ferrum_core::warn!("{}: `{field}` of the saved game makes no sense any more", self.actor_name(id));
            } else if let Some(part) = part {
                self.touch(self.components_of(id)[part]);
            }
        }
    }

    fn restore_sounds(&mut self, saved: &Saved, meaning: &Meaning) {
        let [intensity, volume, fade] = saved.music.to_array();
        self.music = Music { song: Name::new(&saved.song), intensity, volume, fade };
        self.forget_sounds(saved.last_sound);
        for sound in &saved.sounds {
            let place = match (sound.place, sound.piece) {
                (Some(place), _) => SoundPlace::At(place),
                (None, 0) => SoundPlace::Everywhere,
                (None, piece) => SoundPlace::On(nth(&meaning.pieces, piece)),
            };
            let id = SoundId::from_number(sound.number);
            self.resume_sound(id, &sound.name, place, (sound.volume, sound.pitch, sound.seed));
        }
    }
}

impl Dream {
    fn of(part: &SleepingPart) -> Self {
        let values = part.values.iter().map(|(name, value)| (name.as_str().to_owned(), value.clone())).collect();
        Self { name: part.name.clone(), place: Exact(part.transform), values }
    }

    fn back(&self) -> SleepingPart {
        let values = self.values.iter().map(|(name, value)| (Name::new(name), value.clone())).collect();
        SleepingPart { name: self.name.clone(), transform: self.place.0, values }
    }
}

/// The fields that a class still has, by their numbers, with what was saved.
fn matching<'a>(saved: &'a Fields, class: &'static Class, index: &'a Index) -> impl Iterator<Item = (usize, &'a [u8])> {
    let then = entry(&index.kinds, saved.kind).map_or(&[][..], |kind| &kind.fields);
    then.iter().zip(&saved.values).enumerate().filter_map(|(number, (name, value))| {
        // Nearly always the class is what it was.
        let is_it = |number: &usize| class.fields.get(*number).is_some_and(|field| field.name == name);
        let number = Some(number).filter(is_it).or_else(|| (0..class.fields.len()).find(is_it))?;
        Some((number, &value.0.bytes[..]))
    })
}

fn describe(lost: &[(String, Option<SpawnError>)]) -> String {
    let some = lost.iter().take(5).map(|(name, problem)| match problem {
        Some(problem) => format!("{name} ({problem})"),
        None => name.clone(),
    });
    let some: Vec<_> = some.collect();
    let more = if lost.len() > some.len() { format!(" and {} more", lost.len() - some.len()) } else { String::new() };
    format!("{}{more}", some.join(", "))
}
