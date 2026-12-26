//! Components that come with the engine.

mod camera;
mod character_movement;
mod cloth;
mod decal;
mod collision;
mod constraint;
mod label;
mod light;
mod mesh;
mod particles;
mod skeletal_mesh;
mod speaker;
mod terrain;
mod water;

pub use camera::{Camera, SpringArm};
pub use character_movement::{CharacterMovement, MovementMode};
pub use cloth::Cloth;
pub use water::WaterSurface;
pub use decal::Decal;
pub use collision::{BoxTrigger, Capsule};
pub use water::WaterZone;
pub use constraint::PhysicsConstraintComponent;
pub(crate) use constraint::{Grip, Tie};
pub use label::Label;
pub use light::{
    DirectionalLightComponent, PointLightComponent, PostProcess, SkyAtmosphereComponent, SpotLightComponent,
};
pub use mesh::StaticMesh;
pub use particles::Particles;
pub use skeletal_mesh::{SkeletalMesh, Socket};
pub use speaker::Speaker;
pub use terrain::Terrain;

use ferrum_object::Object;

/// A bare transform to attach things to.
#[derive(Default, Object)]
pub struct SceneComponent;

impl crate::Component for SceneComponent {}
