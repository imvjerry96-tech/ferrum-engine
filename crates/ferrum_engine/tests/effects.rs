//! Particle effects in a running world.

use std::sync::Arc;

use ferrum_engine::{Assets, LevelAsset, Transform, Value, Vec3, World, actors::ParticleActor, components::Particles};

const DT: f32 = 1.0 / 60.0;

fn assets() -> Arc<Assets> {
    Arc::new(Assets::from_texts(&[
        ("puff.ron", "(emitters: [(bursts: [(0, 10)], life: (0.2, 0.5))])"),
        ("fire.ron", "(emitters: [(rate: 30)])"),
    ]))
}

fn run(world: &mut World, seconds: f32) {
    (0..(seconds / DT).round() as u32).for_each(|_| world.tick(DT));
}

#[test]
fn effects_that_were_set_off_disappear_when_they_are_over() {
    let mut world = World::with_assets(Default::default(), assets());
    world.begin_play();
    let puff = world.spawn_effect("puff.ron", Transform::at(Vec3::X * 100.0));
    let fire = world.spawn_effect("fire.ron", Transform::IDENTITY);
    run(&mut world, 0.4);
    assert!(world.is_alive(puff) && world.actor_transform(puff).translation == Vec3::X * 100.0);
    run(&mut world, 0.2);
    assert!(!world.is_alive(puff) && world.is_alive(fire), "a fire goes on until it is put out");
    let missing = world.spawn_effect("nothing.ron", Transform::IDENTITY);
    assert!(!world.is_alive(missing));
}

#[test]
fn effects_can_be_switched_off_and_started_again() {
    let mut world = World::with_assets(Default::default(), assets());
    world.begin_play();
    let actor = world.spawn(ParticleActor::default(), Transform::IDENTITY);
    let particles = world.find_component::<Particles>(actor).unwrap();
    world.set_property(actor, "Particles.effect", &Value::Text("puff.ron".into())).unwrap();
    run(&mut world, 1.0);
    world.set_property(actor, "Particles.active", &Value::Bool(false)).unwrap();
    run(&mut world, 1.0);
    let part = world.component(particles).unwrap();
    assert!((part.time() - 2.0).abs() < 1e-3 && (part.emitted() - 1.0).abs() < 1e-3);
    assert!(part.is_over(world.assets()));
    world.component_mut(particles).unwrap().restart();
    let part = world.component(particles).unwrap();
    assert_eq!((part.active, part.emitted(), part.starts()), (true, 0.0, 1));
    assert!(!part.is_over(world.assets()), "it has only just begun");
}

#[test]
fn levels_say_which_effect_is_wrong() {
    let level = |effect: &str| {
        let text = format!(
            r#"(name: "Test", actors: [(class: "ParticleActor", name: "Fire", properties: {{"Particles.effect": "{effect}"}})])"#
        );
        World::from_level(&LevelAsset::parse(&text).unwrap(), Default::default(), assets())
    };
    assert!(level("fire.ron").is_ok());
    let error = level("fir.ron").err().unwrap().to_string();
    assert!(error.contains("`Fire`") && error.contains("there is no fir.ron"), "{error}");
}
