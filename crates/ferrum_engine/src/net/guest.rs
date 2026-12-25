//! A computer that takes part in the game of another one.

use std::{
    collections::{BTreeMap, BTreeSet, HashSet, VecDeque},
    net::SocketAddr,
};

use ferrum_core::{Quat, Reader, Rotator, Transform, Vec3, Writer};
use ferrum_net::{Guest, Stage, Wire};
use ferrum_physics::BodyKind;
use ferrum_ui::Part;

use super::{
    INTERVAL, Venue,
    message::{
        Command, FromGuest, FromHost, Heading, Moment, NewField, Own, PlayerCard, Record, Source, pack_commands,
        unpack_time,
    },
    pack::{Layout, Place, Ride, Spot},
};
use crate::{ActionState, ActorId, PlayerController, PlayerInput, World, actor::Share};

/// Takes part in a game that runs on another computer.
pub struct Visit {
    guest: Guest,
    name: String,
    player: u32,
    /// Which level this is, as the host counts them.
    epoch: u8,
    /// Has a world that shows this level.
    is_inside: bool,
    has_arrived: bool,
    messages: VecDeque<FromHost>,
    payloads: VecDeque<Vec<u8>>,
    clock: Clock,
    mirrors: BTreeMap<u32, Mirror>,
    /// What will have to be shown soon, sorted by time.
    changes: VecDeque<(f64, Change)>,
    /// Actors and places in them that may have to be moved in every frame.
    moving: BTreeSet<(u32, usize)>,
    players: Vec<PlayerCard>,
    pawn: OwnPawn,
    /// When commands were sent last.
    sent: f64,
    reported: HashSet<String>,
}

/// How far a visit has come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VisitStage {
    /// The host has not answered yet.
    Calling,
    /// There, but without a pawn, or still without the level.
    Arriving,
    Playing,
    /// The reason is for the player to read.
    Over(String),
}

/// What is known about an actor of the host.
#[derive(Default)]
struct Mirror {
    id: ActorId,
    /// Class and name, for actors that do not come with the level.
    birth: Option<(String, String)>,
    layout: Layout,
    /// The newest values that are shown, by the number of their spot.
    fields: BTreeMap<usize, Vec<u8>>,
    tracks: BTreeMap<usize, Track>,
    jumps: Option<u8>,
    is_asleep: bool,
}

/// Where a part was and will be.
#[derive(Default)]
struct Track {
    /// The first one is the last that has been reached.
    samples: VecDeque<(f64, Place)>,
    /// The one before that.
    before: Option<(f64, Place)>,
}

enum Change {
    Records(Vec<Record>),
    Field(u32, usize, Vec<u8>),
    Gone(Vec<u32>),
    Moment(Moment),
}

/// Tells which moment of the host is shown.
#[derive(Default)]
struct Clock {
    shown: f64,
    /// How far the clock here is ahead of the one of the host, judged by when
    /// its news arrive.
    offset: f64,
    /// How much later or earlier than usual they are, on average.
    jitter: f64,
    is_set: bool,
}

/// The pawn that the player here controls.
#[derive(Default)]
struct OwnPawn {
    /// The last that the host has said about it.
    news: Option<Own>,
    /// The number of the last command that was given.
    last: u32,
    /// The last one that the host has carried out.
    done: u32,
    /// Commands since then, and what came of them. The first one is the last
    /// that the host has done as well.
    past: VecDeque<Past>,
    actions: Vec<ActionState>,
    jumps: u8,
    /// Where the player should look, once there is a pawn.
    view: Option<Rotator>,
    corrections: u64,
}

/// A command, and what the pawn was like after it.
struct Past {
    command: Command,
    actions: Vec<ActionState>,
    after: State,
}

#[derive(Default)]
struct State {
    place: Vec3,
    rotation: Quat,
    ride: Option<Ride>,
    /// All spots, one after another, and where each ends.
    bytes: Vec<u8>,
    ends: Vec<usize>,
}

