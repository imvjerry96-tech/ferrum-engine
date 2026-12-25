use ferrum_asset::Assets;
use ferrum_core::Vec3;
use ferrum_object::Object;
use ferrum_physics::{BodyKind, Shape};

use crate::{Collision, Component, Solids};

/// Upright capsule: the body of a character.
#[derive(Object)]
pub struct Capsule {
    #[property(category = "Shape", min = 1.0)]
    pub radius: f32,
    /// From the centre to the tip, caps included.
    #[property(category = "Shape", min = 1.0)]
    pub half_height: f32,
    /// False while something else, like a ragdoll, replaces it.
    #[property(category = "Rendering")]
    pub collides: bool,
}

impl Default for Capsule {
    fn default() -> Self {
        Self { radius: 42.0, half_height: 96.0, collides: true }
    }
}

impl Capsule {
    pub fn shape(&self) -> Shape {
        Shape::Capsule { radius: self.radius, half_height: self.half_height }
    }
}

impl Component for Capsule {
    fn collision(&self, _: Vec3, _: &Solids) -> Option<Collision> {
        self.collides.then(|| Collision::new(self.shape(), BodyKind::Character))
    }

    fn bounds(&self, _: &Assets) -> Option<(Vec3, Vec3)> {
        let half = Vec3::new(self.radius, self.radius, self.half_height);
        Some((-half, half))
    }
}

/// Invisible box that reports what enters and leaves it.
#[derive(Object)]
pub struct BoxTrigger {
    #[property(category = "Shape")]
    pub half_extent: Vec3,
}

impl Default for BoxTrigger {
    fn default() -> Self {
        Self { half_extent: Vec3::splat(50.0) }
    }
}

impl Component for BoxTrigger {
    fn collision(&self, scale: Vec3, _: &Solids) -> Option<Collision> {
        Some(Collision::new(Shape::Box { half_extent: self.half_extent * scale }, BodyKind::Trigger))
    }

    fn bounds(&self, _: &Assets) -> Option<(Vec3, Vec3)> {
        Some((-self.half_extent, self.half_extent))
    }
}
