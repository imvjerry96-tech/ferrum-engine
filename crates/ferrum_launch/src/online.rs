//! Playing with others: what a session does besides running its own game.
//!
//! Widgets can say `Host`, `Join("name of the value with the address")` and
//! `Leave`, and these values tell them how things are:
//!
//! - `net.hosting`, `net.joining` and `net.joined` are true or false,
//! - `net.address` is where others can join, or where the host is,
//! - `net.players` is how many play,
//! - `net.message` is why something did not work.
//!
//! Messages are English sentences, which the engine can say in some other
//! languages as well, see `Assets::sentence`.

use std::net::SocketAddr;

use ferrum_engine::{
    Datum, Part,
    net::{Hosting, Venue, Visit, VisitStage, protocol},
};
use ferrum_net::{PORT, Socket, Wire, own_address, resolve};

use crate::{
    Session,
    session::{LevelFile, load},
};

/// Who runs the game.
#[derive(Default)]
pub(crate) enum Online {
    /// This computer, and nobody else takes part.
    #[default]
    Alone,
    Host(Box<Hosting>),
    Guest(Box<Visit>),
}

/// Covers everything while there is nothing to see.
const WIDGET: &str = "engine/online.ron";
const FAREWELL: &str = "the host has closed the game";

impl Session {
    /// Lets a relay know that the host is here, see [`Host::via`](ferrum_net::Host::via).
    pub fn announce_via(&mut self, address: SocketAddr) {
        if let Online::Host(hosting) = &mut self.online {
            hosting.announce_via(address);
        }
    }

    /// Whether others take part, or this takes part in the game of another.
    pub fn is_online(&self) -> bool {
        !matches!(self.online, Online::Alone)
    }

    /// Whether a menu makes the game stand still. Others would not like that.
    pub(crate) fn is_paused(&self) -> bool {
        !self.is_online() && self.world.ui.pauses()
    }

    /// Whether there is something to do for the player here.
    pub fn is_playing(&self) -> bool {
        match &self.online {
            Online::Alone | Online::Host(_) => true,
            Online::Guest(visit) => visit.stage() == VisitStage::Playing,
        }
    }

    /// How often this computer was wrong about where its player went, because
    /// the host knew better.
    pub fn corrections(&self) -> u64 {
        match &self.online {
            Online::Guest(visit) => visit.corrections(),
            _ => 0,
        }
    }

    /// Lets others into the game that is running, or takes care of it for them
    /// without a player here. Answers where they find it.
    pub fn host(&mut self, wire: impl Wire + 'static, is_serving: bool) -> SocketAddr {
        self.leave();
        let hosting = Hosting::new(wire, self.protocol(), &self.player_name());
        let mut hosting = if is_serving { hosting.without_player() } else { hosting };
        let address = hosting.address();
        let venue = self.venue();
        hosting.enter(&mut self.world, venue);
        self.online = Online::Host(Box::new(hosting));
        self.say("");
        address
    }

    /// The same for the local network and everybody who can reach it.
    pub fn host_at(&mut self, port: u16, is_serving: bool) -> Result<SocketAddr, String> {
        let socket = Socket::at_port(port).map_err(|error| format!("cannot open port {port}: {error}"))?;
        let port = self.host(socket, is_serving).port();
        let address = own_address().map(|address| (address, port).into());
        let address = address.unwrap_or(SocketAddr::from(([127, 0, 0, 1], port)));
        ferrum_core::note!("others can join at {address}");
        let ending = if port == PORT { String::new() } else { format!(":{port}") };
        self.world.ui.set("net.address", format!("{}{ending}", address.ip()).as_str());
        Ok(address)
    }

    /// Takes part in the game of another computer, once that lets us in.
    pub fn join(&mut self, wire: impl Wire + 'static, host: SocketAddr) {
        self.leave();
        self.online = Online::Guest(Box::new(Visit::new(wire, host, self.protocol(), &self.player_name())));
        self.world.ui.set("net.address", host.to_string().as_str());
        self.say("looking for the game");
    }

    /// The same, for an address as people write it. `lan` or nothing looks for
    /// a game in the local network.
    pub fn join_at(&mut self, address: &str) -> Result<(), String> {
        let host = resolve(if address.trim().is_empty() { "lan" } else { address }, PORT)?;
        let socket = Socket::towards(host).map_err(|error| format!("no way to {host}: {error}"))?;
        self.join(socket, host);
        Ok(())
    }

    /// Goes on alone: with this game, or at the beginning of the level if it
    /// was that of somebody else.
    pub fn leave(&mut self) {
        match std::mem::take(&mut self.online) {
            Online::Alone => {}
            Online::Host(mut hosting) => hosting.close(&mut self.world, self.clock, FAREWELL),
            Online::Guest(mut visit) => {
                visit.leave(self.clock, "has left");
                self.go_home();
            }
        }
        self.say("");
    }

    /// Moves the game on by some seconds, wherever it runs.
    pub(crate) fn go_on(&mut self, dt: f32) {
        self.clock += f64::from(dt);
        match &mut self.online {
            Online::Alone if self.world.ui.pauses() => {}
            Online::Alone => self.world.tick(dt),
            Online::Host(hosting) => hosting.tick(&mut self.world, dt, self.clock),
            Online::Guest(visit) => {
                let venue = visit.receive(self.clock);
                if let VisitStage::Over(reason) = visit.stage() {
                    self.online = Online::Alone;
                    self.go_home();
                    self.say(&reason);
                    return;
                }
                if let Some(venue) = venue
                    && let Err(error) = self.follow(venue)
                {
                    self.leave();
                    self.say(&error);
                    return;
                }
                if let Online::Guest(visit) = &mut self.online {
                    visit.tick(&mut self.world, dt, self.clock);
                }
            }
        }
        self.tell_how_it_is();
        self.end_notice();
    }

