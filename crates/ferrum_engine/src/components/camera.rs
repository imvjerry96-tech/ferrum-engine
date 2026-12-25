use ferrum_core::{Transform, Vec3, math::damp};
use ferrum_object::Object;
use ferrum_physics::Shape;

use crate::{Component, ComponentId, Ctx, TickGroup};

/// The player sees through the one on their pawn.
#[derive(Object)]
pub struct Camera {
    /// Horizontal field of view in degrees.
    #[property(category = "Camera", min = 5.0, max = 170.0)]
    pub field_of_view: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self { field_of_view: 90.0 }
    }
}

impl Component for Camera {}

/// Holds whatever is attached to it at a distance behind its origin, and pulls
/// it closer when something is in the way.
#[derive(Object)]
pub struct SpringArm {
    #[property(category = "Camera", min = 0.0)]
    pub target_arm_length: f32,
    /// Offset at the far end, in the arm's own axes.
    #[property(category = "Camera")]
    pub socket_offset: Vec3,
    /// Radius of the sphere that looks for obstacles.
    #[property(category = "Collision", min = 1.0)]
    pub probe_size: f32,
    /// Point where the player looks instead of where the pawn faces.
    #[property(category = "Camera")]
    pub use_pawn_control_rotation: bool,
    /// How quickly the arm follows its origin. Zero follows instantly.
    #[property(category = "Lag", min = 0.0)]
    pub lag_speed: f32,
    /// Where the arm currently starts, which trails behind when lag is on.
    #[doc(hidden)]
    pub origin: Option<Vec3>,
}

impl Default for SpringArm {
    fn default() -> Self {
        Self {
            target_arm_length: 300.0,
            socket_offset: Vec3::ZERO,
            probe_size: 12.0,
            use_pawn_control_rotation: false,
            lag_speed: 0.0,
            origin: None,
        }
    }
}

impl Component for SpringArm {
    fn tick_group(&self) -> Option<TickGroup> {
        Some(TickGroup::PostPhysics)
    }

    fn is_show(&self) -> bool {
        true
    }

    fn tick(&mut self, ctx: &mut Ctx, this: ComponentId, dt: f32) {
        let arm = ctx.world.component_transform(this);
        let origin = match self.origin {
            Some(previous) if self.lag_speed > 0.0 => damp(previous, arm.translation, self.lag_speed, dt),
            _ => arm.translation,
        };
        self.origin = Some(origin);

        let possessed = ctx.world.player.pawn == Some(ctx.actor);
        let rotation = if self.use_pawn_control_rotation && possessed {
            ctx.world.player.control_rotation.to_quat()
        } else {
            arm.rotation
        };
        let reach = rotation * (self.socket_offset - Vec3::X * self.target_arm_length);
        let probe = Shape::Sphere { radius: self.probe_size };
        let hit = ctx.world.physics.sweep(probe, origin, reach, Some(ctx.actor.to_bits()));
        let end = hit.map_or(origin + reach, |hit| hit.location);
        for child in ctx.world.component_children(this).to_vec() {
            ctx.world.place_component(child, Transform { translation: end, rotation, scale: Vec3::ONE });
        }
    }

    fn teleported(&mut self) {
        self.origin = None;
    }
}
