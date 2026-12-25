use ferrum_core::{Name, Vec3};
use ferrum_object::Object;
use ferrum_physics::BodyKind;

use crate::{Collision, Component, Solids};

/// A landscape with everything that grows on it, as a terrain file describes it.
#[derive(Object)]
pub struct Terrain {
    #[property(category = "Terrain", asset = "terrain")]
    pub terrain: Name,
    #[property(category = "Rendering")]
    pub cast_shadow: bool,
    #[property(category = "Collision")]
    pub collision: bool,
}

impl Default for Terrain {
    fn default() -> Self {
        Self { terrain: Name::new(""), cast_shadow: true, collision: true }
    }
}

impl Component for Terrain {
    fn collision(&self, scale: Vec3, solids: &Solids) -> Option<Collision> {
        let shape = self.collision.then(|| solids.of_terrain(self.terrain.as_str(), scale)).flatten()?;
        Some(Collision { restitution: 0.0, ..Collision::new(shape, BodyKind::Static) })
    }
}
