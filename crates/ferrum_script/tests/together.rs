//! Scripts in a game that several computers play together.

use std::{rc::Rc, sync::Arc};

use ferrum_engine::{
    ActorId, Assets, ClassRegistry, Datum, LevelAsset, Value, Vec2, World,
    net::{Hosting, Venue, Visit, VisitStage, protocol},
};
use ferrum_net::Air;
use ferrum_script::Scripts;

const DT: f32 = 1.0 / 60.0;

const LEVEL: &str = r#"(name: "yard", game_mode: (default_pawn: "walker.rhai"), actors: [
    (class: "PlayerStart", name: "Start", location: (0, 0, 100)),
    (class: "coin.rhai", name: "Coin", location: (0, 700, 100)),
    (class: "wheel.rhai", name: "Wheel", location: (0, -700, 100)),
])"#;

const FILES: [(&str, &str); 5] = [
    (
        "walker.rhai",
        r#"
        let steps = 0;
        fn construct() { this.add("StaticMesh", "Mesh", #{ movable: true }); }
        fn player_input(dt) {
            if held("Walk") {
                this.steps += 1;
                this.location.y += 400 * dt;
                ui_set("steps", this.steps);
            }
        }
        "#,
    ),
    (
        "coin.rhai",
        r#"
        let owner = "";
        let guests = 0;
        fn construct() { this.add("BoxTrigger", "Trigger", #{ half_extent: vec3(60, 60, 60) }); }
        fn tick(dt) { if is_guest() { this.guests += 1; } }
        fn begin_overlap(other) {
            if other.is_player && this.owner == "" {
                this.owner = other.player_name();
                other.ui_set("coins", 1);
                ui_set("found", other.player_name());
            }
        }
        "#,
    ),
    (
        "wheel.rhai",
        r#"
        const RUNS_AT_GUESTS = true;
        let turns = 0;
        fn construct() { this.add("StaticMesh", "Mesh", #{ movable: true }); }
        fn tick(dt) { this.turns += 1; this.rotation.yaw = time() * 90; }
        "#,
    ),
    (
        "near.rhai",
        "let seen = 0; let nearest = \"\";
        fn count() { this.seen = players().len(); this.nearest = player().player_name(); }",
    ),
    ("bad.rhai", "const RUNS_AT_GUESTS = 3;"),
];

fn world() -> (World, Rc<Scripts>) {
    let mut classes = ClassRegistry::default();
    let scripts = ferrum_script::register(&mut classes);
    let level = LevelAsset::parse(LEVEL).unwrap();
    let mut world = World::from_level(&level, classes, Arc::new(Assets::from_texts(&FILES))).unwrap();
    world.input.bind("Walk", "W", Vec2::X);
    (world, scripts)
}

fn named(world: &World, name: &str) -> ActorId {
    world.find_actor(name).unwrap()
}

#[test]
fn scripts_run_at_the_host_and_everybody_sees_what_comes_of_it() {
    let air = Air::default();
    let ((mut host, host_scripts), (mut guest, guest_scripts)) = (world(), world());
    let number = protocol("Test", host.classes());
    let mut hosting = Hosting::new(air.wire(), number, "Ada");
    let mut visit = Visit::new(air.wire(), hosting.address(), number, "Ben");
    let fingerprint = host.fingerprint(LEVEL);
    hosting.enter(&mut host, Venue { name: "yard".to_owned(), text: None, fingerprint });
    let mut now = 0.0;
    let mut run = |host: &mut World, guest: &mut World, seconds: f32| {
        for _ in 0..(seconds / DT).round() as u32 {
            now += f64::from(DT);
            hosting.tick(host, DT, now);
            if visit.receive(now).is_some() {
                visit.enter(guest);
            }
            if visit.stage() != VisitStage::Calling {
                visit.tick(guest, DT, now);
            }
        }
    };
    run(&mut host, &mut guest, 1.0);
    let near = host.spawn_class("near.rhai", "Near", ferrum_engine::Transform::IDENTITY, &[]).unwrap();
    host.send(near, "count", None);
    assert_eq!(host.property(near, "seen"), Some(Value::Int(2)));
    assert_eq!(host.property(near, "nearest"), Some(Value::Text("Ada".to_owned())));

    // The guest walks to the coin.
    guest.input.key_down("W".into());
    run(&mut host, &mut guest, 1.5);
    guest.input.key_up("W".into());
    run(&mut host, &mut guest, 0.5);
    for world in [&host, &guest] {
        assert_eq!(world.property(named(world, "Coin"), "owner"), Some(Value::Text("Ben".to_owned())));
        assert_eq!(world.ui.get("found"), Some(&Datum::Text("Ben".to_owned())));
    }
    assert_eq!((host.ui.number("coins"), guest.ui.number("coins")), (0.0, 1.0), "only one of them has it");
    assert_eq!((host.ui.number("steps"), guest.ui.number("steps")), (0.0, 90.0));
    let count = |world: &World, name: &str, property: &str| match world.property(named(world, name), property) {
        Some(Value::Int(number)) => number,
        other => panic!("{other:?}"),
    };
    assert_eq!(count(&guest, "Coin", "guests"), 0, "that only runs at the host");
    // The wheel turns everywhere.
    let turns = count(&guest, "Wheel", "turns");
    let angle = |world: &World| world.actor_transform(named(world, "Wheel")).rotator().yaw;
    let behind = (angle(&host) - angle(&guest)).rem_euclid(360.0);
    assert!(turns > 100 && behind < 15.0, "{turns} turns, {behind} degrees behind");
    assert_eq!((host_scripts.problems(), guest_scripts.problems()), (Vec::new(), Vec::new()));
}

#[test]
fn the_constant_has_to_make_sense() {
    let (mut world, _) = world();
    let error = world.spawn_class("bad.rhai", "Bad", ferrum_engine::Transform::IDENTITY, &[]).unwrap_err().to_string();
    assert!(error.contains("RUNS_AT_GUESTS is either true or false"), "{error}");
}
