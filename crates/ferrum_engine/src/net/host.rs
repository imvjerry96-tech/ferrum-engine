//! The computer that the game runs on.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque, btree_map::Entry},
    net::SocketAddr,
};

use ferrum_core::{Rotator, Vec3, Writer};
use ferrum_net::{Event, GuestId, Host, Wire};
use ferrum_ui::{Data, Part};

use super::{
    INTERVAL, Venue,
    message::{
        Command, FIELD_HEADER, FromGuest, FromHost, Heading, Moment, Own, PlayerCard, Record, Source, pack_time,
        unpack_commands,
    },
    pack::{Layout, Ride, Spot},
};
use crate::{ActionState, ActorId, Music, SoundPlace, World, players::Audience, players::Cue};

/// Runs a game that others take part in.
pub struct Hosting {
    host: Host,
    name: String,
    /// Nobody plays at this computer.
    is_serving: bool,
    /// Which level this is, counted from the first.
    epoch: u8,
    venue: Venue,
    visitors: Vec<Visitor>,
    last_player: u32,
    /// Everything that is not as in the level, by its number.
    subjects: BTreeMap<u32, Subject>,
    /// Actors of the level that are no more.
    gone: BTreeSet<u32>,
    /// Everybody who went since the last look.
    just_gone: Vec<u32>,
    last_number: u32,
    /// Number of the last look at the world, and the frame it was in.
    look: u32,
    looked: u64,
    /// Seconds until the next one.
    due: f32,
}

/// An actor that guests have to be told about.
struct Subject {
    id: ActorId,
    /// Class and name, for actors that do not come with the level.
    birth: Option<(String, String)>,
    layout: Layout,
    slots: Vec<Slot>,
    /// The last look at which any of it was new.
    newest: u32,
}

/// What a spot is like now.
#[derive(Default)]
struct Slot {
    bytes: Vec<u8>,
    /// The look at which that was new. 0 if it is as in the level.
    changed: u32,
    /// It was new at the look before, too.
    is_moving: bool,
    /// The end of a movement was told.
    has_rested: bool,
}

/// Somebody who plays along.
struct Visitor {
    guest: GuestId,
    player: u32,
    name: String,
    /// Has loaded the level.
    is_ready: bool,
    /// The look up to which everything has been sent and nothing got lost.
    complete: Option<u32>,
    has_pawn: bool,
    known: HashMap<u32, Known>,
    /// Payloads that may or may not have arrived.
    flights: VecDeque<Flight>,
    /// The pawn, and the looks whose values of its spots have arrived for sure.
    pawn: u32,
    arrived: HashMap<usize, u32>,
    commands: VecDeque<Command>,
    /// Buttons that the player has pressed, for the next command.
    calls: Vec<String>,
    /// Numbers of the newest command that came, and of the last one done.
    heard: u32,
    done: u32,
    /// How much time the pawn may use up.
    credit: f32,
    silence: f32,
    pace: Pace,
    /// Where the player looked after the last command.
    aim: Rotator,
    /// Where the pawn was then, and what it stood on.
    ride: Option<(Vec3, Ride)>,
    values: Data,
    players: Vec<PlayerCard>,
    music: Option<Music>,
}

/// Finds out how many commands have to be kept waiting, so that a pawn moves
/// evenly although they come unevenly.
struct Pace {
    /// The least that was waiting since the window began, in seconds.
    lowest: f32,
    window: f32,
    /// Seconds too many.
    spare: f32,
}

/// What a guest knows about an actor.
#[derive(Default)]
struct Known {
    /// It has certainly heard of it.
    is_known: bool,
    /// For each spot the look whose value was sent last.
    sent: Vec<u32>,
    /// The look up to which everything was sent.
    complete: u32,
}

struct Flight {
    packet: u32,
    look: u32,
    /// Numbers of actors and spots.
    spots: Vec<(u32, u16)>,
    births: Vec<u32>,
}