/// Before all games.
const LONG_AGO: f64 = -1e9;
/// Differences in cm between here and the host that nobody minds.
const CLOSE: f32 = 0.5;
/// Corrections longer than this are not made to look like a movement.
const CUT: f32 = 250.0;
/// How quickly small ones are worked off, per second.
const SETTLE: f32 = 12.0;
/// Seconds that somebody goes on moving of whom there is no news.
const GO_ON: f64 = 0.06;
/// Seconds after which a sound is no longer worth playing.
const TOO_LATE: f64 = 0.5;
/// Most payloads per second.
const SEND_RATE: f64 = 62.0;

impl Visit {
    /// Asks a host to be let in, see [`protocol`](super::protocol).
    pub fn new(wire: impl Wire + 'static, host: SocketAddr, protocol: u64, name: &str) -> Self {
        Self {
            guest: Guest::new(wire, host, protocol, name.as_bytes()),
            name: name.to_owned(),
            player: 0,
            epoch: 0,
            is_inside: false,
            has_arrived: false,
            messages: VecDeque::new(),
            payloads: VecDeque::new(),
            clock: Clock::default(),
            mirrors: BTreeMap::new(),
            changes: VecDeque::new(),
            moving: BTreeSet::new(),
            players: Vec::new(),
            pawn: OwnPawn::default(),
            sent: f64::NEG_INFINITY,
            reported: HashSet::new(),
        }
    }

    pub fn host(&self) -> SocketAddr {
        self.guest.host()
    }

    pub fn stage(&self) -> VisitStage {
        match self.guest.stage() {
            Stage::Over(reason) => VisitStage::Over(reason.clone()),
            Stage::Calling | Stage::Knocking => VisitStage::Calling,
            Stage::Joined if self.has_arrived => VisitStage::Playing,
            Stage::Joined => VisitStage::Arriving,
        }
    }

    /// Seconds that an answer takes, and the share of packets that get lost.
    pub fn quality(&mut self) -> (f64, f64) {
        let connection = self.guest.connection();
        (connection.round_trip(), connection.loss())
    }

    /// Bytes that were sent and received.
    pub fn traffic(&mut self) -> (u64, u64) {
        self.guest.connection().traffic()
    }

    /// How long ago that was at the host what is shown here, in seconds.
    pub fn delay(&self) -> f64 {
        self.clock.delay()
    }

    /// How often something else has come of what the player did than was
    /// expected here.
    pub fn corrections(&self) -> u64 {
        self.pawn.corrections
    }

    pub fn leave(&mut self, now: f64, reason: &str) {
        self.guest.leave(now, reason);
    }

    /// Takes in what the network has brought. Has to be called in every frame.
    /// If this answers with a level, that is where the host is now, and
    /// [`Visit::enter`] has to be next.
    pub fn receive(&mut self, now: f64) -> Option<Venue> {
        self.guest.receive(now);
        if !matches!(self.guest.stage(), Stage::Joined) {
            return None;
        }
        let connection = self.guest.connection();
        connection.receipts();
        let mut level = None;
        while let Some(message) = connection.hear() {
            match FromHost::unpack(&message) {
                Some(FromHost::Level { epoch, player, venue }) => {
                    (self.epoch, self.player, self.is_inside, self.has_arrived) = (epoch, player, false, false);
                    self.messages.clear();
                    level = Some(venue);
                }
                Some(message) => self.messages.push_back(message),
                None => {}
            }
        }
        while let Some(payload) = connection.payload() {
            self.payloads.push_back(payload);
        }
        if !self.is_inside {
            // They are about a level that is not there any more.
            self.payloads.clear();
            if now - self.sent > 0.5 {
                self.sent = now;
                self.guest.send(now, &pack_commands(self.epoch, [].iter()));
            }
        }
        level
    }

