//! Several computers play together, without windows and without a network.

use std::{sync::Arc, time::Instant};

use ferrum_engine::{
    Actor, ActorId, Assets, ClassRegistry, Ctx, Handle, LevelAsset, LinearColor, Object, Rotator, SoundId, Transform,
    Value, Vec2, Vec3, World,
    components::{BoxTrigger, Capsule, CharacterMovement, PointLightComponent, StaticMesh},
    net::{Hosting, Venue, Visit, VisitStage, protocol},
};
use ferrum_net::{Air, Rough, Weather};

const DT: f32 = 1.0 / 60.0;

const LEVEL: &str = r#"(name: "yard", game_mode: (default_pawn: "Walker", hud: ["ui/bar.ron"]), actors: [
    (class: "StaticMeshActor", name: "Floor", location: (0, 0, -50), scale: (100, 100, 1)),
    (class: "PlayerStart", name: "Start", location: (0, 0, 100), rotation: (0, 30, 0)),
    (class: "Lift", name: "Lift", location: (1500, 0, -20), scale: (4, 4, 0.4)),
    (class: "Coin", name: "Coin", location: (600, 0, 60)),
    (class: "StaticMeshActor", name: "Crate", location: (0, 800, 300), properties: {"Mesh.simulate_physics": true}),
    (class: "Wheel", name: "Wheel", location: (0, -800, 100)),
    (class: "PointLight", name: "Lamp", location: (0, 0, 500)),
])"#;

/// Walks where the player wants it to.
#[derive(Default, Object)]
struct Walker {
    #[state]
    jumps: i32,
    #[state]
    bought: i32,
    movement: Handle<CharacterMovement>,
    light: Handle<PointLightComponent>,
    /// Nobody is told about this.
    warmth: f32,
}

impl Actor for Walker {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Capsule", Capsule::default());
        self.movement = ctx.add("Movement", CharacterMovement { jump_z_velocity: 500.0, ..Default::default() });
        self.light = ctx.add("Light", PointLightComponent::default());
    }

    fn player_input(&mut self, ctx: &mut Ctx, _: f32) {
        let look = ctx.world.input.action("Look").value;
        ctx.world.player.add_look(look.x, look.y);
        let ahead = Rotator::from_yaw(ctx.world.player.control_rotation.yaw);
        let walk = ctx.world.input.action("Walk").value;
        let jumps = ctx.world.input.action("Jump").started;
        let place = ctx.location();
        let movement = ctx.get_mut(self.movement).unwrap();
        movement.add_input(ahead.forward() * walk.y + ahead.right() * walk.x);
        if jumps && !movement.is_falling() {
            movement.jump();
            self.jumps += 1;
            ctx.world.play_sound("tap.txt", place);
            ctx.world.ui.set("jumps", self.jumps as f32);
        }
        self.bought += i32::from(ctx.world.ui.called("buy"));
        if self.warmth > 0.0 {
            ctx.get_mut(self.light).unwrap().intensity = self.warmth;
        }
    }
}

/// Goes up and down with the time.
#[derive(Default, Object)]
struct Lift;

impl Actor for Lift {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Mesh", StaticMesh { movable: true, ..Default::default() });
    }

    fn tick(&mut self, ctx: &mut Ctx, _: f32) {
        let transform = Transform { translation: lift_at(ctx.world.time()), ..ctx.transform() };
        ctx.set_transform(transform);
    }
}

fn lift_at(time: f64) -> Vec3 {
    Vec3::new(1500.0 + 100.0 * time.sin() as f32, 0.0, 130.0 - 150.0 * (time * 0.8).cos() as f32)
}

/// Belongs to whoever touches it first.
#[derive(Default, Object)]
struct Coin;

impl Actor for Coin {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Trigger", BoxTrigger { half_extent: Vec3::splat(60.0) });
    }

    fn begin_overlap(&mut self, ctx: &mut Ctx, other: ActorId) {
        if ctx.world.is_player(other) {
            let place = ctx.location();
            ctx.world.play_sound("coin.txt", place);
            ctx.world.as_player(other, |world| world.ui.set("coins", 1.0));
            ctx.world.ui.set("found", 1.0);
            ctx.destroy();
        }
    }
}

