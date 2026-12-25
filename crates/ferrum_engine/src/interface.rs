//! Where the interface and the world meet.

use ferrum_core::{Vec2, Vec3, vec2};
use ferrum_ui::Data;

use crate::{World, components::Label};

/// Labels further than this outside of the picture are not laid out.
const MARGIN: f32 = 200.0;

impl World {
    /// Moves the interface on by some seconds and lays it out for a screen of
    /// this size. Unlike the game, it goes on while a menu is open.
    pub fn update_interface(&mut self, dt: f32, [width, height]: [u32; 2]) {
        self.ui.set_size(width, height);
        self.place_labels();
        let assets = self.assets().clone();
        self.ui.update(&assets, dt);
        for sound in self.ui.take_sounds() {
            self.play_sound_everywhere(&sound);
        }
    }

    /// Where a place is seen on the screen, in pixels. None if it is behind the
    /// player.
    pub fn to_screen(&self, place: Vec3) -> Option<Vec2> {
        let view = self.camera_view();
        let offset = place - view.location;
        let depth = offset.dot(view.rotation.forward());
        if depth < 1.0 {
            return None;
        }
        let size = self.ui.size();
        let pixels = size.x * 0.5 / ((view.field_of_view.to_radians() * 0.5).tan() * depth);
        let away = vec2(offset.dot(view.rotation.right()), -offset.dot(view.rotation.up()));
        Some(size * 0.5 + away * pixels)
    }

    fn place_labels(&mut self) {
        let eye = self.camera_view().location;
        let player = self.player.pawn;
        // How far away something is counts from the player, not from the camera.
        let near = player.map_or(eye, |pawn| self.actor_transform(pawn).translation);
        let mut wanted = Vec::new();
        for (id, owner, label) in self.components_of_type::<Label>().filter(|(.., label)| label.visible) {
            if label.for_others && player == Some(owner) {
                continue;
            }
            let place = self.component_transform(id).translation;
            if label.reach > 0.0 && place.distance(near) > label.reach {
                continue;
            }
            let Some(at) = self.to_screen(place) else { continue };
            if at.cmplt(Vec2::splat(-MARGIN)).any() || at.cmpgt(self.ui.size() + MARGIN).any() {
                continue;
            }
            if !label.through_walls {
                let ignored = player.or(Some(owner)).map(|id| id.to_bits());
                let hit = self.physics.line_trace(eye, place, ignored);
                // What belongs to the label is not in its way.
                if hit.is_some_and(|hit| hit.owner != owner.to_bits() && hit.distance + 30.0 < eye.distance(place)) {
                    continue;
                }
            }
            let shrunk = if label.full_size > 0.0 { label.full_size / eye.distance(place).max(1.0) } else { 1.0 };
            let mut own: Data = label.values.clone();
            own.insert("text".to_owned(), label.text.as_str().into());
            wanted.push((id.to_bits(), label.widget, own, at, shrunk.clamp(0.4, 1.0)));
        }
        for (key, widget, own, at, scale) in wanted {
            self.ui.pin(key, widget.as_str(), own, at, scale);
        }
    }
}