/// Most guests at the same time.
const MOST_GUESTS: usize = 15;
/// Values longer than this travel alone.
const LONG: usize = 600;
/// Seconds after which a pawn whose player says nothing is let go.
const PATIENCE: f32 = 0.3;
/// Commands that may wait.
const MOST_COMMANDS: usize = 240;
/// Out of reach is only what is this much further away.
const LOSE_SIGHT: f32 = 1.2;

impl Hosting {
    /// Lets a relay know that the host is here, so a guest behind a router
    /// that the host cannot answer can still be reached through it.
    pub fn announce_via(&mut self, address: SocketAddr) {
        self.host.via(address);
    }

    /// Waits for guests who run the same program, see [`protocol`](super::protocol).
    pub fn new(wire: impl Wire + 'static, protocol: u64, name: &str) -> Self {
        Self {
            host: Host::new(wire, protocol, MOST_GUESTS),
            name: name.to_owned(),
            is_serving: false,
            epoch: 0,
            venue: Venue::default(),
            visitors: Vec::new(),
            last_player: 0,
            subjects: BTreeMap::new(),
            gone: BTreeSet::new(),
            just_gone: Vec::new(),
            last_number: 0,
            look: 0,
            looked: 0,
            due: 0.0,
        }
    }

    /// The same, but nobody plays at this computer.
    pub fn without_player(self) -> Self {
        Self { is_serving: true, ..self }
    }

    pub fn address(&self) -> SocketAddr {
        self.host.address()
    }

    /// Names of the guests, and how many seconds an answer of theirs takes.
    pub fn guests(&mut self) -> Vec<(String, f64)> {
        let host = &mut self.host;
        let mut guest = |visitor: &Visitor| Some((visitor.title(), host.connection(visitor.guest)?.round_trip()));
        self.visitors.iter().filter_map(&mut guest).collect()
    }

    /// Bytes that were sent and received.
    pub fn traffic(&mut self) -> (u64, u64) {
        let host = &mut self.host;
        let all = self.visitors.iter().filter_map(|visitor| Some(host.connection(visitor.guest)?.traffic()));
        all.fold((0, 0), |(a, b), (c, d)| (a + c, b + d))
    }

    /// Takes everybody to a level: when hosting begins, and whenever the host
    /// goes to another one. The game in it may already be running, or begins
    /// now.
    pub fn enter(&mut self, world: &mut World, venue: Venue) {
        world.company.is_empty_seat = self.is_serving;
        world.set_part(Part::Host, 0, &self.name);
        if self.is_serving
            && let Some(pawn) = world.player.pawn.take()
        {
            world.destroy(pawn);
        }
        for (_, record) in world.actors.iter_mut() {
            if !record.share.is_placed {
                record.share.number = 0;
            }
        }
        self.epoch = self.epoch.wrapping_add(1);
        self.venue = venue;
        self.subjects.clear();
        self.gone.clear();
        self.last_number = world.placed.len() as u32;
        (self.look, self.looked, self.due) = (0, 0, 0.0);
        for visitor in &mut self.visitors {
            *visitor = Visitor::new(visitor.guest, visitor.player, std::mem::take(&mut visitor.name));
            say_level(&mut self.host, visitor, self.epoch, &self.venue);
        }
        world.begin_play();
    }

    /// Sends all guests away, and goes on alone.
    pub fn close(&mut self, world: &mut World, now: f64, reason: &str) {
        self.host.close(now, reason);
        for visitor in std::mem::take(&mut self.visitors) {
            world.remove_player(visitor.player);
        }
        world.set_part(Part::Alone, 0, "");
    }

    /// Moves the world on by some seconds, with everybody in it. `now` is the
    /// time outside of the game.
    pub fn tick(&mut self, world: &mut World, dt: f32, now: f64) {
        self.receive(world, now);
        for visitor in &mut self.visitors {
            visitor.play(world, dt);
        }
        world.tick(dt);
        self.due -= dt;
        if self.due <= 0.0 {
            self.due = (self.due + INTERVAL).max(0.0);
            self.look_around(world);
            self.tell(world, now);
        }
    }

