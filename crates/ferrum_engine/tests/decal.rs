//! A decal sticks to a surface, shrinks, and lets go.

use std::sync::Arc;

use ferrum_core::Vec3;
use ferrum_engine::{Assets, ClassRegistry, LevelAsset, Transform, World};

const DT: f32 = 1.0 / 60.0;

fn load() -> World {
    let level = LevelAsset::parse(r#"(name: "Test", actors: [])"#).unwrap();
    let classes = ClassRegistry::default();
    let mut world = World::from_level(&level, classes, Arc::new(Assets::from_texts(&[]))).unwrap();
    world.wait_for_files(true);
    world.begin_play();
    world
}

#[test]
fn a_decal_sticks_shrinks_and_lets_go() {
    let mut world = load();
    let before = world.actors_of_class("StaticMeshActor").len();
    let mark = world.stamp_decal(Vec3::new(0.0, 0.0, 50.0), Vec3::Z, 40.0, 1.0).expect("the mark sticks");
    assert_eq!(world.actors_of_class("StaticMeshActor").len(), before + 1, "the mark is in the world");
    for _ in 0..(0.5 / DT) as usize {
        world.tick(DT);
    }
    let stuck = world.actor_transform(mark);
    assert!(stuck.scale.x < 0.4, "halfway gone it is {} wide", stuck.scale.x);
    assert!(stuck.scale.z <= 0.02, "it stays thin against the surface: {:?}", stuck.scale);
    for _ in 0..(0.6 / DT) as usize {
        world.tick(DT);
    }
    assert!(!world.actors_of_class("StaticMeshActor").contains(&mark), "the mark let go");
}
