//! Walks a character through small obstacle courses without a window or GPU.

use ferrum_engine::{
    Actor, ActorId, Ctx, Handle, Object, Rotator, Transform, Vec3, World,
    actors::StaticMeshActor,
    components::{Capsule, CharacterMovement, StaticMesh},
};

const DT: f32 = 1.0 / 60.0;
const HALF_HEIGHT: f32 = 96.0;
/// Height of the capsule's centre when standing on z = 0.
const STANDING: f32 = HALF_HEIGHT + 2.0;

#[derive(Default, Object)]
struct Walker {
    movement: Handle<CharacterMovement>,
}

impl Actor for Walker {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Capsule", Capsule::default());
        self.movement = ctx.add("Movement", CharacterMovement::default());
    }
}

struct Course {
    world: World,
    walker: ActorId,
}

impl Course {
    /// A character standing at the origin of a 100 m floor.
    fn new() -> Self {
        let mut world = World::new(Default::default());
        block(&mut world, Vec3::new(0.0, 0.0, -50.0), Vec3::new(10_000.0, 10_000.0, 100.0), Rotator::ZERO);
        let walker = world.spawn(Walker::default(), Transform::at(Vec3::Z * (STANDING + 5.0)));
        world.begin_play();
        let mut course = Self { world, walker };
        course.run(0.5, Vec3::ZERO);
        course
    }

    fn block(mut self, center: Vec3, size: Vec3, rotation: Rotator) -> Self {
        block(&mut self.world, center, size, rotation);
        self
    }

    fn movement(&mut self) -> &mut CharacterMovement {
        let handle = self.world.find_component(self.walker).unwrap();
        self.world.component_mut(handle).unwrap()
    }

    fn run(&mut self, seconds: f32, input: Vec3) -> Vec3 {
        for _ in 0..(seconds / DT).round() as u32 {
            self.movement().add_input(input);
            self.world.tick(DT);
        }
        self.location()
    }

    fn location(&self) -> Vec3 {
        self.world.actor_transform(self.walker).translation
    }
}

fn block(world: &mut World, center: Vec3, size: Vec3, rotation: Rotator) -> ActorId {
    world.spawn(StaticMeshActor, Transform::new(center, rotation, size / 100.0))
}

fn crate_actor(world: &mut World, center: Vec3, size: f32) -> ActorId {
    let properties = [("Mesh.simulate_physics".to_owned(), ferrum_engine::Value::Bool(true))];
    world
        .spawn_class(
            "StaticMeshActor",
            "Crate",
            Transform::at(center).with_scale(Vec3::splat(size / 100.0)),
            &properties,
        )
        .unwrap()
}

#[test]
fn stands_still_at_the_right_height() {
    let mut course = Course::new();
    let location = course.run(1.0, Vec3::ZERO);
    assert!(location.distance(Vec3::Z * STANDING) < 0.1, "{location}");
    assert!(!course.movement().is_falling());
}

#[test]
fn reaches_walking_speed_and_stops_again() {
    let mut course = Course::new();
    course.run(1.0, Vec3::X);
    assert!((course.movement().velocity().x - 600.0).abs() < 1.0, "{}", course.movement().velocity());
    let released = course.location();
    let stopped = course.run(0.5, Vec3::ZERO);
    assert_eq!(course.movement().velocity(), Vec3::ZERO);
    assert!((10.0..60.0).contains(&(stopped.x - released.x)), "stopping distance {}", stopped.x - released.x);
}

#[test]
fn jump_height_matches_physics_at_any_frame_rate() {
    for fps in [20.0, 60.0, 144.0] {
        let mut course = Course::new();
        course.movement().jump_z_velocity = 700.0;
        course.movement().jump();
        let mut top = 0.0_f32;
        for _ in 0..(1.6 * fps) as u32 {
            course.world.tick(1.0 / fps);
            top = top.max(course.location().z - STANDING);
        }
        // v² / 2g = 250 cm. A frame rarely falls exactly on the highest point,
        // which costs at most g·dt²/8.
        let missed = 980.0 / (8.0 * fps * fps) + 0.1;
        assert!((250.0 - missed..250.1).contains(&top), "{top} at {fps} fps");
        assert!((course.location().z - STANDING).abs() < 0.1 && !course.movement().is_falling());
    }
}