    // ---- What guests say ----

    fn receive(&mut self, world: &mut World, now: f64) {
        for event in self.host.receive(now) {
            match event {
                Event::Joined(guest, greeting) => {
                    self.last_player += 1;
                    let visitor = Visitor::new(guest, self.last_player, name_from(&greeting));
                    ferrum_core::note!("{} has joined", visitor.title());
                    say_level(&mut self.host, &visitor, self.epoch, &self.venue);
                    self.visitors.push(visitor);
                }
                Event::Left(guest, reason) => {
                    let Some(at) = self.visitors.iter().position(|visitor| visitor.guest == guest) else { continue };
                    let visitor = self.visitors.remove(at);
                    ferrum_core::note!("{} has left: {reason}", visitor.title());
                    world.remove_player(visitor.player);
                }
            }
        }
        for visitor in &mut self.visitors {
            let Some(connection) = self.host.connection(visitor.guest) else { continue };
            for (packet, has_arrived) in connection.receipts() {
                visitor.settle(packet, has_arrived);
            }
            while let Some(message) = connection.hear() {
                match FromGuest::unpack(&message) {
                    Some(FromGuest::Ready(epoch)) if epoch == self.epoch => {
                        visitor.is_ready = true;
                        let gone = self.gone.iter().copied().collect();
                        connection.say(&FromHost::Gone(0, gone).pack());
                        for widget in world.ui.shown_to_all() {
                            connection.say(&FromHost::Shown(widget.to_owned(), true).pack());
                        }
                    }
                    Some(FromGuest::Called(name)) => visitor.calls.push(name),
                    Some(FromGuest::Typed(name, value)) => world.ui.set_from(visitor.player, &name, value),
                    Some(FromGuest::Closed(widget)) => world.ui.closed_by(visitor.player, &widget),
                    Some(FromGuest::Ready(_)) | None => {}
                }
            }
            while let Some(payload) = connection.payload() {
                let Some((epoch, commands)) = unpack_commands(&payload) else { continue };
                if epoch != self.epoch || !visitor.is_ready {
                    continue;
                }
                for command in commands.into_iter().filter(|command| command.dt() > 0.0) {
                    if command.number > visitor.heard {
                        visitor.heard = command.number;
                        visitor.commands.push_back(command);
                    }
                }
                let too_many = visitor.commands.len().saturating_sub(MOST_COMMANDS);
                visitor.commands.drain(..too_many);
            }
        }
    }

    // ---- What has changed ----

    fn look_around(&mut self, world: &mut World) {
        self.look += 1;
        let new = world.actors.iter().filter(|(_, record)| {
            let share = &record.share;
            share.number == 0 && !share.is_local && !record.doomed
        });
        for id in new.map(|(id, _)| id).collect::<Vec<_>>() {
            self.last_number += 1;
            world.actors.get_mut(id).expect("just found").share.number = self.last_number;
        }
        let is_here = |id: ActorId, number: u32| {
            world.actors.get(id).is_some_and(|record| !record.doomed && record.share.number == number)
        };
        self.just_gone.clear();
        for (index, id) in world.placed.iter().enumerate() {
            let number = index as u32 + 1;
            if !is_here(*id, number) && self.gone.insert(number) {
                self.just_gone.push(number);
            }
        }
        let placed = world.placed.len() as u32;
        let just_gone = &mut self.just_gone;
        self.subjects.retain(|number, subject| {
            let is_here = is_here(subject.id, *number);
            if !is_here && *number > placed {
                just_gone.push(*number);
            }
            is_here
        });
        for (id, record) in world.actors.iter() {
            let share = &record.share;
            if share.number == 0 || record.doomed {
                continue;
            }
            let has_new_parts = || {
                let mut parts = record.components.iter().filter_map(|id| world.components.get(*id));
                parts.any(|part| part.touched > 0 || part.moved > 0)
            };
            let subject = match self.subjects.entry(share.number) {
                Entry::Occupied(subject) => subject.into_mut(),
                Entry::Vacant(place) => {
                    // Those that are asleep hardly ever change.
                    let is_due = record.sleep.is_none() || share.number % 8 == self.look % 8;
                    if share.is_placed && !(is_due && (has_new_parts() || world.is_changed(id))) {
                        continue;
                    }
                    let birth = (!share.is_placed).then(|| (record.class.name.to_owned(), record.name.clone()));
                    place.insert(Subject { id, birth, layout: Layout::default(), slots: Vec::new(), newest: 0 })
                }
            };
            subject.look(world, self.look, self.looked);
        }
        self.looked = world.frame() + 1;
    }

