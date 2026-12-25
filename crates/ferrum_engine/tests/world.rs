use std::{cell::RefCell, rc::Rc};

use ferrum_engine::{
    Actor, ActorId, ClassRegistry, Component, ComponentId, Ctx, Handle, LevelAsset, LinearColor, Object, Rotator,
    TickGroup, Transform, Value, Vec3, World,
    actors::StaticMeshActor,
    components::{BoxTrigger, Camera, SceneComponent, SpringArm, StaticMesh},
};

const DT: f32 = 1.0 / 60.0;

type Log = Rc<RefCell<Vec<String>>>;

#[derive(Default, Object)]
struct Reporter {
    #[property]
    label: String,
    log: Log,
}

impl Reporter {
    fn note(&self, what: &str) {
        self.log.borrow_mut().push(format!("{}:{what}", self.label));
    }
}

impl Actor for Reporter {
    fn construct(&mut self, ctx: &mut Ctx) {
        self.note("construct");
        ctx.add("Trigger", BoxTrigger::default());
        ctx.add("Late", LateTicker { log: self.log.clone() });
    }
    fn begin_play(&mut self, _: &mut Ctx) {
        self.note("begin");
    }
    fn tick(&mut self, _: &mut Ctx, _: f32) {
        self.note("tick");
    }
    fn begin_overlap(&mut self, ctx: &mut Ctx, other: ActorId) {
        self.note(&format!("enter {}", ctx.world.actor_name(other)));
    }
    fn end_overlap(&mut self, ctx: &mut Ctx, other: ActorId) {
        self.note(&format!("leave {}", ctx.world.actor_name(other)));
    }
    fn end_play(&mut self, _: &mut Ctx) {
        self.note("end");
    }
}

#[derive(Default, Object)]
struct LateTicker {
    log: Log,
}

impl Component for LateTicker {
    fn tick_group(&self) -> Option<TickGroup> {
        Some(TickGroup::PostPhysics)
    }
    fn tick(&mut self, _: &mut Ctx, _: ComponentId, _: f32) {
        self.log.borrow_mut().push("component:late".into());
    }
}

fn reporter(label: &str, log: &Log) -> Reporter {
    Reporter { label: label.into(), log: log.clone() }
}

fn dynamic_cube(size: f32) -> Vec<(String, Value)> {
    vec![("Mesh.simulate_physics".into(), Value::Bool(true)), ("Mesh.mass_kg".into(), Value::Float(f64::from(size)))]
}

#[test]
fn actors_live_through_the_expected_sequence() {
    let log = Log::default();
    let mut world = World::new(Default::default());
    let a = world.spawn(reporter("a", &log), Transform::IDENTITY);
    let b = world.spawn(reporter("b", &log), Transform::at(Vec3::X * 500.0));
    world.begin_play();
    world.tick(DT);
    world.destroy(a);
    assert!(!world.is_alive(a) && world.is_alive(b));
    world.tick(DT);
    assert_eq!(
        *log.borrow(),
        [
            "a:construct",
            "b:construct",
            "a:begin",
            "b:begin", // before the first frame
            "a:tick",
            "b:tick",
            "component:late",
            "component:late", // frame 1: groups run in order
            "b:tick",
            "component:late",
            "a:end", // frame 2: a is gone
        ]
    );
    assert!(world.actor::<Reporter>(a).is_none());
    assert_eq!(world.actor_count(), 1);
}

/// Looks for the player as soon as it begins.
#[derive(Default, Object)]
struct Greeter {
    has_met: bool,
}

impl Actor for Greeter {
    fn begin_play(&mut self, ctx: &mut Ctx) {
        self.has_met = ctx.world.player.pawn.is_some_and(|pawn| ctx.world.is_alive(pawn));
    }
}

#[test]
fn the_player_is_there_when_everybody_begins() {
    let mut world = World::new(Default::default());
    world.game_mode.default_pawn = "StaticMeshActor".into();
    let greeter = world.spawn(Greeter::default(), Transform::IDENTITY);
    assert_eq!(world.player.pawn, None);
    world.begin_play();
    assert!(world.actor::<Greeter>(greeter).unwrap().has_met);
}

#[test]
fn triggers_tell_actors_who_came_and_went() {
    let log = Log::default();
    let mut world = World::new(Default::default());
    world.spawn(reporter("trigger", &log), Transform::IDENTITY);
    world
        .spawn_class(
            "StaticMeshActor",
            "Ball",
            Transform::at(Vec3::Z * 200.0).with_scale(Vec3::splat(0.2)),
            &dynamic_cube(5.0),
        )
        .unwrap();
    world.begin_play();
    for _ in 0..120 {
        world.tick(DT);
    }
    let events: Vec<_> = log.borrow().iter().filter(|l| l.contains("Ball")).cloned().collect();
    assert_eq!(events, ["trigger:enter Ball", "trigger:leave Ball"]);
}

