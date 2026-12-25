//! The handles on what is chosen, to move, turn and scale it.

use std::f32::consts::TAU;

use egui::{Color32, Painter, Pos2, Shape, Stroke, pos2};
use ferrum_core::{Quat, Vec2, Vec3};

use crate::camera::Image;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    Select,
    #[default]
    Move,
    Turn,
    Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    /// Along or around x, y or z.
    Axis(usize),
    /// Along the other two.
    Plane(usize),
    /// Along the image, or all axes at once.
    Middle,
}

/// What pulling at a handle does, all of it counted from the beginning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pull {
    /// How far, in the world.
    Move(Vec3),
    /// Around an axis of the world, in degrees.
    Turn(Vec3, f32),
    /// Factors along the axes of the thing.
    Scale(Vec3),
}

#[derive(Clone, Copy, Debug)]
pub struct Gizmo {
    pub tool: Tool,
    pub place: Vec3,
    pub axes: [Vec3; 3],
}

/// How long an axis is in the image, in points.
const LENGTH: f32 = 84.0;
const RING: f32 = 74.0;
/// How far from a handle the pointer may be.
const NEAR: f32 = 8.0;
const PLANE: (f32, f32) = (0.24, 0.46);
const RING_POINTS: usize = 64;

pub const COLORS: [Color32; 3] =
    [Color32::from_rgb(232, 72, 85), Color32::from_rgb(112, 193, 76), Color32::from_rgb(74, 144, 245)];
const BRIGHT: Color32 = Color32::from_rgb(255, 214, 102);
const PALE: Color32 = Color32::from_rgb(225, 228, 235);

impl Gizmo {
    /// How long something is in the world that covers `points` of the image.
    fn length(&self, image: &Image, points: f32) -> f32 {
        image.scale_at(self.place) * points
    }

    /// An axis that points at the eye cannot be pulled along.
    fn is_usable(&self, image: &Image, axis: usize) -> bool {
        let to_eye = (image.view.location - self.place).normalize_or_zero();
        self.axes[axis].dot(to_eye).abs() < 0.985
    }

    fn plane_corners(&self, image: &Image, normal: usize) -> [Option<Vec2>; 4] {
        let length = self.length(image, LENGTH);
        let (a, b) = (self.axes[(normal + 1) % 3], self.axes[(normal + 2) % 3]);
        let (near, far) = PLANE;
        [(near, near), (far, near), (far, far), (near, far)]
            .map(|(x, y)| image.find(self.place + (a * x + b * y) * length))
    }

    /// Points of a ring, and whether they are on the side of the eye.
    fn ring(&self, image: &Image, axis: usize) -> Vec<(Vec2, bool)> {
        let radius = self.length(image, RING);
        let (a, b) = (self.axes[(axis + 1) % 3], self.axes[(axis + 2) % 3]);
        let to_eye = image.view.location - self.place;
        let point = |i: usize| {
            let angle = i as f32 / RING_POINTS as f32 * TAU;
            let offset = a * angle.cos() + b * angle.sin();
            Some((image.find(self.place + offset * radius)?, offset.dot(to_eye.normalize_or_zero()) > -0.08))
        };
        (0..=RING_POINTS).filter_map(point).collect()
    }

    /// The handle at a point of the image.
    pub fn find(&self, image: &Image, at: Vec2) -> Option<Handle> {
        let middle = image.find(self.place)?;
        let mut found: Option<(f32, Handle)> = None;
        let mut offer = |distance: f32, handle| {
            if distance < NEAR && found.is_none_or(|(best, _)| distance < best) {
                found = Some((distance, handle));
            }
        };
        match self.tool {
            Tool::Select => {}
            Tool::Turn => {
                for axis in 0..3 {
                    for pair in self.ring(image, axis).windows(2).filter(|pair| pair[0].1 && pair[1].1) {
                        offer(distance_to_line(at, pair[0].0, pair[1].0), Handle::Axis(axis));
                    }
                }
            }
            Tool::Move | Tool::Scale => {
                // The small things in the middle come first.
                offer(at.distance(middle) - 4.0, Handle::Middle);
                let length = self.length(image, LENGTH);
                for axis in (0..3).filter(|axis| self.is_usable(image, *axis)) {
                    let Some(end) = image.find(self.place + self.axes[axis] * length) else { continue };
                    offer(distance_to_line(at, middle.lerp(end, 0.14), end), Handle::Axis(axis));
                }
                for normal in (0..3).filter(|_| self.tool == Tool::Move) {
                    if let [Some(a), Some(b), Some(c), Some(d)] = self.plane_corners(image, normal)
                        && is_inside(at, &[a, b, c, d])
                    {
                        offer(1.0, Handle::Plane(normal));
                    }
                }
            }
        }
        found.map(|(_, handle)| handle)
    }