    // ---- What the host says ----

    fn tell(&mut self, world: &mut World, now: f64) {
        let moments = moments(world);
        let news = world.ui.take_news();
        let players: Vec<_> = world.players().into_iter().map(|player| card(world, player)).collect();
        let time = pack_time(world.time());
        let placed = world.placed.len() as u32;
        let mut newcomers = Vec::new();
        for visitor in &mut self.visitors {
            if !visitor.is_ready {
                // This is how they learn where to go.
                self.host.send(now, visitor.guest, &[]);
                continue;
            }
            let Some(connection) = self.host.connection(visitor.guest) else { continue };
            let mut say = |message: FromHost| connection.say(&message.pack());
            let known = &mut visitor.known;
            let gone = self.just_gone.iter().filter(|number| known.remove(number).is_some() || **number <= placed);
            let gone: Vec<_> = gone.copied().collect();
            if !gone.is_empty() {
                say(FromHost::Gone(time, gone));
            }
            for (time, audience, moment) in &moments {
                if *audience != Audience::Except(visitor.player) {
                    say(FromHost::Moment(*time, moment.clone()));
                }
            }
            for news in news.iter().filter(|news| news.player.is_none_or(|player| player == visitor.player)) {
                say(FromHost::Shown(news.widget.clone(), news.is_shown));
            }
            if visitor.players != players {
                visitor.players.clone_from(&players);
                say(FromHost::Players(players.clone()));
            }
            if visitor.music.as_ref() != Some(&world.music) {
                visitor.music = Some(world.music.clone());
                say(FromHost::Music(world.music.clone()));
            }
            if self.look % 3 == 1 {
                let values = world.ui.values_for(visitor.player);
                let changed = values.iter().filter(|(name, value)| visitor.values.get(*name) != Some(value));
                let changed: Data = changed.map(|(name, value)| (name.clone(), value.clone())).collect();
                let gone = visitor.values.keys().filter(|name| !values.contains_key(*name));
                let gone: Vec<_> = gone.cloned().collect();
                if !changed.is_empty() || !gone.is_empty() {
                    visitor.values = values;
                    say(FromHost::Values(changed, gone));
                }
            }
            if visitor.has_pawn
                && let Some((player, _)) = world.other(visitor.player)
                && player.control_rotation != visitor.aim
            {
                visitor.aim = player.control_rotation;
                say(FromHost::View(visitor.aim));
            }
            if visitor.send(&mut self.host, &self.subjects, world, self.look, self.epoch, now) {
                visitor.complete.get_or_insert(self.look);
            }
            if !visitor.has_pawn && visitor.knows_enough() {
                newcomers.push(visitor.player);
            }
        }
        // Nobody comes into the world before they can see what it is like.
        for visitor in self.visitors.iter_mut().filter(|visitor| newcomers.contains(&visitor.player)) {
            visitor.has_pawn = true;
            world.add_player(visitor.player, &visitor.name);
        }
    }
}

fn say_level(host: &mut Host, visitor: &Visitor, epoch: u8, venue: &Venue) {
    if let Some(connection) = host.connection(visitor.guest) {
        connection.say(&FromHost::Level { epoch, player: visitor.player, venue: venue.clone() }.pack());
    }
}

/// What somebody wants to be called, without anything that is no letter.
fn name_from(greeting: &[u8]) -> String {
    let name: String = String::from_utf8_lossy(greeting).chars().filter(|c| !c.is_control()).take(24).collect();
    name.trim().to_owned()
}