    /// Makes a world show what happens at the host. It has to be the level that
    /// the host asked for, and must not have begun yet.
    pub fn enter(&mut self, world: &mut World) {
        world.set_part(Part::Guest, self.player, &self.name);
        for (_, record) in world.actors.iter_mut() {
            record.share.is_foreign = !record.behavior.as_ref().is_some_and(|actor| actor.runs_at_guests());
        }
        // Only the host works out how things fall.
        let bodies = world.components.iter().filter_map(|(id, part)| Some((id, part.body?.1)));
        let falling = bodies.filter(|(_, kind)| matches!(kind, BodyKind::Dynamic { .. }));
        for id in falling.map(|(id, _)| id).collect::<Vec<_>>() {
            world.rebuild_body(id);
        }
        (self.clock, self.pawn) = (Clock::default(), OwnPawn::default());
        self.mirrors.clear();
        self.changes.clear();
        self.moving.clear();
        self.is_inside = true;
        world.begin_play();
        self.guest.connection().say(&FromGuest::Ready(self.epoch).pack());
    }

    /// Moves the world on by some seconds. `now` is the time outside of the game.
    pub fn tick(&mut self, world: &mut World, dt: f32, now: f64) {
        if !self.is_inside {
            return;
        }
        let dt = dt.clamp(0.0, 1.0 / 15.0);
        self.hear(world);
        while let Some(payload) = self.payloads.pop_front() {
            if self.take(world, &payload, now).is_none() {
                self.report("the host sends something that makes no sense".to_owned());
            }
        }
        self.clock.go_on(dt, now);
        world.set_time(self.clock.shown.max(0.0));
        world.company.is_applying = true;
        self.apply(world);
        self.greet_players(world);
        world.company.is_applying = false;
        // Before anything moves on, because the pawn may be standing on it.
        self.correct(world);
        world.company.is_applying = true;
        self.move_all(world);
        world.company.is_applying = false;

        let connection = self.guest.connection();
        let (calls, typed, closed) = world.ui.take_deeds();
        let calls = calls.into_iter().map(FromGuest::Called);
        let typed = typed.into_iter().map(|(name, value)| FromGuest::Typed(name, value));
        for deed in calls.chain(typed).chain(closed.into_iter().map(FromGuest::Closed)) {
            connection.say(&deed.pack());
        }
        let has_played = self.play(world, dt);
        world.go_on(dt);
        if has_played {
            self.note_down(world);
        }
        self.send(now);
    }

    fn report(&mut self, problem: String) {
        if !self.reported.contains(&problem) {
            ferrum_core::warn!("{problem}");
            self.reported.insert(problem);
        }
    }

    // ---- What the host says ----

    fn hear(&mut self, world: &mut World) {
        while let Some(message) = self.messages.pop_front() {
            match message {
                FromHost::Level { .. } => {}
                FromHost::Gone(time, numbers) => self.plan(unpack_time(time), Change::Gone(numbers)),
                FromHost::Moment(time, moment) => self.plan(unpack_time(time), Change::Moment(moment)),
                FromHost::Field(time, number, index, bytes) => {
                    self.plan(unpack_time(time), Change::Field(number, index, bytes));
                }
                FromHost::Values(changed, gone) => {
                    changed.into_iter().for_each(|(name, value)| world.ui.set(&name, value));
                    gone.iter().for_each(|name| world.ui.unset(name));
                }
                FromHost::Shown(widget, true) => world.ui.show_here(&widget),
                FromHost::Shown(widget, false) => world.ui.hide_here(&widget),
                FromHost::Players(players) => self.players = players,
                FromHost::Music(music) => world.music = music,
                FromHost::View(view) => match world.player.pawn {
                    Some(_) => world.player.control_rotation = view,
                    None => self.pawn.view = Some(view),
                },
            }
        }
    }

    fn plan(&mut self, time: f64, change: Change) {
        let at = self.changes.partition_point(|(other, _)| *other <= time);
        self.changes.insert(at, (time, change));
    }

