//! Rivet: a small robot with a lantern for a belly collects six embers to
//! light the beacon in the middle of a courtyard.

#[cfg(test)]
mod playthrough;
mod props;
mod robot;
#[cfg(test)]
mod together;

use std::process::ExitCode;

use ferrum_engine::{ClassRegistry, PlayerInput, Vec2, World};
use ferrum_launch::Game;

const GAME: Game = Game {
    title: "Rivet",
    content: concat!(env!("CARGO_MANIFEST_DIR"), "/content"),
    level: "levels/courtyard.ron",
    register,
    bind_input,
    status,
};

fn main() -> ExitCode {
    #[cfg(feature = "editor")]
    return ferrum_editor::run(GAME);
    #[cfg(not(feature = "editor"))]
    ferrum_launch::run(GAME)
}

fn register(classes: &mut ClassRegistry) {
    classes.register::<robot::Robot>();
    classes.register::<props::Ember>();
    classes.register::<props::Lift>();
    classes.register::<props::Gate>();
    classes.register::<props::Beacon>();
    classes.register::<props::Treasure>();
    classes.register::<props::Breakable>();
    classes.register::<props::Car>();
    classes.register::<props::Sheet>();
    classes.register::<props::PondWater>();
    classes.register::<props::HairCap>();
    classes.register_component::<props::Hair>();
}

fn bind_input(input: &mut PlayerInput) {
    for (key, direction) in [
        ("W", Vec2::Y),
        ("S", Vec2::NEG_Y),
        ("D", Vec2::X),
        ("A", Vec2::NEG_X),
        ("Up", Vec2::Y),
        ("Down", Vec2::NEG_Y),
        ("Right", Vec2::X),
        ("Left", Vec2::NEG_X),
    ] {
        input.bind("Move", key, direction);
    }
    input.bind("Look", "MouseX", Vec2::X).bind("Look", "MouseY", Vec2::Y).bind("Jump", "SpaceBar", Vec2::X).bind(
        "Sprint",
        "LeftShift",
        Vec2::X,
    );
    input.bind("Ragdoll", "F", Vec2::X);
    input.bind("Move", "GamepadLeftX", Vec2::X).bind("Move", "GamepadLeftY", Vec2::Y);
    input.bind("Turn", "GamepadRightX", Vec2::X).bind("Turn", "GamepadRightY", Vec2::Y);
    input.bind("Jump", "GamepadA", Vec2::X).bind("Sprint", "GamepadLT", Vec2::X).bind("Sprint", "GamepadLS", Vec2::X);
}

fn status(world: &World) -> String {
    match props::embers_left(world) {
        0 => "All embers found, the beacon is lit".into(),
        1 => "1 ember left".into(),
        left => format!("{left} embers left"),
    }
}

#[cfg(test)]
mod tests {
    use ferrum_engine::{
    ActorId, Rotator, Transform, Value, Vec3,
    components::{CharacterMovement, SkeletalMesh},
};
    use ferrum_launch::{Input, Session};

    use super::*;

    fn play() -> (Session, ActorId) {
        let session = Session::start(GAME, None).expect("the level loads");
        let pawn = session.world.player.pawn.expect("the player has a robot");
        (session, pawn)
    }

    #[test]
    fn a_car_drives_along_its_nose_and_turns_when_steered() {
        let (mut session, _pawn) = play();
        let car = session
            .world
            .spawn_class(
                "Car",
                "",
                Transform::at(Vec3::new(700.0, 700.0, 120.0)),
                &[("throttle".to_owned(), Value::Float(1.0)), ("steer".to_owned(), Value::Float(0.0))],
            )
            .expect("the car spawns");
        let start = session.world.actor_transform(car).translation;
        run(&mut session, 2.0);
        let driven = session.world.actor_transform(car).translation;
        assert!(driven.distance(start) > 200.0, "the car moved {} after two seconds", driven.distance(start));
        session.world.set_property(car, "steer", &Value::Float(1.0)).unwrap();
        let yaw = Rotator::from_quat(session.world.actor_transform(car).rotation).yaw;
        run(&mut session, 1.0);
        let turned = Rotator::from_quat(session.world.actor_transform(car).rotation).yaw - yaw;
        assert!(turned.abs() > 0.3, "the car turned {turned} rad while steered");
    }

