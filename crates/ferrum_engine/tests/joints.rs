//! Doors, ropes, chains and everything else that holds two actors together.

use std::sync::Arc;

use ferrum_core::log;
use ferrum_engine::{
    Actor, ActorId, Assets, ClassRegistry, Ctx, LevelAsset, Object, Transform, Value, Vec3, World,
    components::StaticMesh,
};

const DT: f32 = 1.0 / 60.0;

/// A crate that counts the joints it has lost.
#[derive(Default, Object)]
struct Load {
    #[saved]
    lost: u32,
}

impl Actor for Load {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Mesh", StaticMesh { simulate_physics: true, mass_kg: 10.0, ..StaticMesh::default() });
    }

    fn joint_broke(&mut self, ctx: &mut Ctx, joint: ActorId) {
        assert_eq!(ctx.world.actor_class(joint), "PhysicsConstraint");
        self.lost += 1;
    }
}

fn load(level: &str, files: &[(&str, &str)]) -> World {
    let mut classes = ClassRegistry::default();
    classes.register::<Load>();
    let level = LevelAsset::parse(level).unwrap();
    let mut world = World::from_level(&level, classes, Arc::new(Assets::from_texts(files))).unwrap();
    world.wait_for_files(true);
    world.begin_play();
    world
}

fn run(world: &mut World, seconds: f32) {
    for _ in 0..(seconds / DT) as usize {
        world.tick(DT);
    }
}

fn find(world: &World, name: &str) -> ActorId {
    world.find_actor(name).unwrap_or_else(|| panic!("there is no {name}"))
}

fn place(world: &World, name: &str) -> Vec3 {
    world.actor_transform(find(world, name)).translation
}

fn position(world: &World, name: &str) -> Option<f32> {
    world.joint_position(world.root_component(find(world, name)))
}

/// A door between two posts that opens up to 100° to one side.
const DOOR: &str = r#"
    (class: "StaticMeshActor", name: "Post", location: (-10, 0, 100), scale: (0.2, 0.2, 2)),
    (class: "StaticMeshActor", name: "Door", location: (50, 0, 100), scale: (1, 0.06, 1.96),
        properties: {"Mesh.simulate_physics": true, "Mesh.mass_kg": 20.0}),
    (class: "PhysicsConstraint", name: "Hinge", properties: {
        "Constraint.actor1": "Door", "Constraint.actor2": "Post",
        "Constraint.limited": true, "Constraint.lower_limit": 0.0, "Constraint.upper_limit": 100.0,
    }),"#;

fn level(actors: &str) -> String {
    format!("(name: \"Test\", actors: [{actors}])")
}

#[test]
fn a_door_opens_as_far_as_it_may_and_shuts_itself() {
    let mut world = load(&level(DOOR), &[]);
    let (door, hinge) = (find(&world, "Door"), find(&world, "Hinge"));
    run(&mut world, 1.0);
    assert!(position(&world, "Hinge").unwrap().abs() < 0.5, "nobody has touched it");
    for (push, end) in [(4000.0, 100.0), (-4000.0, 0.0)] {
        for _ in 0..120 {
            world.push_actor(door, world.actor_transform(door).rotation * Vec3::Y * push * DT);
            world.tick(DT);
        }
        let angle = position(&world, "Hinge").unwrap();
        assert!((angle - end).abs() < 2.0, "{angle}° instead of {end}°");
    }
    // It turns around its hinge, not around its middle.
    let middle = place(&world, "Door");
    assert!(middle.distance(Vec3::new(50.0, 0.0, 100.0)) < 3.0, "{middle}");

    let mut set = |name: &str, value: f32| {
        world.set_property(hinge, &format!("Constraint.{name}"), &Value::Float(f64::from(value))).unwrap();
    };
    for (name, value) in [("stiffness", 30.0), ("damping", 11.0), ("target", 60.0)] {
        set(name, value);
    }
    run(&mut world, 3.0);
    let angle = position(&world, "Hinge").unwrap();
    assert!((angle - 60.0).abs() < 1.0, "it has opened by itself: {angle}°");
}

