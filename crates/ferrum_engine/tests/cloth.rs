//! A sheet of cloth hangs from its top row and rests on the floor.

use std::sync::Arc;

use ferrum_object::Value;
use ferrum_engine::{
    Actor, ActorId, Assets, ClassRegistry, Ctx, LevelAsset, Object, Vec3, World, components::Cloth,
};

const DT: f32 = 1.0 / 60.0;

/// A frame the cloth hangs from.
#[derive(Default, Object)]
struct Frame;

impl Actor for Frame {
    fn construct(&mut self, ctx: &mut Ctx) {
        ctx.add("Cloth", Cloth::default());
    }
}

fn load() -> (World, ActorId) {
    let level = LevelAsset::parse(r#"(name: "Test", actors: [
        (class: "Frame", name: "Frame", location: (0, 0, 300)),
    ])"#).unwrap();
    let mut classes = ClassRegistry::default();
    classes.register::<Frame>();
    let mut world = World::from_level(&level, classes, Arc::new(Assets::from_texts(&[]))).unwrap();
    world.wait_for_files(true);
    world.begin_play();
    let frame = world.find_actor("Frame").unwrap();
    (world, frame)
}

#[test]
fn a_cloth_hangs_down_and_lands_on_the_floor() {
    let (mut world, frame) = load();
    for _ in 0..(3.0 / DT) as usize {
        world.tick(DT);
    }
    let handle = world.find_component::<Cloth>(frame).expect("the cloth is there");
    let cloth = world.component::<Cloth>(handle.cast::<Cloth>()).expect("the cloth is there");
    let points = cloth.points();
    assert_eq!(points.len(), 64, "eight by eight points");
    let top = points[0];
    let bottom = points[63];
    assert!(top.z > 250.0, "the top row still hangs at {}", top.z);
    assert!(bottom.z < top.z - 100.0, "the sheet fell {} cm below its top", top.z - bottom.z);
    let floor = world.ground_at(bottom.x, bottom.y).map_or(0.0, |(h, _)| h);
    assert!(bottom.z >= floor - 1.0, "the sheet rests at {} above the floor {}", bottom.z, floor);
    let span = points[7] - points[0];
    assert!(span.length() > 100.0, "the sheet keeps its width: {span}");
}

#[test]
fn a_sheet_with_a_name_builds_a_mesh_the_renderer_can_ask_for() {
    let (mut world, frame) = load();
    world.set_property(frame, "Cloth.sheet", &Value::Text("ClothSheet".into())).expect("the sheet has a name");
    for _ in 0..(1.0 / DT) as usize {
        world.tick(DT);
    }
    let mesh = world.assets().mesh("ClothSheet").expect("the renderer can ask for it");
    assert_eq!(mesh.triangle_count(), 98, "eight by eight cells of quads are 98 triangles twice");
    let handle = world.find_component::<Cloth>(frame).expect("the cloth is there");
    let cloth = world.component::<Cloth>(handle.cast::<Cloth>()).expect("the cloth is there");
    assert_eq!(cloth.points().len(), 64, "one point per corner");
}
