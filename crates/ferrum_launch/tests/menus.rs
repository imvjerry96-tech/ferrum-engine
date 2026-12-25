//! Goes through the menus of a small game the way a player does.

use std::sync::Arc;

use ferrum_engine::{Actor, Assets, ClassRegistry, Ctx, Datum, Object, PlayerInput, Vec2, World};
use ferrum_launch::{Game, Input, Script, Session};

const STEP: f32 = 1.0 / 60.0;
const SIZE: [u32; 2] = [1920, 1080];

/// Walks for as long as a key is held.
#[derive(Default, Object)]
struct Walker {
    steps: i32,
}

impl Actor for Walker {
    fn player_input(&mut self, ctx: &mut Ctx, _: f32) {
        self.steps += i32::from(ctx.world.input.action("Walk").active);
    }
}

const LEVEL: &str = r#"(name: "one", game_mode: (default_pawn: "Walker", hud: ["bar.ron"], menu: "pause.ron"))"#;
const PAUSE: &str = r##"(kind: Menu, pauses: true, back: [Hide], root: (children: [
    (name: "resume", text: "#resume", press: [Hide], focus: true),
    (name: "again", at: (0, 0.2), text: "Again", press: [Restart]),
    (name: "next", at: (0, 0.4), text: "Next", press: [Open("two.ron")]),
    (name: "broken", at: (0, 0.6), text: "Broken", press: [Open("bad.ron")]),
    (name: "quit", at: (0, 0.8), text: "Quit", press: [Quit]),
    (name: "music", at: (1, 0), slider: (value: "settings.volume.music"), width: 200, height: 40),
    (name: "language", at: (1, 0.2), text: "{choice}",
     choice: (value: "settings.language", options: [("en", "English"), ("vi", "Tiếng Việt")])),
]))"##;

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

fn session() -> Session {
    let files = [
        ("one.ron", LEVEL),
        ("two.ron", r#"(name: "two", game_mode: (default_pawn: "Walker"))"#),
        ("bad.ron", r#"(name: "bad", game_mode: (default_pawn: "Nobody"))"#),
        ("bar.ron", r#"(root: (name: "bar", text: "bar"))"#),
        ("pause.ron", PAUSE),
        ("settings.ron", r#"{"settings.volume": 0.5}"#),
        ("texts/en.ron", r#"{"resume": "Resume"}"#),
        ("texts/vi.ron", r#"{"resume": "Chơi tiếp"}"#),
    ];
    Session::with_assets(GAME, Arc::new(Assets::from_texts(&files)), None).unwrap()
}

fn steps(session: &Session) -> i32 {
    session.world.actor::<Walker>(session.world.player.pawn.unwrap()).unwrap().steps
}

/// Plays a script, a second for every step of it.
fn play(session: &mut Session, script: &str) -> bool {
    let lines: Vec<_> = script.split(' ').enumerate().map(|(i, step)| format!("{i} {step}")).collect();
    let mut recorded = Script::parse(&lines.join("\n")).unwrap();
    (0..lines.len() * 60).all(|frame| {
        recorded.play(frame as f64 / 60.0, |input| session.handle(input));
        session.tick(STEP, SIZE)
    })
}

#[test]
fn the_game_stands_still_behind_its_menu() {
    let mut session = session();
    play(&mut session, "+W");
    assert_eq!(steps(&session), 60);
    play(&mut session, "+Escape -Escape");
    assert_eq!(steps(&session), 60, "the menu is open");
    assert!(session.sound_scene().paused && session.world.ui.is_shown("bar.ron"));
    play(&mut session, "-W !resume");
    assert_eq!(steps(&session), 60, "the key was let go while nobody looked");
    play(&mut session, "+W");
    assert_eq!(steps(&session), 120);
    // The same key opens and closes it.
    play(&mut session, "+Escape -Escape +Escape");
    assert!(!session.world.ui.is_modal());
}

#[test]
fn menus_start_levels_over_and_leave() {
    let mut session = session();
    play(&mut session, "+W +Escape @1819,20");
    session.has_jumped = false;
    session.handle(Input::Press("LeftMouseButton".into()));
    assert_eq!(session.world.ui.get("settings.volume.music"), Some(&Datum::Number(0.495)));
    play(&mut session, "-LeftMouseButton !again");
    assert!(session.has_jumped && !session.world.ui.is_modal() && session.world.ui.is_shown("bar.ron"));
    assert_eq!(steps(&session), 0);
    assert_eq!(session.world.ui.number("settings.volume.music"), 0.495, "what the player chose stays");

    play(&mut session, "+Escape !broken");
    assert_eq!(steps(&session), 0, "a level with mistakes does not end this one");
    play(&mut session, "!next");
    assert!(!session.world.ui.is_shown("bar.ron"));
    // This level has no menu.
    play(&mut session, "+W +Escape");
    assert!(steps(&session) > 100);
    play(&mut session, "-W");
    session.world.ui.show("pause.ron");
    session.tick(STEP, SIZE);
    assert!(!play(&mut session, "!quit"));
}

#[test]
fn settings_have_an_effect_at_once() {
    let mut session = session();
    assert_eq!(session.world.ui.number("settings.volume"), 0.5, "what the game suggests");
    play(&mut session, "+Escape");
    let text = |session: &Session, name: &str| session.world.ui.find(name).unwrap().text;
    assert_eq!((text(&session, "resume"), text(&session, "language")), ("Resume".into(), "English".into()));
    play(&mut session, "!language");
    assert_eq!((text(&session, "resume"), text(&session, "language")), ("Chơi tiếp".into(), "Tiếng Việt".into()));
    session.world.ui.set("settings.volume.voice", 0.25);
    session.tick(STEP, SIZE);
    let volumes = session.sound_scene().volumes;
    assert_eq!((volumes.all, volumes.voice, volumes.music), (0.5, 0.25, 1.0));
}

#[test]
fn the_mouse_can_be_made_slower() {
    let mut session = session();
    session.world.input.bind("Look", "MouseX", Vec2::X);
    session.world.ui.set("settings.mouse", 0.5);
    session.handle(Input::Axis("MouseX".into(), 8.0));
    session.tick(STEP, SIZE);
    assert_eq!(session.world.input.action("Look").value, Vec2::new(4.0, 0.0));
}
