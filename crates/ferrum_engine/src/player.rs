use ferrum_core::{Rotator, Vec3};

use crate::{ActorId, World, components::Camera};

/// A player: who they are, which pawn they control and where they look.
#[derive(Default)]
pub struct PlayerController {
    /// Tells several players apart. The one at the host is 0.
    pub id: u32,
    /// What they want to be called, which may be nothing.
    pub name: String,
    pub pawn: Option<ActorId>,
    /// Where the player is looking, independent of where the pawn faces.
    pub control_rotation: Rotator,
}

impl PlayerController {
    /// Turns the view by degrees, stopping just short of straight up and down.
    pub fn add_look(&mut self, yaw: f32, pitch: f32) {
        let r = &mut self.control_rotation;
        r.yaw = ferrum_core::math::wrap_degrees(r.yaw + yaw);
        r.pitch = (r.pitch + pitch).clamp(-89.0, 89.0);
    }
}

/// Where to render from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
    pub location: Vec3,
    pub rotation: Rotator,
    /// Horizontal field of view in degrees.
    pub field_of_view: f32,
}

impl World {
    /// The possessed pawn's camera, else any camera, else a view of the origin.
    pub fn camera_view(&self) -> CameraView {
        let mut cameras: Vec<_> = self.components_of_type::<Camera>().collect();
        cameras.sort_by_key(|(_, owner, _)| Some(*owner) != self.player.pawn);
        match cameras.first() {
            Some((id, _, camera)) => {
                let transform = self.component_transform(*id);
                CameraView {
                    location: transform.translation,
                    rotation: transform.rotator(),
                    field_of_view: camera.field_of_view,
                }
            }
            None => CameraView {
                location: Vec3::new(-800.0, 0.0, 400.0),
                rotation: Rotator::new(-20.0, 0.0, 0.0),
                field_of_view: 90.0,
            },
        }
    }
}