    /// Takes a payload in. `None` if it makes no sense.
    fn take(&mut self, world: &World, payload: &[u8], now: f64) -> Option<()> {
        let input = &mut Reader::new(payload);
        let heading = Heading::unpack(input)?;
        if heading.epoch != self.epoch {
            return Some(());
        }
        let time = unpack_time(heading.time);
        self.clock.hear(time, now);
        let mut records = Vec::new();
        while !input.is_empty() {
            records.push(Record::unpack(input)?);
        }
        for record in &records {
            for field in record.fields.iter().filter(|field| field.is_place) {
                self.remember(world, record.number, field, time)?;
            }
        }
        if let Some(own) = heading.own {
            self.pawn.news = Some(own);
            // For what the player controls, there is no waiting.
            let about_own = |record: &mut Record| record.number == own.number;
            for record in records.extract_if(.., about_own).collect::<Vec<_>>() {
                match self.mirrors.get_mut(&own.number) {
                    Some(mirror) if world.player.pawn == Some(mirror.id) => {
                        let fields = record.fields.into_iter().filter(|field| !field.is_place || field.index > 0);
                        mirror.fields.extend(fields.map(|field| (field.index, field.bytes)));
                    }
                    _ => self.plan(0.0, Change::Records(vec![record])),
                }
            }
        }
        self.plan(time, Change::Records(records));
        Some(())
    }

    /// Notes down where something will be.
    fn remember(&mut self, world: &World, number: u32, field: &NewField, time: f64) -> Option<()> {
        let place = Place::unpack(&mut Reader::new(&field.bytes))?;
        let mirror = self.mirrors.entry(number).or_insert_with(|| Mirror::new(world, number));
        let interval = f64::from(INTERVAL);
        let track = mirror.tracks.entry(field.index).or_default();
        let last = track.samples.back().copied().or_else(|| {
            // It was where the level says.
            world.lay_out(mirror.id, &mut mirror.layout);
            let Spot::Place(part) = mirror.layout.spots.get(field.index)? else { return None };
            Some((LONG_AGO, world.place_of(mirror.id, *part)?))
        });
        if let Some((before, last)) = last {
            let gap = time - before;
            if !field.is_moving && gap > interval * 1.5 || gap > 0.5 {
                // It has rested until now.
                track.samples.push_back((time - interval, last));
            }
        }
        track.samples.push_back((time, place));
        self.moving.insert((number, field.index));
        Some(())
    }

    // ---- What is shown ----

    /// Does everything that has happened by now.
    fn apply(&mut self, world: &mut World) {
        while let Some((time, change)) = self.changes.pop_front_if(|(time, _)| *time <= self.clock.shown) {
            match change {
                Change::Records(records) => {
                    for record in records {
                        let fields = record.fields.into_iter().map(|field| (field.index, field.bytes)).collect();
                        self.update(world, record.number, record.birth, fields);
                    }
                }
                Change::Field(number, index, bytes) => self.update(world, number, None, vec![(index, bytes)]),
                Change::Gone(numbers) => {
                    for number in numbers {
                        let mirror = self.mirrors.remove(&number).unwrap_or_else(|| Mirror::new(world, number));
                        world.destroy(mirror.id);
                    }
                }
                Change::Moment(moment) if self.clock.shown - time < TOO_LATE => self.experience(world, moment),
                Change::Moment(_) => {}
            }
        }
        for mirror in self.mirrors.values_mut() {
            let is_asleep = world.is_asleep(mirror.id);
            if std::mem::replace(&mut mirror.is_asleep, is_asleep) && !is_asleep {
                // It was built again, from what the level says.
                mirror.write(world, mirror.fields.keys().copied().collect(), true);
            }
        }
    }

    fn update(
        &mut self,
        world: &mut World,
        number: u32,
        birth: Option<(String, String)>,
        fields: Vec<(usize, Vec<u8>)>,
    ) {
        let mirror = self.mirrors.entry(number).or_insert_with(|| Mirror::new(world, number));
        if birth.is_some() {
            mirror.birth = birth;
        }
        let new: BTreeSet<_> = fields.iter().map(|(index, _)| *index).collect();
        mirror.fields.extend(fields);
        let problem = if world.actors.get(mirror.id).is_some() {
            mirror.write(world, new, false)
        } else {
            match mirror.create(world, number) {
                Ok(true) => mirror.write(world, mirror.fields.keys().copied().collect(), true),
                Ok(false) => None,
                Err(error) => Some(error),
            }
        };
        if let Some(problem) = problem {
            self.report(problem);
        }
    }

