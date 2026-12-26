//! Works with the editor like a person: with a mouse, a keyboard, and by what
//! can be read on the screen.

use std::{fs, path::PathBuf, process};

use egui::{PointerButton, Pos2, vec2};
use ferrum_core::Vec3;
use ferrum_engine::{ActorEntry, Value, Vec2};
use ferrum_launch::{Game, Input, Options};

use crate::{headless::Robot, reader::Reader};

const GAME: Game = Game {
    title: "Test",
    content: "",
    level: "levels/yard.ron",
    register: |_| (),
    bind_input: |_| (),
    status: |_| String::new(),
};

const YARD: &str = r#"(
    name: "Yard",
    actors: [
        (class: "PlayerStart", location: (-600, 0, 200), rotation: (-15, 0, 0)),
        (class: "DirectionalLight", name: "Sun", rotation: (-50, 30, 0)),
        (class: "StaticMeshActor", name: "Floor", location: (0, 0, -50), scale: (40, 40, 1)),

        // ---- Boxes ----
        // The one in the middle.
        (class: "StaticMeshActor", name: "Box", location: (0, 0, 50)),
        (class: "scripts/spin.rhai", name: "Spinner", location: (0, 300, 50)),
    ],
)
"#;

const SPIN: &str = r#"// Degrees in a second.
let speed = 90.0;

fn construct() {
    this.add("StaticMesh", "Mesh", #{ mesh: "Cylinder" });
}

fn tick(dt) {
    this.rotation.yaw += this.speed * dt;
}
"#;

/// A person in front of the editor, with a game of their own.
struct Person {
    robot: Robot,
    content: PathBuf,
}

impl Person {
    fn new(name: &str) -> Self {
        Self::in_level(name, YARD)
    }

    fn in_level(name: &str, level: &str) -> Self {
        Self::with_files(name, level, &[])
    }

    fn with_files(name: &str, level: &str, more: &[(&str, &str)]) -> Self {
        let content = std::env::temp_dir().join(format!("ferrum-editor-{}-{name}", process::id())).join("content");
        for (file, text) in [("levels/yard.ron", level), ("scripts/spin.rhai", SPIN)].iter().chain(more) {
            let path = content.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let options = Options { size: [1280, 800], content: Some(content.clone()), ..Options::default() };
        let mut person = Self { robot: Robot::open(GAME, &options).unwrap(), content };
        person.wait(3);
        person
    }

    fn wait(&mut self, frames: usize) {
        (0..frames).for_each(|_| self.robot.frame());
    }

    fn click(&mut self, label: &str) {
        assert!(self.robot.find(label).is_some(), "no `{label}` in:\n{}", self.robot.describe());
        self.robot.take(Input::Click(label.to_owned()));
        self.wait(4);
    }

    fn keys(&mut self, keys: &str) {
        let keys: Vec<_> = keys.split('+').collect();
        keys.iter().for_each(|key| self.robot.take(Input::Press((*key).into())));
        self.wait(1);
        keys.iter().rev().for_each(|key| self.robot.take(Input::Release((*key).into())));
        self.wait(3);
    }

    fn write(&mut self, text: &str) {
        self.robot.take(Input::Text(text.to_owned()));
        self.wait(2);
    }

    fn point(&mut self, at: Pos2) {
        self.robot.take(Input::Pointer(Vec2::new(at.x, at.y)));
        self.wait(2);
    }

    fn click_at(&mut self, at: Pos2) {
        self.point(at);
        self.robot.press(PointerButton::Primary, true, 0);
        self.robot.press(PointerButton::Primary, false, 1);
        self.wait(4);
    }

    /// Takes hold of something and moves it, a little at a time.
    fn pull(&mut self, from: Pos2, to: Pos2) {
        self.point(from);
        self.robot.press(PointerButton::Primary, true, 0);
        self.wait(1);
        (1..=8).for_each(|step| self.point(from.lerp(to, step as f32 / 8.0)));
    }

    fn let_go(&mut self) {
        self.robot.press(PointerButton::Primary, false, 0);
        self.wait(3);
    }

    /// Where a point of the level is on the screen.
    fn find(&self, point: Vec3) -> Pos2 {
        let viewport = &self.robot.editor.viewport;
        let at = viewport.image().find(point).expect("it should be in the image");
        viewport.rect.min + vec2(at.x, at.y)
    }

    fn entry(&self, name: &str) -> &ActorEntry {
        &self.robot.editor.work.document.find(name).unwrap_or_else(|| panic!("there is no {name}")).data
    }

    fn names(&self) -> Vec<&str> {
        self.robot.editor.work.document.entries().iter().map(|entry| crate::work::label(&entry.data)).collect()
    }

    fn chosen(&self) -> Vec<String> {
        let work = &self.robot.editor.work;
        work.chosen.iter().map(|id| work.label(*id)).collect()
    }

    fn file(&self, name: &str) -> String {
        fs::read_to_string(self.content.join(name)).unwrap()
    }
}

impl Drop for Person {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.content.parent().unwrap());
    }
}

