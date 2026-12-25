//! Widgets in a running world.

use std::sync::Arc;

use ferrum_engine::{
    Assets, ClassRegistry, LevelAsset, Transform, Value, Vec3, World, actors::LabelActor, components::Label,
};

const STEP: f32 = 1.0 / 60.0;

const BAR: &str = r#"(values: {"embers": 0}, root: (children: [(name: "bar", text: "{embers} found")]))"#;
const PAUSE: &str = r##"(kind: Menu, pauses: true, back: [Hide], root: (
    name: "go", text: "#go", press: [Hide, Call("go"), Sound("click.txt")],
))"##;

fn world(level: &str) -> Result<World, String> {
    let files = [
        ("ui/bar.ron", BAR),
        ("ui/pause.ron", PAUSE),
        ("texts/en.ron", r#"{"go": "Go on", "lever": "Pull"}"#),
        ("click.txt", "length = 0.05\nsound = sine(900)"),
    ];
    let level = LevelAsset::parse(level).map_err(|e| e.to_string())?;
    let assets = Arc::new(Assets::from_texts(&files));
    let mut world = World::from_level(&level, ClassRegistry::default(), assets).map_err(|e| e.to_string())?;
    world.begin_play();
    world.update_interface(STEP, [1280, 720]);
    Ok(world)
}

#[test]
fn levels_say_which_widgets_there_are() {
    let level = r#"(name: "a", game_mode: (hud: ["ui/bar.ron"], menu: "ui/pause.ron"))"#;
    let mut world = world(level).unwrap();
    assert_eq!(world.ui.find("bar").unwrap().text, "0 found");
    world.ui.set("embers", 4.0);
    world.update_interface(STEP, [1280, 720]);
    assert_eq!(world.ui.find("bar").unwrap().text, "4 found");
    let again = LevelAsset::parse(&world.save_level()).unwrap();
    assert_eq!(again.game_mode, world.game_mode);

    let error = mistake(r#"(name: "a", game_mode: (hud: ["ui/bra.ron"], menu: "ui/pause.ron"))"#);
    assert!(error.contains("game_mode: ui/bra.ron") && error.contains("bar.ron"), "{error}");
}

fn mistake(level: &str) -> String {
    world(level).err().expect("there is a mistake in it")
}

#[test]
fn the_game_hears_about_buttons_once() {
    let mut world = world(r#"(name: "a")"#).unwrap();
    world.ui.show("ui/pause.ron");
    world.update_interface(STEP, [1280, 720]);
    assert!(world.ui.pauses());
    world.ui.click("go");
    world.update_interface(STEP, [1280, 720]);
    assert!(!world.ui.pauses());
    let played: Vec<_> = world.sounds().iter().map(|playing| playing.sound.name.clone()).collect();
    assert_eq!(played, ["click.txt"]);
    // Whoever ticks sees it, and then it is over.
    assert!(world.ui.called("go"));
    world.tick(STEP);
    assert!(!world.ui.called("go"));
}

#[test]
fn labels_are_where_things_are_seen() {
    // Without a camera the view is at (-800, 0, 400) and looks down a little.
    let mut world = world(r#"(name: "a")"#).unwrap();
    let ahead = world.camera_view().rotation.forward();
    let place = world.camera_view().location + ahead * 500.0;
    let middle = world.to_screen(place).unwrap();
    assert!((middle.x - 640.0).abs() < 0.1 && (middle.y - 360.0).abs() < 0.1, "{middle}");
    assert_eq!(world.to_screen(place - ahead * 900.0), None, "behind the back");
    let right = world.to_screen(place + Vec3::Y * 500.0).unwrap();
    assert!((right.x - 1280.0).abs() < 0.1, "90 degrees are seen: {right}");

    let label = world.spawn(LabelActor, Transform::at(place));
    let id = world.find_component::<Label>(label).unwrap();
    world.component_mut(id).unwrap().text = "#lever".to_owned();
    let look = |world: &mut World| {
        world.tick(STEP);
        (0..40).for_each(|_| world.update_interface(STEP, [1280, 720]));
        world.ui.find("Pull").map(|info| (info.rect.center().x, info.rect.max.y))
    };
    let (x, y) = look(&mut world).expect("the label is there");
    assert!((x - 640.0).abs() < 1.0 && (350.0..361.0).contains(&y), "{x} {y}");

    // A wall in between hides it, unless it may shine through.
    let wall = [("Mesh.mesh".to_owned(), Value::Text("Cube".into()))];
    let wall = world.spawn_class("StaticMeshActor", "", Transform::at(place - ahead * 200.0), &wall).unwrap();
    assert!(look(&mut world).is_none());
    world.component_mut(id).unwrap().through_walls = true;
    assert!(look(&mut world).is_some());
    world.destroy(wall);
    let label = world.component_mut(id).unwrap();
    (label.through_walls, label.reach) = (false, 400.0);
    assert!(look(&mut world).is_none(), "too far away");
    world.component_mut(id).unwrap().reach = 600.0;
    assert!(look(&mut world).is_some());
}