    /// What it means that the pointer has moved from one point to another.
    pub fn pull(&self, handle: Handle, image: &Image, from: Vec2, to: Vec2) -> Option<Pull> {
        let on_plane = |at: Vec2, normal: Vec3| {
            let ray = image.ray(at);
            ray.meet_plane(self.place, normal).map(|distance| ray.at(distance))
        };
        let between = |normal: Vec3| Some(on_plane(to, normal)? - on_plane(from, normal)?);
        let along = |at: Vec2, axis: Vec3| {
            // The plane through the axis that the eye sees best.
            let to_eye = (image.view.location - self.place).normalize_or_zero();
            let normal = axis.cross(to_eye).cross(axis).normalize_or_zero();
            Some((on_plane(at, normal)? - self.place).dot(axis))
        };
        match (self.tool, handle) {
            (Tool::Select, _) => None,
            (Tool::Move, Handle::Axis(axis)) => {
                let axis = self.axes[axis];
                Some(Pull::Move(axis * (along(to, axis)? - along(from, axis)?)))
            }
            (Tool::Move, Handle::Plane(normal)) => between(self.axes[normal]).map(Pull::Move),
            (Tool::Move, Handle::Middle) => between(image.view.rotation.forward()).map(Pull::Move),
            (Tool::Turn, Handle::Axis(axis)) => self.turn(axis, image, from, to),
            (Tool::Turn, _) => None,
            (Tool::Scale, Handle::Axis(axis)) => {
                let (start, end) = (along(from, self.axes[axis])?, along(to, self.axes[axis])?);
                let factor = if start.abs() > 1e-3 { end / start } else { 1.0 };
                Some(Pull::Scale(Vec3::from_array(std::array::from_fn(|i| if i == axis { factor } else { 1.0 }))))
            }
            (Tool::Scale, _) => {
                let way = (to.x - from.x) - (to.y - from.y);
                Some(Pull::Scale(Vec3::splat((way / 120.0).exp())))
            }
        }
    }

    fn turn(&self, axis: usize, image: &Image, from: Vec2, to: Vec2) -> Option<Pull> {
        let normal = self.axes[axis];
        let to_eye = (image.view.location - self.place).normalize_or_zero();
        let arm = |at: Vec2| {
            let ray = image.ray(at);
            Some(ray.at(ray.meet_plane(self.place, normal)?) - self.place)
        };
        if normal.dot(to_eye).abs() > 0.25
            && let (Some(a), Some(b)) = (arm(from), arm(to))
        {
            return Some(Pull::Turn(normal, a.cross(b).dot(normal).atan2(a.dot(b)).to_degrees()));
        }
        // Seen from the side, a ring is a line: pulling along it turns it.
        let side = normal.cross(to_eye).normalize_or_zero();
        let radius = self.length(image, RING);
        let (a, b) = (image.find(self.place)?, image.find(self.place + side * radius)?);
        let way = (to - from).dot((b - a).normalize_or_zero());
        Some(Pull::Turn(normal, (way / RING).to_degrees()))
    }