fn card(world: &World, player: &crate::PlayerController) -> PlayerCard {
    let pawn = player.pawn.and_then(|pawn| world.actors.get(pawn)).map_or(0, |record| record.share.number);
    PlayerCard { id: player.id, name: player.name.clone(), pawn }
}

/// Sounds and effects since the last look, in words that guests understand.
fn moments(world: &mut World) -> Vec<(u32, Audience, Moment)> {
    let cues = std::mem::take(&mut world.company.cues);
    let translate = |(time, audience, cue): (f64, Audience, Cue)| {
        let moment = match cue {
            Cue::Effect { name, place } => Moment::Effect(name, place),
            Cue::Sound { id, name, place, surface } => {
                let source = match place {
                    SoundPlace::Everywhere => Source::Everywhere,
                    SoundPlace::At(place) => Source::At(place, surface),
                    SoundPlace::On(component) => {
                        let (owner, part) = world.part_number(component)?;
                        Source::On(world.actors.get(owner)?.share.number, part)
                    }
                };
                // Whoever started it may have changed it right away.
                let (volume, pitch) = world.sound_mut(id).map_or((0.0, 1.0), |sound| (sound.volume, sound.pitch));
                Moment::Sound { name, source, volume, pitch }
            }
        };
        Some((pack_time(time), audience, moment))
    };
    cues.into_iter().filter_map(translate).collect()
}

impl Subject {
    /// Finds out what is new since the look before, which was in the frame
    /// `looked`.
    fn look(&mut self, world: &World, now: u32, looked: u64) {
        let Some(record) = world.actors.get(self.id) else { return };
        world.lay_out(self.id, &mut self.layout);
        self.slots.resize_with(self.layout.spots.len(), Slot::default);
        let part = |part: usize| record.components.get(part).and_then(|id| world.components.get(*id));
        let is_changed = self.birth.is_some() || world.is_changed(self.id);
        let mut out = Writer::default();
        for (spot, slot) in self.layout.spots.iter().zip(&mut self.slots) {
            let is_first = slot.changed == 0;
            let may_be_new = match *spot {
                Spot::Own(_) => is_changed || !is_first,
                Spot::Part(_) => is_first,
                Spot::Place(0) if is_first && self.birth.is_some() => true,
                Spot::Place(number) => part(number).is_some_and(|p| p.moved > 0 && (is_first || p.moved >= looked)),
                Spot::Of(number, _) => part(number).is_some_and(|p| p.touched > 0 && (is_first || p.touched >= looked)),
            };
            if may_be_new {
                out.bytes.clear();
                if world.pack_spot(self.id, *spot, &mut out) && (is_first || out.bytes != slot.bytes) {
                    slot.bytes.clone_from(&out.bytes);
                    slot.is_moving = !is_first && slot.changed + 1 == now;
                    (slot.changed, slot.has_rested, self.newest) = (now, false, now);
                    continue;
                }
            }
            // The end of a movement is told twice. Otherwise it could look as if
            // the last step was still going on.
            if matches!(spot, Spot::Place(_)) && !is_first && slot.changed + 1 == now && !slot.has_rested {
                (slot.changed, slot.is_moving, slot.has_rested, self.newest) = (now, true, true, now);
            }
        }
    }
}

impl Visitor {
    fn new(guest: GuestId, player: u32, name: String) -> Self {
        Self {
            guest,
            player,
            name,
            is_ready: false,
            complete: None,
            has_pawn: false,
            known: HashMap::new(),
            flights: VecDeque::new(),
            pawn: 0,
            arrived: HashMap::new(),
            commands: VecDeque::new(),
            calls: Vec::new(),
            heard: 0,
            done: 0,
            credit: 0.0,
            silence: 0.0,
            pace: Pace { lowest: f32::INFINITY, window: 0.0, spare: 0.0 },
            aim: Rotator::ZERO,
            ride: None,
            values: Data::new(),
            players: Vec::new(),
            music: None,
        }
    }