#[test]
fn a_rope_breaks_under_too_much_weight() {
    let mut world = load(
        &level(
            r#"
    (class: "Load", name: "Light", location: (0, 0, 100)),
    (class: "PhysicsConstraint", name: "Rope", location: (0, 0, 300), properties: {
        "Constraint.kind": "rope", "Constraint.actor1": "Light", "Constraint.offset": (0, 0, 50),
        "Constraint.break_force": 250.0,
    }),
    (class: "Load", name: "Heavy", location: (500, 0, 100), properties: {"Mesh.mass_kg": 40.0}),
    (class: "PhysicsConstraint", name: "Rope2", location: (500, 0, 300), properties: {
        "Constraint.kind": "rope", "Constraint.actor1": "Heavy", "Constraint.offset": (0, 0, 50),
        "Constraint.break_force": 250.0,
    }),"#,
        ),
        &[],
    );
    run(&mut world, 2.0);
    let (ends, length) = world.joint_line(world.root_component(find(&world, "Rope"))).unwrap();
    assert!((length - 150.0).abs() < 0.01, "as long as at the beginning: {length}");
    assert!(ends[0].distance(Vec3::Z * 300.0) < 0.01 && ends[1].distance(Vec3::Z * 150.0) < 1.0, "{ends:?}");
    assert!(place(&world, "Light").distance(Vec3::Z * 100.0) < 1.0);
    let lost = |world: &World, name: &str| world.actor::<Load>(find(world, name)).unwrap().lost;
    assert_eq!((lost(&world, "Light"), lost(&world, "Heavy")), (0, 1));
    assert!(place(&world, "Heavy").z < -500.0, "it falls");
    assert_eq!(world.property(find(&world, "Rope2"), "Constraint.enabled"), Some(Value::Bool(false)));
    assert_eq!(world.joint_line(world.root_component(find(&world, "Rope2"))), None, "nothing is left to see");
}

#[test]
fn a_joint_that_is_enabled_again_holds_them_the_way_they_are() {
    let mut world = load(
        &level(
            r#"
    (class: "StaticMeshActor", name: "Crane", location: (0, 0, 500), properties: {"Mesh.movable": true}),
    (class: "StaticMeshActor", name: "Floor", location: (0, 0, -50), scale: (20, 20, 1)),
    (class: "Load", name: "Crate", location: (0, 0, 200)),
    (class: "PhysicsConstraint", name: "Hook", location: (0, 0, 350), properties: {
        "Constraint.kind": "fixed", "Constraint.actor1": "Crate", "Constraint.actor2": "Crane",
    }),"#,
        ),
        &[],
    );
    let (crane, hook) = (find(&world, "Crane"), find(&world, "Hook"));
    let drive = |world: &mut World, step: Vec3, seconds: f32| {
        for _ in 0..(seconds / DT).round() as usize {
            let transform = world.actor_transform(crane);
            world.set_actor_transform(crane, Transform { translation: transform.translation + step * DT, ..transform });
            world.tick(DT);
        }
    };
    drive(&mut world, Vec3::X * 100.0, 2.0);
    let there = place(&world, "Crate");
    assert!(there.distance(Vec3::new(200.0, 0.0, 200.0)) < 3.0, "it goes with the crane: {there}");
    world.set_property(hook, "Constraint.enabled", &Value::Bool(false)).unwrap();
    run(&mut world, 1.5);
    let there = place(&world, "Crate");
    assert!((there.z - 50.0).abs() < 1.0, "it lies on the floor: {there}");
    world.set_property(hook, "Constraint.enabled", &Value::Bool(true)).unwrap();
    drive(&mut world, Vec3::Z * 100.0, 1.0);
    let now = place(&world, "Crate");
    assert!(now.distance(there + Vec3::Z * 100.0) < 3.0, "it goes up from where it was: {now}");
    // Without the crane there is nothing that holds it.
    world.destroy(crane);
    run(&mut world, 1.5);
    assert!((place(&world, "Crate").z - 50.0).abs() < 1.0);
    assert_eq!(world.property(hook, "Constraint.enabled"), Some(Value::Bool(false)));
}

#[test]
fn whoever_holds_nothing_says_why() {
    let since = log::last();
    let mut world = load(
        &level(
            r#"
    (class: "StaticMeshActor", name: "Door1", location: (0, 0, 100)),
    (class: "PhysicsConstraint", name: "A", properties: {"Constraint.actor1": "Dor1"}),
    (class: "PhysicsConstraint", name: "B", properties: {"Constraint.actor1": "Door1"}),
    (class: "PhysicsConstraint", name: "C"),
    (class: "PointLight", name: "Lamp"),
    (class: "PhysicsConstraint", name: "D", properties: {"Constraint.actor1": "Lamp"}),"#,
        ),
        &[],
    );
    run(&mut world, 0.5);
    let said: Vec<_> = log::since(since).into_iter().map(|message| message.text).collect();
    let expected = [
        "the joint of `A` holds nothing: there is no actor `Dor1`, did you mean `Door1`?",
        "the joint of `B` holds nothing: physics does not move `Door1`, which `simulate_physics` would change",
        "the joint of `C` holds nothing: it does not know whom to hold, `actor1` is empty",
    ];
    for text in expected {
        assert_eq!(said.iter().filter(|said| *said == text).count(), 1, "`{text}` in {said:#?}");
    }
    let error = world.set_property(find(&world, "A"), "Constraint.kind", &Value::Text("hing".into())).unwrap_err();
    assert_eq!(
        error.to_string(),
        "PhysicsConstraintComponent.kind cannot be \"hing\"; it can be: hinge, ball, slider, fixed, rope, spring"
    );
}