    fn experience(&mut self, world: &mut World, moment: Moment) {
        match moment {
            Moment::Sound { name, source, volume, pitch } => {
                let id = match source {
                    Source::Everywhere => world.play_sound_everywhere(&name),
                    Source::At(place, surface) => world.play_sound_against(&name, place, &surface),
                    Source::On(number, part) => {
                        let id = self.mirrors.get(&number).map_or_else(|| placed(world, number), |mirror| mirror.id);
                        let Some(part) = world.components_of(id).get(part).copied() else { return };
                        world.play_sound_on(&name, part)
                    }
                };
                if let Some(sound) = world.sound_mut(id) {
                    (sound.volume, sound.pitch) = (volume, pitch);
                }
            }
            Moment::Effect(name, transform) => drop(world.spawn_effect(&name, transform)),
        }
    }

    /// Puts everything where it is at the moment that is shown.
    fn move_all(&mut self, world: &mut World) {
        let (shown, pawn) = (self.clock.shown, world.player.pawn);
        let mirrors = &mut self.mirrors;
        self.moving.retain(|(number, index)| {
            let Some(mirror) = mirrors.get_mut(number) else { return false };
            if world.actors.get(mirror.id).is_none() {
                return true;
            }
            world.lay_out(mirror.id, &mut mirror.layout);
            let Some(Spot::Place(part)) = mirror.layout.spots.get(*index).copied() else { return true };
            if part == 0 && pawn == Some(mirror.id) {
                return false;
            }
            let Some(track) = mirror.tracks.get_mut(index) else { return false };
            let Some((transform, jumps, is_over)) = track.at(shown) else { return true };
            if part > 0 {
                if let Some(part) = world.components_of(mirror.id).get(part) {
                    world.set_relative_transform(*part, transform);
                }
            } else if mirror.jumps.replace(jumps).is_some_and(|before| before != jumps) {
                world.teleport(mirror.id, transform);
            } else {
                world.set_actor_transform(mirror.id, transform);
            }
            !is_over
        });
    }

    /// Makes the world know who the other players are.
    fn greet_players(&mut self, world: &mut World) {
        let others = self.players.iter().filter(|card| card.id != self.player);
        let others = others.map(|card| {
            let pawn = self.mirrors.get(&card.pawn).map(|mirror| mirror.id).filter(|id| world.is_alive(*id));
            let control_rotation = pawn.map_or(Rotator::ZERO, |pawn| world.actor_transform(pawn).rotator());
            let player = PlayerController { id: card.id, name: card.name.clone(), pawn, control_rotation };
            (player, PlayerInput::default())
        });
        world.company.others = others.collect();
    }

    // ---- What the player here does ----