    /// Draws the handles. `active` is the one that is pulled or pointed at.
    pub fn paint(&self, painter: &Painter, image: &Image, corner: Pos2, active: Option<Handle>, is_pulled: bool) {
        let Some(middle) = image.find(self.place) else { return };
        let on_screen = |at: Vec2| pos2(corner.x + at.x, corner.y + at.y);
        let color = |handle: Handle, usual: Color32| match active {
            Some(active) if active == handle => BRIGHT,
            Some(_) if is_pulled => usual.gamma_multiply(0.35),
            _ => usual,
        };
        match self.tool {
            Tool::Select => {}
            Tool::Turn => {
                for (axis, usual) in COLORS.into_iter().enumerate() {
                    let color = color(Handle::Axis(axis), usual);
                    let is_active = active == Some(Handle::Axis(axis));
                    for pair in self.ring(image, axis).windows(2) {
                        let is_near = pair[0].1 && pair[1].1;
                        let color = if is_near || is_active { color } else { color.gamma_multiply(0.22) };
                        let width = if is_active { 3.5 } else { 2.5 };
                        painter.line_segment([on_screen(pair[0].0), on_screen(pair[1].0)], Stroke::new(width, color));
                    }
                }
            }
            Tool::Move | Tool::Scale => {
                let length = self.length(image, LENGTH);
                // What is further away is drawn first.
                let mut order = [0, 1, 2];
                let depth = |axis: &usize| image.depth(self.place + self.axes[*axis] * length);
                order.sort_by(|a, b| depth(b).total_cmp(&depth(a)));
                for normal in (0..3).filter(|_| self.tool == Tool::Move) {
                    if let [Some(a), Some(b), Some(c), Some(d)] = self.plane_corners(image, normal) {
                        let color = color(Handle::Plane(normal), COLORS[normal]);
                        let fill = color.gamma_multiply(if active == Some(Handle::Plane(normal)) { 0.6 } else { 0.28 });
                        let corners = [a, b, c, d].map(on_screen).to_vec();
                        painter.add(Shape::convex_polygon(corners, fill, Stroke::new(1.0, color)));
                    }
                }
                for axis in order {
                    let Some(end) = image.find(self.place + self.axes[axis] * length) else { continue };
                    let is_usable = self.is_usable(image, axis);
                    let color =
                        color(Handle::Axis(axis), COLORS[axis]).gamma_multiply(if is_usable { 1.0 } else { 0.3 });
                    let along = (end - middle).normalize_or_zero();
                    let side = along.perp();
                    let points = |shape: &[(f32, f32)]| {
                        shape.iter().map(|(x, y)| on_screen(end + along * *x + side * *y)).collect::<Vec<_>>()
                    };
                    painter.line_segment([on_screen(middle.lerp(end, 0.08)), on_screen(end)], Stroke::new(2.5, color));
                    let head = match self.tool {
                        Tool::Move => points(&[(-3.0, -6.0), (13.0, 0.0), (-3.0, 6.0)]),
                        _ => points(&[(-5.0, -5.0), (5.0, -5.0), (5.0, 5.0), (-5.0, 5.0)]),
                    };
                    painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
                }
                painter.circle(
                    on_screen(middle),
                    5.0,
                    color(Handle::Middle, PALE),
                    Stroke::new(1.0, Color32::from_black_alpha(120)),
                );
            }
        }
    }

    /// Shows how far something was turned.
    pub fn paint_turn(&self, painter: &Painter, image: &Image, corner: Pos2, from: Vec2, axis: Vec3, angle: f32) {
        let ray = image.ray(from);
        let Some(distance) = ray.meet_plane(self.place, axis) else { return };
        let arm = (ray.at(distance) - self.place).normalize_or_zero() * self.length(image, RING);
        let steps = (angle.abs() / 6.0).ceil().max(1.0) as usize;
        let edge = (0..=steps).filter_map(|i| {
            let turn = Quat::from_axis_angle(axis, (angle * i as f32 / steps as f32).to_radians());
            image.find(self.place + turn * arm)
        });
        let Some(middle) = image.find(self.place) else { return };
        let on_screen = |at: Vec2| pos2(corner.x + at.x, corner.y + at.y);
        let edge: Vec<_> = edge.map(on_screen).collect();
        for pair in edge.windows(2) {
            let corners = vec![on_screen(middle), pair[0], pair[1]];
            painter.add(Shape::convex_polygon(corners, BRIGHT.gamma_multiply(0.22), Stroke::NONE));
        }
        for end in edge.first().into_iter().chain(edge.last()) {
            painter.line_segment([on_screen(middle), *end], Stroke::new(1.5, BRIGHT));
        }
    }
}

fn distance_to_line(at: Vec2, a: Vec2, b: Vec2) -> f32 {
    let way = b - a;
    let part = ((at - a).dot(way) / way.length_squared().max(1e-6)).clamp(0.0, 1.0);
    at.distance(a + way * part)
}

/// Inside of corners that go around in either direction.
fn is_inside(at: Vec2, corners: &[Vec2]) -> bool {
    let sides = (0..corners.len()).map(|i| (corners[(i + 1) % corners.len()] - corners[i]).perp_dot(at - corners[i]));
    let (mut left, mut right) = (false, false);
    sides.for_each(|side| if side > 0.0 { left = true } else { right = true });
    left != right
}

/// The nearest multiple of a step.
pub fn snap(value: f32, step: Option<f32>) -> f32 {
    step.filter(|step| *step > 0.0).map_or(value, |step| (value / step).round() * step)
}

