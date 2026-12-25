use ferrum_asset::Assets;
use ferrum_core::{LinearColor, Name, Vec3};
use ferrum_object::Object;
use ferrum_physics::{BodyKind, Shape};

use crate::{Collision, Component, Fit, Solids};

/// A rigid mesh. The basic shapes measure 100 cm, so scale reads as metres.
#[derive(Object)]
pub struct StaticMesh {
    /// `Cube`, `Sphere`, `Cylinder`, `Capsule`, `Plane` or a model file.
    #[property(category = "Mesh", asset = "mesh")]
    pub mesh: Name,
    /// Takes the place of everything the model is made of. May stay empty.
    #[property(category = "Material", asset = "material")]
    pub material: Name,
    /// Of a basic shape that has no material.
    #[property(category = "Material")]
    pub color: LinearColor,
    /// Multiplies the colours of models and materials.
    #[property(category = "Material")]
    pub tint: LinearColor,
    /// Of surfaces without a material, just like `roughness`.
    #[property(category = "Material", min = 0.0, max = 1.0)]
    pub metallic: f32,
    #[property(category = "Material", min = 0.0, max = 1.0)]
    pub roughness: f32,
    /// Light given off, as a multiple of the colour.
    #[property(category = "Material", min = 0.0)]
    pub emissive: f32,
    /// Draw a one-metre measuring grid over the surface.
    #[property(category = "Material")]
    pub grid: bool,
    /// Hidden things are still solid.
    #[property(category = "Rendering")]
    pub visible: bool,
    #[property(category = "Rendering")]
    pub cast_shadow: bool,
    #[property(category = "Collision")]
    pub collision: bool,
    /// Let physics move this mesh.
    #[property(category = "Physics")]
    pub simulate_physics: bool,
    /// Zero derives the mass from the size.
    #[property(category = "Physics", min = 0.0)]
    pub mass_kg: f32,
    /// Gameplay code moves this mesh, so it must push and carry things.
    #[property(category = "Physics")]
    pub movable: bool,
}

impl Default for StaticMesh {
    fn default() -> Self {
        Self {
            mesh: Name::new("Cube"),
            material: Name::new(""),
            color: LinearColor::new(0.5, 0.5, 0.5),
            tint: LinearColor::WHITE,
            metallic: 0.0,
            roughness: 0.6,
            emissive: 0.0,
            grid: false,
            visible: true,
            cast_shadow: true,
            collision: true,
            simulate_physics: false,
            mass_kg: 0.0,
            movable: false,
        }
    }
}

impl StaticMesh {
    /// Something to look at, without collision.
    pub fn visual(mesh: &str, color: LinearColor) -> Self {
        Self { mesh: mesh.into(), color, collision: false, ..Self::default() }
    }

    /// A model to look at, with its own materials.
    pub fn model(file: &str) -> Self {
        Self { mesh: file.into(), collision: false, ..Self::default() }
    }
}

impl Component for StaticMesh {
    fn collision(&self, scale: Vec3, solids: &Solids) -> Option<Collision> {
        if !self.collision {
            return None;
        }
        let kind = if self.simulate_physics {
            BodyKind::Dynamic { mass_kg: (self.mass_kg > 0.0).then_some(self.mass_kg) }
        } else if self.movable {
            BodyKind::Kinematic
        } else {
            BodyKind::Static
        };
        let half = scale.abs() * 50.0;
        let radius = half.x.max(half.y);
        let shape = match self.mesh.as_str() {
            "Sphere" => Shape::Sphere { radius: half.max_element() },
            "Cylinder" => Shape::Cylinder { radius, half_height: half.z },
            "Capsule" => Shape::Capsule { radius: radius * 0.5, half_height: half.z },
            "Plane" => Shape::Box { half_extent: half.with_z(0.5) },
            "Cube" => Shape::Box { half_extent: half },
            model => solids.of_model(model, if self.simulate_physics { Fit::Hull } else { Fit::Exact }, scale)?,
        };
        Some(Collision::new(shape, kind))
    }

    fn bounds(&self, assets: &Assets) -> Option<(Vec3, Vec3)> {
        assets.bounds(self.mesh.as_str()).ok().map(|bounds| (bounds.min, bounds.max))
    }
}
