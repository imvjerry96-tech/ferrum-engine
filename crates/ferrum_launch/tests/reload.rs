//! Editing a game's files while it runs.

use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime},
};

use ferrum_engine::{Assets, Transform, Vec3};
use ferrum_launch::{Game, Session};

const LEVEL: &str = r#"(name: "Test", actors: [
    (class: "StaticMeshActor", name: "Box", location: (100, 0, 0)),
    (class: "StaticMeshActor", name: "Table", location: (0, 500, 0), properties: {"Mesh.mesh": "models/table.ron"}),
])"#;

/// One metre high.
const TABLE: &str = "(parts: [(shape: Box(size: (200, 100, 10)), at: (0, 0, 95))])";

const GAME: Game = Game {
    title: "Test",
    content: "does/not/exist",
    level: "levels/test.ron",
    register: |_| {},
    bind_input: |_| {},
    status: |world| format!("{} actors", world.actor_count()),
};

struct Content(PathBuf);

impl Content {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("ferrum_{name}_{}", std::process::id()));
        let content = Self(folder);
        content.write("levels/test.ron", LEVEL, 100);
        content.write("models/table.ron", TABLE, 100);
        content
    }

    /// File systems only notice changes that are some time apart, so the time
    /// is set by hand.
    fn write(&self, file: &str, text: &str, seconds_ago: u64) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        let time = SystemTime::now() - Duration::from_secs(seconds_ago);
        fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
    }

    fn play(&self) -> Session {
        Session::with_assets(GAME, Arc::new(Assets::from_folder(&self.0)), None).unwrap()
    }
}

