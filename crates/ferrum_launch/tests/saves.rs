//! Saves games and goes on with them, the way players do.

use std::{path::PathBuf, sync::Arc};

use ferrum_engine::{
    Actor, Assets, ClassRegistry, Ctx, Datum, Object, PlayerInput, Request, Transform, Vec2, Vec3, World,
};
use ferrum_launch::{Game, Input, Label, Saves, Session};

const STEP: f32 = 1.0 / 60.0;
const SIZE: [u32; 2] = [1920, 1080];

/// Goes straight ahead while a key is held, and counts its steps.
#[derive(Default, Object)]
struct Walker {
    #[saved]
    steps: u32,
}

impl Actor for Walker {
    fn player_input(&mut self, ctx: &mut Ctx, dt: f32) {
        if ctx.world.input.action("Walk").active {
            self.steps += 1;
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

const FILES: &[(&str, &str)] = &[
    ("one.ron", r#"(name: "The first one", game_mode: (default_pawn: "Walker", menu: "pause.ron"))"#),
    ("two.ron", r#"(name: "two", game_mode: (default_pawn: "Walker"))"#),
    ("strict.ron", r#"(name: "strict", game_mode: (default_pawn: "Walker", quick_save: false))"#),
    (
        "pause.ron",
        r#"(kind: Menu, pauses: true, back: [Hide], values: {"engine.saves.a": 0}, root: (children: [
            (name: "save", text: "Save", press: [Save("a")]),
            (name: "load", at: (0, 0.5), text: "Load", press: [Load("a")], visible: "engine.saves.a"),
        ]))"#,
    ),
    ("texts/en.ron", "{}"),
    ("texts/vi.ron", "{}"),
];

fn session() -> Session {
    Session::with_assets(GAME, Arc::new(Assets::from_texts(FILES)), None).unwrap()
}

fn run(session: &mut Session, seconds: f32) {
    (0..(seconds / STEP).round() as u32).for_each(|_| assert!(session.tick(STEP, SIZE)));
}

fn walk(session: &mut Session, seconds: f32) {
    session.handle(Input::Press("W".into()));
    run(session, seconds);
    session.handle(Input::Release("W".into()));
}

fn press(session: &mut Session, key: &str) {
    session.handle(Input::Press(key.into()));
    session.tick(STEP, SIZE);
    session.handle(Input::Release(key.into()));
}

fn steps(session: &Session) -> u32 {
    session.world.actor::<Walker>(session.world.player.pawn.unwrap()).unwrap().steps
}

/// What it says for a moment.
fn notice(session: &Session) -> String {
    let is_shown = session.world.ui.is_shown("engine/notice.ron");
    match session.world.ui.get("engine.notice").filter(|_| is_shown) {
        Some(Datum::Text(text)) => text.clone(),
        _ => String::new(),
    }
}

/// A folder that is gone afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("ferrum-saves-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn two_keys_save_and_go_on() {
    let mut session = session();
    press(&mut session, "F7");
    assert_eq!(notice(&session), "There is no saved game yet");
    walk(&mut session, 1.0);
    press(&mut session, "F6");
    assert_eq!((steps(&session), notice(&session).as_str()), (60, "The game is saved"));
    walk(&mut session, 1.0);
    assert_eq!(steps(&session), 120);
    session.has_jumped = false;
    press(&mut session, "F7");
    assert!(session.has_jumped);
    assert_eq!((steps(&session), notice(&session).as_str()), (60, "The saved game goes on"));
    let place = session.world.actor_transform(session.world.player.pawn.unwrap()).translation;
    assert!((place.x - 300.0).abs() < 0.1, "{place}");
    run(&mut session, 4.0);
    assert_eq!(notice(&session), "");
    // In another level, too.
    session.world.ui.request(Request::Open("two.ron".to_owned()));
    run(&mut session, 0.1);
    assert_eq!((session.world.level_name(), steps(&session)), ("two", 0));
    press(&mut session, "F7");
    assert_eq!((session.world.level_name(), steps(&session)), ("The first one", 60));
    // What the player has chosen is not part of the game.
    session.world.ui.set("settings.language", "vi");
    run(&mut session, 0.1);
    press(&mut session, "F7");
    assert_eq!(session.world.ui.language, "vi");
    assert_eq!(notice(&session), "Chơi tiếp từ chỗ đã lưu");
}

#[test]
fn menus_and_scripts_can_ask_for_it() {
    let mut session = session();
    walk(&mut session, 0.5);
    press(&mut session, "Escape");
    run(&mut session, 0.1);
    assert!(session.world.ui.find("load").is_none(), "there is nothing to load");
    session.handle(Input::Click("save".to_owned()));
    run(&mut session, 0.2);
    assert_eq!(session.world.ui.get("engine.saves.a"), Some(&1.0.into()));
    assert_eq!(session.world.ui.get("engine.saves.a.level"), Some(&"The first one".into()));
    press(&mut session, "Escape");
    walk(&mut session, 0.5);
    press(&mut session, "Escape");
    run(&mut session, 0.1);
    session.handle(Input::Click("load".to_owned()));
    run(&mut session, 0.2);
    assert!(!session.world.ui.is_modal(), "whoever loads a game wants to play");
    assert_eq!(steps(&session), 30);
    session.world.ui.request(Request::Forget("a".to_owned()));
    run(&mut session, 0.1);
    assert_eq!(session.world.ui.get("engine.saves.a"), None);
    // Some games decide for themselves when players may save.
    session.world.ui.request(Request::Open("strict.ron".to_owned()));
    run(&mut session, 0.1);
    press(&mut session, "F6");
    assert_eq!(session.saved_games(), []);
    session.world.ui.request(Request::Save("campfire".to_owned()));
    run(&mut session, 0.1);
    let names: Vec<_> = session.saved_games().into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["campfire"]);
}

#[test]
fn damaged_files_do_not_end_the_game() {
    let mut session = session();
    walk(&mut session, 0.5);
    let file = session.saved_game().unwrap();
    walk(&mut session, 0.5);
    let middle = file.len() / 2;
    let text = String::from_utf8_lossy(&file[..file.windows(2).position(|two| two == b"\n\n").unwrap()]).into_owned();
    assert!(text.starts_with("Ferrum saved game\n") && text.contains("name: \"The first one\""), "{text}");
    let mut other = file.clone();
    other[file.len() - 20] ^= 0x55;
    for (file, expected) in [
        (&file[..file.len() - 9], "damaged"),
        (&file[..middle.min(40)], "not a saved game"),
        (&other[..], "damaged"),
        (b"something else", "not a saved game"),
        (b"", "not a saved game"),
    ] {
        let error = session.go_on_with(file).unwrap_err();
        assert!(error.contains(expected), "{error}");
        assert_eq!(steps(&session), 60, "the game goes on as if nothing had happened");
    }
    let game = Game { title: "Other", ..GAME };
    let mut other = Session::with_assets(game, session.world.assets().clone(), None).unwrap();
    assert!(other.go_on_with(&file).unwrap_err().contains("another game"));
    session.go_on_with(&file).unwrap();
    assert_eq!(steps(&session), 30);
}

#[test]
fn levels_that_are_in_no_file_are_saved_as_well() {
    let text = r#"(name: "new", game_mode: (default_pawn: "Walker"), actors: [(class: "PointLight", name: "Lamp")])"#;
    let mut first = Session::from_text(GAME, session().world.assets().clone(), "new", text).unwrap();
    walk(&mut first, 0.5);
    let file = first.saved_game().unwrap();
    let mut session = session();
    session.go_on_with(&file).unwrap();
    assert!(session.world.find_actor("Lamp").is_some() && steps(&session) == 30);
}

#[test]
fn saved_games_are_files_in_a_folder() {
    let folder = Folder::new("files");
    let mut session = session();
    walk(&mut session, 0.5);
    let file = session.saved_game().unwrap();
    let mut saves = Saves::in_folder(folder.0.join("saves"));
    assert_eq!((saves.list(), saves.read("one")), (vec![], Ok(None)));
    for name in ["one", "Trại-lửa_2"] {
        saves.write(name, file.clone()).unwrap();
        assert_eq!(saves.read(name).unwrap().as_ref(), Some(&file));
    }
    std::fs::write(folder.0.join("saves/broken.save"), "nothing").unwrap();
    std::fs::write(folder.0.join("saves/notes.txt"), "nothing").unwrap();
    let label =
        Label { game: "Test".into(), level: "one.ron".into(), name: "The first one".into(), ..Label::default() };
    let all = saves.list();
    assert_eq!(all.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["Trại-lửa_2", "one"]);
    for (_, found) in all {
        assert!((found.seconds - 0.5).abs() < 0.01 && found.moment > 1_700_000_000);
        assert_eq!(Label { seconds: 0.0, moment: 0, ..found }, label);
    }
    for name in ["", "../one", "a/b", "a.b", "C:"] {
        assert!(saves.write(name, Vec::new()).unwrap_err().contains("only letters"), "{name}");
    }
    saves.remove("one").unwrap();
    saves.remove("one").unwrap();
    assert_eq!(saves.list().len(), 1);
}