/// Everybody turns it alone.
#[derive(Default, Object)]
struct Wheel {
    #[state]
    speed: f32,
    turns: u32,
}

impl Actor for Wheel {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Mesh", StaticMesh::default());
    }

    fn begin_play(&mut self, _: &mut Ctx) {
        self.speed = 90.0;
    }

    fn tick(&mut self, ctx: &mut Ctx, _: f32) {
        self.turns += 1;
        let yaw = (ctx.world.time() * f64::from(self.speed)) as f32;
        let transform = ctx.transform().with_rotation(Rotator::from_yaw(yaw));
        ctx.set_transform(transform);
    }

    fn runs_at_guests(&self) -> bool {
        true
    }
}

/// Is made while the game runs, and gets a part later on.
#[derive(Default, Object)]
struct Balloon {
    #[property]
    size: f32,
    #[state]
    air: f32,
}

impl Actor for Balloon {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Mesh", StaticMesh { color: LinearColor::new(1.0, 0.0, self.size), ..Default::default() });
    }

    fn message(&mut self, _: &mut Ctx, name: &str, _: Option<&Value>) {
        if name == "blow" {
            self.air += 1.0;
        }
    }
}

/// Has a lot to say.
#[derive(Default, Object)]
struct Book {
    #[property]
    text: String,
}

impl Actor for Book {}

fn classes() -> ClassRegistry {
    let mut classes = ClassRegistry::default();
    classes.register::<Walker>();
    classes.register::<Lift>();
    classes.register::<Coin>();
    classes.register::<Wheel>();
    classes.register::<Balloon>();
    classes.register::<Book>();
    classes
}

fn assets() -> Arc<Assets> {
    thread_local!(static ASSETS: Arc<Assets> = Arc::new(Assets::from_texts(&[
        ("tap.txt", "length = 0.2\nsound = sine(400)"),
        ("coin.txt", "length = 0.2\nsound = sine(800)"),
        ("ui/bar.ron", r#"(values: {"coins": 0, "jumps": 0}, root: (name: "bar", text: "{coins}"))"#),
        ("ui/shop.ron", r#"(kind: Menu, root: (layout: Column, children: [
            (name: "buy", text: "Buy", press: [Call("buy")]), (name: "close", text: "Close", press: [Hide]),
        ]))"#),
        ("puff.ron", "(emitters: [(bursts: [(0, 5)], life: 0.5)])"),
    ])));
    ASSETS.with(Arc::clone)
}

fn load(level: &str) -> World {
    let asset = LevelAsset::parse(level).unwrap();
    let mut world = World::from_level(&asset, classes(), assets()).unwrap();
    for (action, key, amount) in
        [("Walk", "W", Vec2::Y), ("Walk", "D", Vec2::X), ("Jump", "Space", Vec2::X), ("Look", "Mouse", Vec2::X)]
    {
        world.input.bind(action, key, amount);
    }
    world
}

fn find(world: &World, level: &str) -> Venue {
    Venue { name: "yard.ron".to_owned(), text: None, fingerprint: world.fingerprint(level) }
}

struct Seat {
    visit: Visit,
    world: Option<World>,
    heard: Vec<(SoundId, String)>,
    /// Seconds that a frame takes there, and when the next one is due.
    dt: f32,
    due: f64,
    /// Clocks do not agree. This one is so many seconds ahead.
    ahead: f64,
}

/// Everybody who plays, and the time that goes by for all of them.
struct Party {
    hosting: Hosting,
    world: World,
    heard: Vec<(SoundId, String)>,
    level: String,
    air: Air,
    weather: Weather,
    seats: Vec<Seat>,
    now: f64,
    dt: f32,
    due: f64,
}

fn listen(world: &World, heard: &mut Vec<(SoundId, String)>) {
    for sound in world.sounds() {
        if !heard.iter().any(|(id, _)| *id == sound.id) {
            heard.push((sound.id, sound.sound.name.clone()));
        }
    }
}

fn count(heard: &[(SoundId, String)], name: &str) -> usize {
    heard.iter().filter(|(_, other)| other == name).count()
}

