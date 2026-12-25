//! Several computers join each other's games, as their players ask for it.

use std::sync::Arc;

use ferrum_engine::{
    Actor, ActorId, Assets, ClassRegistry, Ctx, Object, Part, PlayerInput, Transform, Vec2, Vec3, World,
};
use ferrum_launch::{Game, Input, Session};
use ferrum_net::Air;

const STEP: f32 = 1.0 / 60.0;
const SIZE: [u32; 2] = [1920, 1080];

/// Goes straight ahead while a key is held.
#[derive(Default, Object)]
struct Walker;

impl Actor for Walker {
    fn player_input(&mut self, ctx: &mut Ctx, dt: f32) {
        if ctx.world.input.action("Walk").active {
            let transform = ctx.transform();
            ctx.set_transform(Transform { translation: transform.translation + Vec3::X * 300.0 * dt, ..transform });
        }
    }
}

const GAME: Game = Game {
    title: "Test",
    content: "",
    level: "one.ron",
    register: |classes: &mut ClassRegistry| classes.register::<Walker>(),
    bind_input: |input: &mut PlayerInput| {
        input.bind("Walk", "W", Vec2::X);
    },
    status: |_: &World| String::new(),
};

const ONE: &str = r#"(name: "one", game_mode: (default_pawn: "Walker", menu: "pause.ron"),
    actors: [(class: "PlayerStart", name: "Start", location: (0, 0, 100))])"#;
const PAUSE: &str = r#"(kind: Menu, pauses: true, back: [Hide], values: {"settings.address": ""}, root: (layout: Column, children: [
    (name: "resume", text: "Resume", press: [Hide], focus: true),
    (name: "again", text: "Again", press: [Restart]),
    (name: "next", text: "Next", press: [Open("two.ron")]),
    (name: "join", text: "Join", press: [Join("settings.address")]),
    (name: "leave", text: "Leave", press: [Leave]),
]))"#;

