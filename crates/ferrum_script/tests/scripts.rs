//! Scripts in small worlds.

use std::{collections::BTreeSet, rc::Rc, sync::Arc, time::SystemTime};

use ferrum_asset::Source;
use ferrum_engine::{ActorId, Assets, ClassRegistry, LevelAsset, Transform, Value, Vec2, Vec3, World};
use ferrum_script::Scripts;

const STEP: f32 = 1.0 / 60.0;

/// A world that has some files, and what looks after its scripts.
fn world(files: &[(&str, &str)]) -> (World, Rc<Scripts>) {
    let mut classes = ClassRegistry::default();
    let scripts = ferrum_script::register(&mut classes);
    let mut world = World::with_assets(classes, Arc::new(Assets::from_texts(files)));
    world.begin_play();
    (world, scripts)
}

/// A running actor with this script.
fn actor(text: &str) -> (World, ActorId, Rc<Scripts>) {
    let (mut world, scripts) = world(&[("a.rhai", text)]);
    let actor = world.spawn_class("a.rhai", "A", Transform::IDENTITY, &[]).unwrap_or_else(|error| panic!("{error}"));
    (world, actor, scripts)
}

/// What is wrong with a script before it runs.
fn mistake(text: &str) -> String {
    let (mut world, _) = world(&[("a.rhai", text), ("sounds/door.ron", "(waves: [])")]);
    world.spawn_class("a.rhai", "A", Transform::IDENTITY, &[]).unwrap_err().to_string()
}

fn number(world: &World, actor: ActorId, name: &str) -> f64 {
    match world.property(actor, name) {
        Some(Value::Float(value)) => value,
        Some(Value::Int(value)) => value as f64,
        other => panic!("{name} is {other:?}"),
    }
}