impl Seat {
    fn step(&mut self, level: &str, now: f64) {
        if let Some(venue) = self.visit.receive(now) {
            let mut world = load(level);
            assert_eq!(venue, find(&world, level));
            self.visit.enter(&mut world);
            (self.world, self.heard) = (Some(world), Vec::new());
        }
        if let Some(world) = &mut self.world {
            self.visit.tick(world, self.dt, now);
            listen(world, &mut self.heard);
        }
    }
}

impl Party {
    fn new(level: &str, weather: Weather) -> Self {
        let (air, mut world) = (Air::default(), load(level));
        let wire = Rough::new(air.wire(), weather, 1);
        let mut hosting = Hosting::new(wire, protocol("test", world.classes()), "Host");
        let venue = find(&world, level);
        hosting.enter(&mut world, venue);
        let (heard, seats, level) = (Vec::new(), Vec::new(), level.to_owned());
        Self { hosting, world, heard, level, air, weather, seats, now: 0.0, dt: DT, due: 0.0 }
    }

    fn join(&mut self, name: &str) -> usize {
        let wire = Rough::new(self.air.wire(), self.weather, 100 + self.seats.len() as u64);
        let visit = Visit::new(wire, self.hosting.address(), protocol("test", self.world.classes()), name);
        let ahead = 1000.0 * (self.seats.len() + 1) as f64;
        self.seats.push(Seat { visit, world: None, heard: Vec::new(), dt: DT, due: self.now, ahead });
        self.seats.len() - 1
    }

    /// A game that somebody has joined, with a pawn.
    fn with_guests(level: &str, weather: Weather, names: &[&str]) -> Self {
        let mut party = Self::new(level, weather);
        for name in names {
            party.join(name);
        }
        party.wait_for_all();
        party
    }

    /// Until everybody is there, and a little longer.
    fn wait_for_all(&mut self) {
        for _ in 0..600 {
            self.step();
            if self.seats.iter().all(|seat| seat.visit.stage() == VisitStage::Playing) {
                return self.run(1.0);
            }
        }
        panic!("nobody gets in");
    }

    /// The 60th part of a second, in which some may have several frames.
    fn step(&mut self) {
        self.now += f64::from(DT);
        while self.due <= self.now {
            self.due += f64::from(self.dt);
            self.hosting.tick(&mut self.world, self.dt, self.due);
            listen(&self.world, &mut self.heard);
        }
        for seat in &mut self.seats {
            while seat.due <= self.now {
                seat.due += f64::from(seat.dt);
                seat.step(&self.level, seat.due + seat.ahead);
            }
        }
    }

    fn run(&mut self, seconds: f32) {
        (0..(seconds / DT).round() as u32).for_each(|_| self.step());
    }

    fn guest(&mut self, seat: usize) -> &mut World {
        self.seats[seat].world.as_mut().expect("has a world")
    }

    /// Where the pawn of a guest is: here, and at the host.
    fn pawns(&mut self, seat: usize) -> (Vec3, Vec3) {
        let world = self.guest(seat);
        let (id, pawn) = (world.player.id, world.player.pawn.expect("has a pawn"));
        let here = world.actor_transform(pawn).translation;
        let there = self.world.players().into_iter().find(|player| player.id == id).unwrap().pawn.unwrap();
        (here, self.world.actor_transform(there).translation)
    }

    fn place(world: &World, name: &str) -> Transform {
        world.actor_transform(world.find_actor(name).unwrap_or_else(|| panic!("{name} is not there")))
    }
}

/// A connection across a country.
const FAR: Weather = Weather { lag: 0.05, jitter: 0.01, loss: 0.0, copies: 0.0 };
/// One that is hardly of any use.
const STORM: Weather = Weather { lag: 0.08, jitter: 0.04, loss: 0.2, copies: 0.05 };

#[test]
fn guests_see_what_happens_at_the_host() {
    let mut party = Party::with_guests(LEVEL, FAR, &["An"]);
    for _ in 0..200 {
        party.step();
        let guest = party.guest(0);
        let (time, lift) = (guest.time(), Party::place(guest, "Lift").translation);
        assert!(lift.distance(lift_at(time)) < 1.0, "{lift} instead of {} after {time}", lift_at(time));
        let wheel = Party::place(guest, "Wheel").rotator().yaw;
        let expected = ferrum_core::math::wrap_degrees((time * 90.0) as f32);
        assert!(ferrum_core::math::wrap_degrees(wheel - expected).abs() < 0.1, "{wheel} instead of {expected}");
    }
    let behind = party.world.time() - party.guest(0).time();
    assert!((0.1..0.2).contains(&behind), "{behind} seconds behind");
    let (there, here) = (Party::place(&party.world, "Crate"), Party::place(party.guest(0), "Crate"));
    assert!(there.translation.distance(Vec3::new(0.0, 800.0, 50.0)) < 5.0, "has fallen: {there:?}");
    assert!(here.translation.distance(there.translation) < 0.1, "{here:?}");
}

