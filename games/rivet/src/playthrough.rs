//! Plays the whole game the way a person would: with keys and a mouse only.
//!
//! This proves that the level can be finished. It also writes down every input,
//! which gives a script that repeats the same game:
//!
//! ```sh
//! RIVET_SCRIPT=game.txt cargo test -p rivet playthrough
//! cargo run --release -p rivet -- --headless --exit-after 70 --input "$(cat game.txt)" --movie game.mp4
//! ```

use std::fmt::Write;

use ferrum_core::{log, math::wrap_degrees};
use ferrum_engine::{ActorId, Rotator, Transform, Vec2, Vec3, components::CharacterMovement};
use ferrum_launch::{Script, Session};
use ferrum_net::{Air, Rough, Weather};

use crate::{GAME, props};

const STEP: f32 = 1.0 / 60.0;
const SIZE: [u32; 2] = [1280, 720];
/// From the ground to the middle of a standing robot.
const STANDING: f32 = 82.0;

struct Player {
    session: Session,
    /// Runs the game if this is somebody else's.
    host: Option<Session>,
    robot: ActorId,
    ticks: u32,
    /// The key that is held to walk, if any.
    walking: Option<&'static str>,
    script: String,
}

impl Player {
    fn new() -> Self {
        Self::with(Session::start(GAME, None).expect("the level loads"), None)
    }

    fn with(session: Session, host: Option<Session>) -> Self {
        let robot = session.world.player.pawn.expect("the player has a robot");
        Self { session, host, robot, ticks: 0, walking: None, script: String::new() }
    }

    /// Plays in the game of another computer.
    fn far_away(weather: Weather) -> Self {
        let air = Air::default();
        let [mut host, mut session] = [(); 2].map(|()| Session::start(GAME, None).expect("the level loads"));
        let address = host.host(Rough::new(air.wire(), weather, 1), false);
        session.join(Rough::new(air.wire(), weather, 2), address);
        for _ in 0..600 {
            host.tick(STEP, SIZE);
            session.tick(STEP, SIZE);
            if session.is_playing() {
                break;
            }
        }
        Self::with(session, Some(host))
    }

    fn act(&mut self, action: &str) {
        let time = f64::from(self.ticks) * f64::from(STEP);
        writeln!(self.script, "{time:.6} {action}").unwrap();
        let mut now = Script::parse(&format!("0 {action}")).unwrap();
        now.play(0.0, |input| self.session.handle(input));
    }

    fn tick(&mut self) {
        if let Some(host) = &mut self.host {
            host.tick(STEP, SIZE);
        }
        assert!(self.session.tick(STEP, SIZE), "nobody wants to leave");
        self.ticks += 1;
    }

    fn wait(&mut self, seconds: f32) {
        self.walk(None);
        (0..(seconds / STEP) as u32).for_each(|_| self.tick());
    }

    fn walk(&mut self, key: Option<&'static str>) {
        if key != self.walking {
            if let Some(old) = self.walking {
                self.act(&format!("-{old}"));
            }
            if let Some(new) = key {
                self.act(&format!("+{new}"));
            }
            self.walking = key;
        }
    }

    fn at(&self) -> Vec3 {
        self.session.world.actor_transform(self.robot).translation
    }

    fn movement(&self) -> &CharacterMovement {
        let world = &self.session.world;
        world.find_component(self.robot).and_then(|id| world.component(id)).expect("robots can move")
    }

    /// Moves the mouse towards a place. Returns by how many degrees the camera
    /// still misses it.
    fn look(&mut self, to: Vec2) -> f32 {
        let way = to - self.at().truncate();
        let yaw = self.session.world.player.control_rotation.yaw;
        let turn = wrap_degrees(way.y.atan2(way.x).to_degrees() - yaw);
        let mouse = (turn * 1.2).clamp(-40.0, 40.0).round();
        if mouse != 0.0 {
            self.act(&format!("MouseX={mouse}"));
        }
        turn.abs()
    }

    fn look_at(&mut self, x: f32, y: f32) {
        self.walk(None);
        while self.look(Vec2::new(x, y)) > 1.0 {
            self.tick();
        }
    }

    fn go(&mut self, x: f32, y: f32) {
        let goal = Vec2::new(x, y);
        for _ in 0..60 * 12 {
            if self.at().truncate().distance(goal) < 40.0 {
                return;
            }
            let ahead = self.look(goal) < 40.0;
            self.walk(ahead.then_some("W"));
            self.tick();
        }
        panic!("stuck at {} on the way to {goal}", self.at());
    }