/// Every house has a door of its own, with the same name.
#[test]
fn joints_of_an_inset_hold_what_is_in_it() {
    let mut world = load(
        &level(
            r#"
    (class: "levels/house.ron", name: "North", location: (1000, 0, 0)),
    (class: "levels/house.ron", name: "South", location: (-1000, 0, 0), rotation: (0, 180, 0)),"#,
        ),
        &[("levels/house.ron", &level(DOOR))],
    );
    let door = find(&world, "South/Door");
    for _ in 0..120 {
        world.push_actor(door, world.actor_transform(door).rotation * Vec3::Y * 4000.0 * DT);
        world.tick(DT);
    }
    let angle = |name: &str| position(&world, name).unwrap();
    assert!((angle("South/Hinge") - 100.0).abs() < 2.0, "{}", angle("South/Hinge"));
    assert!(angle("North/Hinge").abs() < 1.0, "{}", angle("North/Hinge"));
}

#[test]
fn a_saved_game_goes_on_with_a_door_that_is_half_open() {
    let mut world = load(&level(DOOR), &[]);
    let door = find(&world, "Door");
    let push = |world: &mut World, force: f32, frames: usize| {
        for _ in 0..frames {
            world.push_actor(door, world.actor_transform(door).rotation * Vec3::Y * force * DT);
            world.tick(DT);
        }
    };
    push(&mut world, 4000.0, 30);
    let angle = position(&world, "Hinge").unwrap();
    assert!((20.0..90.0).contains(&angle), "{angle}");
    let mut other = load(&level(DOOR), &[]);
    other.load_game(&world.save_game()).unwrap();
    for world in [&mut world, &mut other] {
        push(world, 4000.0, 90);
        // The limits are still where they were.
        let angle = position(world, "Hinge").unwrap();
        assert!((angle - 100.0).abs() < 2.0, "{angle}");
    }
}

/// Without its hinge, a door would fall over before anybody comes close.
#[test]
fn those_that_are_tied_wake_up_together() {
    // The hinge is just within reach, but the door and the post are not.
    let far = DOOR.replace(
        "(class: \"PhysicsConstraint\", name: \"Hinge\",",
        "(class: \"PhysicsConstraint\", name: \"Hinge\", reach: Some(1500),",
    );
    let house = level(&far);
    let mut world = load(
        r#"(name: "Test", streaming: (reach: 1000), actors: [
            (class: "PlayerStart", location: (0, 0, 100)),
            (class: "levels/house.ron", name: "House", location: (3000, 0, 0)),
        ])"#,
        &[("levels/house.ron", &house)],
    );
    let names = ["House/Door", "House/Post", "House/Hinge"];
    let asleep = |world: &World| names.map(|name| world.is_asleep(find(world, name)));
    run(&mut world, 0.5);
    assert_eq!(asleep(&world), [true; 3]);
    world.look_at_place(Some(Vec3::new(1600.0, 0.0, 100.0)));
    run(&mut world, 2.0);
    assert_eq!(asleep(&world), [false; 3], "the hinge has woken the others");
    assert!(place(&world, "House/Door").distance(Vec3::new(3050.0, 0.0, 100.0)) < 1.0, "it still stands");
    world.look_at_place(None);
    run(&mut world, 1.0);
    assert_eq!(asleep(&world), [false; 3], "they do not fall asleep one after the other");
    assert!(position(&world, "House/Hinge").unwrap().abs() < 0.5);
}

/// Planks between two posts, each held by both of its neighbours.
#[test]
fn a_bridge_carries_what_falls_on_it() {
    let mut actors = String::from(
        r#"(class: "StaticMeshActor", name: "P0", location: (-50, 0, 300)),
           (class: "StaticMeshActor", name: "P9", location: (450, 0, 300)),
           (class: "Load", name: "Load", location: (200, 0, 420), scale: (0.5, 0.5, 0.5), properties: {"Mesh.mass_kg": 60.0}),"#,
    );
    for i in 1..9 {
        let x = 25 + (i - 1) * 50;
        actors += &format!(
            r#"(class: "StaticMeshActor", name: "P{i}", location: ({x}, 0, 345), scale: (0.46, 1.5, 0.06),
                properties: {{"Mesh.simulate_physics": true, "Mesh.mass_kg": 8.0}}),"#
        );
    }
    for i in 0..9 {
        actors += &format!(
            r#"(class: "PhysicsConstraint", location: ({}, 0, 345), rotation: (0, 0, 90),
                properties: {{"Constraint.actor1": "P{}", "Constraint.actor2": "P{i}"}}),"#,
            i * 50,
            i + 1,
        );
    }
    let mut world = load(&level(&actors), &[]);
    let mut lowest = f32::MAX;
    for _ in 0..360 {
        world.tick(DT);
        lowest = lowest.min(place(&world, "Load").z);
    }
    let load = place(&world, "Load");
    assert!(load.z > 330.0 && load.x > 0.0 && load.x < 400.0, "the load lies on the bridge: {load}, lowest {lowest}");
    run(&mut world, 20.0);
    let speed = |i: usize| world.actor_velocity(find(&world, &format!("P{i}"))).length();
    assert!((1..9).all(|i| speed(i) == 0.0), "it comes to rest");
}