#[test]
fn the_keys_page_opens_and_loads() {
    let mut bot = Person::new("keys_page");
    bot.click("Keys");
    bot.wait(2);
    bot.click("Load");
    bot.wait(2);
}

#[test]
fn a_box_is_pulled_taken_back_and_saved() {
    let mut person = Person::new("pull");
    person.click_at(person.find(Vec3::new(0.0, 0.0, 60.0)));
    assert_eq!(person.chosen(), ["Box"]);

    // The arrow for Y points to the right.
    let middle = person.find(Vec3::new(0.0, 0.0, 50.0));
    let end = person.find(Vec3::new(0.0, 100.0, 50.0));
    let arrow = middle + (end - middle).normalized() * 60.0;
    let goal = arrow + (person.find(Vec3::new(0.0, 153.0, 50.0)) - middle);
    person.pull(arrow, goal);
    person.let_go();
    // In steps of 10 cm.
    assert_eq!(person.entry("Box").location, (0.0, 150.0, 50.0));

    person.keys("LeftControl+Z");
    assert_eq!(person.entry("Box").location, (0.0, 0.0, 50.0));
    assert_eq!(person.chosen(), ["Box"]);
    person.keys("LeftControl+Y");
    assert_eq!(person.entry("Box").location, (0.0, 150.0, 50.0));

    // Pressing Escape while pulling is as if nothing had happened.
    let arrow = arrow + (goal - arrow);
    person.pull(arrow, arrow + vec2(80.0, 0.0));
    assert_ne!(person.entry("Box").location.1, 150.0);
    person.keys("Escape");
    person.let_go();
    assert_eq!((person.entry("Box").location.1, person.chosen()), (150.0, vec!["Box".to_owned()]));

    person.keys("LeftControl+S");
    let expected = YARD.replace("name: \"Box\", location: (0, 0, 50)", "name: \"Box\", location: (0, 150, 50)");
    assert_eq!(person.file("levels/yard.ron"), expected);
    assert!(!person.robot.editor.work.document.is_changed());
}

#[test]
fn everything_that_can_be_seen_has_a_small_picture() {
    let files = [
        ("models/post.ron", "(parts: [(shape: Cylinder(radius: 10, height: 90))])"),
        ("materials/red.ron", "(base_color: (0.6, 0.1, 0.1))"),
        ("effects/smoke.ron", "(emitters: [(rate: 30, life: (1, 2), speed: (20, 40), look: Smoke, size: [(0, 20)])])"),
        ("levels/pair.ron", "(name: \"Pair\", actors: [(class: \"StaticMeshActor\", name: \"One\")])"),
    ];
    let mut person = Person::with_files("pictures", YARD, &files);
    person.robot.look();
    let finished = person.robot.editor.pictures.finished();
    for name in files.map(|(name, _)| name).into_iter().chain(["scripts/spin.rhai", "Cube"]) {
        assert!(finished.contains(name), "no picture of {name}, only of {finished:?}");
    }
}

#[test]
fn what_is_scrolled_away_cannot_be_clicked_on() {
    let row = |i| format!("(class: \"StaticMeshActor\", name: \"Row{i}\", location: (0, 0, {i}00)),\n");
    let rows: String = (0..80).map(row).collect();
    let mut person = Person::in_level("rows", &YARD.replace("// ---- Boxes ----", &(rows + "// ---- Boxes ----")));
    assert!(person.robot.find("Row1").is_some() && person.robot.find("Row79").is_none());
    person.click("find_actors");
    person.write("Row79");
    person.click("Row79");
    assert_eq!(person.chosen(), ["Row79"]);
}