#[test]
fn things_come_change_and_go_for_everybody() {
    for weather in [FAR, STORM] {
        let mut party = Party::with_guests(LEVEL, weather, &["An"]);
        let properties = [("size".to_owned(), Value::Float(0.5)), ("Mesh.metallic".to_owned(), Value::Float(0.25))];
        let place = Transform::new(Vec3::new(100.0, 200.0, 300.0), Rotator::new(10.0, 20.0, 30.0), Vec3::splat(2.0));
        let balloon = party.world.spawn_class("Balloon", "Red", place, &properties).unwrap();
        let glow = [("intensity".to_owned(), Value::Float(77.0))];
        let above = Transform::at(Vec3::Z * 50.0);
        party.world.add_component_of(balloon, "PointLight", "Glow", None, above, &glow).unwrap();
        party.world.send(balloon, "blow", None);
        let lamp = party.world.find_actor("Lamp").unwrap();
        party.world.set_property(lamp, "Light.intensity", &Value::Float(12.0)).unwrap();
        party.run(1.0);

        let guest = party.guest(0);
        let red = guest.find_actor("Red").expect("has arrived");
        let here = guest.actor_transform(red);
        assert!(here.translation.distance(place.translation) < 0.1 && here.scale.distance(place.scale) < 0.01);
        assert!(here.rotation.angle_between(place.rotation) < 0.01, "{here:?}");
        assert_eq!(guest.property(red, "size"), Some(Value::Float(0.5)));
        assert_eq!(guest.actor::<Balloon>(red).unwrap().air, 1.0);
        assert_eq!(guest.property(red, "Mesh.metallic"), Some(Value::Float(0.25)));
        let color = guest.property(red, "Mesh.color");
        assert_eq!(color, party.world.property(balloon, "Mesh.color"), "comes from its size");
        let guest = party.guest(0);
        assert_eq!(guest.property(red, "Glow.intensity"), Some(Value::Float(77.0)));
        let glow = guest.component_named(red, "Glow").unwrap();
        assert!(guest.relative_transform(glow).translation.distance(Vec3::Z * 50.0) < 0.1);
        let lamp = guest.find_actor("Lamp").unwrap();
        assert_eq!(guest.property(lamp, "Light.intensity"), Some(Value::Float(12.0)));

        // Guests cannot change what belongs to the host.
        guest.destroy(red);
        guest.set_actor_transform(red, Transform::IDENTITY);
        guest.set_property(red, "size", &Value::Float(9.0)).unwrap();
        party.run(0.2);
        let guest = party.guest(0);
        assert!(guest.is_alive(red) && guest.property(red, "size") == Some(Value::Float(0.5)));

        party.world.destroy(balloon);
        party.world.destroy(party.world.find_actor("Crate").unwrap());
        party.run(1.0);
        let guest = party.guest(0);
        assert!(guest.find_actor("Red").is_none() && guest.find_actor("Crate").is_none());
    }
}

#[test]
fn players_do_not_wait_for_an_answer() {
    let mut party = Party::with_guests(LEVEL, FAR, &["An"]);
    let (start, _) = party.pawns(0);
    party.guest(0).input.key_down("W".into());
    party.step();
    party.step();
    let (here, there) = party.pawns(0);
    assert!(here.distance(start) > 0.5, "moves at once: {here}");
    assert!(there.distance(start) < 0.1, "the host does not know yet");
    let mut last = here;
    for frame in 0..90 {
        if frame == 40 {
            party.guest(0).input.key_down("Space".into());
        }
        party.guest(0).input.analog("Mouse".into(), 0.4);
        party.step();
        let (here, _) = party.pawns(0);
        assert!(here.distance(last) < 13.0, "nothing jerks: {last} to {here}");
        last = here;
    }
    party.guest(0).input.release_all();
    party.run(1.0);
    let (here, there) = party.pawns(0);
    assert!(here.distance(start) > 500.0, "{here}");
    assert!(here.distance(there) < 0.5, "{here} here, {there} at the host");
    assert_eq!(party.seats[0].visit.corrections(), 0);
}