#[test]
fn a_trigger_goes_along_with_its_actor() {
    let log = Log::default();
    let mut world = World::new(Default::default());
    let trigger = world.spawn(reporter("trigger", &log), Transform::at(Vec3::X * -900.0));
    let place = Transform::at(Vec3::Z * 50.0).with_scale(Vec3::splat(0.2));
    let movable = [("Mesh.movable".to_owned(), Value::Bool(true))];
    world.spawn_class("StaticMeshActor", "Rock", place, &movable).unwrap();
    world.begin_play();
    for frame in 0..180 {
        world.set_actor_transform(trigger, Transform::at(Vec3::new(-900.0 + frame as f32 * 10.0, 0.0, 50.0)));
        world.tick(DT);
    }
    let events: Vec<_> = log.borrow().iter().filter(|l| l.contains("Rock")).cloned().collect();
    assert_eq!(events, ["trigger:enter Rock", "trigger:leave Rock"]);
}

#[test]
fn attached_components_follow_their_parent() {
    #[derive(Default, Object)]
    struct Crane {
        hook: Handle<SceneComponent>,
    }
    impl Actor for Crane {
        fn construct(&mut self, ctx: &mut Ctx) {
            ctx.add("Base", SceneComponent);
            let arm = ctx.attach("Arm", SceneComponent, Default::default(), Transform::at(Vec3::Z * 100.0));
            self.hook = ctx.attach("Hook", SceneComponent, arm.cast(), Transform::at(Vec3::X * 50.0));
        }
    }
    let mut world = World::new(Default::default());
    let id = world
        .spawn(Crane::default(), Transform::new(Vec3::new(10.0, 0.0, 0.0), Rotator::from_yaw(90.0), Vec3::splat(2.0)));
    let hook = world.actor::<Crane>(id).unwrap().hook.cast();
    let at = world.component_transform(hook).translation;
    assert!(at.distance(Vec3::new(10.0, 100.0, 200.0)) < 1e-3, "{at}");

    world.place_component(hook, Transform::at(Vec3::new(1.0, 2.0, 3.0)));
    let at = world.component_transform(hook).translation;
    assert!(at.distance(Vec3::new(1.0, 2.0, 3.0)) < 1e-3, "{at}");
}

#[test]
fn timers_fire_on_schedule_and_stop_with_their_actor() {
    let fired = Rc::new(RefCell::new((0, 0)));
    let (once, repeating) = (fired.clone(), fired.clone());
    let mut world = World::new(Default::default());
    let id = world.spawn(StaticMeshActor, Transform::IDENTITY);
    world.begin_play();
    let mut ctx = Ctx { world: &mut world, actor: id };
    ctx.set_timer(0.5, false, move |_, _| once.borrow_mut().0 += 1);
    ctx.set_timer(0.01, true, move |_, _| repeating.borrow_mut().1 += 1);
    for _ in 0..60 {
        world.tick(DT);
    }
    let (single, many) = *fired.borrow();
    assert_eq!(single, 1);
    assert!((99..=100).contains(&many), "several ticks per frame: {many}");

    world.destroy(id);
    world.tick(DT);
    let before = fired.borrow().1;
    world.tick(DT);
    assert_eq!(fired.borrow().1, before);
}

#[test]
fn a_spring_arm_pulls_the_camera_in_front_of_walls() {
    #[derive(Default, Object)]
    struct Watcher;
    impl Actor for Watcher {
        fn construct(&mut self, ctx: &mut Ctx) {
            let arm = ctx.add("Arm", SpringArm { target_arm_length: 400.0, ..Default::default() });
            ctx.attach("Camera", Camera::default(), arm.cast(), Transform::IDENTITY);
        }
    }
    let mut world = World::new(Default::default());
    world.spawn(Watcher, Transform::at(Vec3::Z * 100.0));
    world.begin_play();
    world.tick(DT);
    assert!(world.camera_view().location.distance(Vec3::new(-400.0, 0.0, 100.0)) < 0.1);

    // A wall whose near face is 200 cm behind the actor; the probe is 12 cm wide.
    world.spawn(StaticMeshActor, Transform::at(Vec3::new(-250.0, 0.0, 100.0)).with_scale(Vec3::new(1.0, 10.0, 10.0)));
    world.tick(DT);
    let x = world.camera_view().location.x;
    assert!((-188.1..-187.0).contains(&x), "camera at {x}");
}

