//! Saved games: a world is written down in the middle of a game, and another
//! one goes on with it.

use std::{collections::BTreeMap, sync::Arc};

use ferrum_engine::{
    Actor, ActorId, Assets, ClassRegistry, ComponentId, Ctx, Handle, LevelAsset, Object, SoundId, TimerId, Transform,
    Value, Vec3, World,
    components::{BoxTrigger, Camera, Capsule, CharacterMovement, StaticMesh},
};

const DT: f32 = 1.0 / 60.0;

const LEVEL: &str = r#"(name: "Test", game_mode: (default_pawn: "Hero"), actors: [
    (class: "StaticMeshActor", name: "Floor", location: (0, 0, -50), scale: (40, 40, 1)),
    (class: "PlayerStart", location: (-800, 0, 100)),
    (class: "Launcher", name: "Launcher", location: (0, 0, 400)),
    (class: "Counter", name: "Counter", location: (0, 0, 50)),
    (class: "Guard", name: "Guard", location: (0, 800, 100)),
    (class: "Guard", name: "Dog", location: (0, 1200, 100)),
    (class: "StaticMeshActor", name: "CrateA", location: (600, 0, 55), properties: {"Mesh.simulate_physics": true}),
    (class: "StaticMeshActor", name: "CrateB", location: (610, 0, 400), properties: {"Mesh.simulate_physics": true}),
    (class: "StaticMeshActor", name: "Vase", location: (600, 600, 50)),
])"#;

/// Whoever is played.
#[derive(Default, Object)]
struct Hero {
    #[saved]
    seen: u32,
}

impl Actor for Hero {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Capsule", Capsule { radius: 40.0, half_height: 90.0, collides: true });
        ctx.add("Movement", CharacterMovement { orient_rotation_to_movement: true, ..CharacterMovement::default() });
        ctx.attach("Camera", Camera::default(), ComponentId::default(), Transform::at(Vec3::new(-300.0, 0.0, 100.0)));
    }

    fn tick(&mut self, ctx: &mut Ctx, _: f32) {
        self.seen += 1;
        let movement = ctx.world.find_component::<CharacterMovement>(ctx.actor).unwrap();
        ctx.get_mut(movement).unwrap().add_input(Vec3::X * 0.3);
    }
}

/// Lets balls fall.
#[derive(Default, Object)]
struct Launcher {
    #[property]
    thrown: i32,
    #[saved]
    last: ActorId,
    #[saved]
    alarm: TimerId,
    /// Not marked, but `begin_play` sets it again.
    is_ready: bool,
    #[saved]
    hum: SoundId,
}

impl Actor for Launcher {
    fn begin_play(&mut self, ctx: &mut Ctx) {
        self.is_ready = true;
        ctx.set_timer(0.8, true, |world, id| {
            // Side by side. Where a ball goes that falls onto another one
            // depends on the last digit of every number.
            let number = world.actor::<Self>(id).unwrap().thrown;
            let place = Vec3::new(0.0, -110.0 * number as f32, world.random() * 50.0);
            let place = world.actor_transform(id).then(&Transform::at(place));
            let ball = world.spawn(Ball { number, thrown_by: id }, place);
            let launcher = world.actor_mut::<Self>(id).unwrap();
            assert!(launcher.is_ready);
            (launcher.thrown, launcher.last) = (number + 1, ball);
        });
        // Is long over when the game is saved.
        ctx.set_timer(0.1, false, |world, _| world.ui.set("horn", 1.0));
    }

    fn message(&mut self, ctx: &mut Ctx, name: &str, _: Option<&Value>) {
        match name {
            "set" => {
                self.alarm = ctx.send_later(3.0, false, "ring");
                self.hum = ctx.world.play_sound("hum.txt", Vec3::X);
            }
            "ring" => ctx.world.ui.set("rang_at", ctx.world.time() as f32),
            "stop" => ctx.clear_timer(self.alarm),
            _ => panic!("{name}"),
        }
    }
}

#[derive(Default, Object)]
struct Ball {
    #[property]
    number: i32,
    #[saved]
    thrown_by: ActorId,
}