#[test]
fn climbs_low_steps_but_not_high_ones() {
    for (height, climbs) in [(20.0, true), (44.0, true), (50.0, false), (60.0, false), (120.0, false)] {
        let mut course =
            Course::new().block(Vec3::new(700.0, 0.0, height / 2.0), Vec3::new(1000.0, 1000.0, height), Rotator::ZERO);
        let location = course.run(1.0, Vec3::X);
        if climbs {
            assert!((location.z - STANDING - height).abs() < 0.2 && location.x > 400.0, "step {height}: {location}");
        } else {
            assert!((location.z - STANDING).abs() < 0.2 && location.x < 200.0, "step {height}: {location}");
        }
    }
}

#[test]
fn walks_up_a_staircase() {
    let mut course = Course::new();
    for step in 1..=10 {
        let height = step as f32 * 30.0;
        block(
            &mut course.world,
            Vec3::new(200.0 + step as f32 * 40.0 + 2000.0, 0.0, height / 2.0),
            Vec3::new(4000.0, 400.0, height),
            Rotator::ZERO,
        );
    }
    let location = course.run(2.0, Vec3::X);
    assert!((location.z - STANDING - 300.0).abs() < 0.2, "{location}");
    assert!(location.x > 700.0, "stairs should not slow the walk down much: {location}");
}

#[test]
fn walks_up_gentle_slopes_only() {
    for (angle, climbs) in [(15.0_f32, true), (30.0, true), (43.0, true), (50.0, false), (70.0, false)] {
        // The top face starts at x = 200 on the floor and rises along X.
        let rotation = Rotator::new(angle, 0.0, 0.0);
        let center = Vec3::new(200.0, 0.0, 0.0) + rotation.forward() * 1000.0 - rotation.up() * 50.0;
        let mut course = Course::new().block(center, Vec3::new(2000.0, 1000.0, 100.0), rotation);
        let location = course.run(1.0, Vec3::X);
        if climbs {
            let expected = (location.x - 200.0) * angle.to_radians().tan();
            assert!(location.x > 450.0, "slope {angle} slows the walk down: {location}");
            assert!(
                (location.z - STANDING - expected).abs() < 25.0,
                "slope {angle}: {location}, surface at {expected}"
            );
        } else {
            assert!(location.z < STANDING + 20.0 && location.x < 220.0, "slope {angle}: {location}");
        }
    }
}

#[test]
fn stays_on_the_ground_when_walking_downhill() {
    let rotation = Rotator::new(-30.0, 0.0, 0.0);
    let center = rotation.forward() * 1000.0 - rotation.up() * 50.0;
    let mut world = World::new(Default::default());
    block(&mut world, Vec3::new(-500.0, 0.0, -50.0), Vec3::new(1000.0, 1000.0, 100.0), Rotator::ZERO);
    block(&mut world, center, Vec3::new(2000.0, 1000.0, 100.0), rotation);
    let walker = world.spawn(Walker::default(), Transform::at(Vec3::new(-300.0, 0.0, STANDING)));
    world.begin_play();
    let mut course = Course { world, walker };
    course.run(0.2, Vec3::ZERO);
    for _ in 0..90 {
        course.run(DT, Vec3::X);
        assert!(!course.movement().is_falling(), "left the ground at {}", course.location());
    }
    assert!(course.location().x > 400.0);
}

#[test]
fn slides_along_walls_and_stops_in_corners() {
    let wall =
        |course: Course| course.block(Vec3::new(250.0, 0.0, 200.0), Vec3::new(100.0, 4000.0, 400.0), Rotator::ZERO);
    let mut course = wall(Course::new());
    let location = course.run(2.0, Vec3::new(1.0, 1.0, 0.0));
    assert!((157.0..158.1).contains(&location.x), "stays against the wall: {location}");
    assert!(location.y > 500.0, "keeps moving along it: {location}");

    let mut course =
        wall(Course::new()).block(Vec3::new(0.0, 450.0, 200.0), Vec3::new(4000.0, 100.0, 400.0), Rotator::ZERO);
    let location = course.run(3.0, Vec3::new(1.0, 1.0, 0.0));
    assert!(location.x < 158.1 && location.y < 358.1, "corner holds: {location}");
    assert!(course.movement().velocity().length() < 20.0, "{}", course.movement().velocity());
}

