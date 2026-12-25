//! The eye of the editor, and the way from the image to the world and back.

use ferrum_core::{Rotator, Vec2, Vec3, math::damp};
use ferrum_render::View;

use crate::pick::Ray;

/// An image of the world, as big as it is on the screen.
#[derive(Clone, Copy, Debug)]
pub struct Image {
    pub view: View,
    pub size: Vec2,
}

impl Image {
    /// Half of what the image shows, one centimetre away.
    fn half(&self) -> Vec2 {
        let width = (self.view.field_of_view.to_radians() * 0.5).tan();
        Vec2::new(width, width * self.size.y / self.size.x.max(1.0))
    }

    /// How far a point is in front of the eye.
    pub fn depth(&self, point: Vec3) -> f32 {
        (point - self.view.location).dot(self.view.rotation.forward())
    }

    /// Where a point of the world is in the image. It may be outside, but not
    /// behind the eye.
    pub fn find(&self, point: Vec3) -> Option<Vec2> {
        let (offset, depth) = (point - self.view.location, self.depth(point));
        let side = Vec2::new(offset.dot(self.view.rotation.right()), -offset.dot(self.view.rotation.up()));
        (depth > 1.0).then(|| (side / (depth * self.half()) * 0.5 + 0.5) * self.size)
    }

    /// Everything that is behind a point of the image.
    pub fn ray(&self, at: Vec2) -> Ray {
        let side = (at / self.size * 2.0 - 1.0) * self.half();
        let turn = self.view.rotation;
        let along = turn.forward() + turn.right() * side.x - turn.up() * side.y;
        Ray { from: self.view.location, along: along.normalize() }
    }

