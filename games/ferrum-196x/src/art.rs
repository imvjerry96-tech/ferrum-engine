//! Mesh paths for the entity spawns.
//!
//! Every procedural mesh is a `.ron` under `content/models/`. The engine loads
//! `.glb`/`.gltf` as a Model kind too, so dropping a real scan into
//! `content/models/` and pointing the constant at it swaps the art without
//! touching gameplay, physics or input.
#![allow(dead_code)]

/// Base armour, no weapon — the drop-in point for a full `.glb` hunter.
pub const HUNTER_MESH: &str = "models/hunter.ron";
/// Hunter carrying the cyan blade (skirmish kits).
pub const HUNTER_BLADE_MESH: &str = "models/hunter_blade.ron";
/// Hunter carrying the emissive-strip rifle (gun kits).
pub const HUNTER_RIFLE_MESH: &str = "models/hunter_rifle.ron";
/// The hunched monster.
pub const ANOMALY_MESH: &str = "models/anomaly.ron";
/// Civilian.
pub const CITIZEN_MESH: &str = "models/citizen.ron";
/// Blender-built skinned humanoid (hunter_v2.glb) with Walk + Idle clips.
pub const HUNTER_V2: &str = "models/hunter_v2.glb";
pub const HUNTER_V2_WALK: &str = "models/hunter_v2.glb#Walk";
pub const HUNTER_V2_IDLE: &str = "models/hunter_v2.glb#Idle";
/// Ambient traffic: bike, car, bus, train, flyer, boat.
pub const TRAFFIC_BIKE: &str = "models/traffic_bike.ron";
pub const TRAFFIC_CAR: &str = "models/traffic_car.ron";
pub const TRAFFIC_BUS: &str = "models/traffic_bus.ron";
pub const TRAFFIC_TRAIN: &str = "models/traffic_train.ron";
pub const TRAFFIC_FLYER: &str = "models/traffic_flyer.ron";
pub const TRAFFIC_BOAT: &str = "models/traffic_boat.ron";

/// Blade for the skirmish classes, rifle for the gun classes.
pub fn hunter_mesh(cls: f32) -> &'static str {
    match cls as i32 {
        1 | 3 | 5 => HUNTER_BLADE_MESH,
        _ => HUNTER_RIFLE_MESH,
    }
}