const LEVEL: &str = r#"(
    name: "Test",
    game_mode: (default_pawn: "", kill_z: -500.0),
    actors: [
        (class: "StaticMeshActor", name: "Floor", location: (0, 0, -50), scale: (10, 10, 1), properties: {"Mesh.grid": true}),
        (class: "StaticMeshActor", name: "Ball", location: (0, 0, 300), rotation: (0, 45, 0), properties: {"Mesh.mesh": "Sphere", "Mesh.color": (1, 0.2, 0.1), "Mesh.simulate_physics": true}),
        (class: "DirectionalLight", rotation: (-45, 30, 0)),
    ],
)"#;

#[test]
fn levels_load_and_survive_being_saved() {
    let level = LevelAsset::parse(LEVEL).unwrap();
    let world = World::from_level(&level, ClassRegistry::default(), Default::default()).unwrap();
    let ball = world.find_actor("Ball").unwrap();
    let mesh = world.component(world.find_component::<StaticMesh>(ball).unwrap()).unwrap();
    assert_eq!(
        (mesh.mesh.as_str(), mesh.color, mesh.simulate_physics),
        ("Sphere", LinearColor::new(1.0, 0.2, 0.1), true)
    );

    let saved = world.save_level();
    assert!(!saved.contains("roughness"), "defaults are left out:\n{saved}");
    let again =
        World::from_level(&LevelAsset::parse(&saved).unwrap(), ClassRegistry::default(), Default::default()).unwrap();
    assert_eq!(again.save_level(), saved);
    assert_eq!(again.actor_count(), 3);
    assert_eq!(again.game_mode, world.game_mode);
}

#[test]
fn level_errors_name_the_actor_and_what_would_be_valid() {
    let text = LEVEL
        .replace("Mesh.grid", "Mesh.gird")
        .replace("\"Mesh.simulate_physics\": true", "\"Mesh.roughness\": 7")
        .replace("DirectionalLight", "SunLight");
    let Err(error) =
        World::from_level(&LevelAsset::parse(&text).unwrap(), ClassRegistry::default(), Default::default())
    else {
        panic!("the level is broken")
    };
    let [floor, ball, sun] = &error.0[..] else { panic!("one problem per actor: {error}") };
    assert!(
        floor.starts_with("`Floor`: StaticMesh has no property `gird`; it has: mesh, material, color, tint"),
        "{floor}"
    );
    assert_eq!(ball, "`Ball`: StaticMesh.roughness = 7 is out of range (0 to 1)");
    assert!(sun.starts_with("actor 2: no class `SunLight`; known: AmbientSound, DirectionalLight"), "{sun}");

    let error = LevelAsset::parse("(name: \"X\", actors: [(clas: \"A\")])").unwrap_err().to_string();
    assert!(error.contains("1:") && error.contains("clas"), "{error}");
}

#[test]
fn whatever_falls_out_of_the_world_is_removed() {
    let text = LEVEL.replace("scale: (10, 10, 1)", "scale: (0.1, 0.1, 0.1)");
    let mut world =
        World::from_level(&LevelAsset::parse(&text).unwrap(), ClassRegistry::default(), Default::default()).unwrap();
    world.begin_play();
    let ball = world.find_actor("Ball").unwrap();
    world.teleport(ball, Transform::at(Vec3::new(500.0, 0.0, 0.0)));
    for _ in 0..120 {
        world.tick(DT);
    }
    assert!(!world.is_alive(ball));
    assert_eq!(world.actor_count(), 2);
}

#[test]
fn names_are_unique_and_free_again_once_their_actor_is_gone() {
    let mut world = World::new(Default::default());
    let taken = world.spawn_class("StaticMeshActor", "StaticMeshActor_2", Transform::IDENTITY, &[]).unwrap();
    let ids: Vec<_> = (0..3).map(|_| world.spawn(StaticMeshActor, Transform::IDENTITY)).collect();
    let names: Vec<_> = ids.iter().map(|id| world.actor_name(*id)).collect();
    assert_eq!(names, ["StaticMeshActor_1", "StaticMeshActor_3", "StaticMeshActor_4"]);
    assert_eq!(world.find_actor("StaticMeshActor_2"), Some(taken));

    world.destroy(taken);
    assert_eq!(world.find_actor("StaticMeshActor_2"), None);
    world.tick(DT);
    let again = world.spawn_class("StaticMeshActor", "StaticMeshActor_2", Transform::IDENTITY, &[]).unwrap();
    assert_eq!(world.find_actor("StaticMeshActor_2"), Some(again));
}