fn session(one: &str) -> Session {
    let files = [
        ("one.ron", one),
        ("two.ron", r#"(name: "two", game_mode: (default_pawn: "Walker", menu: "pause.ron"))"#),
        ("pause.ron", PAUSE),
        ("texts/en.ron", "{}"),
        ("texts/vi.ron", r#"{"the host has closed the game": "Chủ phòng đã đóng trò chơi", "OK": "Được"}"#),
        ("settings.ron", r#"{"settings.name": "Tí"}"#),
    ];
    Session::with_assets(GAME, Arc::new(Assets::from_texts(&files)), None).unwrap()
}

fn run(sessions: &mut [Session], seconds: f32) {
    for _ in 0..(seconds / STEP).round() as u32 {
        sessions.iter_mut().for_each(|session| assert!(session.tick(STEP, SIZE)));
    }
}

/// Two of them, the second one at the first one's.
fn together() -> [Session; 2] {
    let air = Air::default();
    let mut sessions = [session(ONE), session(ONE)];
    let host = sessions[0].host(air.wire(), false);
    sessions[1].join(air.wire(), host);
    run(&mut sessions, 1.0);
    assert!(sessions[1].is_playing());
    sessions
}

fn click(session: &mut Session, name: &str) {
    session.handle(Input::Click(name.to_owned()));
    session.tick(STEP, SIZE);
}

fn message(session: &Session) -> String {
    let info =
        session.world.ui.boxes().into_iter().find(|info| info.widget == "engine/online.ron" && info.role.is_empty());
    info.map(|info| info.text).unwrap_or_default()
}

fn pawn(world: &World, player: u32) -> ActorId {
    world.players().into_iter().find(|other| other.id == player).unwrap().pawn.unwrap()
}

#[test]
fn a_menu_does_not_stop_the_game_of_others() {
    let mut sessions = together();
    let [host, guest] = &mut sessions;
    assert_eq!((host.world.part(), guest.world.part()), (Part::Host, Part::Guest));
    let names: Vec<_> = host.world.players().iter().map(|player| player.name.clone()).collect();
    assert_eq!(names, ["Tí", "Tí"]);
    guest.handle(Input::Press("W".into()));
    host.handle(Input::Press("Escape".into()));
    let time = host.world.time();
    run(&mut sessions, 1.0);
    let [host, guest] = &mut sessions;
    assert!(host.world.ui.is_modal() && host.world.time() > time + 0.9);
    let place = |session: &Session| session.world.actor_transform(pawn(&session.world, 1)).translation.x;
    assert!(place(host) > 250.0 && place(guest) > place(host), "{} and {}", place(host), place(guest));
    let numbers = |session: &Session| {
        ["net.hosting", "net.joined", "net.joining", "net.players"].map(|x| session.world.ui.number(x))
    };
    assert_eq!((numbers(host), numbers(guest)), ([1.0, 0.0, 0.0, 2.0], [0.0, 1.0, 0.0, 2.0]));
}

#[test]
fn everybody_goes_where_the_host_goes() {
    let mut sessions = together();
    sessions[0].handle(Input::Press("Escape".into()));
    run(&mut sessions, 0.1);
    click(&mut sessions[0], "next");
    run(&mut sessions, 1.0);
    assert!(sessions[1].is_playing() && sessions[1].world.find_actor("Start").is_none(), "that was in the other level");
    assert_eq!(sessions[1].world.players().len(), 2);

    // Guests cannot do that.
    sessions[1].handle(Input::Press("Escape".into()));
    run(&mut sessions, 0.1);
    let time = sessions[1].world.time();
    click(&mut sessions[1], "again");
    run(&mut sessions, 0.5);
    assert!(sessions[1].world.time() > time && sessions[1].is_playing());
}

#[test]
fn whoever_is_sent_away_learns_why_and_plays_alone() {
    let mut sessions = together();
    sessions[1].world.ui.language = "vi".to_owned();
    sessions[1].world.ui.set("settings.language", "vi");
    sessions[0].leave();
    assert_eq!((sessions[0].world.part(), sessions[0].world.pawns().len()), (Part::Alone, 1));
    run(&mut sessions, 0.5);
    let guest = &mut sessions[1];
    assert_eq!(message(guest), "Chủ phòng đã đóng trò chơi");
    assert_eq!((guest.world.part(), guest.world.pawns().len(), guest.is_online()), (Part::Alone, 1, false));
    let start = guest.world.actor_transform(pawn(&guest.world, 0)).translation;
    click(guest, "Được");
    guest.handle(Input::Press("W".into()));
    run(&mut sessions, 1.0);
    let guest = &sessions[1];
    assert_eq!(message(guest), "");
    let place = guest.world.actor_transform(pawn(&guest.world, 0)).translation;
    assert!(place.x > start.x + 200.0, "the keys work again: {place}");
}

#[test]
fn nobody_joins_with_other_levels() {
    let air = Air::default();
    let other = ONE.replace("(0, 0, 100)", "(0, 0, 200)");
    let mut sessions = [session(ONE), session(&other)];
    let host = sessions[0].host(air.wire(), false);
    sessions[1].join(air.wire(), host);
    assert_eq!(message(&sessions[1]), "", "not laid out yet");
    run(&mut sessions[1..], 0.1);
    assert_eq!(message(&sessions[1]), "Looking for the game");
    run(&mut sessions, 1.0);
    assert_eq!(message(&sessions[1]), "The host has another version of the levels or scripts");
    assert!(!sessions[1].is_online() && sessions[0].world.players().len() == 1);

    // Nobody is there, and the player gives up.
    let nowhere = "127.0.0.1:99".parse().unwrap();
    sessions[1].join(air.wire(), nowhere);
    run(&mut sessions[1..], 1.0);
    assert!(!sessions[1].is_playing());
    click(&mut sessions[1], "Cancel");
    run(&mut sessions[1..], 1.0);
    assert!(sessions[1].is_playing() && message(&sessions[1]).is_empty());
    sessions[1].join(air.wire(), nowhere);
    run(&mut sessions[1..], 11.0);
    assert_eq!(message(&sessions[1]), "Nobody answers");
}

#[test]
fn levels_that_are_in_no_file_are_sent_along() {
    let air = Air::default();
    let guest = session(ONE);
    let text = r#"(name: "new", game_mode: (default_pawn: "Walker"), actors: [(class: "PointLight", name: "Lamp")])"#;
    let host = Session::from_text(GAME, guest.world.assets().clone(), "new", text).unwrap();
    let mut sessions = [host, guest];
    let address = sessions[0].host(air.wire(), false);
    sessions[1].join(air.wire(), address);
    run(&mut sessions, 1.0);
    assert!(sessions[1].is_playing() && sessions[1].world.find_actor("Lamp").is_some());
}

#[test]
fn guests_come_along_when_the_host_loads_a_game() {
    let mut sessions = together();
    let place = |session: &Session, player: u32| {
        let world = &session.world;
        world.actor_transform(pawn(world, player)).translation
    };
    sessions[0].handle(Input::Press("W".into()));
    run(&mut sessions, 10.0);
    sessions[0].handle(Input::Release("W".into()));
    sessions[0].handle(Input::Press("F6".into()));
    run(&mut sessions, 0.1);
    let (saved, time) = (place(&sessions[0], 0), sessions[0].world.time());
    assert!(saved.x > 2900.0);
    sessions[0].handle(Input::Press("W".into()));
    sessions[1].handle(Input::Press("W".into()));
    run(&mut sessions, 2.0);
    sessions.iter_mut().for_each(|session| session.handle(Input::Release("W".into())));
    // That is up to the host.
    sessions[1].handle(Input::Press("F7".into()));
    run(&mut sessions, 0.1);
    assert!(place(&sessions[0], 0).x > saved.x + 500.0);
    assert_eq!(sessions[1].world.ui.get("engine.notice"), Some(&"Only the host can load a game".into()));

    sessions[0].handle(Input::Press("F7".into()));
    run(&mut sessions, 1.0);
    let [host, guest] = &sessions;
    assert!(guest.is_playing() && host.world.time() < time + 1.1);
    for player in 0..2 {
        let places = [place(host, player), place(guest, player)];
        assert!(places[0].distance(places[1]) < 1.0 && places[0].distance(saved) < 200.0, "{places:?} and {saved}");
    }
    assert!(place(host, 0).distance(saved) < 1.0 && place(host, 1).distance(saved) > 100.0);
}

#[test]
fn games_find_each_other_through_real_sockets() {
    let mut sessions = [session(ONE), session(ONE)];
    let port = sessions[0].host_at(0, false).unwrap().port();
    sessions[1].join_at(&format!("127.0.0.1:{port}")).unwrap();
    for _ in 0..300 {
        run(&mut sessions, STEP);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(sessions[1].is_playing() && sessions[0].world.players().len() == 2);
    assert!(sessions[1].join_at("not an address").unwrap_err().contains("192.168.1.20"));
}