#[test]
fn what_is_only_seen_or_heard_corrects_nobody() {
    let mut party = Party::with_guests(LEVEL, FAR, &["An"]);
    let pawn = party.world.player_named("An");
    party.world.actor_mut::<Walker>(pawn).unwrap().warmth = 3.0;
    party.guest(0).input.key_down("W".into());
    party.run(1.0);
    assert_eq!(party.seats[0].visit.corrections(), 0);
    let light = |world: &World, id| {
        world.component(world.find_component::<PointLightComponent>(id).unwrap()).unwrap().intensity
    };
    let world = &*party.guest(0);
    assert_eq!(light(world, world.player.pawn.unwrap()), 3.0, "but what the host says is still seen");
}

#[test]
fn everybody_has_their_own_frame_rate() {
    for (host, guest) in [(30.0, 144.0), (144.0, 25.0), (60.0, 61.0)] {
        let mut party = Party::with_guests(LEVEL, FAR, &["An"]);
        (party.dt, party.seats[0].dt) = (1.0 / host, 1.0 / guest);
        party.run(1.0);
        let (start, _) = party.pawns(0);
        let before = party.seats[0].visit.corrections();
        for key in ["W", "D"] {
            party.guest(0).input.key_down(key.into());
            party.run(0.7);
            party.guest(0).input.key_down("Space".into());
            party.run(0.9);
            party.guest(0).input.release_all();
        }
        party.run(1.0);
        let (here, there) = party.pawns(0);
        assert!(here.distance(start) > 1000.0, "{here}");
        assert!(here.distance(there) < 0.5, "{here} here, {there} at the host");
        let corrections = party.seats[0].visit.corrections() - before;
        assert_eq!(corrections, 0, "{host} and {guest} frames per second");
    }
}

#[test]
fn the_host_is_right() {
    for weather in [FAR, STORM] {
        let mut party = Party::with_guests(LEVEL, weather, &["An"]);
        // The guest cannot know that it is thrown into the air.
        let pawn = party.world.player_named("An");
        let movement = party.world.find_component::<CharacterMovement>(pawn).unwrap();
        party.world.component_mut(movement).unwrap().launch(Vec3::new(300.0, 0.0, 600.0));
        let mut top = 0.0_f32;
        for _ in 0..120 {
            party.step();
            top = top.max(party.pawns(0).0.z);
        }
        assert!(top > 200.0, "{top}");
        party.run(0.5);
        let (here, there) = party.pawns(0);
        assert!(here.distance(there) < 0.5, "{here} here, {there} at the host");

        // Nor that it is put somewhere else.
        party.world.teleport(pawn, Transform::at(Vec3::new(-2000.0, 1000.0, 100.0)));
        party.run(1.0);
        let (here, there) = party.pawns(0);
        assert!(here.distance(there) < 0.5 && there.x < -1900.0, "{here} here, {there} at the host");
    }
}

trait Named {
    fn player_named(&self, name: &str) -> ActorId;
}

impl Named for World {
    fn player_named(&self, name: &str) -> ActorId {
        self.players().into_iter().find(|player| player.name == name).and_then(|player| player.pawn).expect("is there")
    }
}

#[test]
fn a_lift_takes_players_along_without_shaking_them() {
    let mut party = Party::with_guests(LEVEL, FAR, &["An"]);
    let pawn = party.world.player_named("An");
    let lift = Party::place(&party.world, "Lift").translation;
    party.world.teleport(pawn, Transform::at(lift + Vec3::Z * 130.0));
    party.run(1.5);
    for _ in 0..400 {
        party.step();
        let here = party.pawns(0).0;
        let lift = Party::place(party.guest(0), "Lift").translation;
        let over = here - lift;
        assert!((115.0..121.0).contains(&over.z), "{over}");
        let there = party.pawns(0).1 - Party::place(&party.world, "Lift").translation;
        assert!(over.with_z(0.0).distance(there.with_z(0.0)) < 1.0, "{over} here, {there} at the host");
    }
}