    /// Jumps from standing onto the middle of something whose top is at `z`,
    /// steering in the air like a player does.
    fn jump(&mut self, x: f32, y: f32, z: f32) {
        self.look_at(x, y);
        let goal = Vec2::new(x, y);
        let ahead = (goal - self.at().truncate()).normalize();
        self.act("+SpaceBar");
        self.tick();
        self.act("-SpaceBar");
        while self.movement().is_falling() {
            let velocity = self.movement().velocity();
            let height = self.at().z - STANDING - z;
            let time = (velocity.z + (velocity.z.powi(2) + 2.0 * 980.0 * height).max(0.0).sqrt()) / 980.0;
            let lands = self.at().truncate() + velocity.truncate() * time;
            let missing = (goal - lands).dot(ahead);
            self.walk(match missing {
                20.0.. => Some("W"),
                ..=-20.0 => Some("S"),
                _ => None,
            });
            self.tick();
        }
        assert!((self.at().z - STANDING - z).abs() < 5.0, "landed at {}, not on ({x}, {y}, {z})", self.at());
    }

    fn height_of_lift(&self) -> f32 {
        let world = &self.session.world;
        world.actor_transform(world.find_actor("Lift").expect("there is a lift")).translation.z
    }

    /// Runs after something until it is gone.
    fn chase(&mut self, name: &str) {
        self.act("+LeftShift");
        let mut last = None;
        for _ in 0..60 * 25 {
            let world = &self.session.world;
            let Some(prey) = world.find_actor(name).filter(|prey| world.is_alive(*prey)) else {
                self.act("-LeftShift");
                self.walk(None);
                return;
            };
            // To where it is going to be.
            let place = world.actor_transform(prey).translation.truncate();
            let speed = (place - last.replace(place).unwrap_or(place)) / STEP;
            let time = self.at().truncate().distance(place) / 760.0;
            let ahead = self.look(place + speed.clamp_length_max(700.0) * time * 0.8) < 50.0;
            self.walk(ahead.then_some("W"));
            self.tick();
        }
        panic!("{name} got away, and is at {:?}", last);
    }

    fn found(&mut self, left: usize) {
        // The host may need a moment to tell.
        for _ in 0..60 {
            if self.host.is_some() && props::embers_left(&self.session.world) != left {
                self.tick();
            }
        }
        assert_eq!(props::embers_left(&self.session.world), left, "at {}", self.at());
    }
}

/// From the beginning to the treasure.
fn play(player: &mut Player) {
    begin(player);
    finish(player);
}

/// Until the lift is halfway up.
fn begin(player: &mut Player) {
    player.wait(1.0);

    player.go(-900.0, -148.0);
    player.found(5);
    // Somebody has taken the next one and runs away with it.
    player.go(-1100.0, -450.0);
    player.chase("EmberWick");
    player.found(4);

    // Up the stairs to the terrace, and down the ramp.
    player.go(-350.0, -1100.0);
    player.go(450.0, -1100.0);
    player.go(900.0, -1100.0);
    player.go(1500.0, -900.0);
    player.found(3);
    player.go(1800.0, -560.0);
    player.go(1800.0, 100.0);

    // Through the slit into the gallery, and out at the front.
    player.go(1225.0, 560.0);
    player.go(1225.0, 950.0);
    player.go(1660.0, 950.0);
    player.found(2);
    player.go(480.0, 950.0);

    // Up the tower, over the stones and onto the roof of the gallery.
    player.go(-645.0, 1120.0);
    player.look_at(-645.0, 1400.0);
    while player.height_of_lift() > 8.5 {
        player.tick();
    }
    player.go(-645.0, 1400.0);
    player.look_at(-300.0, 1400.0);
    while player.height_of_lift() < 200.0 {
        player.tick();
    }
}

/// Scripts go on after a mistake and only say so, which nobody hears in a test.
pub fn nothing_was_wrong() {
    let warnings = log::since(0).into_iter().filter(|message| message.kind == log::Kind::Warning);
    let warnings: Vec<_> = warnings.map(|message| message.text).collect();
    assert!(warnings.is_empty(), "{warnings:#?}");
}

fn finish(player: &mut Player) {
    while player.height_of_lift() < 491.0 {
        player.tick();
    }
    player.go(-300.0, 1400.0);
    player.found(1);
    player.go(-170.0, 1380.0);
    player.jump(90.0, 1330.0, 485.0);
    player.jump(410.0, 1180.0, 455.0);
    player.jump(760.0, 1050.0, 380.0);
    player.go(1500.0, 950.0);
    player.found(0);

    // The beacon is lit and the gate is open.
    player.look_at(200.0, 0.0);
    player.wait(3.0);
    player.go(1600.0, 560.0);
    player.go(1900.0, 0.0);
    player.go(2200.0, 0.0);
    player.walk(Some("W"));
    while !player.session.world.ui.is_modal() {
        player.tick();
    }
    player.wait(1.5);
    assert!(player.session.world.ui.is_shown("ui/victory.ron"));
    nothing_was_wrong();
}

