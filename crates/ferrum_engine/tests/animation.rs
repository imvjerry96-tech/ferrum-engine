//! Bodies with joints in a running world.

use std::sync::Arc;

use ferrum_engine::{
    Actor, Assets, Ctx, Handle, Object, Rotator, Transform, Vec3, World,
    actors::StaticMeshActor,
    components::{SceneComponent, SkeletalMesh, Socket, StaticMesh},
};

const DT: f32 = 1.0 / 60.0;

/// Two legs of 80 cm and a hand that waves.
const BODY: &str = r#"(
    joints: [
        (name: "hips", at: (0, 0, 80)),
        (name: "left_thigh", parent: "hips", at: (0, -15, 0), mirror: true),
        (name: "left_shin", parent: "left_thigh", at: (0, 0, -40), mirror: true),
        (name: "left_foot", parent: "left_shin", at: (0, 0, -40), mirror: true),
        (name: "hand", parent: "hips", at: (50, 0, 40)),
    ],
    parts: [(shape: Box(size: (10, 10, 10)), joint: "hips")],
    clips: {
        "Stand": (duration: 1, turn: {"left_thigh": [(0, (12, 0, 0))], "left_shin": [(0, (-24, 0, 0))]}, other_side: 0),
        "Wave": (duration: 0.5, shift: {"hand": [(0, (0, 0, 0)), (0.25, (0, 0, 30)), (0.5, (0, 0, 0))]}, events: [(0.25, "top")]),
    },
)"#;

const MOTION: &str = r#"(
    model: "body.ron", start: "Stand", states: {"Stand": Loop("Stand")},
    legs: [("left_thigh", "left_shin", "left_foot"), ("right_thigh", "right_shin", "right_foot")],
)"#;

#[derive(Default, Object)]
struct Dummy {
    body: Handle<SkeletalMesh>,
    lamp: Handle<SceneComponent>,
    heard: Vec<String>,
}

impl Actor for Dummy {
    fn construct(&mut self, ctx: &mut Ctx) {
        let body = SkeletalMesh { feet_on_ground: 1.0, ..SkeletalMesh::new("body.ron", "motion.ron") };
        self.body = ctx.add("Body", body);
        let hand = ctx.attach("Hand", Socket::new("hand"), self.body.cast(), Transform::IDENTITY);
        self.lamp = ctx.attach("Lamp", SceneComponent, hand.cast(), Transform::at(Vec3::X * 10.0));
    }

    fn animation_event(&mut self, _: &mut Ctx, event: &str) {
        self.heard.push(event.to_owned());
    }
}

fn world() -> World {
    let assets = Assets::from_texts(&[("body.ron", BODY), ("motion.ron", MOTION)]);
    let mut world = World::with_assets(Default::default(), Arc::new(assets));
    world.begin_play();
    world
}

fn block(world: &mut World, center: Vec3, size: Vec3, rotation: Rotator) {
    let id = world.spawn(StaticMeshActor, Transform::new(center, rotation, size / 100.0));
    assert!(world.find_component::<StaticMesh>(id).is_some());
}

fn joint(world: &World, body: Handle<SkeletalMesh>, name: &str) -> Vec3 {
    let place = world.component_transform(body.cast());
    place.transform_point(world.component(body).unwrap().joint(name).unwrap().translation)
}

#[test]
fn feet_stand_on_steps_and_knees_bend_for_it() {
    let mut world = world();
    // Only the right foot has a step below it.
    block(&mut world, Vec3::new(0.0, 0.0, -10.0), Vec3::new(400.0, 400.0, 20.0), Rotator::ZERO);
    block(&mut world, Vec3::new(0.0, 60.0, 9.0), Vec3::new(100.0, 100.0, 18.0), Rotator::ZERO);
    let id = world.spawn(Dummy::default(), Transform::IDENTITY);
    (0..60).for_each(|_| world.tick(DT));
    let body = world.actor::<Dummy>(id).unwrap().body;
    let (left, right) = (joint(&world, body, "left_foot"), joint(&world, body, "right_foot"));
    // The clip itself holds the feet a little above zero.
    let rest = 80.0 - 2.0 * 40.0 * 12.0_f32.to_radians().cos();
    assert!((left.z - rest).abs() < 0.3, "on the floor: {left}");
    assert!((right.z - rest - 18.0).abs() < 0.3, "on the step: {right}");
    assert!(joint(&world, body, "right_shin").x > joint(&world, body, "left_shin").x + 5.0, "the right knee is bent");
}

#[test]
fn soles_follow_slopes_and_hips_sink_with_the_lower_foot() {
    let mut world = world();
    block(&mut world, Vec3::ZERO, Vec3::new(500.0, 500.0, 0.2), Rotator::new(0.0, 0.0, 20.0));
    let id = world.spawn(Dummy::default(), Transform::IDENTITY);
    (0..60).for_each(|_| world.tick(DT));
    let body = world.actor::<Dummy>(id).unwrap().body;
    let (left, right) = (joint(&world, body, "left_foot"), joint(&world, body, "right_foot"));
    let slope = (left.z - right.z) / (left.y - right.y);
    assert!((slope.abs() - 20.0_f32.to_radians().tan()).abs() < 0.03, "{left} {right}");
    assert!(joint(&world, body, "hips").z < 78.0);
    let sole = world.component(body).unwrap().joint("left_foot").unwrap();
    assert!((sole.rotation * Vec3::Z).angle_between(Vec3::Z).to_degrees() > 19.0);
}

#[test]
fn a_shot_moves_what_is_held_and_tells_the_actor() {
    let mut world = world();
    let id = world.spawn(Dummy::default(), Transform::at(Vec3::new(0.0, 0.0, 500.0)));
    world.tick(DT);
    let (body, lamp) = {
        let dummy = world.actor::<Dummy>(id).unwrap();
        (dummy.body, dummy.lamp)
    };
    let height = |world: &World| world.component_transform(lamp.cast()).translation;
    assert!(height(&world).distance(Vec3::new(60.0, 0.0, 620.0)) < 0.1, "{}", height(&world));
    world.component_mut(body).unwrap().play("Wave", None, 0.05);
    let mut highest = 0.0_f32;
    for _ in 0..40 {
        world.tick(DT);
        highest = highest.max(height(&world).z);
    }
    assert!((highest - 650.0).abs() < 1.0, "{highest}");
    assert!((height(&world).z - 620.0).abs() < 0.1, "and back again");
    assert_eq!(world.actor::<Dummy>(id).unwrap().heard, ["top"]);
}