impl Drop for Content {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_game_can_live_in_memory() {
    let files = Assets::from_texts(&[("levels/test.ron", LEVEL), ("models/table.ron", TABLE)]);
    let mut session = Session::with_assets(GAME, Arc::new(files), None).unwrap();
    assert_eq!(session.status(), "2 actors");
    assert_eq!(session.scene(None).all_meshes().nth(1).unwrap().mesh.name, "models/table.ron");
    let Err(error) = Session::start(GAME, Some("nowhere.ron".as_ref())) else { panic!("there is no such file") };
    assert!(error.to_string().contains("nowhere.ron"), "{error}");
}

#[test]
fn missing_content_is_found_before_the_game_starts() {
    let files = Assets::from_texts(&[("levels/test.ron", LEVEL), ("models/chair.ron", TABLE)]);
    let error = Session::with_assets(GAME, Arc::new(files), None).err().unwrap().to_string();
    assert_eq!(
        error,
        "levels/test.ron:\n`Table`: models/table.ron: there is no models/table.ron; models has chair.ron"
    );
}

#[test]
fn a_changed_level_replaces_the_old_one_unless_it_is_broken() {
    let content = Content::new("level");
    let mut session = content.play();
    assert!(!session.reload_if_changed(), "nothing happened yet");

    let mut save = |text: String, seconds_ago| {
        content.write("levels/test.ron", &text, seconds_ago);
        let reloaded = session.reload_if_changed();
        let found = session.world.find_actor("Box").expect("the box is there");
        (reloaded, session.world.actor_transform(found))
    };
    assert_eq!(save(LEVEL.replace("100", "250"), 90), (true, Transform::at(Vec3::X * 250.0)));
    assert_eq!(save(LEVEL.replace("StaticMeshActor", "Tpyo"), 80), (false, Transform::at(Vec3::X * 250.0)));
    assert_eq!(save(LEVEL.replace("100", "300"), 70), (true, Transform::at(Vec3::X * 300.0)));
}

#[test]
fn a_changed_part_of_a_level_starts_it_over_too() {
    let content = Content::new("inset");
    let lamp =
        |x: f32| format!("(name: \"Lamp\", actors: [(class: \"PointLight\", name: \"Bulb\", location: ({x}, 0, 0))])");
    content.write("levels/lamp.ron", &lamp(10.0), 100);
    let house = "(name: \"House\", actors: [(class: \"levels/lamp.ron\", name: \"Lamp\", location: (0, 5, 0))])";
    content.write("levels/house.ron", house, 100);
    let end = LEVEL.rfind(']').unwrap();
    let level = format!(
        "{}, (class: \"levels/house.ron\", name: \"House\"){}",
        LEVEL[..end].trim_end_matches([',', '\n', ' ']),
        &LEVEL[end..]
    );
    content.write("levels/test.ron", &level, 100);
    let mut session = content.play();
    let place = |session: &Session| {
        let bulb = session.world.find_actor("House/Lamp/Bulb").expect("the bulb is there");
        session.world.actor_transform(bulb).translation
    };
    assert_eq!(place(&session), Vec3::new(10.0, 5.0, 0.0));
    content.write("levels/lamp.ron", &lamp(20.0), 90);
    assert!(session.reload_if_changed());
    assert_eq!(place(&session), Vec3::new(20.0, 5.0, 0.0));
    // A mistake keeps the level as it is, until it is mended.
    content.write("levels/lamp.ron", "(name: ", 80);
    assert!(!session.reload_if_changed());
    assert_eq!(place(&session), Vec3::new(20.0, 5.0, 0.0));
    content.write("levels/lamp.ron", &lamp(30.0), 70);
    assert!(session.reload_if_changed());
    assert_eq!(place(&session), Vec3::new(30.0, 5.0, 0.0));
}

#[test]
fn a_changed_model_is_swapped_while_the_game_goes_on() {
    let content = Content::new("model");
    let mut session = content.play();
    let height = |session: &Session| {
        let above = Vec3::new(50.0, 500.0, 900.0);
        session.world.physics.line_trace(above, above - Vec3::Z * 2000.0, None).unwrap().point.z
    };
    assert!((height(&session) - 100.0).abs() < 0.01);
    session.world.tick(0.05);
    content.write("models/table.ron", &TABLE.replace("95", "145"), 50);
    assert!(!session.reload_if_changed(), "the level is still the same");
    assert!(session.world.time() > 0.04, "and goes on");
    assert!((height(&session) - 150.0).abs() < 0.01, "but the table got higher");
    assert_eq!(session.scene(None).all_meshes().nth(1).unwrap().mesh.bounds.max.z, 150.0);
}

/// Things that stand still for a while are drawn as a group. Whoever is hidden
/// has to leave it, and comes back afterwards.
#[test]
fn hidden_things_are_not_drawn() {
    let files = Assets::from_texts(&[("levels/test.ron", LEVEL), ("models/table.ron", TABLE)]);
    let mut session = Session::with_assets(GAME, Arc::new(files), None).unwrap();
    let names = |session: &mut Session| {
        let scene = session.scene(None);
        let mut names: Vec<_> = scene.all_meshes().map(|mesh| mesh.mesh.name.to_string()).collect();
        names.sort();
        names
    };
    let wait = |session: &mut Session| (0..60).for_each(|_| drop((session.tick(1.0 / 60.0, [64, 64]), names(session))));
    let everything = names(&mut session);
    assert_eq!(everything.len(), 2, "{everything:?}");
    let table = session.world.find_actor("Table").unwrap();
    // At first by itself, later as part of a group.
    for _ in 0..2 {
        assert!(session.world.is_visible(table));
        session.world.set_visible(table, false);
        assert!(!session.world.is_visible(table));
        assert_eq!(names(&mut session), everything[..1], "only the box is left");
        wait(&mut session);
        assert_eq!(names(&mut session), everything[..1], "also after a while");
        session.world.set_visible(table, true);
        assert_eq!(names(&mut session), everything, "it is back");
        wait(&mut session);
        assert_eq!(names(&mut session), everything);
    }
}

#[test]
fn effects_reach_the_renderer_with_their_own_clock() {
    const FIRE: &str = "(emitters: [(rate: 30, color: \"#ff8020\", glow: 5)])";
    let content = Content::new("effect");
    content.write("effects/fire.ron", FIRE, 100);
    let mut session = content.play();
    session.world.tick(0.05);
    let place = Transform::at(Vec3::new(1.0, 2.0, 3.0));
    session.world.spawn_effect("effects/fire.ron", place);
    (0..3).for_each(|_| session.world.tick(0.05));
    let scene = session.scene(None);
    let [fire] = &scene.effects[..] else { panic!("one effect, not {}", scene.effects.len()) };
    assert_eq!((fire.effect.emitters.len(), fire.transform.translation), (1, place.translation));
    assert!((fire.time - 0.15).abs() < 1e-6 && fire.time == fire.emitted, "{}", fire.time);

    // Saving the file changes the fire that is burning.
    let before = fire.effect.id;
    content.write("effects/fire.ron", &FIRE.replace("30", "60"), 50);
    session.reload_if_changed();
    let scene = session.scene(None);
    assert!(scene.effects[0].effect.id != before && scene.effects[0].effect.emitters[0].rate == 60.0);
}