    /// Learns what became of a payload.
    fn settle(&mut self, packet: u32, has_arrived: bool) {
        while self.flights.front().is_some_and(|flight| flight.packet < packet) {
            self.flights.pop_front();
        }
        let Some(flight) = self.flights.pop_front_if(|flight| flight.packet == packet) else { return };
        for number in flight.births.iter().filter(|_| has_arrived) {
            if let Some(known) = self.known.get_mut(number) {
                known.is_known = true;
            }
        }
        if has_arrived {
            let own = flight.spots.iter().filter(|(number, _)| *number == self.pawn);
            self.arrived.extend(own.map(|(_, spot)| (usize::from(*spot), flight.look)));
        } else {
            self.lose(flight);
        }
    }

    /// Whether everything that there was to tell at some time has arrived.
    fn knows_enough(&self) -> bool {
        self.complete.is_some_and(|look| self.flights.front().is_none_or(|flight| flight.look > look))
    }

    /// What was in there has to be sent again, as it is by then.
    fn lose(&mut self, flight: Flight) {
        self.complete.take_if(|look| flight.look <= *look);
        for (number, spot) in flight.spots {
            let Some(known) = self.known.get_mut(&number) else { continue };
            // Something newer may be on its way already.
            if let Some(sent) = known.sent.get_mut(usize::from(spot)).filter(|sent| **sent == flight.look) {
                (*sent, known.complete) = (0, 0);
            }
        }
    }

    /// For messages about guests who have no name.
    fn title(&self) -> String {
        if self.name.is_empty() { format!("player {}", self.player + 1) } else { self.name.clone() }
    }

    // ---- What the player wants ----

    /// Lets the pawn do what has come from its player.
    fn play(&mut self, world: &mut World, dt: f32) {
        let has_pawn = |world: &mut World| world.other(self.player).is_some_and(|(player, _)| player.pawn.is_some());
        if !has_pawn(world) {
            self.commands.clear();
            self.done = self.heard;
            self.pass_calls(world);
            return;
        }
        if self.commands.is_empty() {
            (self.credit, self.silence, self.pace.lowest) = (0.0, self.silence + dt, 0.0);
            if self.silence > PATIENCE {
                self.carry_out(world, &Command::new(self.done, dt, self.aim, [].into_iter()));
            }
            return;
        }
        self.silence = 0.0;
        self.credit += dt + self.pace.catch_up(dt);
        while let Some(command) = self.commands.pop_front_if(|command| command.dt() <= self.credit + 1e-3) {
            self.credit = (self.credit - command.dt()).max(0.0);
            self.carry_out(world, &command);
        }
        self.pace.watch(self.commands.iter().map(Command::dt).sum(), dt);
    }

    /// Nobody would see them in a frame in which the pawn does nothing.
    fn pass_calls(&mut self, world: &mut World) {
        self.calls.drain(..).for_each(|name| world.ui.call_from(self.player, &name));
    }

    fn carry_out(&mut self, world: &mut World, command: &Command) {
        self.pass_calls(world);
        let names = world.input.sorted_actions();
        let Some((player, input)) = world.other(self.player) else { return };
        let Some(pawn) = player.pawn else { return };
        player.control_rotation = command.view();
        let before: Vec<_> = names.iter().map(|name| input.state(*name)).collect();
        let mut actions = command.actions(before.iter().copied());
        for (name, before) in names.iter().zip(&before) {
            let let_go = ActionState { completed: before.active, ..ActionState::default() };
            input.set_action(*name, actions.next().unwrap_or(let_go));
        }
        drop(actions);
        world.play(pawn, command.dt());
        self.done = command.number;
        self.aim = world.other(self.player).map_or(Rotator::ZERO, |(player, _)| player.control_rotation);
        self.ride = world.ride_of(pawn).map(|ride| (world.actor_transform(pawn).translation, ride));
    }

    // ---- What the guest has to know ----