    #[test]
    fn a_car_rolls_on_wheels_that_turn_with_it() {
        let (mut session, _pawn) = play();
        let car = session
            .world
            .spawn_class(
                "Car",
                "",
                Transform::at(Vec3::new(700.0, 700.0, 120.0)),
                &[("throttle".to_owned(), Value::Float(1.0))],
            )
            .expect("the car spawns");
        run(&mut session, 1.0);
        let mesh = session.world.assets().mesh("CarWheels").expect("the wheels are drawn");
        // One body box plus four tubes of ten segments and two hubs each; the
        // builder may cluster the points, so the count only has to reach them.
        assert!(mesh.vertices.len() >= 8 + 4 * (10 * 2 + 2), "body and four wheels: {}", mesh.vertices.len());
        let spin = session.world.property(car, "spin").expect("the wheels count their roll");
        let Value::Float(rad) = spin else { panic!("spin is a number, got {spin:?}") };
        assert!(rad > 1.0, "the wheels rolled {rad} rad in a second");
        let straight = mesh.vertices[10].position;
        session.world.set_property(car, "steer", &Value::Float(1.0)).unwrap();
        run(&mut session, 0.5);
        let turned = session.world.assets().mesh("CarWheels").unwrap();
        let moved = (turned.vertices[10].position - straight).length();
        assert!(moved > 1.0, "the steered wheels moved {} cm", moved);
    }

    fn run(session: &mut Session, seconds: f32) {
        for _ in 0..(seconds * 60.0) as u32 {
            session.tick(1.0 / 60.0, [1280, 720]);
        }
        crate::playthrough::nothing_was_wrong();
    }

    fn place(session: &Session, id: ActorId) -> Vec3 {
        session.world.actor_transform(id).translation
    }

    #[test]
    fn a_robot_wears_hair_that_follows_its_head() {
        let (mut session, pawn) = play();
        session
            .world
            .spawn_class("HairCap", "Hair1", Transform::at(Vec3::new(300.0, 300.0, 60.0)), &[])
            .expect("the hair spawns");
        run(&mut session, 0.5);
        let mesh = session.world.assets().mesh("HairSheet").expect("the renderer can ask for it");
        assert_eq!(mesh.vertices.len(), 14 * 4, "every card has four points");
        let body = session.world.find_component::<SkeletalMesh>(pawn).expect("the robot has a body");
        let head = session.world.component::<SkeletalMesh>(body).unwrap().joint("head").expect("the robot has a head");
        let top = mesh.vertices.iter().map(|v| v.position.z).fold(f32::NEG_INFINITY, f32::max);
        assert!((top - head.translation.z).abs() < 80.0, "hair hangs from the head, not the floor");
    }

    #[test]
    fn the_level_starts_with_a_robot_on_the_ground() {
        let (mut session, pawn) = play();
        run(&mut session, 1.0);
        let at = session.world.actor_transform(pawn).translation;
        assert!((at.z - 82.0).abs() < 0.2, "{at}");
        assert_eq!(props::embers_left(&session.world), 6);
    }

    #[test]
    fn walking_forward_collects_the_first_ember() {
        let (mut session, _) = play();
        session.world.input.key_down("W".into());
        run(&mut session, 2.5);
        assert_eq!(props::embers_left(&session.world), 5);
        assert_eq!(session.status(), "5 embers left");
    }

    #[test]
    fn every_ember_can_be_collected_and_then_the_gate_opens() {
        let (mut session, pawn) = play();
        let closed = gate(&session);
        for left in (0..6).rev() {
            let (ember, _) = session.world.actors_of_type::<props::Ember>().next().expect("one is left");
            let there = session.world.actor_transform(ember).translation;
            session.world.teleport(pawn, Transform::at(there));
            run(&mut session, 0.1);
            assert_eq!(props::embers_left(&session.world), left);
        }
        run(&mut session, 4.0);
        assert!(gate(&session).z < closed.z - 200.0, "the gate is out of the way");
    }