#[test]
fn content_is_dragged_into_the_level() {
    let mut person = Person::new("drag");
    person.click("find content");
    person.write("spin");
    let from = person.robot.find("scripts/spin.rhai").unwrap().rect.center();
    let to = person.find(Vec3::new(-100.0, -200.0, 0.0));
    person.pull(from, to);
    // It is there already, but does not count until it is dropped.
    assert_eq!(person.names().last(), Some(&"Spin"));
    person.keys("Escape");
    person.let_go();
    assert_eq!(person.names().len(), 5);

    person.pull(from, to);
    person.let_go();
    let (x, y, _) = person.entry("Spin").location;
    assert!((x + 100.0).abs() < 10.0 && (y + 200.0).abs() < 10.0, "{x} {y}");
    assert_eq!(person.chosen(), ["Spin"]);
    person.keys("LeftControl+Z");
    assert_eq!(person.names().len(), 5);
}

#[test]
fn properties_are_typed() {
    let mut person = Person::new("type");
    person.click("Spinner");
    assert_eq!(person.chosen(), ["Spinner"]);
    person.click("Location Z");
    person.keys("LeftControl+A");
    person.write("75.5");
    person.keys("Enter");
    assert_eq!(person.entry("Spinner").location, (0.0, 300.0, 75.5));

    // What the script brings along can be changed as well.
    person.click("Speed");
    person.keys("LeftControl+A");
    person.write("45");
    person.keys("Enter");
    let entry = person.entry("Spinner");
    assert_eq!(entry.properties.get("speed"), Some(&Value::Float(45.0)), "{:?}", entry.properties);
    // The usual value does not have to be written down.
    person.click("Reset Speed");
    assert!(person.entry("Spinner").properties.is_empty());

    person.click("Mesh");
    person.write("cub");
    person.keys("Enter");
    assert_eq!(person.entry("Spinner").properties.get("Mesh.mesh"), Some(&Value::Text("Cube".to_owned())));
}

#[test]
fn a_level_is_played_without_being_changed() {
    let mut person = Person::new("play");
    person.click("Play");
    assert!(person.robot.editor.play.is_some());
    person.wait(60);
    let world = &person.robot.editor.play.as_ref().unwrap().world;
    let spinner = world.find_actor("Spinner").unwrap();
    let yaw = world.actor_transform(spinner).rotator().yaw;
    assert!((60.0..120.0).contains(&yaw), "{yaw}");
    person.keys("F5");
    assert!(person.robot.editor.play.is_none());
    assert!(!person.robot.editor.work.document.is_changed());
}

#[test]
fn files_are_changed_from_both_sides() {
    let mut person = Person::new("files");
    // Somebody else, such as a program, changes the level.
    let path = person.content.join("levels/yard.ron");
    fs::write(&path, YARD.replace("location: (0, 300, 50)", "location: (0, 400, 50)")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(450));
    person.wait(3);
    assert_eq!(person.entry("Spinner").location.1, 400.0);
    assert!(!person.robot.editor.work.document.is_changed());

    // Scripts can be changed in the editor. Everything follows at once.
    let mut reader = Reader::open("scripts/spin.rhai", &person.robot.editor.work).unwrap();
    assert!(!reader.is_changed());
    reader.replace("\"Cylinder\"", "\"Cube\"");
    reader.save(&person.robot.editor.work).unwrap();
    assert!(person.file("scripts/spin.rhai").contains("mesh: \"Cube\""));
    std::thread::sleep(std::time::Duration::from_millis(450));
    person.wait(3);
    let stage = &person.robot.editor.work.stage;
    let spinner = person.robot.editor.work.document.find("Spinner").unwrap().id;
    let fields = stage.fields(spinner);
    let mesh = fields.iter().find(|field| field.name() == "Mesh.mesh").unwrap();
    assert_eq!(stage.value(mesh), Some(Value::Text("Cube".to_owned())));
}