    /// How many centimetres one point of the image covers there.
    pub fn scale_at(&self, point: Vec3) -> f32 {
        self.depth(point).max(1.0) * self.half().x * 2.0 / self.size.x.max(1.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub view: View,
    /// How fast it flies, in centimetres per second.
    pub speed: f32,
    /// How far away the place is that it goes around.
    pub distance: f32,
    velocity: Vec3,
    /// On the way to another place.
    target: Option<(View, f32)>,
}

const STEEPEST: f32 = 89.0;
pub const SPEEDS: std::ops::RangeInclusive<f32> = 25.0..=50_000.0;

impl Eye {
    pub fn new(view: View) -> Self {
        Self { view, speed: 800.0, distance: 1000.0, velocity: Vec3::ZERO, target: None }
    }

    pub fn look(&mut self, by: Vec2) {
        self.target = None;
        let rotation = &mut self.view.rotation;
        rotation.yaw = (rotation.yaw + by.x + 180.0).rem_euclid(360.0) - 180.0;
        rotation.pitch = (rotation.pitch - by.y).clamp(-STEEPEST, STEEPEST);
    }

    /// Flies forward, to the right and up, all from -1 to 1.
    pub fn fly(&mut self, direction: Vec3, dt: f32) {
        let turn = self.view.rotation;
        let wanted = turn.forward() * direction.x + turn.right() * direction.y + Vec3::Z * direction.z;
        self.velocity = damp(self.velocity, wanted * self.speed, 12.0, dt);
        if direction != Vec3::ZERO {
            self.target = None;
        } else if self.velocity.length() < self.speed * 0.001 {
            self.velocity = Vec3::ZERO;
        }
        self.view.location += self.velocity * dt;
        if let Some((view, distance)) = self.target {
            let now = &mut self.view;
            now.location = damp(now.location, view.location, 14.0, dt);
            self.distance = damp(self.distance, distance, 14.0, dt);
            if now.location.distance(view.location) < 0.1 + distance * 1e-4 {
                now.location = view.location;
                self.target = None;
            }
        }
    }

    /// Whether it is still moving on its own.
    pub fn is_moving(&self) -> bool {
        self.target.is_some() || self.velocity != Vec3::ZERO
    }

    /// Moves sideways, so that what is looked at follows the pointer.
    pub fn slide(&mut self, by: Vec2, image: &Image) {
        self.target = None;
        let scale = image.scale_at(image.view.location + image.view.rotation.forward() * self.distance);
        let turn = self.view.rotation;
        self.view.location += (turn.up() * by.y - turn.right() * by.x) * scale;
    }

    /// Goes around what is looked at.
    pub fn circle(&mut self, by: Vec2) {
        let middle = self.view.location + self.view.rotation.forward() * self.distance;
        self.look(by);
        self.view.location = middle - self.view.rotation.forward() * self.distance;
    }

    /// Comes closer to a place, or goes away from it.
    pub fn approach(&mut self, steps: f32, towards: Vec3) {
        self.target = None;
        let factor = 0.85f32.powf(steps);
        let way = towards - self.view.location;
        // A little further each time, so that it never gets stuck.
        self.view.location += way * (1.0 - factor) + way.normalize_or_zero() * steps * 2.0;
        self.distance = (self.distance * factor).max(20.0);
    }

    /// Puts a box into the middle of the image.
    pub fn show(&mut self, (min, max): (Vec3, Vec3), image: &Image) {
        let radius = ((max - min).length() * 0.5).max(30.0);
        let half = image.half().min_element().atan();
        let distance = radius / half.sin() * 1.15;
        let location = (min + max) * 0.5 - self.view.rotation.forward() * distance;
        self.velocity = Vec3::ZERO;
        self.target = Some((View { location, ..self.view }, distance));
    }

    /// Goes there at once.
    pub fn arrive(&mut self) {
        if let Some((view, distance)) = self.target.take() {
            (self.view.location, self.distance) = (view.location, distance);
        }
    }

    /// Where a new level is looked at from.
    pub fn first_view(start: Option<(Vec3, Rotator)>) -> View {
        let view = View { field_of_view: 80.0, ..View::default() };
        match start {
            Some((location, rotation)) => {
                let rotation = Rotator::new(-15.0, rotation.yaw, 0.0);
                View { location: location - rotation.forward() * 600.0 + Vec3::Z * 60.0, rotation, ..view }
            }
            None => {
                View { location: Vec3::new(-900.0, -500.0, 500.0), rotation: Rotator::new(-24.0, 30.0, 0.0), ..view }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> Image {
        let view = View {
            location: Vec3::new(10.0, 20.0, 300.0),
            rotation: Rotator::new(-20.0, 70.0, 0.0),
            field_of_view: 80.0,
        };
        Image { view, size: Vec2::new(800.0, 500.0) }
    }

    #[test]
    fn points_of_the_image_lead_to_the_world_and_back() {
        let image = image();
        for at in [Vec2::new(400.0, 250.0), Vec2::new(30.0, 480.0), Vec2::new(790.0, 5.0)] {
            let point = image.ray(at).at(700.0);
            assert!(image.find(point).unwrap().distance(at) < 0.05, "{at}");
        }
        let middle = image.ray(Vec2::new(400.0, 250.0));
        assert!(middle.along.distance(image.view.rotation.forward()) < 1e-4);
        assert!(image.find(middle.at(-10.0)).is_none());
        let (a, b) =
            (middle.at(500.0), middle.at(500.0) + image.view.rotation.right() * image.scale_at(middle.at(500.0)));
        assert!((image.find(b).unwrap().x - image.find(a).unwrap().x - 1.0).abs() < 1e-2);
    }

    #[test]
    fn it_goes_around_and_shows_things() {
        let image = image();
        let mut eye = Eye::new(image.view);
        let middle = |eye: &Eye| eye.view.location + eye.view.rotation.forward() * eye.distance;
        let before = middle(&eye);
        eye.circle(Vec2::new(33.0, -12.0));
        assert!(middle(&eye).distance(before) < 0.1 && (eye.view.rotation.yaw - 103.0).abs() < 1e-3);
        let bounds = (Vec3::new(5000.0, 0.0, 0.0), Vec3::new(5400.0, 300.0, 200.0));
        eye.show(bounds, &image);
        (0..120).for_each(|_| eye.fly(Vec3::ZERO, 1.0 / 60.0));
        assert!(!eye.is_moving());
        let seen = Image { view: eye.view, ..image };
        for corner in [bounds.0, bounds.1, Vec3::new(5000.0, 300.0, 200.0)] {
            let at = seen.find(corner).unwrap();
            assert!(at.min_element() > 0.0 && at.x < 800.0 && at.y < 500.0, "{at}");
        }
        assert!(middle(&eye).distance((bounds.0 + bounds.1) * 0.5) < 1.0);
        (0..60).for_each(|_| eye.fly(Vec3::X, 1.0 / 60.0));
        assert!(eye.is_moving());
    }
}