    /// Compares what has come of a command here and at the host. If that is not
    /// the same, the host is right, and everything since then is done again.
    fn correct(&mut self, world: &mut World) {
        let Some(own) = self.pawn.news.take() else { return };
        self.pawn.done = own.done;
        let Some(mirror) = self.mirrors.get_mut(&own.number).filter(|mirror| world.is_alive(mirror.id)) else { return };
        let id = mirror.id;
        if world.player.pawn != Some(id) {
            world.adopt(id);
            if let Some(view) = self.pawn.view.take() {
                world.player.control_rotation = view;
            }
            self.pawn.past.clear();
            self.has_arrived = true;
        }
        world.lay_out(id, &mut mirror.layout);
        let pawn = &mut self.pawn;
        while pawn.past.front().is_some_and(|past| past.command.number < own.done) {
            pawn.past.pop_front();
        }
        let then = pawn.past.front().filter(|past| past.command.number == own.done);
        let is_different = |index: &usize, bytes: &[u8], then: &State| {
            // Where it is, is told apart from all others.
            let spot = mirror.layout.spots.get(*index).filter(|spot| **spot != Spot::Place(0));
            spot.is_some_and(|spot| then.spot(*index).is_none_or(|then| !world.is_near(id, *spot, bytes, then)))
        };
        // What it only looks like is taken over without any fuss.
        let is_show = |index: &usize| match mirror.layout.spots.get(*index) {
            Some(Spot::Place(part) | Spot::Of(part, _)) => world.is_show_part(id, *part),
            _ => false,
        };
        let (shows, deeds): (Vec<_>, Vec<_>) = mirror.fields.iter().partition(|(index, _)| is_show(index));
        let is_right = then.is_some_and(|then| {
            own.jumps == pawn.jumps
                && then.after.is_there(&own)
                && !deeds.iter().any(|(index, bytes)| is_different(index, bytes, &then.after))
        });
        let shows =
            shows.into_iter().filter(|(index, bytes)| then.is_none_or(|then| is_different(index, bytes, &then.after)));
        let shows: Vec<_> = shows.map(|(index, bytes)| (mirror.layout.spots[*index], bytes.clone())).collect();
        let deeds: Vec<_> = match is_right {
            true => Vec::new(),
            false => {
                let known = deeds
                    .into_iter()
                    .filter_map(|(index, bytes)| Some((*mirror.layout.spots.get(*index)?, bytes.clone())));
                known.filter(|(spot, _)| *spot != Spot::Place(0)).collect()
            }
        };
        world.company.is_applying = true;
        for (spot, bytes) in shows {
            world.unpack_spot(id, spot, &bytes);
        }
        if is_right {
            world.company.is_applying = false;
            return;
        }
        pawn.corrections += u64::from(then.is_some());

        let drift = world.actors.get(id).map_or(Vec3::ZERO, |record| record.share.drift);
        let before = world.actor_transform(id).translation + drift;
        world.company.is_replaying = true;
        world.hold(id, true);
        let carrier = |ride: &Ride| self.mirrors.get(&ride.number).map_or_else(|| placed(world, ride.number), |m| m.id);
        let place = own.ride.and_then(|ride| world.place_on(carrier(&ride), &ride)).unwrap_or(own.place);
        let scale = world.actor_transform(id).scale;
        let transform = Transform { translation: place, rotation: own.rotation, scale };
        let is_cut = std::mem::replace(&mut pawn.jumps, own.jumps) != own.jumps;
        if is_cut {
            world.teleport(id, transform);
        } else {
            world.set_actor_transform(id, transform);
        }
        for (spot, bytes) in deeds {
            world.unpack_spot(id, spot, &bytes);
        }
        world.company.is_applying = false;

        // This is what it is like after the last command that the host did.
        if pawn.past.front().is_none_or(|past| past.command.number != own.done) {
            let command = Command::numbered(own.done);
            pawn.past.push_front(Past { command, actions: Vec::new(), after: State::default() });
        }
        let aim = world.player.control_rotation;
        let spots = &self.mirrors[&own.number].layout.spots;
        for (index, past) in pawn.past.iter_mut().enumerate() {
            if index > 0 {
                carry_out(world, id, &past.command, &past.actions);
            }
            past.after = State::of(world, id, spots);
        }
        world.player.control_rotation = aim;
        put_actions(world, &pawn.actions);
        world.hold(id, false);
        world.company.is_replaying = false;
        let drift = before - world.actor_transform(id).translation;
        if let Some(record) = world.actors.get_mut(id) {
            record.share.drift = if is_cut || drift.length() > CUT { Vec3::ZERO } else { drift };
        }
        world.tell_of_drift(id);
    }

    /// The pawn does what the player wants, without waiting for the host. False
    /// if there is none.
    fn play(&mut self, world: &mut World, dt: f32) -> bool {
        world.input.update();
        let Some(id) = world.player.pawn.filter(|id| dt > 1e-5 && world.is_alive(*id)) else { return false };
        if let Some(record) = world.actors.get_mut(id) {
            record.share.drift *= (-SETTLE * dt).exp();
        }
        world.tell_of_drift(id);
        let pawn = &mut self.pawn;
        pawn.last += 1;
        let names = world.input.sorted_actions();
        let now = names.iter().map(|name| world.input.state(*name));
        let command = Command::new(pawn.last, dt, world.player.control_rotation, now);
        pawn.actions.resize(names.len(), ActionState::default());
        pawn.actions = command.actions(pawn.actions.iter().copied()).collect();
        carry_out(world, id, &command, &pawn.actions);
        let (place, ride) = (world.actor_transform(id).translation, world.ride_of(id));
        let after = State { place, ride, ..State::default() };
        pawn.past.push_back(Past { command, actions: pawn.actions.clone(), after });
        if pawn.past.len() > 1000 {
            pawn.past.pop_front();
        }
        true
    }