    fn gate(session: &Session) -> Vec3 {
        let (id, _) = session.world.actors_of_type::<props::Gate>().next().expect("there is a gate");
        session.world.actor_transform(id).translation
    }

    #[test]
    fn the_lift_carries_the_robot_up_the_tower() {
        let (mut session, pawn) = play();
        let lift = session.world.find_actor("Lift").expect("there is a lift");
        let start = session.world.actor_transform(lift).translation;
        session.world.teleport(pawn, Transform::at(start + Vec3::Z * 100.0));
        let mut highest = 0.0_f32;
        for _ in 0..600 {
            session.world.tick(1.0 / 60.0);
            highest = highest.max(session.world.actor_transform(pawn).translation.z);
        }
        assert!(highest > 580.0, "got up to {highest}");
        let movement = session.world.find_component::<CharacterMovement>(pawn).unwrap();
        assert!(session.world.component(movement).is_some());
    }

    #[test]
    fn the_yard_is_full_of_sounds() {
        let (mut session, pawn) = play();
        let mut heard = std::collections::BTreeSet::new();
        let mut listen = |session: &mut Session, seconds: f32| {
            for _ in 0..(seconds * 60.0) as u32 {
                session.world.tick(1.0 / 60.0);
                let scene = session.sound_scene();
                assert!(scene.sounds.iter().all(|sound| sound.volume.is_finite() && sound.location.is_finite()));
                heard.extend(scene.sounds.iter().map(|sound| sound.sound.name.clone()));
            }
        };
        session.world.input.key_down("W".into());
        listen(&mut session, 2.5);
        // Into the meadow behind the wall, beside the road.
        session.world.teleport(pawn, Transform::at(Vec3::new(-3300.0, -1500.0, 300.0)));
        listen(&mut session, 2.5);
        for name in ["step.ron", "step_grass.ron", "servo.ron", "ember_taken.ron", "birds.ron", "meadow.ron"] {
            assert!(heard.contains(&format!("sounds/{name}")), "no {name} in {heard:?}");
        }
        assert!(heard.contains("music/lamplighter.song"));
        assert!(session.world.music.intensity > 0.2, "more music with every ember");
    }

    #[test]
    fn the_screen_shows_what_is_found() {
        let (mut session, pawn) = play();
        let flames = |session: &Session| (0..6).filter(|i| *i < session.world.ui.number("embers.found") as i32).count();
        run(&mut session, 0.1);
        assert_eq!((flames(&session), session.world.ui.number("embers.total")), (0, 6.0));
        session.world.input.key_down("W".into());
        run(&mut session, 2.5);
        assert_eq!(flames(&session), 1);
        for (language, words) in [("en", "1 of 6 embers found"), ("vi", "Đã tìm được 1 trên 6 tàn lửa")] {
            session.world.ui.set("settings.language", language);
            session.world.ui.show("ui/pause.ron");
            run(&mut session, 0.1);
            assert!(session.world.ui.find(words).is_some(), "{:#?}", session.world.ui.boxes());
        }
        session.handle(Input::Click("resume".to_owned()));
        // The gate says what it is waiting for, until it opens.
        let hint =
            |session: &Session| session.world.ui.boxes().into_iter().find(|info| info.widget == "engine/label.ron");
        session.world.teleport(pawn, Transform::at(Vec3::new(1700.0, 0.0, 90.0)).with_rotation(Rotator::ZERO));
        session.world.player.control_rotation = Rotator::ZERO;
        run(&mut session, 0.5);
        assert_eq!(hint(&session).unwrap().text, "Cổng chỉ mở khi hải đăng sáng: còn 5 tàn lửa");
    }

    #[test]
    fn every_screen_can_be_shown_in_every_language() {
        let (mut session, _) = play();
        let assets = session.world.assets().clone();
        let texts = |language: &str| assets.language(language).unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(assets.languages(), ["en", "vi"]);
        assert_eq!(texts("en"), texts("vi"));
        for file in ["hud", "pause", "settings", "victory"] {
            let file = format!("ui/{file}.ron");
            assets.widget(&file).unwrap_or_else(|error| panic!("{error}"));
            session.world.ui.show(&file);
        }
        run(&mut session, 1.0);
        // Everything that can be used is on the screen.
        for info in session.world.ui.boxes().iter().filter(|info| !info.role.is_empty()) {
            let (min, max) = (info.rect.min, info.rect.max);
            assert!(min.min_element() >= 0.0 && max.x <= 1280.0 && max.y <= 720.0, "{info:?}");
        }
    }

