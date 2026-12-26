//! Things float in water and slow down in it.

use std::sync::Arc;

use ferrum_object::Value;
use ferrum_engine::{
    Actor, Assets, ClassRegistry, Ctx, LevelAsset, Object, Vec3, World, components::StaticMesh, components::WaterSurface,
    components::WaterZone,
};

const DT: f32 = 1.0 / 60.0;

/// The pool: an actor that says where the water is.
#[derive(Default, Object)]
struct Lake;

impl Actor for Lake {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("WaterZone", WaterZone { half: Vec3::new(600.0, 600.0, 0.0), level: 0.0, lift: 3200.0, drag: 10.0 });
    }
}

fn load(level: &str) -> World {
    let mut classes = ClassRegistry::default();
    classes.register::<Lake>();
    let level = LevelAsset::parse(level).unwrap();
    let mut world = World::from_level(&level, classes, Arc::new(Assets::from_texts(&[]))).unwrap();
    world.wait_for_files(true);
    world.begin_play();
    world
}

#[test]
fn a_crate_floats_in_the_pool_and_keeps_falling_outside_it() {
    let level = r#"(name: "Test", actors: [
        (class: "Lake", name: "Lake", location: (0, 0, 0)),
        (class: "StaticMeshActor", name: "Inside", location: (0, 0, 300), scale: (2, 2, 2),
            properties: {"Mesh.simulate_physics": true, "Mesh.mass_kg": 10.0}),
        (class: "StaticMeshActor", name: "Outside", location: (3000, 0, 300), scale: (2, 2, 2),
            properties: {"Mesh.simulate_physics": true, "Mesh.mass_kg": 10.0}),
    ])"#;
    let mut world = load(level);
    for _ in 0..(3.0 / DT) as usize {
        world.tick(DT);
    }
    let inside = world.actor_transform(world.find_actor("Inside").unwrap()).translation.z;
    let outside = world.actor_transform(world.find_actor("Outside").unwrap()).translation.z;
    assert!((-1.5..0.6).contains(&inside), "the crate floats: {inside}");
    assert!(outside < -200.0, "outside the pool there is no water: {outside}");
}

#[test]
fn a_water_sheet_moves_and_the_renderer_can_ask_for_it() {
    let level = LevelAsset::parse(r#"(name: "Test", actors: [
        (class: "Lake", name: "Lake", location: (0, 0, 0)),
        (class: "Pond", name: "Pond", location: (0, 0, 10)),
    ])"#).unwrap();
    let mut classes = ClassRegistry::default();
    classes.register::<Lake>();
    classes.register::<Pond>();
    let mut world = World::from_level(&level, classes, Arc::new(Assets::from_texts(&[]))).unwrap();
    world.wait_for_files(true);
    world.begin_play();
    let pond = world.find_actor("Pond").unwrap();
    world.set_property(pond, "WaterSurface.sheet", &Value::Text("WaterSheet".into())).expect("the sheet has a name");
    for _ in 0..(0.2 / DT) as usize {
        world.tick(DT);
    }
    let first = world.assets().mesh("WaterSheet").expect("the renderer can ask for it");
    assert_eq!(first.triangle_count(), 242, "eleven by eleven cells of quads");
    for _ in 0..(0.5 / DT) as usize {
        world.tick(DT);
    }
    let moved = world.assets().mesh("WaterSheet").expect("the sheet moved");
    let shift = first
        .vertices
        .iter()
        .zip(moved.vertices.iter())
        .map(|(a, b)| (a.position.z - b.position.z).abs())
        .fold(0.0f32, f32::max);
    assert!(shift > 0.5, "the waves moved {} cm between the two looks", shift);
}

/// A pond that draws its water.
#[derive(Default, Object)]
struct Pond;

impl Actor for Pond {
    fn construct(&mut self, ctx: &mut Ctx) {
        let mut surface = WaterSurface::default();
        surface.sheet = "WaterSheet".into();
        ctx.add("WaterSurface", surface);
    }
}

