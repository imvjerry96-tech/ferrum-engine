//! How long big levels take. `cargo test -p ferrum_engine --release --test big_level -- --ignored --nocapture`

use std::{sync::Arc, time::Instant};

use ferrum_engine::{Assets, ClassRegistry, LevelAsset, Transform, Vec3, World};

#[test]
#[ignore = "only measures"]
fn time() {
    let kinds: Vec<(String, String)> = (0..200)
        .map(|i| (format!("models/{i}.ron"), format!("(parts: [(shape: Ball(size: ({}, 90, 90)))])", 60 + i)))
        .collect();
    let files: Vec<_> = kinds.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    for count in [10_000, 100_000] {
        let side = (count as f32).sqrt() as usize;
        let actors: String = (0..count)
            .map(|i| {
                let (x, y) = (i % side * 1000, i / side * 1000);
                let kind = i % 200;
                format!(
                    "(class: \"StaticMeshActor\", location: ({x}, {y}, 0), properties: {{\"Mesh.mesh\": \"models/{kind}.ron\"}}),"
                )
            })
            .collect();
        let middle = side * 500;
        let level = format!(
            r#"(name: "Big", streaming: (reach: 15000), actors: [(class: "PlayerStart", location: ({middle}, {middle}, 0)), {actors}])"#
        );
        let started = Instant::now();
        let level = LevelAsset::parse(&level).unwrap();
        let parsed = started.elapsed();
        let assets = Arc::new(Assets::from_texts(&files));
        let mut world = World::from_level(&level, ClassRegistry::default(), assets).unwrap();
        world.begin_play();
        let awake = world.actor_ids().into_iter().filter(|id| !world.is_asleep(*id)).count();
        println!("{count} actors: read in {parsed:?}, there after {:?}, {awake} awake", started.elapsed());
        let eye = world.spawn_class("StaticMeshActor", "Eye", Transform::at(Vec3::ZERO), &[]).unwrap();
        world.possess(eye);
        let mut times = Vec::new();
        for frame in 0..600 {
            world.teleport(eye, Transform::at(Vec3::new(frame as f32 * 100.0, middle as f32, 500.0)));
            let started = Instant::now();
            world.tick(1.0 / 60.0);
            times.push(started.elapsed().as_secs_f32() * 1e3);
        }
        let slow: Vec<_> = times.iter().enumerate().filter(|(_, time)| **time > 5.0).collect();
        println!("  slow frames: {slow:.1?}");
        times.remove(0);
        times.sort_by(f32::total_cmp);
        println!(
            "  60 m/s: usual frame {:.2} ms, 1% above {:.2} ms, longest {:.2} ms",
            times[300], times[593], times[598]
        );
    }
}