/// Everything opens, and everything in it has a name in both languages.
#[test]
fn every_menu_and_panel_opens() {
    let mut person = Person::new("open");
    person.click("Box");
    for (menu, entry) in [
        ("File", "Read the level as text"),
        ("Edit", "Choose everything"),
        ("View", "Show what is chosen"),
        ("Help", "Keys and mouse"),
    ] {
        person.click(menu);
        person.click(entry);
    }
    person.click("Good");
    for page in ["Log", "Problems", "Text", "Content", "Whole level", "Details"] {
        person.click(page);
    }
    person.keys("LeftControl+O");
    person.write("yard");
    person.keys("Enter");
    assert_eq!(person.robot.editor.work.file, "levels/yard.ron");

    person.click("Steps for moving");
    person.click("10 cm");
    person.click("50 cm");
    assert_eq!(person.robot.editor.viewport.snaps[0].step, 50.0);
    person.click("Add something");
    person.click("Shapes");
    person.click("Cylinder");
    assert_eq!(person.names().last(), Some(&"Cylinder"));
    person.click("Add something");
    person.click("Lamps, joints and others");
    person.click("PointLight");
    assert_eq!(person.chosen(), ["PointLight"]);
    person.click("Add something");
    person.click("Lamps, joints and others");
    person.click("SpotLight");
    assert_eq!(person.chosen(), ["SpotLight"]);
    assert_eq!(person.entry("SpotLight").rotation.0, -90.0, "it shines on what is below");
    // A joint holds what was chosen before it, whatever that is called later on.
    person.click("Cylinder");
    person.click("Add something");
    person.click("Lamps, joints and others");
    person.click("PhysicsConstraint");
    let joint = |person: &Person, name: &str| {
        let entry = person.entry("PhysicsConstraint");
        entry.properties.get(&format!("Constraint.{name}")).cloned()
    };
    assert_eq!(joint(&person, "actor1"), Some(Value::Text("Cylinder".into())));
    person.click("Kind");
    person.click("rope");
    assert_eq!(joint(&person, "kind"), Some(Value::Text("rope".into())));
    person.click("Actor2");
    person.write("Point");
    person.click("PointLight");
    assert_eq!(joint(&person, "actor2"), Some(Value::Text("PointLight".into())));
    let id = person.robot.editor.work.document.find("Cylinder").unwrap().id;
    person.robot.editor.work.rename(id, "Drum");
    assert_eq!(joint(&person, "actor1"), Some(Value::Text("Drum".into())));

    // A script that does not work is a problem of the level.
    fs::write(person.content.join("scripts/spin.rhai"), "fn tick(dt) { this.nonsense(); ").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(450));
    person.wait(3);
    person.click("Problems");
    assert!(person.robot.describe().contains("problem: scripts/spin.rhai"), "{}", person.robot.describe());
    // A click on it shows the file, where it can be put right.
    person.click("scripts/spin.rhai");
    person.click("Problems");
    fs::write(person.content.join("scripts/spin.rhai"), SPIN).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(450));
    person.wait(3);
    assert!(!person.robot.describe().contains("problem:"), "{}", person.robot.describe());
}

#[test]
fn nothing_is_lost_without_asking() {
    let mut person = Person::new("leave");
    person.click("Box");
    person.keys("Delete");
    assert_eq!(person.names(), ["PlayerStart", "Sun", "Floor", "Spinner"]);
    person.click("File");
    person.click("Quit");
    assert!(!person.robot.editor.wants_to_quit);
    person.click("Go back");
    assert!(!person.robot.editor.wants_to_quit);
    person.keys("LeftControl+Q");
    person.click("Do not save");
    assert!(person.robot.editor.wants_to_quit);
    assert_eq!(person.file("levels/yard.ron"), YARD);

    // A level without a file asks for a name first.
    person.keys("LeftControl+N");
    assert_eq!(person.robot.editor.work.file, "");
    person.click("Save");
    person.keys("LeftControl+A");
    person.write("levels/second");
    person.keys("Enter");
    assert_eq!(person.robot.editor.work.file, "levels/second.ron");
    assert!(person.file("levels/second.ron").contains("class: \"SkyAtmosphere\""));
}