#[test]
fn sounds_and_effects_are_noticed_once_by_everybody() {
    for weather in [FAR, STORM] {
        let mut party = Party::with_guests(LEVEL, weather, &["An", "Binh"]);
        party.guest(0).input.key_down("Space".into());
        party.step();
        assert_eq!(count(&party.seats[0].heard, "tap.txt"), 1, "without delay");
        party.guest(0).input.key_up("Space".into());
        party.world.spawn_effect("puff.ron", Transform::at(Vec3::Z * 100.0));
        party.run(0.3);
        let puffs = party.guest(1).actors_of_class("ParticleActor").len();
        party.run(0.5);
        assert_eq!(puffs, 1);
        let place = Transform::at(Vec3::new(600.0, 0.0, 100.0));
        party.world.teleport(party.world.player_named("Binh"), place);
        party.run(1.5);
        for (name, times) in [("tap.txt", 1), ("coin.txt", 1)] {
            assert_eq!(count(&party.heard, name), times, "{name} at the host");
            for seat in &party.seats {
                assert_eq!(count(&seat.heard, name), times, "{name} at a guest");
            }
        }
        let jumps = |world: &World| world.actor::<Walker>(world.player_named("An")).unwrap().jumps;
        assert_eq!((jumps(&party.world), jumps(party.guest(0)), jumps(party.guest(1))), (1, 1, 1));
        assert!(party.world.find_actor("Coin").is_none() && party.guest(0).find_actor("Coin").is_none());
        // One has it, but everybody knows.
        let numbers = |world: &World| (world.ui.number("coins"), world.ui.number("found"));
        assert_eq!(numbers(&party.world), (0.0, 1.0));
        assert_eq!((numbers(party.guest(0)), numbers(party.guest(1))), ((0.0, 1.0), (1.0, 1.0)));
    }
}

#[test]
fn whoever_comes_later_sees_the_same() {
    let mut party = Party::with_guests(LEVEL, STORM, &["An"]);
    party.world.destroy(party.world.find_actor("Coin").unwrap());
    let place = Transform::at(Vec3::new(0.0, 300.0, 50.0));
    let blue = party.world.spawn_class("Balloon", "Blue", place, &[]).unwrap();
    party.world.spawn_class("Balloon", "Green", place, &[]).unwrap();
    party.world.send(blue, "blow", None);
    party.world.ui.show("ui/shop.ron");
    party.guest(0).input.key_down("W".into());
    party.run(1.0);
    party.world.destroy(party.world.find_actor("Green").unwrap());
    party.join("Binh");
    party.wait_for_all();

    let (there, _) = party.pawns(0);
    let late = party.guest(1);
    assert!(late.find_actor("Coin").is_none() && late.find_actor("Green").is_none());
    assert_eq!(late.actor::<Balloon>(late.find_actor("Blue").unwrap()).unwrap().air, 1.0);
    assert!(late.ui.is_shown("ui/shop.ron") && late.ui.is_shown("ui/bar.ron"));
    let names: Vec<_> = late.players().iter().map(|player| player.name.clone()).collect();
    assert_eq!(names, ["Host", "An", "Binh"]);
    let an = late.actor_transform(late.player_named("An")).translation;
    assert!((50.0..300.0).contains(&an.distance(there)), "still a little behind: {an} and {there}");
    let starts: Vec<_> = party.world.pawns().iter().map(|pawn| party.world.actor_name(*pawn).to_owned()).collect();
    assert_eq!(starts, ["Player", "Player2", "Player3"]);
}