    /// Remembers what has come of the last command.
    fn note_down(&mut self, world: &World) {
        let Some((id, past)) = world.player.pawn.zip(self.pawn.past.back_mut()) else { return };
        let number = world.actors.get(id).map_or(0, |record| record.share.number);
        let spots = self.mirrors.get(&number).map_or(&[][..], |mirror| &mirror.layout.spots);
        let State { place, ride, .. } = past.after;
        past.after = State::of(world, id, spots);
        // By now, what it stands on may have moved on.
        past.after.ride = ride.filter(|_| place == past.after.place);
    }

    /// Tells the host about all commands that it may not have got yet.
    fn send(&mut self, now: f64) {
        if now - self.sent < 1.0 / SEND_RATE - 1e-4 {
            return;
        }
        self.sent = now;
        let room = self.guest.connection().room();
        let new: Vec<_> = self.pawn.past.iter().map(|past| &past.command).collect();
        let mut new = &new[new.partition_point(|command| command.number <= self.pawn.done)..];
        let payload = loop {
            let payload = pack_commands(self.epoch, new.iter().copied());
            if payload.len() <= room {
                break payload;
            }
            new = &new[new.len().div_ceil(4)..];
        };
        self.guest.send(now, &payload);
    }
}

/// The actor of the level with this number.
fn placed(world: &World, number: u32) -> ActorId {
    world.placed.get((number as usize).wrapping_sub(1)).copied().unwrap_or_default()
}

fn put_actions(world: &mut World, actions: &[ActionState]) {
    for (name, action) in world.input.sorted_actions().into_iter().zip(actions) {
        world.input.set_action(name, *action);
    }
}

/// Exactly what the host does with a command.
fn carry_out(world: &mut World, pawn: ActorId, command: &Command, actions: &[ActionState]) {
    put_actions(world, actions);
    world.player.control_rotation = command.view();
    world.play(pawn, command.dt());
}

impl State {
    fn of(world: &World, id: ActorId, spots: &[Spot]) -> Self {
        let transform = world.actor_transform(id);
        let mut out = Writer::default();
        let ends = spots.iter().map(|spot| {
            world.pack_spot(id, *spot, &mut out);
            out.len()
        });
        let ends = ends.collect();
        let (place, rotation, ride) = (transform.translation, transform.rotation, world.ride_of(id));
        Self { place, rotation, ride, bytes: out.bytes, ends }
    }

    fn spot(&self, index: usize) -> Option<&[u8]> {
        let start = if index == 0 { 0 } else { *self.ends.get(index - 1)? };
        self.bytes.get(start..*self.ends.get(index)?)
    }

    /// Whether this is where the host has it.
    fn is_there(&self, own: &Own) -> bool {
        let is_near = match (self.ride, own.ride) {
            // What carries them is not in the same place here and there.
            (Some(a), Some(b)) if (a.number, a.part) == (b.number, b.part) => a.offset.distance(b.offset) < CLOSE,
            _ => self.place.distance(own.place) < CLOSE,
        };
        is_near && self.rotation.angle_between(own.rotation) < 0.05
    }
}

impl Mirror {
    fn new(world: &World, number: u32) -> Self {
        let id = placed(world, number);
        Self { id, is_asleep: world.is_asleep(id), ..Self::default() }
    }

    /// Brings an actor into the world that does not come with the level. False
    /// if something about it is not known yet.
    fn create(&mut self, world: &mut World, number: u32) -> Result<bool, String> {
        let Some((class, name)) = &self.birth else { return Ok(false) };
        let mut actor = world.classes.create(world.assets(), class).map_err(|error| error.to_string())?;
        let own: Vec<_> = actor.class().travelling().map(|(_, field)| field).collect();
        let place = self.fields.get(&own.len()).and_then(|bytes| Place::unpack(&mut Reader::new(bytes)));
        let Some(place) = place.filter(|_| (0..own.len()).all(|index| self.fields.contains_key(&index))) else {
            return Ok(false);
        };
        for (index, field) in own.iter().enumerate() {
            let is_fine = (field.unpack)(actor.as_any_mut(), field.name, &mut Reader::new(&self.fields[&index]));
            if !is_fine {
                return Err(format!("{class}: `{}` makes no sense", field.name));
            }
        }
        let share = Share { number, is_foreign: !actor.runs_at_guests(), ..Share::default() };
        let id = world.construct(name.clone(), actor, place.transform, &[], share);
        self.id = id.map_err(|error| format!("{class}: {error}"))?;
        self.jumps = Some(place.jumps);
        Ok(true)
    }