#[cfg(test)]
mod tests {
    use ferrum_core::Rotator;
    use ferrum_render::View;

    use super::*;

    const PLACE: Vec3 = Vec3::new(600.0, 40.0, 80.0);

    fn image() -> Image {
        let view = View {
            location: Vec3::new(0.0, -300.0, 400.0),
            rotation: Rotator::new(-26.0, 28.0, 0.0),
            field_of_view: 80.0,
        };
        Image { view, size: Vec2::new(900.0, 600.0) }
    }

    fn gizmo(tool: Tool) -> Gizmo {
        Gizmo { tool, place: PLACE, axes: [Vec3::X, Vec3::Y, Vec3::Z] }
    }

    #[test]
    fn handles_are_where_they_are_drawn_and_follow_the_pointer() {
        let (image, gizmo) = (image(), gizmo(Tool::Move));
        let length = image.scale_at(PLACE) * LENGTH;
        for (axis, along) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
            let from = image.find(PLACE + along * length * 0.8).unwrap();
            assert_eq!(gizmo.find(&image, from), Some(Handle::Axis(axis)));
            // Whoever pulls the handle to another point of the axis gets there.
            let to = image.find(PLACE + along * (length * 0.8 + 150.0)).unwrap();
            let Some(Pull::Move(way)) = gizmo.pull(Handle::Axis(axis), &image, from, to) else { panic!() };
            assert!(way.distance(along * 150.0) < 0.5, "{way}");
        }
        let middle = image.find(PLACE).unwrap();
        assert_eq!(gizmo.find(&image, middle), Some(Handle::Middle));
        assert_eq!(gizmo.find(&image, middle + Vec2::new(300.0, 0.0)), None);
        let from = image.find(PLACE + (Vec3::X + Vec3::Y) * length * 0.35).unwrap();
        assert_eq!(gizmo.find(&image, from), Some(Handle::Plane(2)));
        let to = image.find(PLACE + (Vec3::X + Vec3::Y) * length * 0.35 + Vec3::new(50.0, -20.0, 0.0)).unwrap();
        let Some(Pull::Move(way)) = gizmo.pull(Handle::Plane(2), &image, from, to) else { panic!() };
        assert!(way.distance(Vec3::new(50.0, -20.0, 0.0)) < 0.5, "{way}");
        assert!(Gizmo { tool: Tool::Select, ..gizmo }.find(&image, middle).is_none());
    }

    #[test]
    fn rings_turn_and_boxes_scale() {
        let image = image();
        let turning = gizmo(Tool::Turn);
        let radius = image.scale_at(PLACE) * RING;
        let on_ring = |angle: f32| {
            let (sin, cos) = angle.to_radians().sin_cos();
            image.find(PLACE + Vec3::new(cos, sin, 0.0) * radius).unwrap()
        };
        assert_eq!(turning.find(&image, on_ring(200.0)), Some(Handle::Axis(2)));
        let Some(Pull::Turn(axis, angle)) = turning.pull(Handle::Axis(2), &image, on_ring(200.0), on_ring(245.0))
        else {
            panic!()
        };
        // The same way round as a yaw.
        assert!(axis == Vec3::Z && (angle - 45.0).abs() < 0.5, "{angle}");
        assert!(
            (Quat::from_axis_angle(axis, 45f32.to_radians()) * Vec3::X).distance(Rotator::from_yaw(45.0).forward())
                < 1e-5
        );

        let scaling = gizmo(Tool::Scale);
        let length = image.scale_at(PLACE) * LENGTH;
        let [from, to] = [1.0, 1.5].map(|part| image.find(PLACE + Vec3::Y * length * part).unwrap());
        assert_eq!(scaling.find(&image, from), Some(Handle::Axis(1)));
        let Some(Pull::Scale(factors)) = scaling.pull(Handle::Axis(1), &image, from, to) else { panic!() };
        assert!(factors.distance(Vec3::new(1.0, 1.5, 1.0)) < 0.01, "{factors}");
        let Some(Pull::Scale(all)) = scaling.pull(Handle::Middle, &image, from, from + Vec2::new(30.0, -30.0)) else {
            panic!()
        };
        assert!(all.x > 1.5 && all.x == all.y && all.y == all.z);
        assert_eq!((snap(37.0, Some(10.0)), snap(37.0, None)), (40.0, 37.0));
    }
}
