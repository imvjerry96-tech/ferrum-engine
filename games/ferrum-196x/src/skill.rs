//! Shared ability plumbing (Phase 2): area damage pokes and the cooldowns
//! behind the Hunter tech tree. Effects are distance-gated property pokes,
//! the same contract the claws and the devour already use.

use ferrum_core::Vec3;
use ferrum_engine::{Value, World};

/// Orbital strike: cooldown, blast radius and damage (GDD tech tree).
pub const STRIKE_CD: f32 = 60.0;
pub const STRIKE_R: f32 = 700.0;
pub const STRIKE_DMG: f32 = 150.0;
/// Plague cloud: radius and damage per second around a Plague Spreader.
pub const PLAGUE_R: f32 = 500.0;
pub const PLAGUE_DPS: f32 = 8.0;

/// Poke damage onto every actor of a class inside a radius. The poked
/// "damage" property accumulates and is consumed by each actor's own tick.
pub fn aoe_poke(world: &mut World, center: Vec3, radius: f32, dmg: f32, class: &str) -> usize {
    let mut hits = 0;
    for id in world.actors_of_class(class) {
        if world.actor_transform(id).translation.distance(center) > radius {
            continue;
        }
        let cur = match world.property(id, "damage") {
            Some(Value::Float(v)) => v as f32,
            _ => 0.0,
        };
        world
            .set_property(id, "damage", &Value::Float(f64::from(cur + dmg)))
            .ok();
        hits += 1;
    }
    hits
}