//! A crate that breaks into chunks when something says so.

use std::sync::Arc;

use ferrum_engine::{Assets, ClassRegistry, LevelAsset, World};

const DT: f32 = 1.0 / 60.0;

#[test]
fn a_crate_bursts_into_chunks_that_fly_apart() {
    let level = r#"(name: "Test", actors: [
        (class: "StaticMeshActor", name: "Crate", location: (0, 0, 100), scale: (200, 200, 200),
            properties: {"Mesh.simulate_physics": true}),
    ])"#;
    let mut classes = ClassRegistry::default();
    let level = LevelAsset::parse(level).unwrap();
    let mut world = World::from_level(&level, classes, Arc::new(Assets::from_texts(&[]))).unwrap();
    world.wait_for_files(true);
    world.begin_play();

    let crate_id = world.find_actor("Crate").unwrap();
    world.shatter(crate_id, 8, 600.0);
    for _ in 0..(1.0 / DT) as usize {
        world.tick(DT);
    }

    let chunks: Vec<_> = world.actors_of_class("StaticMeshActor");
    assert!(chunks.len() >= 8, "the crate left {} chunks", chunks.len());
    assert!(!world.is_alive(crate_id), "the crate itself is gone");
    let mut spread = 0.0f32;
    for a in 0..chunks.len() {
        for b in a + 1..chunks.len() {
            let da = world.actor_transform(chunks[a]).translation;
            let db = world.actor_transform(chunks[b]).translation;
            spread = spread.max(da.distance(db));
        }
    }
    assert!(spread > 200.0, "the chunks flew apart by {spread}");
}