impl Actor for Ball {
    fn construct(&mut self, ctx: &mut Ctx) {
        let mesh = StaticMesh { mesh: "Sphere".into(), simulate_physics: true, ..StaticMesh::default() };
        ctx.add("Mesh", mesh);
    }
}

/// Counts who comes and goes.
#[derive(Default, Object)]
struct Counter {
    #[property]
    came: i32,
    #[property]
    left: i32,
}

impl Actor for Counter {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Box", BoxTrigger { half_extent: Vec3::new(150.0, 150.0, 100.0) });
    }

    fn begin_overlap(&mut self, _: &mut Ctx, _: ActorId) {
        self.came += 1;
    }

    fn end_overlap(&mut self, _: &mut Ctx, _: ActorId) {
        self.left += 1;
    }
}

#[derive(Default, Object)]
struct Guard {
    #[property]
    arrivals: i32,
}

impl Actor for Guard {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Capsule", Capsule { radius: 40.0, half_height: 90.0, collides: true });
        ctx.add("Movement", CharacterMovement { orient_rotation_to_movement: true, ..CharacterMovement::default() });
    }

    fn arrived(&mut self, _: &mut Ctx) {
        self.arrivals += 1;
    }
}

const FILES: &[(&str, &str)] = &[
    ("ui/hint.ron", r#"(root: (text: "Hello"))"#),
    ("ui/pause.ron", r#"(kind: Menu, pauses: true, root: (text: "Pause"))"#),
    ("hum.txt", "loop = 1\nsound = sine(100)"),
];

fn begin(level: &str) -> World {
    let mut classes = ClassRegistry::default();
    classes.register::<Hero>();
    classes.register::<Launcher>();
    classes.register::<Ball>();
    classes.register::<Counter>();
    classes.register::<Guard>();
    let level = LevelAsset::parse(level).unwrap();
    let mut world = World::from_level(&level, classes, Arc::new(Assets::from_texts(FILES))).unwrap();
    world.wait_for_files(true);
    world.begin_play();
    world
}

fn run(world: &mut World, seconds: f32) {
    (0..(seconds / DT).round() as usize).for_each(|_| world.tick(DT));
}

fn find(world: &World, name: &str) -> ActorId {
    world.find_actor(name).unwrap_or_else(|| panic!("no {name}"))
}

/// Everybody who is there, by name: where they are, and their properties.
fn all(world: &World) -> BTreeMap<String, (Vec3, String)> {
    let ids = world.actor_ids().into_iter();
    let known = ids.map(|id| {
        let values = world.property_paths(id).into_iter().map(|path| (world.property(id, &path), path));
        (
            world.actor_name(id).to_owned(),
            (world.actor_transform(id).translation, format!("{:?}", values.collect::<Vec<_>>())),
        )
    });
    known.collect()
}

fn compare_places(a: &World, b: &World, distance: f32) {
    let (one, other) = (all(a), all(b));
    assert_eq!(one.keys().collect::<Vec<_>>(), other.keys().collect::<Vec<_>>());
    for (name, (place, values)) in &one {
        let (there, others) = &other[name];
        // Those who walk look for their way anew.
        let distance = if ["Dog", "Guard"].contains(&name.as_str()) { distance * 6.0 } else { distance };
        assert!(place.distance(*there) <= distance, "{name}: {place} and {there}");
        assert_eq!(values, others, "{name}");
    }
}

fn compare(a: &World, b: &World, distance: f32) {
    compare_places(a, b, distance);
    assert!((a.time() - b.time()).abs() < 1e-9 && a.frame() == b.frame());
    assert_eq!(a.ui.state(), b.ui.state());
}

#[test]
fn a_saved_game_goes_on_as_if_nothing_had_happened() {
    let mut world = begin(LEVEL);
    let (guard, dog) = (find(&world, "Guard"), find(&world, "Dog"));
    world.walk_to(guard, Vec3::new(1500.0, 800.0, 0.0), None);
    world.follow(dog, guard, 200.0);
    let vase = find(&world, "Vase");
    world.destroy(vase);
    let launcher = find(&world, "Launcher");
    world.send(launcher, "set", None);
    world.ui.set("score", 12.0);
    world.ui.set("settings.volume", 0.5);
    world.ui.show("ui/hint.ron");
    world.music.intensity = 0.75;
    run(&mut world, 1.95);
    // Whoever saves a game does so from a menu.
    world.ui.show("ui/pause.ron");
    world.ui.prepare(&world.assets().clone());
    let saved = world.save_game();
    world.ui.hide("ui/pause.ron");

    let mut other = begin(LEVEL);
    other.ui.set("settings.volume", 0.9);
    other.load_game(&saved).unwrap();
    assert_eq!(other.ui.number("settings.volume"), 0.9, "that is up to the computer");
    other.ui.set("settings.volume", 0.5);
    assert!(!other.ui.is_shown("ui/pause.ron") && other.ui.is_shown("ui/hint.ron"));
    assert_eq!((other.ui.number("score"), other.music.intensity), (12.0, 0.75));
    compare(&world, &other, 0.0);
    let ids = |world: &World| world.sounds().iter().map(|sound| (sound.id, sound.name)).collect::<Vec<_>>();
    assert_eq!(ids(&world), ids(&other));
    assert_eq!(ids(&other).len(), 1);

    // Nothing happens twice, and nothing is left out.
    for _ in 0..4 {
        run(&mut world, 1.0);
        run(&mut other, 1.0);
        compare(&world, &other, 5.0);
    }
    let launcher = find(&other, "Launcher");
    assert_eq!(other.property(launcher, "thrown"), Some(Value::Int(7)));
    assert!((other.ui.number("rang_at") - 3.0).abs() < 0.05, "{}", other.ui.number("rang_at"));
    assert_eq!(other.property(find(&other, "Guard"), "arrivals"), Some(Value::Int(1)));
    let place = |name| other.actor_transform(find(&other, name)).translation;
    assert!(place("Dog").distance(place("Guard")) < 260.0, "{} {}", place("Dog"), place("Guard"));
    // And once more from there.
    let saved = other.save_game();
    let mut third = begin(LEVEL);
    third.load_game(&saved).unwrap();
    compare(&other, &third, 0.0);
    run(&mut other, 1.0);
    run(&mut third, 1.0);
    compare(&other, &third, 5.0);
}

#[test]
fn handles_mean_the_same_as_before() {
    let mut world = begin(LEVEL);
    let launcher = find(&world, "Launcher");
    world.send(launcher, "set", None);
    run(&mut world, 1.0);
    let saved = world.save_game();
    // Here, somebody else has got the places of the balls.
    let mut other = begin(LEVEL);
    for _ in 0..5 {
        other.spawn(Counter::default(), Transform::IDENTITY);
    }
    other.load_game(&saved).unwrap();
    let launcher = find(&other, "Launcher");
    let ball = other.actor::<Launcher>(launcher).unwrap().last;
    assert_eq!(other.actor_name(ball), "Ball_1");
    assert_ne!(ball, world.actor::<Launcher>(find(&world, "Launcher")).unwrap().last);
    assert_eq!(other.actor::<Ball>(ball).unwrap().thrown_by, launcher);
    assert_eq!(other.actors_of_class("Counter").len(), 1, "those are not in the saved game");
    let hum = other.actor::<Launcher>(launcher).unwrap().hum;
    other.sound_mut(hum).unwrap().volume = -3.0;
    other.send(launcher, "stop", None);
    run(&mut other, 4.0);
    assert!(other.ui.get("rang_at").is_none(), "the handle of the timer is right");
}

#[test]
fn piles_of_crates_do_not_collapse() {
    let crates = (0..12).map(|index| {
        let (x, height) = (index % 3 * 101 + index / 3 * 20, index / 3 * 100 + 50);
        format!(r#"(class: "StaticMeshActor", location: ({x}, 0, {height}), properties: {{"Mesh.simulate_physics": true}}),"#)
    });
    let floor = r#"(class: "StaticMeshActor", location: (0, 0, -50), scale: (40, 40, 1)),"#;
    let level = format!(r#"(name: "Test", actors: [{floor} {}])"#, crates.collect::<String>());
    let mut world = begin(&level);
    run(&mut world, 4.0);
    let saved = world.save_game();
    let mut other = begin(&level);
    other.load_game(&saved).unwrap();
    run(&mut other, 2.0);
    compare_places(&world, &other, 0.0);
    // Also while they are still falling over.
    let mut world = begin(&level);
    let first = world.actors_of_class("StaticMeshActor")[1];
    world.set_actor_velocity(first, Vec3::new(700.0, 100.0, 100.0));
    run(&mut world, 0.3);
    let mut other = begin(&level);
    other.load_game(&world.save_game()).unwrap();
    run(&mut world, 0.5);
    run(&mut other, 0.5);
    compare_places(&world, &other, 15.0);
}

#[test]
fn parts_that_were_added_later_on_come_back() {
    let mut world = begin(LEVEL);
    let guard = find(&world, "Guard");
    let hat = [("mesh".to_owned(), Value::Text("Cylinder".into()))];
    let place = Transform::at(Vec3::Z * 100.0);
    let hat = world.add_component_of(guard, "StaticMesh", "Hat", None, place, &hat).unwrap();
    let feather = world.add_component_of(guard, "StaticMesh", "Feather", Some(hat), place, &[]).unwrap();
    world.set_component_property(feather, "color", &Value::Vector(Vec3::X)).unwrap();
    let mut other = begin(LEVEL);
    other.load_game(&world.save_game()).unwrap();
    compare(&world, &other, 0.0);
    let guard = find(&other, "Guard");
    let feather = other.component_named(guard, "Feather").unwrap();
    let top = other.component_transform(feather).translation;
    assert_eq!(top, other.actor_transform(guard).translation + Vec3::Z * 200.0);
    assert_eq!(other.property(guard, "Feather.color"), Some(Value::Vector(Vec3::X)));
}

#[test]
fn whoever_played_far_away_does_not_begin_again() {
    let level = r#"(name: "Test", streaming: (reach: 1000), actors: [
        (class: "PlayerStart"),
        (class: "Bell", name: "Near", location: (300, 0, 0)),
        (class: "Bell", name: "Far", location: (5000, 0, 0)),
        (class: "Bell", name: "Farther", location: (9000, 0, 0)),
    ])"#;
    /// Tells when it begins.
    #[derive(Default, Object)]
    struct Bell {
        #[property]
        rung: i32,
        #[property]
        pull: f32,
    }
    impl Actor for Bell {
        fn construct(&mut self, ctx: &mut Ctx) {
            ctx.add("Mesh", StaticMesh::default());
        }
        fn begin_play(&mut self, ctx: &mut Ctx) {
            let bells = ctx.world.ui.number("bells") + 1.0;
            ctx.world.ui.set("bells", bells);
            self.rung += 1;
        }
    }
    let begin = || {
        let mut classes = ClassRegistry::default();
        classes.register::<Bell>();
        let level = LevelAsset::parse(level).unwrap();
        let mut world = World::from_level(&level, classes, Arc::default()).unwrap();
        world.wait_for_files(true);
        world.begin_play();
        world.catch_up();
        world
    };
    let mut world = begin();
    let look = |world: &mut World, x: f32| {
        world.look_at_place(Some(Vec3::X * x));
        run(world, 0.5);
    };
    assert_eq!(world.ui.number("bells"), 1.0);
    look(&mut world, 5000.0);
    let far = find(&world, "Far");
    world.set_property(far, "pull", &Value::Float(7.0)).unwrap();
    let mesh: Handle<StaticMesh> = world.find_component(far).unwrap();
    world.set_component_property(mesh.cast(), "cast_shadow", &Value::Bool(false)).unwrap();
    look(&mut world, 0.0);
    assert!(world.is_asleep(far) && world.ui.number("bells") == 2.0);
    let saved = world.save_game();
    for place in [0.0, 5000.0] {
        let mut other = begin();
        other.look_at_place(Some(Vec3::X * place));
        other.load_game(&saved).unwrap();
        let far = find(&other, "Far");
        assert_eq!(other.is_asleep(far), place == 0.0);
        look(&mut other, 5000.0);
        assert_eq!(other.ui.number("bells"), 2.0, "it has begun before");
        let property = |path| other.property(far, path);
        assert_eq!((property("rung"), property("pull")), (Some(Value::Int(1)), Some(Value::Float(7.0))));
        assert_eq!(property("Mesh.cast_shadow"), Some(Value::Bool(false)));
        look(&mut other, 9000.0);
        assert_eq!(other.ui.number("bells"), 3.0, "but this one has not");
    }
}

mod old {
    use super::*;

    /// A lamp.
    #[derive(Default, Object)]
    pub struct Lamp {
        #[property]
        pub brightness: f32,
        #[property]
        pub kind: i32,
        #[saved]
        pub forgotten: bool,
        #[saved]
        pub wicks: u32,
    }
    impl Actor for Lamp {}
}

#[test]
fn a_new_version_of_the_game_reads_what_an_old_one_has_written() {
    /// A better lamp.
    #[derive(Default, Object)]
    struct Lamp {
        #[saved]
        wicks: u32,
        #[property]
        is_new: bool,
        #[property]
        kind: String,
        #[property]
        brightness: f32,
    }
    impl Actor for Lamp {}
    #[derive(Default, Object)]
    struct Shovel {}
    impl Actor for Shovel {}

    let mut classes = ClassRegistry::default();
    classes.register::<old::Lamp>();
    classes.register::<Shovel>();
    let level = |text: &str| LevelAsset::parse(text).unwrap();
    let old = level(
        r#"(name: "Test", actors: [
            (class: "Lamp", name: "A"), (class: "Lamp", name: "B"), (class: "Lamp", name: "C"), (class: "Lamp", name: "D"),
        ])"#,
    );
    let mut world = World::from_level(&old, classes, Arc::default()).unwrap();
    world.begin_play();
    for (name, wicks) in [("A", 1), ("B", 2), ("D", 4)] {
        let id = find(&world, name);
        let lamp = world.actor_mut::<old::Lamp>(id).unwrap();
        (lamp.brightness, lamp.wicks, lamp.kind) = (0.5, wicks, 700_000);
    }
    world.destroy(find(&world, "C"));
    world.spawn(Shovel {}, Transform::at(Vec3::X));
    run(&mut world, 0.1);
    let saved = world.save_game();

    let mut classes = ClassRegistry::default();
    classes.register::<Lamp>();
    let new = level(
        r#"(name: "Test", actors: [
            (class: "Lamp", name: "New"), (class: "Lamp", name: "C"), (class: "Lamp", name: "A"), (class: "Lamp", name: "D"),
        ])"#,
    );
    let mut world = World::from_level(&new, classes, Arc::default()).unwrap();
    world.begin_play();
    let before = ferrum_core::log::last();
    world.load_game(&saved).unwrap();
    let names: Vec<_> = world.actor_ids().into_iter().map(|id| world.actor_name(id).to_owned()).collect();
    assert_eq!(names, ["New", "A", "D"], "C is gone");
    let lamp = |name| world.actor::<Lamp>(find(&world, name)).unwrap();
    assert_eq!((lamp("A").brightness, lamp("A").wicks, lamp("D").wicks, lamp("New").wicks), (0.5, 1, 4, 0));
    assert!(!lamp("A").is_new);
    let told = ferrum_core::log::since(before).into_iter().map(|message| message.text).collect::<Vec<_>>().join("\n");
    assert!(told.contains("not in this version of the game any more: B, Shovel_1 ("), "{told}");
    assert!(told.contains("A: `kind` of the saved game makes no sense any more"), "{told}");
}

#[test]
fn damaged_files_are_refused() {
    let mut world = begin(LEVEL);
    let launcher = find(&world, "Launcher");
    world.send(launcher, "set", None);
    run(&mut world, 1.0);
    let saved = world.save_game();
    let mut other = begin(LEVEL);
    let before = all(&other);
    for length in (0..saved.len()).step_by(7) {
        assert!(other.load_game(&saved[..length]).is_err());
    }
    let newer = [&[200], &saved[1..]].concat();
    assert_eq!(other.load_game(&newer).unwrap_err(), "the saved game is from a newer version");
    assert_eq!(all(&other), before);
    // Whatever comes of it, the program goes on.
    for place in (1..saved.len()).step_by(3) {
        let mut damaged = saved.clone();
        damaged[place] ^= 0xFF;
        let mut other = begin(LEVEL);
        if other.load_game(&damaged).is_ok() {
            other.tick(DT);
        }
    }
}