#[test]
fn never_sticks_to_a_wall() {
    // Far from the origin numbers are less exact, and the wall ends on the way.
    let wall = (Vec3::new(1050.0, 250.0, 150.0), Vec3::new(100.0, 100.0, 300.0));
    let mut course = Course::new().block(wall.0, wall.1, Rotator::ZERO);
    let mut way = |x: f32, gap: f32, slant: f32| {
        let start = Vec3::new(x, 300.0 + 42.0 + gap, STANDING - 0.0064);
        course.world.teleport(course.walker, Transform::at(start));
        course.run(0.25, Vec3::new(1.0, -slant, 0.0).normalize()).x - x
    };
    for x in [990.0, 1010.0, 1060.0, 1099.7876] {
        for slant in [0.0, 0.0005, 0.01, 0.0632, 0.3, 1.0] {
            // It slides along, however hard it pushes and however close it is.
            let usual = way(x, 0.2, slant);
            for gap in [-0.05, -0.01, -0.004, -0.001, 0.0, 0.0001, 0.001, 0.004, 0.01, 0.05, 0.1] {
                let way = way(x, gap, slant);
                assert!(way > usual * 0.7, "{way} cm instead of {usual} from {x} with {gap}, slant {slant}");
            }
        }
    }
}

#[test]
fn never_passes_through_thin_walls() {
    let mut course = Course::new().block(Vec3::new(400.0, 0.0, 200.0), Vec3::new(2.0, 2000.0, 400.0), Rotator::ZERO);
    course.movement().max_walk_speed = 20_000.0;
    course.movement().max_acceleration = 1.0e6;
    let location = course.run(1.0, Vec3::X);
    assert!(location.x < 358.0, "{location}");
}

#[test]
fn low_ceilings_end_a_jump() {
    let mut course = Course::new().block(Vec3::new(0.0, 0.0, 300.0), Vec3::new(500.0, 500.0, 100.0), Rotator::ZERO);
    course.movement().jump_z_velocity = 700.0;
    course.movement().jump();
    let mut top = 0.0_f32;
    for _ in 0..90 {
        course.run(DT, Vec3::ZERO);
        top = top.max(course.location().z + HALF_HEIGHT);
    }
    assert!((249.0..250.0).contains(&top), "head reached {top}, ceiling is at 250");
    assert!(!course.movement().is_falling());
}

#[test]
fn pushes_crates() {
    let mut course = Course::new();
    let pushed = crate_actor(&mut course.world, Vec3::new(200.0, 0.0, 50.0), 100.0);
    let location = course.run(2.0, Vec3::X);
    let moved = course.world.actor_transform(pushed);
    assert!(moved.translation.x > 400.0, "crate at {}, character at {location}", moved.translation);
    assert!(moved.translation.x > location.x + 50.0, "the crate stays in front");
    assert!((moved.translation.z - 50.0).abs() < 2.0, "slides instead of tumbling: {}", moved.translation);
}

#[test]
fn rides_moving_platforms() {
    #[derive(Default, Object)]
    struct Platform;
    impl Actor for Platform {
        fn construct(&mut self, ctx: &mut Ctx) {
            ctx.add("Mesh", StaticMesh { movable: true, ..StaticMesh::default() });
        }
        fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
            let mut transform = ctx.transform();
            transform.translation += Vec3::new(100.0, 0.0, 50.0) * dt;
            ctx.set_transform(transform);
        }
    }

    let mut world = World::new(Default::default());
    world.spawn(Platform, Transform::at(Vec3::new(0.0, 0.0, -50.0)).with_scale(Vec3::new(4.0, 4.0, 1.0)));
    let walker = world.spawn(Walker::default(), Transform::at(Vec3::Z * STANDING));
    world.begin_play();
    let mut course = Course { world, walker };
    let location = course.run(2.0, Vec3::ZERO);
    assert!((location.x - 200.0).abs() < 12.0, "carried along: {location}");
    assert!((location.z - STANDING - 100.0).abs() < 5.0, "carried up: {location}");
}

#[test]
fn the_same_input_always_gives_the_same_result() {
    let play = || {
        let mut course = Course::new();
        for i in 0..6 {
            crate_actor(&mut course.world, Vec3::new(200.0 + 60.0 * i as f32, 0.0, 50.0 + 110.0 * i as f32), 100.0);
        }
        course.run(1.0, Vec3::X);
        course.movement().jump();
        course.run(2.0, Vec3::new(0.5, 0.3, 0.0));
        let world = &course.world;
        world.actor_ids().iter().map(|id| world.actor_transform(*id)).collect::<Vec<_>>()
    };
    assert_eq!(play(), play());
}
