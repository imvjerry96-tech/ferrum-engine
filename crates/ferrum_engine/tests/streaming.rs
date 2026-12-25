//! Levels in levels, and levels that are too big to be there all at once.

use std::sync::Arc;

use ferrum_engine::{
    Actor, ActorId, Assets, ClassRegistry, Ctx, Handle, LevelAsset, Object, Rotator, Transform, Value, Vec3, World,
    components::{Capsule, CharacterMovement, PointLightComponent, StaticMesh},
};

const DT: f32 = 1.0 / 60.0;

fn load(level: &str, files: &[(&str, &str)]) -> Result<World, String> {
    let mut classes = ClassRegistry::default();
    classes.register::<Lamp>();
    classes.register::<Counter>();
    classes.register::<Postman>();
    let level = LevelAsset::parse(level).map_err(|error| error.to_string())?;
    let mut world =
        World::from_level(&level, classes, Arc::new(Assets::from_texts(files))).map_err(|error| error.to_string())?;
    world.wait_for_files(true);
    Ok(world)
}

/// Gets brighter over time, and is switched off by a timer.
#[derive(Default, Object)]
struct Lamp {
    #[property]
    glow: f32,
    ticks: u32,
    light: Handle<PointLightComponent>,
}

impl Actor for Lamp {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Mesh", StaticMesh::default());
        self.light = ctx.add("Light", PointLightComponent { attenuation_radius: 1.0, ..Default::default() });
    }

    fn begin_play(&mut self, ctx: &mut Ctx) {
        self.glow = 1.0;
        ctx.set_timer(2.0, false, |world, id| world.actor_mut::<Self>(id).unwrap().glow = -1.0);
    }

    fn tick(&mut self, ctx: &mut Ctx, _: f32) {
        self.ticks += 1;
        ctx.get_mut(self.light).unwrap().intensity = 100.0 + self.ticks as f32;
    }
}

const HOUSE: &str = r#"(name: "House", actors: [
    (class: "StaticMeshActor", name: "Wall", location: (100, 0, 50), scale: (0.2, 2, 1)),
    (class: "Lamp", name: "Lamp", location: (0, 100, 200), properties: {"Light.source_radius": 5.0}),
    (class: "StaticMeshActor", location: (0, 0, 300), properties: {"Mesh.mesh": "Sphere"}),
])"#;
const VILLAGE: &str = r#"(name: "Village", actors: [
    (class: "levels/house.ron", name: "North", location: (1000, 0, 0)),
    (class: "levels/house.ron", name: "South", location: (-1000, 0, 0), rotation: (0, 180, 0), properties: {"Lamp.Light.source_radius": 7.0}),
])"#;

