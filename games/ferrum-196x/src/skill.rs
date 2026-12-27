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
/// Orbital strike vs nests: concrete (z < 0 outside the canal) swallows the
/// beam; over water the strike boils the channel off and the sunken nest
/// takes the hit (design dump: orbital reveals the Sunken Nest).
pub fn strike_nest(world: &mut World, center: Vec3, dmg: f32) -> usize {
    let mut hits = 0;
    for id in world.actors_of_class("Nest") {
        let p = world.actor_transform(id).translation;
        if p.distance(center) > STRIKE_R {
            continue;
        }
        if p.z < 0.0 && p.distance(crate::anomaly::WATER) > crate::anomaly::WATER_R {
            println!("[skill] strike: concrete swallows the beam (sewer nest)");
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
        println!("[skill] strike: nest at z={:.0} takes {:.0}", p.z, dmg);
    }
    hits
}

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