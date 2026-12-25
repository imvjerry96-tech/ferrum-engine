//! Several robots in one courtyard.

use ferrum_engine::{ActorId, Rotator, Transform, Value, Vec3, World, components::SkeletalMesh};
use ferrum_launch::{Input, Session};
use ferrum_net::{Air, Rough, Weather};

use crate::{GAME, props, robot::COLORS};

const STEP: f32 = 1.0 / 60.0;
const SIZE: [u32; 2] = [1280, 720];

fn run(sessions: &mut [Session], seconds: f32) {
    for _ in 0..(seconds / STEP).round() as u32 {
        sessions.iter_mut().for_each(|session| assert!(session.tick(STEP, SIZE)));
    }
}

/// The first of them is the host.
fn together(names: &[&str]) -> Vec<Session> {
    let air = Air::default();
    let mut sessions: Vec<_> = names.iter().map(|_| Session::start(GAME, None).expect("the level loads")).collect();
    for (session, name) in sessions.iter_mut().zip(names) {
        session.world.ui.set("settings.name", *name);
    }
    let address = sessions[0].host(air.wire(), false);
    for guest in &mut sessions[1..] {
        guest.join(air.wire(), address);
    }
    run(&mut sessions, 1.0);
    assert!(sessions.iter().all(Session::is_playing));
    sessions
}

fn pawn(world: &World, player: u32) -> ActorId {
    world.players().into_iter().find(|other| other.id == player).unwrap().pawn.unwrap()
}

fn looks(world: &World, player: u32) -> String {
    let body = world.find_component::<SkeletalMesh>(pawn(world, player)).unwrap();
    world.component(body).unwrap().mesh.to_string()
}

#[test]
fn everybody_has_a_colour_and_a_name() {
    let sessions = together(&["", "Lan", "Minh"]);
    for session in &sessions {
        let world = &session.world;
        assert_eq!([0, 1, 2].map(|player| looks(world, player)), [COLORS[0], COLORS[1], COLORS[2]]);
        let names = [0, 1, 2].map(|player| world.property(pawn(world, player), "Name.text"));
        let text = |text: &str| Some(Value::Text(text.to_owned()));
        assert_eq!(names, [text("#player.nameless"), text("Lan"), text("Minh")]);
        assert_eq!(world.ui.number("net.players"), 3.0);
    }
    let assets = sessions[0].world.assets();
    let joints = |file: &str| {
        let model = assets.model(file).unwrap_or_else(|error| panic!("{file}: {error}"));
        model.mesh.skeleton.as_ref().unwrap().joints.iter().map(|joint| joint.name.clone()).collect::<Vec<_>>()
    };
    assert!(COLORS.iter().all(|file| joints(file) == joints(COLORS[0])));
}

#[test]
fn robots_see_the_names_of_others_but_not_their_own() {
    let mut sessions = together(&["Hoa", "Lan"]);
    // Side by side, and the guest looks at the host.
    let host = &mut sessions[0];
    let (first, second) = (pawn(&host.world, 0), pawn(&host.world, 1));
    host.world.teleport(first, Transform::at(Vec3::new(-1300.0, 300.0, 90.0)));
    host.world.teleport(second, Transform::at(Vec3::new(-1700.0, 300.0, 90.0)));
    sessions.iter_mut().for_each(|session| session.world.player.control_rotation = Rotator::ZERO);
    run(&mut sessions, 1.0);
    let names = |session: &Session| -> Vec<String> {
        let boxes = session.world.ui.boxes().into_iter().filter(|info| info.widget == "ui/name.ron");
        boxes.map(|info| info.text).collect()
    };
    assert_eq!(names(&sessions[1]), ["Hoa"]);
    assert_eq!(names(&sessions[0]), [""; 0], "the other one is behind");
}