    /// Sends what is new, the most urgent first, as much as the network can
    /// take. True if that was everything.
    fn send(
        &mut self,
        host: &mut Host,
        subjects: &BTreeMap<u32, Subject>,
        world: &World,
        look: u32,
        epoch: u8,
        now: f64,
    ) -> bool {
        let pawn = world.company.others.iter().find(|(player, _)| player.id == self.player);
        let pawn = pawn.and_then(|(player, _)| player.pawn);
        let own = pawn.and_then(|pawn| self.own(world, pawn));
        let number = own.map_or(0, |own| own.number);
        if self.pawn != number {
            self.arrived.clear();
            // Everything about the one before is only known as of some time ago.
            self.known.entry(self.pawn).and_modify(|known| (known.sent, known.complete) = (Vec::new(), 0));
            self.pawn = number;
        }
        let eye = own.map_or_else(|| world.player_start(self.player).0.translation, |own| own.place);
        let Some(connection) = host.connection(self.guest) else { return false };
        let wanted = self.wanted(subjects, world, eye, look, &mut |number| {
            connection.say(&FromHost::Gone(pack_time(world.time()), vec![number]).pack());
        });

        let heading = Heading { epoch, time: pack_time(world.time()), own };
        let begin = || {
            let mut out = Writer::default();
            heading.pack(&mut out);
            (out, Flight { packet: 0, look, spots: Vec::new(), births: Vec::new() })
        };
        let (mut out, mut flight) = begin();
        let mut packets = 0;
        let mut waiting = wanted.into_iter().peekable();
        while let Some(number) = waiting.peek().copied() {
            let Some(connection) = host.connection(self.guest) else { return false };
            let subject = &subjects[&number];
            let long = |index: usize, slot: &Slot| {
                let time = pack_time(world.time());
                FromHost::Field(time, number, index, slot.bytes.clone()).pack()
            };
            let (has_all, long) = self.write(number, subject, connection.room(), &mut out, &mut flight, long);
            for message in &long {
                connection.say(message);
            }
            if has_all {
                waiting.next();
                continue;
            }
            if flight.spots.is_empty() && flight.births.is_empty() {
                // Messages take up all the room. They will be gone next time.
                break;
            }
            packets += 1;
            if !self.launch(host, &out, flight, now) {
                return false;
            }
            (out, flight) = begin();
            if !host.connection(self.guest).is_some_and(|connection| connection.may_send(now)) {
                break;
            }
        }
        let has_more = waiting.peek().is_some();
        if packets == 0 || !flight.spots.is_empty() || !flight.births.is_empty() {
            self.launch(host, &out, flight, now);
        }
        !has_more
    }

    fn launch(&mut self, host: &mut Host, out: &Writer, flight: Flight, now: f64) -> bool {
        let has_room = host.connection(self.guest).is_some_and(|connection| out.len() <= connection.room());
        match has_room.then(|| host.send(now, self.guest, &out.bytes)).flatten() {
            Some(packet) => self.flights.push_back(Flight { packet, ..flight }),
            None => self.lose(flight),
        }
        has_room
    }

    fn own(&self, world: &World, pawn: ActorId) -> Option<Own> {
        let share = &world.actors.get(pawn)?.share;
        let transform = world.actor_transform(pawn);
        Some(Own {
            number: share.number,
            done: self.done,
            jumps: share.jumps,
            place: transform.translation,
            rotation: transform.rotation,
            // Something else may have moved it since.
            ride: self.ride.filter(|(place, _)| *place == transform.translation).map(|(_, ride)| ride),
        })
        .filter(|own| own.number > 0)
    }