    #[test]
    fn lamps_burn_once_somebody_walks_by() {
        let (mut session, pawn) = play();
        run(&mut session, 0.2);
        let lamps = session.world.actors_of_class("scripts/lantern.rhai");
        assert_eq!(lamps.len(), 14, "twelve by the road and one at every place to rest");
        let burning = |session: &Session| {
            lamps.iter().filter(|lamp| session.world.property(**lamp, "is_lit") == Some(Value::Bool(true))).count()
        };
        assert_eq!(burning(&session), 0);
        let lamp = session.world.find_actor("RestLake/Lamp").unwrap();
        let near = session.world.actor_transform(lamp).translation + Vec3::new(150.0, 0.0, 100.0);
        session.world.teleport(pawn, Transform::at(near));
        run(&mut session, 2.0);
        assert_eq!(burning(&session), 1);
        let Some(Value::Float(light)) = session.world.property(lamp, "Light.intensity") else { panic!("no light") };
        assert!(light > 10.0, "{light}");
    }

    #[test]
    fn evening_comes_when_the_beacon_burns() {
        let (mut session, _) = play();
        let height = |session: &Session| {
            let sun = session.world.find_actor("Sun").unwrap();
            session.world.actor_transform(sun).rotator().pitch
        };
        let beam = |session: &Session| {
            let lens = session.world.find_actor("Lens").unwrap();
            session.world.property(lens, "Beam1.intensity")
        };
        run(&mut session, 1.0);
        assert_eq!(height(&session).round(), -38.0);
        assert_eq!(beam(&session), Some(Value::Float(0.0)));
        for ember in session.world.actors_of_class("Ember") {
            session.world.destroy(ember);
        }
        run(&mut session, 15.0);
        assert_eq!(height(&session).round(), -7.0);
        for lantern in session.world.actors_of_class("scripts/hanging_lantern.rhai") {
            assert_eq!(session.world.property(lantern, "is_lit"), Some(Value::Bool(true)));
        }
        let Some(Value::Float(beam)) = beam(&session) else { panic!("no beam") };
        assert!(beam > 500.0, "the lens turns: {beam}");
        // And the moon comes up, here a little sooner than usual.
        let evening = session.world.find_actor("Evening").unwrap();
        session.world.set_property(evening, "evening", &Value::Float(1.0)).unwrap();
        session.world.set_property(evening, "nightfall", &Value::Float(4.0)).unwrap();
        run(&mut session, 5.0);
        assert_eq!(height(&session).round(), -32.0);
        let sun = session.world.find_actor("Sun").unwrap();
        let Some(Value::Float(light)) = session.world.property(sun, "Light.intensity") else { panic!("no light") };
        assert!((light - 0.35).abs() < 0.01, "{light}");
    }

    #[test]
    fn wick_runs_away_and_comes_along_in_the_end() {
        let (mut session, pawn) = play();
        let wick = session.world.find_actor("Wick").unwrap();
        let ember = session.world.find_actor("EmberWick").unwrap();
        let mood = |session: &Session| match session.world.property(wick, "mood") {
            Some(Value::Text(mood)) => mood,
            other => panic!("{other:?}"),
        };
        run(&mut session, 0.5);
        let home = place(&session, wick);
        assert_eq!(mood(&session), "shy");
        session.world.teleport(pawn, Transform::at(home + Vec3::new(-300.0, -200.0, 35.0)));
        run(&mut session, 1.5);
        assert_eq!(mood(&session), "running");
        let there = place(&session, wick);
        assert!(there.distance(place(&session, pawn)) > 700.0, "{there}");
        assert!(there.distance(place(&session, ember)) < 100.0, "and takes the ember along");

        // Once the ember is taken back, it needs a moment.
        let there = place(&session, ember);
        session.world.teleport(pawn, Transform::at(there));
        run(&mut session, 0.6);
        assert_eq!((props::embers_left(&session.world), mood(&session)), (5, "sad".to_owned()));
        run(&mut session, 2.5);
        assert_eq!(mood(&session), "friend");
        session.world.teleport(pawn, Transform::at(home + Vec3::new(0.0, 0.0, 35.0)));
        run(&mut session, 5.0);
        let gap = place(&session, wick).distance(place(&session, pawn));
        assert!(gap < 330.0, "comes along: {gap}");

        for ember in session.world.actors_of_class("Ember") {
            session.world.destroy(ember);
        }
        run(&mut session, 3.0);
        assert_eq!(mood(&session), "glad");
        let Some(Value::Float(light)) = session.world.property(wick, "Lantern.intensity") else { panic!("no light") };
        assert!(light > 2.0, "and has a fire of its own: {light}");
    }

