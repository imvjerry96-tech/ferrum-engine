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

/// Blade for the skirmish classes, rifle for the gun classes.
pub fn hunter_mesh(cls: f32) -> &'static str {
    match cls as i32 {
        1 | 3 | 5 => HUNTER_BLADE_MESH,
        _ => HUNTER_RIFLE_MESH,
    }
}