#[test]
fn players_leave_and_games_begin_again() {
    let mut party = Party::with_guests(LEVEL, FAR, &["An", "Binh"]);
    let now = party.now + 1000.0;
    party.seats[0].visit.leave(now, "I have to go");
    party.run(1.0);
    assert_eq!(party.seats[0].visit.stage(), VisitStage::Over("I have to go".to_owned()));
    assert_eq!((party.world.players().len(), party.world.pawns().len()), (2, 2));
    assert_eq!((party.guest(1).players().len(), party.guest(1).pawns().len()), (2, 2));
    assert!(party.guest(1).find_actor("Player2").is_none());
    party.seats.remove(0);

    // The host begins the level again.
    party.world.destroy(party.world.find_actor("Crate").unwrap());
    party.run(0.5);
    assert!(party.guest(0).find_actor("Crate").is_none());
    let mut world = load(LEVEL);
    let venue = find(&world, LEVEL);
    party.hosting.enter(&mut world, venue);
    party.world = world;
    party.run(0.2);
    party.wait_for_all();
    assert!(party.guest(0).find_actor("Crate").is_some());
    party.guest(0).input.key_down("W".into());
    party.run(1.0);
    party.guest(0).input.release_all();
    party.run(0.5);
    let (here, there) = party.pawns(0);
    assert!(here.distance(there) < 0.5 && here.length() > 400.0, "{here} here, {there} at the host");

    let now = party.now;
    party.hosting.close(&mut party.world, now, "the game is over");
    party.run(0.5);
    assert_eq!(party.seats[0].visit.stage(), VisitStage::Over("the game is over".to_owned()));
    assert_eq!(party.world.pawns().len(), 1);
}

#[test]
fn menus_are_for_whoever_opened_them() {
    let mut party = Party::with_guests(LEVEL, FAR, &["An", "Binh"]);
    let pawn = party.world.player_named("Binh");
    party.world.as_player(pawn, |world| world.ui.show("ui/shop.ron"));
    party.run(0.3);
    let shown = |world: &World| world.ui.is_shown("ui/shop.ron");
    assert!(!shown(&party.world) && !shown(party.guest(0)) && shown(party.guest(1)));

    party.guest(1).update_interface(DT, [1280, 720]);
    assert!(party.guest(1).ui.click("buy"));
    party.guest(1).update_interface(DT, [1280, 720]);
    let mut buyers = Vec::new();
    for _ in 0..30 {
        // Actors would look at this in their `tick`.
        party.step();
        for pawn in party.world.pawns() {
            let coins = party.world.as_player(pawn, |world| world.actor::<Walker>(pawn).unwrap().bought);
            buyers.extend((coins > 0).then(|| party.world.actor_name(pawn).to_owned()));
        }
    }
    buyers.dedup();
    assert_eq!(buyers, ["Player3"]);
    assert!(party.guest(1).ui.click("close"));
    party.guest(1).update_interface(DT, [1280, 720]);
    assert!(!shown(party.guest(1)), "at once");
    party.run(0.3);
    assert!(!shown(party.guest(1)));
}

#[test]
fn a_host_need_not_play_itself() {
    let mut party = Party::new(LEVEL, FAR);
    let wire = party.air.wire();
    let mut world = load(LEVEL);
    party.hosting = Hosting::new(wire, protocol("test", world.classes()), "Server").without_player();
    let venue = find(&world, LEVEL);
    party.hosting.enter(&mut world, venue);
    party.world = world;
    assert!(party.world.pawns().is_empty());
    party.join("An");
    party.wait_for_all();
    let names: Vec<_> = party.guest(0).players().iter().map(|player| player.name.clone()).collect();
    assert_eq!((names, party.world.pawns().len()), (vec!["An".to_owned()], 1));
}

#[test]
fn only_what_is_near_is_sent() {
    let far = LEVEL.replace("actors: [", "streaming: Some((reach: 3000)), actors: [");
    let mut party = Party::with_guests(&far, FAR, &["An"]);
    let place = |x: f32| Transform::at(Vec3::new(x, 500.0, 100.0));
    let near = party.world.spawn_class("Balloon", "Near", place(-2000.0), &[]).unwrap();
    party.world.spawn_class("Balloon", "Far", place(-9000.0), &[]).unwrap();
    party.run(0.5);
    let is_there = |party: &mut Party, name: &str| party.guest(0).find_actor(name).is_some();
    assert!(is_there(&mut party, "Near") && !is_there(&mut party, "Far"));
    party.world.teleport(party.world.player_named("An"), place(-7000.0));
    party.run(1.0);
    assert!(!is_there(&mut party, "Near") && is_there(&mut party, "Far"));
    party.world.destroy(near);
    party.world.teleport(party.world.player_named("An"), place(0.0));
    party.run(1.0);
    assert!(!is_there(&mut party, "Near") && !is_there(&mut party, "Far"));
}