    #[test]
    fn dusty_sweeps_the_yard_and_stays_out_of_the_pool() {
        let (mut session, pawn) = play();
        let dusty = session.world.find_actor("Dusty").unwrap();
        let (mut way, mut last) = (0.0, place(&session, dusty));
        for _ in 0..80 {
            run(&mut session, 0.5);
            let now = place(&session, dusty);
            assert!(now.z > 35.0, "{now}");
            way += now.distance(last);
            last = now;
        }
        assert!(way > 2000.0, "{way} cm in 40 seconds");
        // It stops for whoever stands before it.
        let ahead = session.world.actor_transform(dusty).rotation * Vec3::X * 170.0;
        session.world.teleport(pawn, Transform::at(last + ahead + Vec3::new(0.0, 0.0, 45.0)));
        run(&mut session, 1.5);
        let speed = session.world.actor_velocity(dusty).length();
        assert!(speed < 1.0 && place(&session, dusty).distance(last) < 120.0, "{speed}");
    }

    #[test]
    fn the_door_of_the_gallery_opens_and_shuts_itself() {
        let (mut session, pawn) = play();
        let door = session.world.find_actor("GalleryDoor").unwrap();
        let angle = |session: &Session| session.world.actor_transform(door).rotator().yaw.abs();
        let before = Transform::at(Vec3::new(1225.0, 560.0, 90.0)).with_rotation(Rotator::from_yaw(90.0));
        session.world.teleport(pawn, before);
        session.world.player.control_rotation = Rotator::from_yaw(90.0);
        run(&mut session, 0.5);
        assert!(angle(&session) < 2.0);
        session.world.input.key_down("W".into());
        run(&mut session, 0.6);
        assert!(angle(&session) > 25.0, "{}", angle(&session));
        run(&mut session, 0.3);
        session.world.input.release_all();
        run(&mut session, 6.0);
        assert!(place(&session, pawn).y > 850.0, "{}", place(&session, pawn));
        assert!(angle(&session) < 4.0, "{}", angle(&session));
    }

    #[test]
    fn the_menu_saves_the_game_and_goes_back() {
        let (mut session, pawn) = play();
        let start = place(&session, pawn);
        let open = |session: &mut Session| {
            session.world.ui.show("ui/pause.ron");
            run(session, 0.5);
        };
        open(&mut session);
        let has = |session: &Session, name: &str| session.world.ui.boxes().iter().any(|info| info.name == name);
        assert!(has(&session, "save") && !has(&session, "load"));
        session.handle(Input::Click("save".to_owned()));
        run(&mut session, 0.5);
        session.world.input.key_down("W".into());
        run(&mut session, 2.5);
        assert_eq!(props::embers_left(&session.world), 5);
        session.world.input.release_all();
        open(&mut session);
        session.handle(Input::Click("load".to_owned()));
        run(&mut session, 0.1);
        let pawn = session.world.player.pawn.unwrap();
        assert!(place(&session, pawn).distance(start) < 60.0, "{}", place(&session, pawn));
        assert_eq!(props::embers_left(&session.world), 6);
    }

    #[test]
    fn falling_off_the_world_starts_over() {
        let (mut session, pawn) = play();
        session.world.teleport(pawn, Transform::at(Vec3::new(9000.0, 0.0, 0.0)));
        run(&mut session, 3.0);
        let at = session.world.actor_transform(pawn).translation;
        assert!(at.x < 0.0 && at.z > 0.0, "back at the start: {at}");
    }