#[test]
fn all_embers_together_open_the_gate_and_the_host_can_begin_again() {
    let mut sessions = together(&["Hoa", "Lan"]);
    let left = |sessions: &[Session]| [0, 1].map(|i| props::embers_left(&sessions[i].world));
    let gate = |session: &Session| {
        let gate = session.world.actors_of_class("Gate")[0];
        session.world.actor_transform(gate).translation.z
    };
    let closed = gate(&sessions[0]);
    for round in 0..6_u32 {
        let world = &mut sessions[0].world;
        let (ember, _) = world.actors_of_type::<props::Ember>().next().expect("one is left");
        let there = world.actor_transform(ember).translation;
        let robot = pawn(world, round % 2);
        world.teleport(robot, Transform::at(there));
        run(&mut sessions, 0.4);
        assert_eq!(left(&sessions), [5 - round as usize; 2]);
        let found = [0, 1].map(|i| sessions[i].world.ui.number("embers.found"));
        assert_eq!(found, [round as f32 + 1.0; 2]);
    }
    run(&mut sessions, 4.0);
    let heights = [0, 1].map(|i| gate(&sessions[i]));
    assert!(heights[0] < closed - 200.0 && (heights[0] - heights[1]).abs() < 1.0, "{heights:?}");

    // Whoever comes to the treasure first has won for all.
    let robot = pawn(&sessions[0].world, 1);
    sessions[0].world.teleport(robot, Transform::at(Vec3::new(2450.0, 0.0, 100.0)));
    run(&mut sessions, 1.5);
    assert!(sessions.iter().all(|session| session.world.ui.is_shown("ui/victory.ron")));
    let button = |session: &Session| session.world.ui.find("again").is_some();
    assert_eq!((button(&sessions[0]), button(&sessions[1])), (true, false), "only the host can do that");
    sessions[0].handle(Input::Click("again".to_owned()));
    run(&mut sessions, 1.0);
    assert_eq!(left(&sessions), [6; 2]);
    assert!(sessions.iter().all(|session| session.is_playing() && !session.world.ui.is_modal()));
    assert_eq!([0, 1].map(|i| looks(&sessions[i].world, 1)), [COLORS[1]; 2]);
}

#[test]
fn a_guest_rides_the_lift_without_a_jolt() {
    let air = Air::default();
    let weather = Weather { lag: 0.06, jitter: 0.01, loss: 0.05, ..Weather::default() };
    let mut sessions = [(); 2].map(|()| Session::start(GAME, None).expect("the level loads"));
    let address = sessions[0].host(Rough::new(air.wire(), weather, 1), false);
    sessions[1].join(Rough::new(air.wire(), weather, 2), address);
    run(&mut sessions, 1.5);
    let world = &mut sessions[0].world;
    let lift = world.find_actor("Lift").expect("there is a lift");
    let place = world.actor_transform(lift).translation + Vec3::Z * 100.0;
    world.teleport(pawn(world, 1), Transform::at(place));
    run(&mut sessions, 1.0);
    let (before, mut highest) = (sessions[1].corrections(), 0.0_f32);
    for _ in 0..600 {
        run(&mut sessions, STEP);
        let world = &sessions[1].world;
        let [robot, lift] = [pawn(world, 1), lift].map(|actor| world.actor_transform(actor).translation);
        assert!((robot.z - lift.z - 92.0).abs() < 8.0, "{robot} on {lift}");
        highest = highest.max(robot.z);
    }
    assert!(highest > 570.0, "{highest}");
    let corrections = sessions[1].corrections() - before;
    assert!(corrections < 10, "{corrections} corrections");
}

#[test]
fn a_menu_opens_and_closes_the_game_for_others() {
    let mut sessions = [Session::start(GAME, None).unwrap()];
    let session = &mut sessions[0];
    session.world.ui.set("settings.language", "vi");
    session.handle(Input::Press("Escape".into()));
    session.tick(STEP, SIZE);
    session.handle(Input::Click("together".to_owned()));
    session.tick(STEP, SIZE);
    let ui = |session: &Session, name: &str| session.world.ui.find(name).is_some();
    assert!(ui(session, "host") && ui(session, "join") && !ui(session, "close"));

    // Any port will do, so that tests do not get in each other's way.
    let address = session.host_at(0, false).unwrap();
    run(&mut sessions, 0.5);
    let session = &mut sessions[0];
    assert!(ui(session, "close") && !ui(session, "host"));
    let line = format!("Phòng đang mở ở địa chỉ {address}");
    assert!(session.world.ui.boxes().iter().any(|info| line.starts_with(&info.text) && info.text.contains("địa chỉ")));
    session.handle(Input::Click("close".to_owned()));
    run(&mut sessions, 0.5);
    let session = &mut sessions[0];
    assert!(ui(session, "host") && !session.is_online());
    for info in session.world.ui.boxes().iter().filter(|info| !info.role.is_empty()) {
        let (min, max) = (info.rect.min, info.rect.max);
        assert!(min.min_element() >= 0.0 && max.x <= 1280.0 && max.y <= 720.0, "{info:?}");
    }
}