#[test]
fn a_level_can_be_put_into_another_one() {
    let level = r#"(name: "Test", actors: [
        (class: "levels/village.ron", name: "V", location: (0, 0, 100), rotation: (0, 90, 0), scale: (2, 2, 2), properties: {
            "North/Lamp.glow": 0.5, "North/Wall.Mesh.color": (1, 0, 0),
        }),
        (class: "levels/house.ron", name: "Home"),
    ])"#;
    let files = [("levels/house.ron", HOUSE), ("levels/village.ron", VILLAGE)];
    let mut world = load(level, &files).unwrap();
    assert_eq!(world.actor_count(), 9);
    let find = |world: &World, name: &str| world.find_actor(name).unwrap_or_else(|| panic!("no {name}"));
    let close = |world: &World, name: &str, place: Vec3| {
        let at = world.actor_transform(find(world, name)).translation;
        assert!(at.distance(place) < 0.01, "{name} is at {at} instead of {place}");
    };
    close(&world, "Home/Lamp", Vec3::new(0.0, 100.0, 200.0));
    // Turned to the right, and twice as large.
    close(&world, "V/North/Wall", Vec3::new(0.0, 2200.0, 200.0));
    close(&world, "V/South/Wall", Vec3::new(0.0, -2200.0, 200.0));
    let lamp = find(&world, "V/North/Lamp");
    assert_eq!(world.actor_transform(lamp).scale, Vec3::splat(2.0));
    assert_eq!(world.property(lamp, "glow"), Some(Value::Float(0.5)));
    let radius = |world: &World, name: &str| world.property(find(world, name), "Light.source_radius");
    assert_eq!(radius(&world, "V/North/Lamp"), Some(Value::Float(5.0)));
    assert_eq!(radius(&world, "V/South/Lamp"), Some(Value::Float(7.0)));

    // It is saved as it was: one entry, with what is different.
    let saved = world.save_level();
    assert!(!saved.contains("Lamp\", name"), "{saved}");
    assert!(saved.contains(r#"(class: "levels/house.ron", name: "Home"),"#), "{saved}");
    let again = load(&saved, &files).unwrap();
    assert_eq!(again.save_level(), saved);
    assert_eq!(again.actor_count(), 9);

    assert!(world.contains_level("levels/house.ron"));
    let number = world.inset_of(find(&world, "Home/Lamp")).unwrap();
    assert_eq!(world.insets()[number].name, "Home");
    world.move_inset(number, Transform::at(Vec3::X * 50.0).with_rotation(Rotator::from_yaw(90.0)));
    close(&world, "Home/Lamp", Vec3::new(-50.0, 0.0, 200.0));
    assert!(world.save_level().contains(r#"name: "Home", location: (50.0, 0.0, 0.0), rotation: (0.0, 90.0, 0.0))"#));
}

#[test]
fn mistakes_in_levels_inside_of_levels_are_named() {
    let files = [
        ("levels/house.ron", HOUSE),
        ("levels/loop.ron", r#"(name: "Loop", actors: [(class: "levels/loop.ron", name: "Me")])"#),
        ("levels/bad.ron", r#"(name: "Bad", actors: [(class: "Lamb", name: "Lamp")])"#),
    ];
    for (entry, problem) in [
        (
            r#"(class: "levels/hut.ron", name: "A")"#,
            "`A`: levels/hut.ron: there is no levels/hut.ron; levels has bad.ron",
        ),
        (r#"(class: "levels/loop.ron", name: "A")"#, "levels/loop.ron contains itself"),
        (r#"(class: "levels/bad.ron", name: "A")"#, "`A/Lamp`: no class `Lamb`; known: AmbientSound"),
        (r#"(class: "levels/house.ron")"#, "actor 0: a level that is put into another one needs a name"),
        (
            r#"(class: "levels/house.ron", name: "A", properties: {"Door.glow": 1})"#,
            "`A`: `Door.glow` names no actor of levels/house.ron; it has: Wall, Lamp",
        ),
        (
            r#"(class: "levels/house.ron", name: "A", properties: {"Lamp.glo": 1})"#,
            "`A/Lamp`: Lamp has no property `glo`",
        ),
    ] {
        let error = load(&format!(r#"(name: "Test", actors: [{entry}])"#), &files).map(drop).unwrap_err();
        assert!(error.contains(problem), "{entry}\n  gives: {error}\n  instead of: {problem}");
    }
}

/// A row of lamps, ten metres apart, and somebody to look at them.
fn row(count: usize, more: &str) -> World {
    let lamps: String =
        (0..count).map(|i| format!("(class: \"Lamp\", name: \"L{i}\", location: ({}, 0, 0)),\n", i * 1000)).collect();
    let level = format!(
        r#"(name: "Row", streaming: (reach: 2500), actors: [
            (class: "PlayerStart", location: (0, 0, 100)), (class: "DirectionalLight", name: "Sun", location: (99999, 0, 0)),
            {lamps}{more}
        ])"#
    );
    let mut world = load(&level, &[]).unwrap();
    world.begin_play();
    let eye = world.spawn_class("StaticMeshActor", "Eye", Transform::at(Vec3::Z * 500.0), &[]).unwrap();
    world.possess(eye);
    world
}

fn awake(world: &World) -> Vec<&str> {
    let ids = world.actor_ids().into_iter().filter(|id| !world.is_asleep(*id));
    ids.map(|id| world.actor_name(id)).filter(|name| name.starts_with('L')).collect()
}

fn go(world: &mut World, x: f32, ticks: usize) {
    let eye = world.player.pawn.unwrap();
    world.teleport(eye, Transform::at(Vec3::new(x, 0.0, 500.0)));
    for _ in 0..ticks {
        world.tick(DT);
    }
}

fn lamp(world: &World, name: &str) -> (ActorId, u32, f32) {
    let id = world.find_actor(name).unwrap();
    let lamp = world.actor::<Lamp>(id).unwrap();
    (id, lamp.ticks, lamp.glow)
}

#[test]
fn only_what_is_near_the_player_is_there() {
    let mut world = row(100, r#"(class: "Lamp", name: "LFar", location: (50000, 0, 0), reach: inf),"#);
    assert_eq!(awake(&world), ["L0", "L1", "L2", "LFar"]);
    assert_eq!(world.components_of_type::<PointLightComponent>().count(), 4);
    assert!(!world.is_asleep(world.find_actor("Sun").unwrap()));
    assert_eq!(world.actors_of_type::<Lamp>().count(), 101, "the others are known all the same");
    let far = world.find_actor("L50").unwrap();
    assert_eq!(world.actor_transform(far).translation.x, 50_000.0);

    go(&mut world, 10_000.0, 2);
    assert_eq!(awake(&world), ["L8", "L9", "L10", "L11", "L12", "LFar"]);
    // They only fall asleep further away than they wake up.
    go(&mut world, 9_400.0, 2);
    assert_eq!(awake(&world), ["L7", "L8", "L9", "L10", "L11", "L12", "LFar"]);
    world.look_at_place(Some(Vec3::X * 60_000.0));
    go(&mut world, 9_400.0, 2);
    assert_eq!(awake(&world).len(), 7 + 5, "somebody else looks at another place");
}

#[test]
fn sleeping_actors_remember_everything() {
    let mut world = row(20, "");
    go(&mut world, 0.0, 60);
    let (first, ticks, glow) = lamp(&world, "L0");
    assert_eq!((ticks, glow), (60, 1.0));
    let sofa = world.component_named(first, "Mesh").unwrap();
    world.set_component_property(sofa, "roughness", &Value::Float(0.25)).unwrap();
    world.set_property(first, "Light.source_radius", &Value::Float(3.0)).unwrap();
    world.set_actor_transform(first, Transform::at(Vec3::new(10.0, 20.0, 30.0)));
    world.destroy(world.find_actor("L1").unwrap());

    go(&mut world, 15_000.0, 200);
    let (id, ticks, glow) = lamp(&world, "L0");
    assert!(world.is_asleep(id) && id == first);
    assert_eq!((ticks, glow), (61, 1.0), "time stands still for it");
    assert_eq!(lamp(&world, "L15").2, -1.0, "but not for others");
    assert!(world.save_level().contains(r#""Mesh.roughness": 0.25"#));

    go(&mut world, 0.0, 30);
    assert!(!world.is_asleep(first));
    assert_eq!(world.actor_transform(first).translation, Vec3::new(10.0, 20.0, 30.0));
    assert_eq!(world.property(first, "Mesh.roughness"), Some(Value::Float(0.25)));
    assert_eq!(world.property(first, "Light.source_radius"), Some(Value::Float(3.0)));
    let (_, ticks, glow) = lamp(&world, "L0");
    assert!((88..=90).contains(&ticks) && glow == 1.0, "it goes on where it was: {ticks} {glow}");
    assert_eq!(world.find_actor("L1"), None, "what is gone does not come back");
    go(&mut world, 0.0, 40);
    assert_eq!(lamp(&world, "L0").2, -1.0, "its timer went on");
    // It can be bumped into again.
    let (from, to) = (Vec3::new(10.0, 20.0, 400.0), Vec3::new(10.0, 20.0, -400.0));
    let hit = world.physics.line_trace(from, to, world.player.pawn.map(|id| id.to_bits())).unwrap();
    assert_eq!(hit.owner, first.to_bits());
}

#[test]
fn a_big_level_is_checked_and_saved_as_a_whole() {
    let far = r#"(name: "Far", streaming: (reach: 1000), actors: [
        (class: "Lamp", name: "Near"), (class: "Lamp", name: "Away", location: (90000, 0, 0), properties: {GIVEN}),
    ])"#;
    let files = [("models/box.ron", "()")];
    for (given, problem) in [
        (r#""glo": 1"#, "`Away`: Lamp has no property `glo`"),
        (r#""Mesh.rough": 1"#, "`Away`: StaticMesh has no property `rough`"),
        (r#""Mesh.mesh": "models/bax.ron""#, "`Away`: there is no models/bax.ron; models has box.ron"),
    ] {
        let error = load(&far.replace("GIVEN", given), &files).map(drop).unwrap_err();
        assert!(error.contains(problem), "{error}");
    }
    let world = load(&far.replace("GIVEN", r#""Mesh.roughness": 0.125, "glow": 3"#), &files).unwrap();
    assert!(world.is_asleep(world.find_actor("Away").unwrap()));
    let saved = world.save_level();
    assert!(saved.contains("streaming: (reach: 1000.0)"), "{saved}");
    assert!(saved.contains(r#"properties: {"glow": 3, "Mesh.roughness": 0.125}"#), "{saved}");
    let level = LevelAsset::parse(&saved).unwrap();
    let mut classes = ClassRegistry::default();
    classes.register::<Lamp>();
    let whole = World::from_whole_level(&level, classes, Arc::default()).unwrap();
    assert!(!whole.is_asleep(whole.find_actor("Away").unwrap()));
    assert_eq!(whole.save_level(), saved);
}

#[test]
fn files_are_loaded_while_the_game_goes_on() {
    let model = r#"(materials: {"a": "red.ron"}, parts: [(shape: Box(size: (1, 1, 1)), material: "a")])"#;
    let files = [("box.ron", model), ("red.ron", "(base_color: (1, 0, 0))")];
    let boxes: String = (1..9)
        .map(|i| {
            format!(
                "(class: \"StaticMeshActor\", name: \"B{i}\", location: ({}, 0, 0), properties: {{\"Mesh.mesh\": \"box.ron\"}}),",
                i * 5000
            )
        })
        .collect();
    let level = format!(r#"(name: "Boxes", streaming: (reach: 2000), actors: [(class: "PlayerStart"), {boxes}])"#);
    let mut world = load(&level, &files).unwrap();
    world.wait_for_files(false);
    world.begin_play();
    assert!(!world.assets().is_loaded("mesh", "box.ron"));
    let eye = world.spawn_class("StaticMeshActor", "Eye", Transform::at(Vec3::X * 5000.0), &[]).unwrap();
    world.possess(eye);
    let first = world.find_actor("B1").unwrap();
    let started = std::time::Instant::now();
    while world.is_asleep(first) {
        world.tick(DT);
        assert!(started.elapsed().as_secs() < 20, "it never wakes up");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(world.assets().is_loaded("mesh", "box.ron"));
    // Nobody needs it any more once the player is somewhere else.
    world.teleport(eye, Transform::at(Vec3::X * -50_000.0));
    for _ in 0..60 * 16 {
        world.tick(DT);
    }
    assert!(world.is_asleep(first));
    assert!(!world.assets().is_loaded("mesh", "box.ron") && !world.assets().is_loaded("material", "red.ron"));
}

#[test]
fn large_things_are_there_as_soon_as_their_border_is_near() {
    let model = "(parts: [(shape: Box(size: (6000, 6000, 20)))])";
    let level = r#"(name: "Field", streaming: (reach: 1000), actors: [
        (class: "PlayerStart", location: (2500, 0, 100)),
        (class: "StaticMeshActor", name: "Floor", scale: (50, 50, 1)),
        (class: "StaticMeshActor", name: "Yard", location: (-20000, 0, 0), properties: {"Mesh.mesh": "yard.ron"}),
        (class: "StaticMeshActor", name: "Crate", location: (400, 0, 80)),
    ])"#;
    let mut world = load(level, &[("yard.ron", model)]).unwrap();
    world.begin_play();
    let is_asleep = |world: &World, name: &str| world.is_asleep(world.find_actor(name).unwrap());
    assert!(!is_asleep(&world, "Floor") && is_asleep(&world, "Crate") && is_asleep(&world, "Yard"));
    let eye = world.spawn_class("StaticMeshActor", "Eye", Transform::at(Vec3::Z * 500.0), &[]).unwrap();
    world.possess(eye);
    go(&mut world, -16_300.0, 2);
    assert!(is_asleep(&world, "Floor") && !is_asleep(&world, "Yard"), "its border is 7 m away");
    go(&mut world, 0.0, 2);
    assert!(!is_asleep(&world, "Floor") && !is_asleep(&world, "Crate") && is_asleep(&world, "Yard"));

    // Also those that code has brought along.
    let raft = world.spawn_class("StaticMeshActor", "Raft", Transform::at(Vec3::Y * 9000.0), &[]).unwrap();
    let transform = world.actor_transform(raft);
    world.set_actor_transform(raft, Transform { scale: Vec3::new(1.0, 160.0, 1.0), ..transform });
    go(&mut world, 0.0, 20);
    assert!(!world.is_asleep(raft));
    go(&mut world, 9000.0, 20);
    assert!(world.is_asleep(raft));
}

/// Counts what happens, without having any parts.
#[derive(Default, Object)]
struct Counter {
    #[property]
    frames: i32,
}

impl Actor for Counter {
    fn tick(&mut self, _: &mut Ctx, _: f32) {
        self.frames += 1;
    }
}

#[test]
fn others_can_reach_somebody_who_sleeps() {
    let mut world =
        row(20, r#"(class: "Lamp", name: "Last", location: (90000, 0, 0), properties: {"Mesh.roughness": 0.5}),"#);
    let last = world.find_actor("Last").unwrap();
    assert!(world.is_asleep(last));
    assert_eq!(world.property(last, "Mesh.roughness"), Some(Value::Float(0.5)));
    assert_eq!(world.find_component::<StaticMesh>(last), None);
    world.set_property(last, "glow", &Value::Float(0.75)).unwrap();
    assert!(world.is_asleep(last), "that needs no parts");
    assert!(world.set_property(last, "Mesh.rough", &Value::Float(0.75)).is_err());
    world.set_property(last, "Mesh.metallic", &Value::Float(0.75)).unwrap();
    assert!(!world.is_asleep(last), "this does");
    go(&mut world, 0.0, 9);
    assert!(world.is_asleep(last));
    assert_eq!(world.property(last, "Mesh.metallic"), Some(Value::Float(0.75)));

    let counter = world.spawn(Counter::default(), Transform::at(Vec3::X * 90_000.0));
    let lamp = world.spawn(Lamp::default(), Transform::at(Vec3::X * 90_000.0));
    go(&mut world, 0.0, 60);
    assert_eq!(world.actor::<Counter>(counter).unwrap().frames, 60, "it is nowhere in particular");
    assert!(world.is_asleep(lamp), "it does not matter who has brought it");
    world.set_reach(lamp, Some(f32::INFINITY));
    go(&mut world, 0.0, 9);
    assert!(!world.is_asleep(lamp));
}

/// Walks to places.
#[derive(Default, Object)]
struct Postman {
    arrived: usize,
    gave_up: usize,
}

impl Actor for Postman {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Body", Capsule::default());
        ctx.add("Walk", CharacterMovement::default());
    }

    fn arrived(&mut self, _: &mut Ctx) {
        self.arrived += 1;
    }

    fn gave_up(&mut self, _: &mut Ctx) {
        self.gave_up += 1;
    }
}

#[test]
fn whoever_falls_asleep_on_the_way_goes_on_later() {
    let floors: String = (0..12)
        .map(|i| format!("(class: \"StaticMeshActor\", location: ({}, 0, -50), scale: (10, 10, 1)),\n", i * 1000))
        .collect();
    let level = format!(
        r#"(name: "Road", streaming: (reach: 2500), actors: [
            (class: "PlayerStart"), (class: "Postman", name: "Postman", location: (0, 0, 98)), {floors}
        ])"#
    );
    let mut world = load(&level, &[]).unwrap();
    world.begin_play();
    let eye = world.spawn_class("StaticMeshActor", "Eye", Transform::at(Vec3::Z * 500.0), &[]).unwrap();
    world.possess(eye);
    go(&mut world, 0.0, 10);
    let postman = world.find_actor("Postman").unwrap();
    let news = |world: &World| {
        let postman = world.actor::<Postman>(postman).unwrap();
        (postman.arrived, postman.gave_up)
    };
    let place = |world: &World| world.actor_transform(postman).translation.x;

    // The end of the road is not there yet.
    world.walk_to(postman, Vec3::X * 10_000.0, None);
    go(&mut world, 0.0, 900);
    assert!(world.is_asleep(postman) || !world.is_walking(postman));
    let first = place(&world);
    assert!((2000.0..4000.0).contains(&first), "{first}");
    assert_eq!(news(&world).0, 0);

    // Somebody who keeps up with it sees it walk all the way.
    world.walk_to(postman, Vec3::X * 10_000.0, None);
    for _ in 0..1500 {
        let x = place(&world);
        go(&mut world, x, 1);
    }
    assert!((place(&world) - 10_000.0).abs() < 20.0, "{}", place(&world));
    assert_eq!(news(&world).0, 1);
    assert!(!world.is_walking(postman));

    // Left alone in the middle of the road, it goes on when somebody comes back.
    world.walk_to(postman, Vec3::X * 6000.0, None);
    go(&mut world, 10_000.0, 60);
    let middle = place(&world);
    go(&mut world, 0.0, 300);
    assert!(world.is_asleep(postman) && world.is_walking(postman));
    assert!((place(&world) - middle).abs() < 30.0);
    go(&mut world, 7500.0, 600);
    assert!((place(&world) - 6000.0).abs() < 20.0, "{}", place(&world));
    assert_eq!(news(&world).0, 2);
}

#[test]
fn whatever_falls_waits_for_the_ground() {
    let slab = "(parts: [(shape: Box(size: (400, 400, 20)))])";
    let pairs: String = (1..30)
        .map(|i| {
            let x = i * 1000;
            format!(
                r#"(class: "StaticMeshActor", name: "Crate{i}", location: ({x}, 0, 65), properties: {{"Mesh.simulate_physics": true}}),
                (class: "StaticMeshActor", name: "Slab{i}", location: ({x}, 0, 0), properties: {{"Mesh.mesh": "slab.ron"}}),"#
            )
        })
        .collect();
    let level = format!(r#"(name: "Slabs", streaming: (reach: 3000), actors: [(class: "PlayerStart"), {pairs}])"#);
    let mut world = load(&level, &[("slab.ron", slab)]).unwrap();
    world.wait_for_files(false);
    world.begin_play();
    let eye = world.spawn_class("StaticMeshActor", "Eye", Transform::at(Vec3::Z * 500.0), &[]).unwrap();
    world.possess(eye);
    // Much faster than anybody can run.
    for frame in 0..900 {
        go(&mut world, frame as f32 * 30.0, 1);
    }
    for i in 1..30 {
        let height = world.actor_transform(world.find_actor(&format!("Crate{i}")).unwrap()).translation.z;
        assert!((55.0..70.0).contains(&height), "Crate{i} is at {height}");
    }
}