    /// Makes the actor what the host says about some of its spots. Tells what
    /// is wrong, if anything is.
    fn write(&mut self, world: &mut World, mut spots: BTreeSet<usize>, with_places: bool) -> Option<String> {
        let own = world.class_of(self.id).map_or(0, |class| class.travelling().count());
        if spots.last().is_some_and(|last| *last >= own) {
            world.wake_up(self.id);
            self.is_asleep = false;
        }
        let mut problem = None;
        while let Some(index) = spots.pop_first() {
            world.lay_out(self.id, &mut self.layout);
            let known = self.layout.spots.len();
            // The next spot after all that there are says what the next part is.
            let is_new_part = index == known;
            let spot = match self.layout.spots.get(index) {
                Some(spot) => *spot,
                None if is_new_part => Spot::Part(world.components_of(self.id).len()),
                None => continue,
            };
            if matches!(spot, Spot::Place(_)) && !with_places && self.tracks.contains_key(&index) {
                continue;
            }
            let Some(bytes) = self.fields.get(&index) else { continue };
            if !world.unpack_spot(self.id, spot, bytes) {
                problem = Some(format!("{}: the host says something strange about it", world.actor_name(self.id)));
            } else if is_new_part {
                spots.extend(self.fields.range(index + 1..).map(|(index, _)| *index));
            }
        }
        problem
    }
}

impl Track {
    /// Where it is at some time, how often it has jumped by then, and whether
    /// nothing more is going to happen. `None` as long as that is not known.
    fn at(&mut self, time: f64) -> Option<(Transform, u8, bool)> {
        while self.samples.get(1).is_some_and(|(next, _)| *next <= time) {
            self.before = self.samples.pop_front();
        }
        let (reached, place) = self.samples.front().filter(|(reached, _)| *reached <= time)?;
        if let Some((next, to)) = self.samples.get(1) {
            let share = ((time - reached) / (next - reached)) as f32;
            let transform = if to.jumps == place.jumps { place.towards(to, share) } else { place.transform };
            return Some((transform, place.jumps, false));
        }
        let since = time - reached;
        let transform = match self.before {
            Some((before, from)) if from.jumps == place.jumps && reached - before < 0.2 => {
                from.towards(place, 1.0 + (since.min(GO_ON) / (reached - before)) as f32)
            }
            _ => place.transform,
        };
        Some((transform, place.jumps, since > 0.5))
    }
}

impl Clock {
    /// News from the host have arrived, from when it was so late there.
    fn hear(&mut self, time: f64, now: f64) {
        let offset = now - time;
        if !self.is_set {
            (self.offset, self.is_set) = (offset, true);
            self.shown = time - self.delay();
            return;
        }
        let error = offset - self.offset;
        self.jitter += (error.abs() - self.jitter) * 0.1;
        // Somebody who has just stood still for long is not late, but elsewhere.
        self.offset += error * if error.abs() > 0.5 { 1.0 } else { 0.1 };
    }

    /// How far behind the host to stay, so that the next news are there before
    /// they are needed, even if some get lost or come late.
    fn delay(&self) -> f64 {
        f64::from(INTERVAL) * 2.2 + (self.jitter * 2.5).min(0.3)
    }

    fn go_on(&mut self, dt: f32, now: f64) {
        if !self.is_set {
            return;
        }
        let behind = now - self.offset - self.delay() - self.shown;
        if behind.abs() > 0.3 {
            self.shown += behind;
        } else {
            // Nobody notices if time goes a little faster or slower.
            self.shown += f64::from(dt) * (1.0 + (behind * 2.0).clamp(-0.1, 0.1));
        }
    }
}
