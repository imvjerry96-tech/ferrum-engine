//! A mark stuck to a surface: it shrinks away and then lets go.

use ferrum_core::Vec3;
use ferrum_object::Object;

use crate::{Component, Ctx, TickGroup};

/// A thin plate pinned to a surface, fading by shrinking.
#[derive(Object)]
pub struct Decal {
    /// How wide the mark is, in cm.
    #[property(category = "Decal", min = 1.0)]
    pub size: f32,
    /// How long it stays before letting go, in seconds.
    #[property(category = "Decal", min = 0.1)]
    pub ttl: f32,
    age: f32,
}

impl Default for Decal {
    fn default() -> Self {
        Self { size: 40.0, ttl: 6.0, age: 0.0 }
    }
}

impl Component for Decal {
    fn tick_group(&self) -> Option<TickGroup> {
        Some(TickGroup::PostPhysics)
    }

    fn tick(&mut self, ctx: &mut Ctx, this: crate::ComponentId, dt: f32) {
        let _ = this;
        self.age += dt;
        let left = (1.0 - self.age / self.ttl).clamp(0.0, 1.0);
        let wide = self.size / 100.0 * left;
        let mut transform = ctx.transform();
        transform.scale = Vec3::new(wide, wide, 0.02 * left);
        ctx.set_transform(transform);
        if self.age >= self.ttl {
            ctx.destroy();
        }
    }
}
