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
/// The four FERRUM hero classes from the reference sheet.
pub const HERO_C1: &str = "models/hero_c1.glb";
pub const HERO_C2: &str = "models/hero_c2.glb";
pub const HERO_C3: &str = "models/hero_c3.glb";
pub const HERO_C4: &str = "models/hero_c4.glb";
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

pub const HERO_C1_WALK: &str = "models/hero_c1.glb#Walk";
pub const HERO_C1_IDLE: &str = "models/hero_c1.glb#Idle";
pub const HERO_C2_WALK: &str = "models/hero_c2.glb#Walk";
pub const HERO_C2_IDLE: &str = "models/hero_c2.glb#Idle";
pub const HERO_C3_WALK: &str = "models/hero_c3.glb#Walk";
pub const HERO_C3_IDLE: &str = "models/hero_c3.glb#Idle";
pub const HERO_C4_WALK: &str = "models/hero_c4.glb#Walk";
pub const HERO_C4_IDLE: &str = "models/hero_c4.glb#Idle";

/// Skinned hero body per class: Scout = Elena (recon), Saber = Vu (plate +
/// hip blade), Jetpack/Bike = Jax (mechanized), everything else = Vance.
pub fn hero_glb(cls: f32) -> &'static str {
    match cls as i32 {
        1 => HERO_C2,
        3 => HERO_C1,
        5 | 6 => HERO_C4,
        _ => HERO_C3,
    }
}

/// Walk / Idle clip of that class's glb.
pub fn hero_walk(cls: f32) -> &'static str {
    match cls as i32 {
        1 => HERO_C2_WALK,
        3 => HERO_C1_WALK,
        5 | 6 => HERO_C4_WALK,
        _ => HERO_C3_WALK,
    }
}

pub fn hero_idle(cls: f32) -> &'static str {
    match cls as i32 {
        1 => HERO_C2_IDLE,
        3 => HERO_C1_IDLE,
        5 | 6 => HERO_C4_IDLE,
        _ => HERO_C3_IDLE,
    }
}