#[test]
fn long_values_arrive_as_well() {
    for weather in [FAR, STORM] {
        let mut party = Party::with_guests(LEVEL, weather, &["An"]);
        let book = party.world.spawn_class("Book", "Book", Transform::IDENTITY, &[]).unwrap();
        party.run(0.5);
        let text: String = (0..20_000).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
        party.world.set_property(book, "text", &Value::Text(text.clone())).unwrap();
        party.run(2.0);
        let guest = party.guest(0);
        assert_eq!(guest.property(guest.find_actor("Book").unwrap(), "text"), Some(Value::Text(text)));
    }
}

#[test]
fn a_quiet_game_says_little() {
    let mut party = Party::with_guests(LEVEL, FAR, &["An"]);
    party.world.destroy(party.world.find_actor("Lift").unwrap());
    party.run(3.0);
    let before = party.air.sent();
    party.run(10.0);
    let per_second = (party.air.sent() - before) / 10;
    assert!(per_second < 6000, "{per_second} bytes per second, both ways");
}

/// Not a test, but tells how long it takes:
/// `cargo test --release -p ferrum_engine --test network -- --ignored --nocapture`
#[test]
#[ignore = "measures time"]
fn how_long_it_takes_with_many() {
    let boxes = (0..10_000).map(|i| {
        let (x, y) = ((i % 100) as f32 * 300.0 - 15_000.0, (i / 100) as f32 * 300.0 + 1000.0);
        format!("(class: \"StaticMeshActor\", name: \"Box{i}\", location: ({x}, {y}, 50)),")
    });
    let level = LEVEL.replace("actors: [", &format!("actors: [{}", boxes.collect::<String>()));
    for (guests, crates) in [(0, 0), (1, 0), (1, 300), (15, 300)] {
        let names: Vec<_> = (0..guests).map(|i| format!("Guest {i}")).collect();
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        let mut party = Party::with_guests(&level, FAR, &names);
        for i in 0..crates {
            let place = Transform::at(Vec3::new((i % 20) as f32 * 150.0, -2000.0 - (i / 20) as f32 * 150.0, 800.0));
            let properties = [("Mesh.simulate_physics".to_owned(), Value::Bool(true))];
            party.world.spawn_class("StaticMeshActor", "", place, &properties).unwrap();
        }
        let (sent, mut host, mut guest) = (party.air.sent(), Vec::new(), Vec::new());
        for _ in 0..120 {
            party.now += f64::from(DT);
            let start = Instant::now();
            party.hosting.tick(&mut party.world, DT, party.now);
            host.push(start.elapsed().as_secs_f64() * 1000.0);
            for seat in &mut party.seats {
                let start = Instant::now();
                seat.step(&party.level, party.now + seat.ahead);
                guest.push(start.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let traffic = (party.air.sent() - sent) as f64 / 2.0 / 1000.0 / f64::from(guests.max(1));
        host.sort_by(f64::total_cmp);
        guest.sort_by(f64::total_cmp);
        let middle = |times: &[f64]| (times.get(times.len() / 2).copied(), times.last().copied());
        println!(
            "{guests} guests, {crates} falling crates: host {:?} ms, guest {:?} ms",
            middle(&host),
            middle(&guest)
        );
        println!("    {traffic:.1} kB per second and guest");
    }
}

#[test]
fn a_shot_is_aimed_where_the_target_was_when_it_was_fired() {
    let mut party = Party::with_guests(LEVEL, FAR, &["An"]);
    party.run(1.0);
    let host_lift = party.world.find_actor("Lift").unwrap();
    let when = party.world.time() - 0.2;
    let back = party.world.position_at(host_lift, when).expect("the host keeps history");
    let truth = lift_at(when);
    assert!(back.distance(truth) < 1.0, "{back} vs {truth}");

    let guest = party.guest(0);
    let guest_lift = guest.find_actor("Lift").unwrap();
    let guest_now = guest.time();
    let ago = guest.position_at(guest_lift, guest_now - 0.2).expect("the guest keeps history");
    let then = lift_at(guest_now - 0.2 + 0.05);
    assert!(ago.distance(then) < 40.0, "{ago} vs {then}");
}