    /// Numbers of the actors that there is something new to tell about, the
    /// most urgent first. Those that are too far away are left out, and those
    /// that do not come with the level are taken away until they are back.
    fn wanted(
        &mut self,
        subjects: &BTreeMap<u32, Subject>,
        world: &World,
        eye: Vec3,
        look: u32,
        take_away: &mut impl FnMut(u32),
    ) -> Vec<u32> {
        let mut wanted = Vec::new();
        for (&number, subject) in subjects {
            let known = self.known.get(&number);
            let reach = world.reach(subject.id).unwrap_or(f32::INFINITY);
            let is_new = known.is_none_or(|known| subject.newest > known.complete) || number == self.pawn;
            if !is_new && reach == f32::INFINITY {
                continue;
            }
            let place = world.actor_transform(subject.id);
            let distance = world.actors.get(subject.id).map_or(0.0, |record| record.needs.distance(&[eye], &place));
            let is_pawn = world.is_player(subject.id);
            if distance > reach && !is_pawn && !world.is_present_everywhere(subject.id) {
                let is_far = distance > reach * LOSE_SIGHT;
                if is_far && subject.birth.is_some() && self.known.remove(&number).is_some() {
                    take_away(number);
                }
                continue;
            }
            if is_new {
                let waits = (look - known.map_or(0, |known| known.complete)).min(30) as f32;
                let weight = if number == self.pawn { f32::INFINITY } else { waits * if is_pawn { 4.0 } else { 1.0 } };
                wanted.push((weight / (1.0 + place.translation.distance(eye) / 1000.0), number));
            }
        }
        wanted.sort_by(|a, b| b.0.total_cmp(&a.0));
        wanted.into_iter().map(|(_, number)| number).collect()
    }

    /// Writes what is new about an actor, as far as there is room. Answers
    /// whether that was all of it, and with messages for values that are too
    /// long.
    fn write(
        &mut self,
        number: u32,
        subject: &Subject,
        room: usize,
        out: &mut Writer,
        flight: &mut Flight,
        long: impl Fn(usize, &Slot) -> Vec<u8>,
    ) -> (bool, Vec<Vec<u8>>) {
        let is_own = number == self.pawn;
        let known = self.known.entry(number).or_default();
        known.sent.resize(subject.slots.len(), 0);
        let birth = subject.birth.as_ref().filter(|_| !known.is_known);
        let start = out.len();
        Record::begin(number, birth, out);
        if out.len() + 1 > room {
            out.bytes.truncate(start);
            return (false, Vec::new());
        }
        let (mut has_all, mut messages, mut count) = (true, Vec::new(), 0);
        for (index, slot) in subject.slots.iter().enumerate() {
            let sent = &mut known.sent[index];
            // The own pawn has to be right at any moment, so whatever may not
            // have arrived is sent again.
            let seen = if is_own { self.arrived.get(&index).copied().unwrap_or(0) } else { *sent };
            let spot = subject.layout.spots[index];
            if slot.changed <= seen || is_own && known.is_known && spot == Spot::Place(0) {
                continue;
            }
            if slot.bytes.len() > LONG {
                messages.push(long(index, slot));
                *sent = flight.look;
                self.arrived.extend(is_own.then_some((index, flight.look)));
                continue;
            }
            if out.len() + FIELD_HEADER + slot.bytes.len() + 1 > room {
                has_all = false;
                continue;
            }
            Record::field(index, matches!(spot, Spot::Place(_)), slot.is_moving, &slot.bytes, out);
            *sent = flight.look;
            flight.spots.push((number, index as u16));
            count += 1;
        }
        if count == 0 && birth.is_none() {
            out.bytes.truncate(start);
        } else {
            out.count(0);
            if birth.is_some() {
                flight.births.push(number);
            }
        }
        if has_all {
            known.complete = flight.look;
        }
        (has_all, messages)
    }
}

impl Pace {
    /// Remembers how much is waiting after a frame.
    fn watch(&mut self, waiting: f32, dt: f32) {
        self.lowest = self.lowest.min(waiting);
        self.window += dt;
        if self.window > 1.0 {
            // A little may always wait, because frames are not all as long.
            self.spare = (self.lowest - 0.004).max(0.0);
            (self.lowest, self.window) = (f32::INFINITY, 0.0);
        }
    }

    /// Seconds to do on top of a frame, because too much is waiting.
    fn catch_up(&mut self, dt: f32) -> f32 {
        let more = self.spare.min(dt * 0.1);
        self.spare -= more;
        more
    }
}