    #[test]
    fn the_level_file_can_be_saved_and_loaded_again() {
        let (session, _) = play();
        let text = session.world.save_level();
        let level = ferrum_engine::LevelAsset::parse(&text).unwrap();
        let again = World::from_level(&level, GAME.classes(), session.world.assets().clone()).unwrap();
        assert_eq!(again.save_level(), text);
    }
    #[test]
    fn the_robot_falls_and_lies_when_it_ragdolls() {
        let (mut session, pawn) = play();
        session.world.teleport(pawn, Transform::at(Vec3::new(-3300.0, -1500.0, 1500.0)));
        run(&mut session, 0.2);
        let body = session
            .world
            .find_component::<SkeletalMesh>(pawn)
            .expect("the robot has a mesh");
        let head = |session: &Session| {
            let mesh = session.world.component::<SkeletalMesh>(body).expect("mesh");
            mesh.body_z(&session.world, "head").unwrap_or(f32::NAN)
        };
        let before = {
            let mesh = session.world.component::<SkeletalMesh>(body).expect("mesh");
            let joint = mesh.joint("head").expect("head joint");
            session.world.component_transform(body.cast()).transform_point(joint.translation).z
        };
        assert!(before > 1400.0, "the robot did not go up: {before}");
        session.world.input.key_down("F".into());
        let mut highest: f32 = 0.0;
        let mut lowest_after: f32 = f32::INFINITY;
        let mut highest_after: f32 = 0.0;
        let pose_z = |session: &Session, name: &str| {
            let mesh = session.world.component::<SkeletalMesh>(body).expect("mesh");
            mesh.body_z(&session.world, name).unwrap_or(f32::NAN)
        };
        for step in 0..3600 {
            session.world.tick(1.0 / 60.0);
            if step % 120 == 0 && step >= 240 {
                println!(
                    "t={} root={} hips={} chest={} head={} foot1={} foot2={}",
                    step / 60,
                    pose_z(&session, "root"),
                    pose_z(&session, "hips"),
                    pose_z(&session, "chest"),
                    pose_z(&session, "head"),
                    pose_z(&session, "left_foot"),
                    pose_z(&session, "right_foot")
                );
            }
            if step > 300 {
                let z = head(&session);
                highest = highest.max(z);
                if step > 3000 {
                    lowest_after = lowest_after.min(z);
                    highest_after = highest_after.max(z);
                }
            }
        }
        let fallen = head(&session);
        assert!(fallen < before - 10.0, "head stayed at {fallen}, started at {before}");
        assert!(fallen < 5.0, "the robot is still up in the air: {fallen}");
        assert!(highest < 20.0, "the ragdoll launched itself to {highest}");
        assert!(
            highest_after - lowest_after < 1.0,
            "still moving after it settled: {}..{}",
            lowest_after,
            highest_after
        );
        // Stand it back up.
        session.world.stand(body);
        for _ in 0..900 {
            session.world.tick(1.0 / 60.0);
        }
        let standing = {
            let mesh = session.world.component::<SkeletalMesh>(body).expect("mesh");
            let joint = mesh.joint("head").expect("head joint");
            session.world.component_transform(body.cast()).transform_point(joint.translation).z
        };
        assert!(standing > 200.0, "it did not stand back up: {standing}");
    }

    #[test]
    fn a_single_body_settles_on_the_floor() {
        let (mut session, pawn) = play();
        session.world.set_restitution(0.0);
        let body = session.world.drop_probe(0.0, 0.0, 500.0);
        let height = |session: &Session| session.world.physics.pose(body).map(|(p, _)| p.z).unwrap_or(-1.0);
        for _ in 0..600 {
            session.world.tick(1.0 / 60.0);
        }
        let rest = height(&session);
        let (mut low, mut high) = (rest, rest);
        for _ in 0..300 {
            session.world.tick(1.0 / 60.0);
            let z = height(&session);
            low = low.min(z);
            high = high.max(z);
        }
        println!("probe rest {rest}, later {low}..{high}");
        assert!(high - low < 5.0, "probe still moving: {low}..{high}");
    }

}
