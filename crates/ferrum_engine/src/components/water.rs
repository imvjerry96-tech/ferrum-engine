//! A pool an actor stands in: things inside it float and slow down.

use ferrum_core::Vec3;
use ferrum_object::Object;

use crate::{Component, Solids, Collision};

/// Still water at the actor's height: things below the surface are pushed up.
#[derive(Object)]
pub struct WaterZone {
    /// How far the pool reaches from the actor, in each horizontal direction.
    #[property(category = "Shape", min = 1.0)]
    pub half: Vec3,
    /// The height of the surface.
    #[property(category = "Shape")]
    pub level: f32,
    /// How hard the water pushes per unit of depth, per second.
    #[property(category = "Shape", min = 0.0)]
    pub lift: f32,
    /// How much the water slows things that are in it.
    #[property(category = "Shape", min = 0.0)]
    pub drag: f32,
}

impl Default for WaterZone {
    fn default() -> Self {
        Self { half: Vec3::new(500.0, 500.0, 0.0), level: 0.0, lift: 3200.0, drag: 10.0 }
    }
}

impl Component for WaterZone {
    fn collision(&self, _: Vec3, _: &Solids) -> Option<Collision> {
        None
    }
}