#[test]
fn a_guest_can_finish_the_game_over_a_bad_connection() {
    // As if the host was on another continent, and with one packet in twenty lost.
    let mut player = Player::far_away(Weather { lag: 0.06, jitter: 0.01, loss: 0.05, ..Weather::default() });
    play(&mut player);
    let host = player.host.as_ref().unwrap();
    assert!(host.world.ui.is_shown("ui/victory.ron"), "everybody has won");
    let behind = |name: &str| player.session.world.ui.number(name) - host.world.ui.number(name);
    assert_eq!((behind("game.time"), behind("embers.found")), (0.0, 0.0));
    println!("{} corrections in {} frames", player.session.corrections(), player.ticks);
    assert!(player.session.corrections() < 60, "{}", player.session.corrections());
}

/// The end of the video in `docs`: home by moonlight, past the lamps. Writes a
/// saved game and what to press from then on.
#[test]
#[ignore = "only prepares a video"]
fn a_walk_home_at_night() {
    let Ok(file) = std::env::var("RIVET_NIGHT") else { return };
    let mut player = Player::new();
    for ember in player.session.world.actors_of_class("Ember") {
        player.session.world.destroy(ember);
    }
    player.wait(112.0);
    let world = &mut player.session.world;
    let wick = world.find_actor("Wick").unwrap();
    let ground = world.actor_transform(world.find_actor("Lamp4").unwrap()).translation.z;
    for (id, x, y) in [(player.robot, -5830.0, 2620.0), (wick, -5950.0, 2900.0)] {
        world.teleport(id, Transform::at(Vec3::new(x, y, ground + 160.0)).with_rotation(Rotator::from_yaw(-60.0)));
    }
    world.player.control_rotation = Rotator::new(-4.0, -60.0, 0.0);
    player.wait(3.0);
    std::fs::write(format!("{file}.save"), player.session.saved_game().unwrap()).unwrap();
    player.script.clear();
    player.ticks = 0;
    for (x, y) in [(-5560.0, 1900.0), (-5420.0, 900.0), (-4900.0, 420.0), (-4050.0, -60.0), (-2900.0, -270.0)] {
        player.go(x, y);
    }
    player.go(-1750.0, -270.0);
    player.look_at(200.0, -400.0);
    player.wait(6.0);
    std::fs::write(file, &player.script).unwrap();
    nothing_was_wrong();
}

#[test]
fn a_saved_game_can_be_finished() {
    let mut player = Player::new();
    begin(&mut player);
    let file = player.session.saved_game().unwrap();
    let mut session = Session::start(GAME, None).unwrap();
    session.go_on_with(&file).unwrap();
    let mut later = Player::with(session, None);
    assert!(
        later.at().distance(player.at()) < 0.01 && later.height_of_lift() == player.height_of_lift(),
        "loaded at {:?} (lift {}) but saved at {:?} (lift {})",
        later.at(),
        later.height_of_lift(),
        player.at(),
        player.height_of_lift()
    );
    later.found(2);
    finish(&mut later);
    // Whoever has won has not won again after loading.
    let file = later.session.saved_game().unwrap();
    let mut session = Session::start(GAME, None).unwrap();
    session.go_on_with(&file).unwrap();
    (0..60).for_each(|_| assert!(session.tick(STEP, SIZE)));
    let sounds: Vec<_> = session.world.sounds().iter().map(|sound| sound.name.to_string()).collect();
    let is_quiet = ["beacon", "fireworks", "gate_shut"].iter().all(|loud| !sounds.iter().any(|x| x.contains(loud)));
    assert!(is_quiet, "{sounds:?}");
}

#[test]
fn playthrough() {
    let mut player = Player::new();
    play(&mut player);
    let screen = |name: &str| player.session.world.ui.find(name).map(|info| info.text);
    println!("finished: {}", screen("Time: 0:49").or(screen("Time: 0:50")).expect("the screen shows the time"));

    // The same inputs give the same game.
    let mut script = Script::parse(&player.script).unwrap();
    let mut again = Session::start(GAME, None).unwrap();
    for tick in 0..player.ticks {
        script.play(f64::from(tick) * f64::from(STEP), |input| again.handle(input));
        again.tick(STEP, SIZE);
    }
    assert_eq!(again.world.save_level(), player.session.world.save_level());

    if let Some(path) = std::env::var_os("RIVET_SCRIPT") {
        std::fs::write(path, &player.script).unwrap();
    }

    // And from the beginning.
    player.act("!again");
    player.wait(0.1);
    player.found(6);
    assert!(!player.session.world.ui.is_modal());
}