#[test]
fn a_script_is_a_class_with_properties() {
    let text = "
        // Turns around.

        // Degrees per second.
        let speed = limited(90.0, 0.0, 720.0);
        let steps = 3;
        let title = \"\";
        let tint = color(1, 0.5, 0);
        let _hidden = 1;
        let things = [];
    ";
    let level = r#"(name: "Test", actors: [
        (class: "a.rhai", name: "Fast", properties: {"speed": 180, "tint": (0.0, 0.0, 1.0)}),
        (class: "a.rhai", name: "Slow"),
    ])"#;
    let mut classes = ClassRegistry::default();
    ferrum_script::register(&mut classes);
    let assets = Arc::new(Assets::from_texts(&[("a.rhai", &text.replace("        ", ""))]));
    let read = |level: &str| World::from_level(&LevelAsset::parse(level).unwrap(), classes.clone(), assets.clone());

    let world = read(level).unwrap();
    let (fast, slow) = (world.find_actor("Fast").unwrap(), world.find_actor("Slow").unwrap());
    assert_eq!(world.property(fast, "speed"), Some(Value::Float(180.0)), "numbers keep their kind");
    assert_eq!(world.property(slow, "speed"), Some(Value::Float(90.0)));
    assert_eq!(world.property(fast, "tint"), Some(Value::Vector(Vec3::Z)));
    assert_eq!(world.property_paths(slow), ["speed", "steps", "title", "tint"], "in the order of the file");
    let saved = world.save_level();
    assert!(saved.contains(r#"(class: "a.rhai", name: "Slow"),"#), "{saved}");
    assert!(saved.contains(r#""speed": 180"#), "{saved}");

    for (given, problem) in [
        (r#""speed": "fast""#, "a.rhai.speed expects a float, got \"fast\""),
        (r#""speed": 900.0"#, "a.rhai.speed = 900 is out of range (0 to 720)"),
        (r#""steps": 1.5"#, "a.rhai.steps expects a int, got 1.5"),
        (r#""sped": 1"#, "a.rhai has no property `sped`; it has: speed, steps, title, tint"),
    ] {
        let level = format!(r#"(name: "Test", actors: [(class: "a.rhai", properties: {{{given}}})])"#);
        let error = read(&level).map(drop).unwrap_err().to_string();
        assert!(error.contains(problem), "{error}");
    }
}

#[test]
fn a_script_moves_its_actor_and_remembers_things() {
    let (mut world, actor, scripts) = actor(
        "let speed = 90.0;
        let ticks = 0;
        let list = [];
        fn begin_play() {
            this.location = vec3(1, 2, 3);
            this.list.push(5);
            this.list.push(6);
        }
        fn tick(dt) {
            this.ticks += 1;
            this.rotation.yaw += this.speed * dt;
            this.location.z += 10 * dt;
            this.list[0] += 1;
            if this.ticks == 60 { this.speed = this.list[0] + this.list.len(); }
        }",
    );
    for _ in 0..60 {
        world.tick(STEP);
    }
    assert_eq!(scripts.problems(), [""; 0]);
    let place = world.actor_transform(actor);
    assert!(place.translation.distance(Vec3::new(1.0, 2.0, 13.0)) < 0.01, "{place:?}");
    assert!((place.rotator().yaw - 90.0).abs() < 0.01, "{place:?}");
    assert_eq!(world.property(actor, "ticks"), Some(Value::Int(60)));
    assert_eq!(world.property(actor, "speed"), Some(Value::Float(67.0)), "it stays a number with a fraction");
}

#[test]
fn a_script_builds_its_actor_from_parts() {
    let (mut world, actor, scripts) = actor(
        "let mesh_part = ();
        fn construct() {
            this.add(\"BoxTrigger\", \"Trigger\", #{ half_extent: vec3(10, 20, 30) });
            this.mesh_part = this.add(\"StaticMesh\", \"Mesh\", #{ mesh: \"Sphere\", collision: false, location: vec3(0, 0, 50), scale: 0.5 });
            this.add(\"PointLight\", \"Light\", #{ parent: this.Mesh, location: vec3(0, 0, 10) });
        }
        fn tick(dt) {
            this.Mesh.tint = color(1, 0, 0);
            this.Mesh.tint.g = 0.25;
            this.Light.location.x = 100;
            this.mesh_part.emissive += 1;
        }",
    );
    world.tick(STEP);
    world.tick(STEP);
    assert_eq!(scripts.problems(), [""; 0]);
    assert_eq!(world.property(actor, "Mesh.tint"), Some(Value::Vector(Vec3::new(1.0, 0.25, 0.0))));
    assert_eq!(world.property(actor, "Mesh.emissive"), Some(Value::Float(2.0)));
    assert_eq!(world.property(actor, "Trigger.half_extent"), Some(Value::Vector(Vec3::new(10.0, 20.0, 30.0))));
    let light = world.component_named(actor, "Light").unwrap();
    // Half as large, and on top of the mesh.
    assert_eq!(world.component_transform(light).translation, Vec3::new(50.0, 0.0, 55.0));
}

#[test]
fn a_script_can_hide_actors() {
    let text = "
        let was_seen = false;
        fn construct() {
            this.add(\"StaticMesh\", \"Mesh\");
            this.add(\"PointLight\", \"Lamp\");
            this.add(\"BoxTrigger\", \"Trigger\");
        }
        fn hide() { this.was_seen = this.visible; this.visible = false; }
        fn show() { this.visible = true; this.Lamp.visible = false; }
        fn is_seen() { this.visible }";
    let (mut world, ghost, _) = actor(&text.replace("\n        ", "\n"));
    let seen = |world: &World| ["Mesh.visible", "Lamp.visible"].map(|name| world.property(ghost, name).unwrap());
    world.send(ghost, "hide", None);
    assert_eq!(seen(&world), [Value::Bool(false), Value::Bool(false)]);
    assert_eq!(world.property(ghost, "was_seen"), Some(Value::Bool(true)));
    assert!(!world.is_visible(ghost));
    world.send(ghost, "show", None);
    assert_eq!(seen(&world), [Value::Bool(true), Value::Bool(false)]);
    assert!(world.is_visible(ghost), "one part is enough");
}

#[test]
fn a_script_can_hang_things_on_ropes_and_doors_on_hinges() {
    let text = "
        let broken_by = \"\";
        let angle = 0.0;
        let was_held = false;
        fn construct() {
            let solid = #{ mesh: \"Cube\", movable: true, simulate_physics: true, mass_kg: 10.0 };
            this.add(\"StaticMesh\", \"Mesh\", solid);
            this.add(\"PhysicsConstraint\", \"Hinge\", #{ kind: \"hinge\", location: vec3(-60, 0, 0), break_force: 2000.0 });
        }
        fn shove(speed) { this.push(vec3(0, 10 * speed, 0)); }
        fn look() { this.was_held = this.Hinge.joint_position != (); if this.was_held { this.angle = this.Hinge.joint_position; } }
        fn joint_broke(joint) { this.broken_by = joint.name; }";
    let (mut world, door, scripts) = actor(&text.replace("\n        ", "\n"));
    world.send(door, "shove", Some(&Value::Float(100.0)));
    for _ in 0..60 {
        world.tick(STEP);
    }
    world.send(door, "look", None);
    let Some(Value::Float(angle)) = world.property(door, "angle") else { panic!("no angle") };
    assert!((10.0..100.0).contains(&angle), "it turned by {angle}");
    assert_eq!(world.property(door, "broken_by"), Some(Value::Text(String::new())));
    // Nobody can hold it at such a speed.
    world.send(door, "shove", Some(&Value::Float(4000.0)));
    for _ in 0..10 {
        world.tick(STEP);
    }
    world.send(door, "look", None);
    assert_eq!(world.property(door, "broken_by"), Some(Value::Text("A".into())));
    assert_eq!(world.property(door, "was_held"), Some(Value::Bool(false)));
    assert_eq!(scripts.problems(), [""; 0]);
}

#[test]
fn actors_meet_and_ask_each_other() {
    let door = "
        let open = false;
        let visitors = 0;
        fn construct() { this.add(\"BoxTrigger\", \"Trigger\", #{ half_extent: vec3(50, 50, 50) }); }
        fn begin_overlap(other) { if other.name == \"Ball\" { this.visitors += 1; other.send(\"greet\", this); } }
        fn end_overlap(other) { this.visitors -= 1; }
        fn set_open(value) { this.open = value; `now ${value}` }
        fn is_open() { this.open }";
    let ball = "
        let greeted_by = \"\";
        let answer = \"\";
        fn construct() { this.add(\"StaticMesh\", \"Mesh\", #{ mesh: \"Sphere\", movable: true, scale: 0.2 }); }
        fn tick(dt) { this.location.x += 100 * dt; }
        fn greet(door) {
            this.greeted_by = door.name;
            // The door is still busy with the visit, and answers all the same.
            this.answer = door.send(\"set_open\", true);
            if !door.send(\"is_open\") || !door.open { throw \"it is closed\"; }
        }";
    let (mut world, scripts) = world(&[("door.rhai", door), ("ball.rhai", ball)]);
    let door = world.spawn_class("door.rhai", "Door", Transform::IDENTITY, &[]).unwrap();
    let ball = world.spawn_class("ball.rhai", "Ball", Transform::at(Vec3::X * -100.0), &[]).unwrap();
    let mut most = 0.0_f64;
    for _ in 0..150 {
        world.tick(STEP);
        most = most.max(number(&world, door, "visitors"));
    }
    assert_eq!(scripts.problems(), [""; 0]);
    assert_eq!((most, number(&world, door, "visitors")), (1.0, 0.0), "it came and went");
    assert_eq!(world.property(ball, "greeted_by"), Some(Value::Text("Door".to_owned())));
    assert_eq!(world.property(ball, "answer"), Some(Value::Text("now true".to_owned())));

    // Code in Rust can ask, too.
    world.send(door, "set_open", Some(&Value::Bool(false)));
    assert_eq!(world.property(door, "open"), Some(Value::Bool(false)));
    world.send(door, "explode", None);
    let problems = scripts.problems().join("\n");
    assert!(problems.contains("door.rhai: there is no function `explode` that takes 0 values; it has"), "{problems}");
}

#[test]
fn timers_and_new_actors_work() {
    let (mut world, actor, scripts) = actor(
        "let ticks = 0;
        let done = false;
        let timer = ();
        fn begin_play() {
            this.after(0.5, \"finish\");
            this.timer = this.every(0.1, \"count\");
        }
        fn count() {
            this.ticks += 1;
            let box = spawn(\"StaticMeshActor\", this.location + vec3(0, 0, this.ticks * 200), #{
                name: `Box${this.ticks}`, scale: 0.5, Mesh: #{ mesh: \"Cube\", simulate_physics: false },
            });
            if this.ticks == 3 { this.timer.stop(); box.destroy(); }
        }
        fn finish() { this.done = true; }",
    );
    for _ in 0..60 {
        world.tick(STEP);
    }
    assert_eq!(scripts.problems(), [""; 0]);
    assert_eq!(world.property(actor, "done"), Some(Value::Bool(true)));
    assert_eq!(number(&world, actor, "ticks"), 3.0);
    let second = world.find_actor("Box2").unwrap();
    assert_eq!(world.actor_transform(second).translation, Vec3::Z * 400.0);
    assert_eq!(world.actor_transform(second).scale, Vec3::splat(0.5));
    assert_eq!(world.find_actor("Box3"), None);
    assert!(!world.save_level().contains("Box2"), "only what was placed belongs to the level");
}

#[test]
fn a_script_can_be_the_player() {
    let pawn = "
        let jumps = 0;
        fn construct() {
            this.add(\"Capsule\", \"Capsule\");
            this.add(\"CharacterMovement\", \"Movement\", #{ max_walk_speed: 300 });
        }
        fn player_input(dt) {
            let wish = axis(\"Move\");
            let ahead = rotator(0, aim().yaw, 0);
            this.move(ahead.forward * wish.y + ahead.right * wish.x);
            turn_aim(axis(\"Look\").x, 0);
            if pressed(\"Jump\") && !this.is_falling { this.jump(); this.jumps += 1; }
        }";
    let (mut world, scripts) = world(&[("pawn.rhai", pawn)]);
    world.input.bind("Move", "W", Vec2::Y).bind("Look", "MouseX", Vec2::X).bind("Jump", "SpaceBar", Vec2::X);
    let floor = Transform::at(Vec3::Z * -50.0).with_scale(Vec3::new(100.0, 100.0, 1.0));
    world.spawn_class("StaticMeshActor", "Floor", floor, &[]).unwrap();
    let pawn = world.spawn_class("pawn.rhai", "", Transform::at(Vec3::Z * 100.0), &[]).unwrap();
    world.possess(pawn);
    for _ in 0..30 {
        world.tick(STEP);
    }
    world.input.analog("MouseX".into(), 90.0);
    world.tick(STEP);
    world.input.key_down("W".into());
    for _ in 0..60 {
        world.tick(STEP);
    }
    let place = world.actor_transform(pawn).translation;
    assert!(place.y > 200.0 && place.x.abs() < 5.0, "it walks where the player looks: {place}");
    world.input.key_down("SpaceBar".into());
    for _ in 0..10 {
        world.tick(STEP);
    }
    assert!(world.actor_transform(pawn).translation.z > place.z + 30.0);
    assert_eq!((number(&world, pawn, "jumps"), scripts.problems().len()), (1.0, 0), "{:?}", scripts.problems());
}

#[test]
fn a_script_sends_its_actor_somewhere() {
    let walker = r#"
        let told = "";
        let corners = 0;
        fn construct() {
            this.add("Capsule", "Body");
            this.add("CharacterMovement", "Walk", #{ orient_rotation_to_movement: true });
        }
        fn go_to(place) { this.walk_to(place); }
        fn come_here(other) { this.walk_to(other, 150); }
        fn stay_close(other) { this.follow(other); }
        fn arrived() { this.told += "arrived "; }
        fn gave_up() { this.told += "gave up "; }
        fn look(other) {
            this.corners = this.path_to(other).len();
            [this.can_reach(other), this.can_reach(vec3(9000, 0, 0)), this.sees(other), this.sees(other, 10)]
        }
        fn places(other) { [this.random_place(500), this.place_away_from(other, 500), this.place_away_from(other, 500, this, 200)] }
    "#;
    // Tells the first one what to do with the second one.
    let leader = r#"
        let seen = "";
        let places = 0;
        fn look() { this.seen = "" + actor("One").send("look", actor("Other")); }
        fn tell(what) { actor("One").send(what, actor("Other")); }
        fn go_to(place) { actor("One").send("go_to", place); }
        fn ask_places() {
            let one = actor("One");
            for place in one.send("places", actor("Other")) {
                if one.distance(place) < 600 { this.places += 1; }
            }
        }
    "#;
    let (mut world, scripts) = world(&[("walker.rhai", walker), ("leader.rhai", leader)]);
    let floor = Transform::at(Vec3::new(0.0, 0.0, -50.0)).with_scale(Vec3::new(20.0, 20.0, 1.0));
    let wall = Transform::at(Vec3::new(0.0, 0.0, 150.0)).with_scale(Vec3::new(1.0, 8.0, 3.0));
    let place = |x: f32| Transform::at(Vec3::new(x, 0.0, 98.0));
    let mut spawn = |class: &str, name: &str, at: Transform| world.spawn_class(class, name, at, &[]).unwrap();
    spawn("StaticMeshActor", "Floor", floor);
    spawn("StaticMeshActor", "Wall", wall);
    let (one, other) = (spawn("walker.rhai", "One", place(-500.0)), spawn("walker.rhai", "Other", place(500.0)));
    let leader = spawn("leader.rhai", "Leader", Transform::IDENTITY);
    let wait = |world: &mut World, seconds: f32| (0..(seconds / STEP) as usize).for_each(|_| world.tick(STEP));
    let distance = |world: &World| {
        let [a, b] = [one, other].map(|id| world.actor_transform(id).translation);
        a.distance(b)
    };
    let text = |world: &World, actor, name: &str| match world.property(actor, name) {
        Some(Value::Text(text)) => text,
        other => panic!("{name} is {other:?}"),
    };
    wait(&mut world, 0.2);

    world.send(leader, "look", None);
    assert_eq!(text(&world, leader, "seen"), "[true, false, false, false]");
    // Around the wall there are some corners.
    assert!((4.0..=7.0).contains(&number(&world, one, "corners")), "{}", number(&world, one, "corners"));
    world.send(leader, "ask_places", None);
    assert_eq!(number(&world, leader, "places"), 3.0);

    let tell = |world: &mut World, what: &str| world.send(leader, "tell", Some(&Value::Text(what.to_owned())));
    tell(&mut world, "come_here");
    wait(&mut world, 0.5);
    assert!(world.is_walking(one));
    wait(&mut world, 4.0);
    assert_eq!(text(&world, one, "told"), "arrived ");
    assert!((90.0..160.0).contains(&distance(&world)), "{}", distance(&world));
    // Now nothing is in between, and it has turned to the other one.
    world.send(leader, "look", None);
    assert_eq!(text(&world, leader, "seen"), "[true, false, true, true]");

    world.send(leader, "go_to", Some(&Value::Vector(Vec3::new(5000.0, 0.0, 0.0))));
    wait(&mut world, 4.0);
    assert_eq!(text(&world, one, "told"), "arrived gave up ");
    tell(&mut world, "stay_close");
    wait(&mut world, 2.0);
    world.walk_to(other, Vec3::new(-800.0, -800.0, 0.0), None);
    wait(&mut world, 5.0);
    assert!((90.0..285.0).contains(&distance(&world)), "{}", distance(&world));
    assert_eq!(scripts.problems(), [""; 0]);
}

#[test]
fn mistakes_are_found_before_anything_runs() {
    for (text, problem) in [
        ("fn tick(dt) {\n    this.x = 1\n    this.y = 2;\n}", "a.rhai:3: "),
        ("fn tick(dt) { let x = sped * dt; }", "a.rhai:1: Undefined variable: sped"),
        (
            "let speed = 1;\nfn tick(dt) { let x = speed * dt; }",
            "a.rhai:2: `speed` belongs to the actor, so it is `this.speed`",
        ),
        ("fn tick() {}", "a.rhai: it has to be `fn tick(dt)`"),
        ("fn tick(dt) {}\nfn late_tick(dt) {}", "a.rhai: it can have `tick` or `late_tick`, not both"),
        ("let location = 1;", "a.rhai: every actor has a `location` already"),
        (
            "fn tick(dt) {\n    play_suond(\"sounds/door.ron\");\n}",
            "a.rhai:2: there is no function `play_suond`, did you mean `play_sound`?",
        ),
        ("fn tick(dt) { let a = 1; a.explode(); }", "functions of other scripts are asked with `send(\"explode\")`"),
        ("fn open(a) {}\nfn tick(dt) { this.open(); }", "a.rhai:2: `open` takes 1 values, not 0"),
        ("fn tick(dt) { let a = vec3(1, 2); }", "a.rhai:1: `vec3` takes 3 values, not 2"),
        ("fn begin_play() { this.after(1, \"opne\"); }", "a.rhai:1: there is no function `opne()` in this script"),
        (
            "fn tick(dt) {\n  play_sound(pick([\"sounds/dor.ron\"]), this.location);\n}",
            "a.rhai:2: there is no sounds/dor.ron; sounds has door.ron",
        ),
        ("fn tick(dt) { spawn(\"Bal\", this.location); }", "no class `Bal`; known: AmbientSound"),
        ("let a = sound(\"sounds/dor.ron\");", "a.rhai:1: there is no sounds/dor.ron"),
        (
            "fn construct() {\n  this.add(\"StaticMsh\", \"Mesh\");\n}",
            "a.rhai:2: no class `StaticMsh`; known: BoxTrigger",
        ),
        (
            "fn construct() { this.add(\"StaticMesh\", \"Mesh\", #{ colour: 1 }); }",
            "a.rhai:1: StaticMesh has no property `colour`; it has: mesh",
        ),
        ("fn construct() { this.add(\"StaticMesh\", \"Mesh\", #{ mesh: \"Cub\" }); }", "a mesh is one of Cube"),
        (
            "fn tick(dt) {\n  actor(\"Sun\").Light.intensity = 1;\n}",
            "a.rhai:2: what a function returns has to be kept before it can be changed",
        ),
        ("let x = random();", "a.rhai:1: this only works in functions, not at the top of the file"),
        ("import scripts/b;", "a.rhai:1: imports look like"),
        ("import \"b.rhai\";", "a.rhai:1: there is no b.rhai"),
    ] {
        let found = mistake(text);
        assert!(found.contains(problem), "{text}\n  gives: {found}\n  instead of: {problem}");
    }
}

#[test]
fn problems_while_running_are_told_once_with_their_place() {
    for (text, problem) in [
        ("fn tick(dt) {\n    this.speeed = 1;\n}", "a.rhai:2: a.rhai has no `speeed`; it has: Root, location"),
        ("fn tick(dt) {\n    let a = this.speeed;\n}", "a.rhai:2: a.rhai has no `speeed`"),
        ("fn tick(dt) { helper(); }\nfn helper() {\n    throw \"no way\";\n}", "a.rhai:3: no way"),
        (
            "fn tick(dt) { this.teleport(5); }",
            "a.rhai:1: `teleport` cannot take (Actor, int), it takes (Actor, Vec3) or (Actor, Vec3, Vec3)",
        ),
        ("fn tick(dt) { this.move(vec3(1, 0, 0)); }", "a.rhai:1: this needs a `CharacterMovement` part"),
        ("fn tick(dt) { this.location = 5; }", "a.rhai:1: "),
        ("fn tick(dt) { this.location.x = \"far\"; }", "a.rhai:1: this has to be a number, not `far`"),
        ("fn tick(dt) { let a = [1]; a[7] = 1; }", "a.rhai:1: Array index 7 out of bounds"),
        ("fn tick(dt) { this.Root.colour = 1; }", "a.rhai:1: SceneComponent has no property `colour`"),
        ("fn tick(dt) { player().jump(); }", "a.rhai:1: "),
        (
            "fn tick(dt) { spawn(\"PointLight\", this.location, #{ intensity: 5 }); }",
            "a.rhai:1: PointLight has no property",
        ),
    ] {
        let (mut world, _, scripts) = actor(text);
        for _ in 0..3 {
            world.tick(STEP);
        }
        let found = scripts.problems();
        assert!(found.len() == 1 && found[0].contains(problem), "{text}\n  gives: {found:?}\n  instead of: {problem}");
    }
}

#[test]
fn a_script_that_never_ends_is_stopped() {
    let (mut world, actor, scripts) = actor("let ticks = 0; fn tick(dt) { this.ticks += 1; loop {} }");
    let start = std::time::Instant::now();
    for _ in 0..100 {
        world.tick(STEP);
    }
    assert!(start.elapsed().as_secs_f32() < 20.0);
    assert_eq!(number(&world, actor, "ticks"), 1.0);
    let problems = scripts.problems().join("\n");
    assert_eq!(problems, "a.rhai: `tick` takes too long. The script rests until its file is saved again");

    // Neither do two that ask each other for ever.
    let text = "fn tick(dt) { this.ask(); } fn ask() { actors(\"a.rhai\")[0].send(\"ask\"); }";
    let (mut world, scripts) = self::world(&[("a.rhai", text)]);
    for _ in 0..2 {
        world.spawn_class("a.rhai", "", Transform::IDENTITY, &[]).unwrap();
    }
    world.tick(STEP);
    let problems = scripts.problems().join("\n");
    assert!(problems.contains("the actors ask each other in circles"), "{problems}");
}

#[test]
fn files_share_functions_and_constants() {
    let shared = "const REACH = 50;\nconst DIRECTIONS = [vec3(1, 0, 0), vec3(0, 1, 0)];\nfn half(x) { x / 2.0 }\nfn fail() { throw \"broken\"; }";
    let text = "import \"lib/shared.rhai\";\nconst TWICE = REACH * 2;\nlet reach = TWICE;\nlet turned = vec3(0, 0, 0);\nfn tick(dt) {\n    this.reach = half(REACH) + TWICE;\n    this.turned = DIRECTIONS[1];\n    fail();\n}";
    let (mut world, scripts) = world(&[("a.rhai", text), ("lib/shared.rhai", shared)]);
    let actor = world.spawn_class("a.rhai", "", Transform::IDENTITY, &[]).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(number(&world, actor, "reach"), 100.0);
    world.tick(STEP);
    assert_eq!(number(&world, actor, "reach"), 125.0);
    assert_eq!(world.property(actor, "turned"), Some(Value::Vector(Vec3::Y)));
    assert_eq!(scripts.problems(), ["lib/shared.rhai:4: broken"], "problems name the right file");

    let (mut world, _) = self::world(&[("a.rhai", "import \"b.rhai\";\nfn run() {}"), ("b.rhai", "fn run() {}")]);
    let error = world.spawn_class("a.rhai", "", Transform::IDENTITY, &[]).unwrap_err().to_string();
    assert_eq!(error, "a.rhai: `run` is also in b.rhai");
}

/// Files on disk that can be changed while a world uses them.
struct Folder(std::path::PathBuf, std::cell::Cell<u64>);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("ferrum_script_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path, std::cell::Cell::new(0))
    }

    /// Every version is a second newer than the one before.
    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        std::fs::write(&path, text).unwrap();
        self.1.set(self.1.get() + 1);
        let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000 + self.1.get());
        std::fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
    }

    fn world(&self) -> (World, Rc<Scripts>) {
        let mut classes = ClassRegistry::default();
        let scripts = ferrum_script::register(&mut classes);
        let mut world = World::with_assets(classes, Arc::new(Assets::from_folder(&self.0)));
        world.begin_play();
        (world, scripts)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What the program around the game does every now and then.
fn refresh(world: &mut World) {
    if !world.assets().refresh().is_empty() {
        world.files_changed();
    }
}

#[test]
fn a_script_can_be_changed_while_the_game_runs() {
    let folder = Folder::new("change");
    let version = |speed: &str, color: &str, more: &str| {
        format!(
            "import \"shared.rhai\";
            let speed = {speed};
            let ticks = 0;
            fn construct() {{ this.add(\"StaticMesh\", \"Mesh\", #{{ tint: color({color}), collision: false }}); }}
            fn begin_play() {{ this.after(1.0, \"ring\"); }}
            fn tick(dt) {{ this.ticks += 1; this.location.x += this.speed; }}
            {more}"
        )
    };
    folder.write("shared.rhai", "fn step() { 1 }");
    folder.write("a.rhai", &version("1.0", "1, 0, 0", "fn ring() { this.ticks += 1000; }"));
    let (mut world, scripts) = folder.world();
    let spawn = |world: &mut World, properties: &[(String, Value)]| {
        world.spawn_class("a.rhai", "", Transform::IDENTITY, properties).unwrap_or_else(|error| panic!("{error}"))
    };
    let usual = spawn(&mut world, &[]);
    let quick =
        spawn(&mut world, &[("speed".to_owned(), Value::Int(5)), ("Mesh.roughness".to_owned(), Value::Float(0.1))]);
    let tick = |world: &mut World, times: usize| (0..times).for_each(|_| world.tick(STEP));
    let x = |world: &World, id: ActorId| world.actor_transform(id).translation.x;
    tick(&mut world, 10);
    refresh(&mut world);
    assert_eq!((x(&world, usual), x(&world, quick)), (10.0, 50.0));

    // Numbers that nobody has touched follow the file. Everything else stays.
    folder.write("a.rhai", &version("2.0", "0, 1, 0", "let extra = 7; fn ring() { this.ticks += 2000; }"));
    refresh(&mut world);
    tick(&mut world, 10);
    assert_eq!((x(&world, usual), x(&world, quick)), (30.0, 100.0));
    assert_eq!((number(&world, usual, "ticks"), number(&world, usual, "extra")), (20.0, 7.0));
    assert_eq!(world.property(quick, "Mesh.tint"), Some(Value::Vector(Vec3::Y)), "parts are built anew");
    assert_eq!(world.property(quick, "Mesh.roughness"), Some(Value::Float(0.1)), "what the level says still counts");

    // With a mistake in it, the version before goes on.
    folder.write("a.rhai", &version("3.0", "0, 0, 1", "fn ring() { this.ticks += }"));
    refresh(&mut world);
    refresh(&mut world);
    tick(&mut world, 10);
    assert_eq!(x(&world, usual), 50.0);
    let problems = scripts.problems();
    assert!(problems.len() == 1 && problems[0].starts_with("a.rhai:7: "), "{problems:?}");
    assert!(world.spawn_class("a.rhai", "", Transform::IDENTITY, &[]).is_err());

    // A file that is imported counts as well, and timers go on.
    folder.write("a.rhai", &version("this_is_missing", "0, 0, 1", ""));
    refresh(&mut world);
    assert!(scripts.problems()[0].contains("this_is_missing"), "{:?}", scripts.problems());
    folder.write("a.rhai", &version("4.0", "0, 0, 1", "fn ring() { this.ticks += 1000 * step(); }"));
    refresh(&mut world);
    assert_eq!(scripts.problems(), [""; 0]);
    folder.write("shared.rhai", "fn step() { 3 }");
    refresh(&mut world);
    tick(&mut world, 40);
    assert_eq!(number(&world, usual, "ticks"), 3070.0);
}

#[test]
fn the_same_game_gives_the_same_random_numbers() {
    let text = "let sum = 0.0; fn tick(dt) { this.sum += random() + random(5, 6) + pick([1, 2, 3]); }";
    let play = || {
        let (mut world, actor, scripts) = actor(text);
        for _ in 0..50 {
            world.tick(STEP);
        }
        assert_eq!(scripts.problems(), [""; 0]);
        number(&world, actor, "sum")
    };
    let sum = play();
    assert!((50.0 * 6.0..50.0 * 10.0).contains(&sum), "{sum}");
    assert_eq!(sum, play());
}

#[test]
fn everything_that_scripts_can_call_is_described() {
    let scripts = ferrum_script::register(&mut ClassRegistry::default());
    let signatures = scripts.signatures();
    let names = signatures.iter().filter_map(|text| text.split(['(', ':']).next()?.rsplit('.').next());
    let names: BTreeSet<&str> = names.filter(|name| !["to_string", "to_debug"].contains(name)).collect();
    let book = include_str!("../../../docs/scripts.md");
    let is_missing = |name: &&str| !book.contains(&format!("`{name}")) && !book.contains(&format!(".{name}"));
    let missing: Vec<_> = names.into_iter().filter(is_missing).collect();
    assert!(missing.is_empty(), "docs/scripts.md says nothing about {missing:?}");
}

/// The files of Rivet, and one more.
struct WithScript(String, Assets);

impl Source for WithScript {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        if path == "example.rhai" { Ok(self.0.clone().into_bytes()) } else { self.1.read(path) }
    }
    fn list(&self, folder: &str) -> Vec<String> {
        self.1.list(folder)
    }
    fn all(&self) -> Vec<String> {
        self.1.files()
    }
    fn version(&self, path: &str) -> Option<SystemTime> {
        self.1.version(path)
    }
}

#[test]
fn the_examples_in_the_description_work() {
    let book = include_str!("../../../docs/scripts.md");
    let examples: Vec<_> = book.split("```rhai\n").skip(1).map(|text| text.split("```").next().unwrap()).collect();
    assert!(examples.len() >= 5);
    for text in examples {
        let content = Assets::from_folder(concat!(env!("CARGO_MANIFEST_DIR"), "/../../games/rivet/content"));
        let mut classes = ClassRegistry::default();
        let scripts = ferrum_script::register(&mut classes);
        let mut world =
            World::with_assets(classes, Arc::new(Assets::from_source(WithScript(text.to_owned(), content))));
        world.begin_play();
        for action in ["Move", "Look", "Jump"] {
            world.input.bind(action, "SpaceBar", Vec2::X);
        }
        let actor = world.spawn_class("example.rhai", "Example", Transform::at(Vec3::Z * 200.0), &[]);
        let actor = actor.unwrap_or_else(|error| panic!("{error}\n{text}"));
        // Somebody comes by, and is also the player if the example is not one.
        let ball = [
            ("Mesh.mesh".to_owned(), Value::Text("Sphere".to_owned())),
            ("Mesh.movable".to_owned(), Value::Bool(true)),
        ];
        let guest = world.spawn_class("StaticMeshActor", "Guest", Transform::at(Vec3::X * 300.0), &ball).unwrap();
        world.possess(if text.contains("fn player_input") { actor } else { guest });
        for frame in 0..300 {
            if frame == 60 {
                world.input.key_down("SpaceBar".into());
            }
            world.set_actor_transform(guest, Transform::at(Vec3::new(300.0 - 3.0 * frame as f32, 0.0, 200.0)));
            world.tick(STEP);
        }
        assert_eq!(scripts.problems(), [""; 0], "{text}");
    }
}

/// How long scripts take. `cargo test -p ferrum_script -- --ignored --nocapture`
#[test]
#[ignore = "only measures"]
fn speed() {
    let measure = |name: &str, text: &str, count: usize| {
        let (mut world, scripts) = world(&[("a.rhai", text)]);
        for _ in 0..count {
            world.spawn_class("a.rhai", "", Transform::IDENTITY, &[]).unwrap_or_else(|error| panic!("{error}"));
        }
        for _ in 0..10 {
            world.tick(STEP);
        }
        let start = std::time::Instant::now();
        for _ in 0..100 {
            world.tick(STEP);
        }
        assert_eq!(scripts.problems(), [""; 0]);
        let micros = start.elapsed().as_secs_f64() * 1e6 / (100 * count) as f64;
        println!("{name}: {micros:.2} microseconds per actor and frame");
    };
    measure("nothing", "fn begin_play() {}", 1000);
    measure("an empty tick", "fn tick(dt) {}", 1000);
    measure("one value", "let a = 0.0; fn tick(dt) { this.a += dt; }", 1000);
    measure("ten values", &format!("let a = 0.0; fn tick(dt) {{ {} }}", "this.a += dt;".repeat(10)), 1000);
    measure("ten places", &format!("fn tick(dt) {{ {} }}", "this.location.x += dt;".repeat(10)), 1000);
    measure("a loop of 100", "fn tick(dt) { let sum = 0.0; for i in 0..100 { sum += i * dt; } }", 1000);
}

#[test]
fn a_saved_game_knows_whom_scripts_mean() {
    let files = [
        (
            "a.rhai",
            "
            let friend = ();
            let part = ();
            let alarm = ();
            let hum = ();
            let friends = [];
            let _secret = 1;
            let rung = 0;
            fn construct() { this.add(\"StaticMesh\", \"Mesh\"); }
            fn meet() {
                this.friend = spawn(\"b.rhai\", vec3(1, 2, 3));
                this.friends = [this.friend, #{ who: this }];
                this.part = this.friend.Mesh;
                this.hum = play_sound(\"hum.txt\", vec3(0, 0, 0));
                this._secret = 7;
                this.every(1.0, \"ring\");
                this.alarm = this.after(1.5, \"ring\");
            }
            fn ring() { this.rung += 1; }
            fn act() {
                this.friend.kind = \"found\";
                this.friends[1].who.rung += 100;
                this.part.tint = color(1, 0, 0);
                this.hum.volume = -5;
                this.alarm.stop();
            }
            ",
        ),
        (
            "b.rhai",
            "
            let kind = \"\";
            fn construct() { this.add(\"StaticMesh\", \"Mesh\"); }
            ",
        ),
        ("hum.txt", "loop = 1\nsound = sine(100)"),
    ];
    let level = LevelAsset::parse(r#"(name: "Test", actors: [(class: "a.rhai", name: "A")])"#).unwrap();
    let begin = || {
        let mut classes = ClassRegistry::default();
        let scripts = ferrum_script::register(&mut classes);
        let mut world = World::from_level(&level, classes, Arc::new(Assets::from_texts(&files))).unwrap();
        world.begin_play();
        (world, scripts)
    };
    let (mut world, scripts) = begin();
    let a = world.find_actor("A").unwrap();
    world.send(a, "meet", None);
    assert_eq!(scripts.problems(), [""; 0]);
    for _ in 0..66 {
        world.tick(STEP);
    }
    let saved = world.save_game();

    let (mut world, scripts) = begin();
    for _ in 0..3 {
        world.spawn_class("StaticMeshActor", "", Transform::IDENTITY, &[]).unwrap();
    }
    world.load_game(&saved).unwrap();
    let a = world.find_actor("A").unwrap();
    assert_eq!(number(&world, a, "rung"), 1.0);
    world.send(a, "act", None);
    assert_eq!(scripts.problems(), [""; 0]);
    let b = world.find_actor("b.rhai_1").unwrap();
    assert_eq!(world.property(b, "kind"), Some(Value::Text("found".to_owned())));
    assert_eq!(world.property(b, "Mesh.tint"), Some(Value::Vector(Vec3::X)));
    assert_eq!(world.sounds()[0].volume, -5.0);
    for _ in 0..60 {
        world.tick(STEP);
    }
    // The alarm was taken away, but the bell goes on.
    assert_eq!(number(&world, a, "rung"), 102.0);
    assert_eq!(world.actor_count(), 2);
}