    /// After a level was begun again: everybody else has to come along.
    pub(crate) fn begin(&mut self, mut world: ferrum_engine::World) {
        if let Online::Host(hosting) = &mut self.online {
            let venue = venue(&self.level, &world);
            hosting.enter(&mut world, venue);
        }
        world.begin_play();
        self.world = world;
    }

    /// Goes where the host is.
    fn follow(&mut self, venue: Venue) -> Result<(), String> {
        let assets = self.world.assets().clone();
        // The host may be faster to notice that something was saved.
        assets.refresh();
        let level = match venue.text {
            None => LevelFile::Content(venue.name),
            Some(text) => LevelFile::Text { name: venue.name, text },
        };
        let mut world = load(self.game, &level, &assets).map_err(|error| {
            ferrum_core::warn!("{error}");
            "this level is missing here".to_owned()
        })?;
        if world.fingerprint(&level.read(&assets)?) != venue.fingerprint {
            return Err("the host has another version of the levels or scripts".to_owned());
        }
        world.ui = std::mem::take(&mut self.world.ui);
        world.ui.start_over();
        world.wait_for_files(self.waits);
        let Online::Guest(visit) = &mut self.online else { return Ok(()) };
        visit.enter(&mut world);
        self.changed = level.version(&assets);
        (self.world, self.level, self.has_jumped) = (world, level, true);
        self.say("the level is loading");
        Ok(())
    }

    /// Plays the level alone in which somebody else was the host.
    fn go_home(&mut self) {
        if self.world.part() == Part::Guest {
            self.world.ui.take_part(Part::Alone, 0);
            self.start_over(false);
        }
    }

    fn protocol(&self) -> u64 {
        protocol(self.game.title, self.world.classes())
    }

    fn venue(&self) -> Venue {
        venue(&self.level, &self.world)
    }

    fn player_name(&self) -> String {
        match self.world.ui.get("settings.name") {
            Some(Datum::Text(name)) => name.clone(),
            _ => String::new(),
        }
    }

    // ---- What the player gets to know ----

    /// Sets a message, or takes it away.
    pub(crate) fn say(&mut self, sentence: &str) {
        let is_joining = matches!(self.online, Online::Guest(_)) && !self.is_playing();
        let (assets, language) = (self.world.assets(), &self.world.ui.language);
        let message = if sentence.is_empty() { String::new() } else { assets.sentence(language, sentence) };
        let button = assets.sentence(language, if is_joining { "Cancel" } else { "OK" });
        let ui = &mut self.world.ui;
        ui.set("net.message", message.as_str());
        ui.set("net.button", button.as_str());
        if !sentence.is_empty() {
            ui.show_here(WIDGET);
        } else if ui.is_shown(WIDGET) {
            ui.hide_here(WIDGET);
        }
        if !(sentence.is_empty() || is_joining) {
            ferrum_core::note!("{sentence}");
        }
        self.tell_how_it_is();
    }

    fn tell_how_it_is(&mut self) {
        let is_playing = self.is_playing();
        let (is_hosting, is_guest) = (matches!(self.online, Online::Host(_)), matches!(self.online, Online::Guest(_)));
        let players = self.world.players().len();
        let ui = &mut self.world.ui;
        ui.set("net.hosting", is_hosting);
        ui.set("net.joining", is_guest && !is_playing);
        ui.set("net.joined", is_guest && is_playing);
        ui.set("net.players", players as f32);
        if is_guest && is_playing && ui.is_shown(WIDGET) {
            ui.hide_here(WIDGET);
        }
    }

    /// Tells how good the connection is, in values that start with `engine.net.`.
    pub(crate) fn measure_network(&mut self, seconds: f32) {
        let (mut round_trip, mut loss) = (0.0_f64, 0.0);
        let traffic = match &mut self.online {
            Online::Alone => (0, 0),
            Online::Host(hosting) => {
                round_trip = hosting.guests().iter().fold(0.0, |worst, (_, time)| worst.max(*time));
                hosting.traffic()
            }
            Online::Guest(visit) => {
                (round_trip, loss) = visit.quality();
                visit.traffic()
            }
        };
        let rate = |now: u64, before: u64| now.saturating_sub(before) as f32 / 1000.0 / seconds.max(1e-3);
        let before = std::mem::replace(&mut self.traffic, traffic);
        let is_online = self.is_online();
        let ui = &mut self.world.ui;
        for (name, value) in [
            ("engine.net.ping", round_trip as f32 * 1000.0),
            ("engine.net.loss", loss as f32 * 100.0),
            ("engine.net.sent", rate(traffic.0, before.0)),
            ("engine.net.received", rate(traffic.1, before.1)),
        ] {
            ui.set(name, value);
        }
        ui.set("engine.net", is_online);
    }
}

fn venue(level: &LevelFile, world: &ferrum_engine::World) -> Venue {
    let text = level.read(world.assets()).unwrap_or_default();
    let fingerprint = world.fingerprint(&text);
    let is_file = matches!(level, LevelFile::Content(_));
    Venue { name: level.name(), text: (!is_file).then_some(text), fingerprint }
}
