//! Meshes arrive a few at a time, not all at once on the first ask.

use ferrum_asset::Assets;

const MATERIAL: &str = "(texture: \"textures/wood.txt\", mapping: World(size: 100), surface: \"wood\")";
const WOOD: &str = "height = 0.4";
const MODEL_A: &str = "(materials: {\"m\": \"materials/m.ron\"}, parts: [(shape: Box(size: (50, 50, 50)), material: \"m\", color: (1, 1, 1))])";
const MODEL_B: &str = "(materials: {\"m\": \"materials/m.ron\"}, parts: [(shape: Cylinder(radius: 20, height: 40), material: \"m\", color: (1, 1, 1))])";

fn assets() -> Assets {
    Assets::from_texts(&[
        ("materials/m.ron", MATERIAL),
        ("textures/wood.txt", WOOD),
        ("models/a.ron", MODEL_A),
        ("models/b.ron", MODEL_B),
    ])
}

#[test]
fn asked_for_meshes_arrive_a_few_at_a_time() {
    let assets = assets();
    assets.request_mesh("models/a.ron");
    assets.request_mesh("models/b.ron");
    assets.request_mesh("models/a.ron");
    assert!(assets.mesh_pending("models/a.ron"), "the first ask is on its way");
    assert_eq!(assets.pump_meshes(1), 1, "one mesh arrives per pump of one");
    assert!(!assets.mesh_pending("models/a.ron"), "the first has arrived");
    assert!(assets.mesh_pending("models/b.ron"), "the second waits its turn");
    assert_eq!(assets.pump_meshes(2), 1, "the second arrives on the next pump");
    assert!(assets.mesh("models/a.ron").is_ok());
    assert!(assets.mesh("models/b.ron").is_ok());
}
