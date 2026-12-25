use std::ops::{Add, Mul, Sub};

use glam::{Mat3, Mat4, Quat, Vec3};

/// Euler rotation in degrees. Yaw turns around Z, pitch tilts the nose up,
/// roll leans sideways, applied in the order roll, pitch, yaw.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rotator {
    pub pitch: f32,
    pub yaw: f32,
    pub roll: f32,
}

impl Rotator {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);

    pub const fn new(pitch: f32, yaw: f32, roll: f32) -> Self {
        Self { pitch, yaw, roll }
    }

    pub const fn from_yaw(yaw: f32) -> Self {
        Self::new(0.0, yaw, 0.0)
    }

    /// Columns are the rotated forward, right and up axes.
    pub fn to_mat3(self) -> Mat3 {
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sr, cr) = self.roll.to_radians().sin_cos();
        Mat3::from_cols(
            Vec3::new(cp * cy, cp * sy, sp),
            Vec3::new(sr * sp * cy - cr * sy, sr * sp * sy + cr * cy, -sr * cp),
            Vec3::new(-cr * sp * cy - sr * sy, sr * cy - cr * sp * sy, cr * cp),
        )
    }

    pub fn to_quat(self) -> Quat {
        Quat::from_mat3(&self.to_mat3()).normalize()
    }

    pub fn from_quat(q: Quat) -> Self {
        let m = Mat3::from_quat(q);
        let x = m.x_axis;
        let yaw = x.y.atan2(x.x);
        let pitch = x.z.atan2(x.x.hypot(x.y));
        let level_right = Vec3::new(-yaw.sin(), yaw.cos(), 0.0);
        let roll = m.z_axis.dot(level_right).atan2(m.y_axis.dot(level_right));
        Self::new(pitch.to_degrees(), yaw.to_degrees(), roll.to_degrees())
    }

    /// Rotation whose forward axis points along `direction`, with no roll.
    pub fn from_direction(direction: Vec3) -> Self {
        let pitch = direction.z.atan2(direction.x.hypot(direction.y));
        let yaw = direction.y.atan2(direction.x);
        Self::new(pitch.to_degrees(), yaw.to_degrees(), 0.0)
    }

    pub fn forward(self) -> Vec3 {
        self.to_mat3().x_axis
    }

    pub fn right(self) -> Vec3 {
        self.to_mat3().y_axis
    }

    pub fn up(self) -> Vec3 {
        self.to_mat3().z_axis
    }

    /// Wraps every axis into (-180, 180].
    pub fn normalized(self) -> Self {
        Self::new(wrap_degrees(self.pitch), wrap_degrees(self.yaw), wrap_degrees(self.roll))
    }
}

/// Wraps an angle into (-180, 180].
pub fn wrap_degrees(angle: f32) -> f32 {
    let a = angle.rem_euclid(360.0);
    if a > 180.0 { a - 360.0 } else { a }
}

/// Turns `current` towards `target` by at most `max_step` degrees, the short way.
pub fn turn_towards(current: f32, target: f32, max_step: f32) -> f32 {
    let delta = wrap_degrees(target - current);
    wrap_degrees(current + delta.clamp(-max_step, max_step))
}

/// Exponential approach that gives the same result at any frame rate.
pub fn damp<T>(current: T, target: T, speed: f32, dt: f32) -> T
where
    T: Copy + Add<Output = T> + Sub<Output = T> + Mul<f32, Output = T>,
{
    target + (current - target) * (-speed * dt).exp()
}

/// Location, rotation and scale. Scales multiply per axis, so shear is dropped,
/// exactly as in Unreal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Self = Self { translation: Vec3::ZERO, rotation: Quat::IDENTITY, scale: Vec3::ONE };

    pub fn new(translation: Vec3, rotation: Rotator, scale: Vec3) -> Self {
        Self { translation, rotation: rotation.to_quat(), scale }
    }

    pub fn at(translation: Vec3) -> Self {
        Self { translation, ..Self::IDENTITY }
    }

    pub fn with_rotation(mut self, rotation: Rotator) -> Self {
        self.rotation = rotation.to_quat();
        self
    }

    pub fn with_scale(mut self, scale: Vec3) -> Self {
        self.scale = scale;
        self
    }

    /// Applies `self` first, then `parent`. `relative.then(&parent)` is the
    /// world transform of an attached child.
    pub fn then(&self, parent: &Transform) -> Transform {
        Transform {
            translation: parent.transform_point(self.translation),
            rotation: (parent.rotation * self.rotation).normalize(),
            scale: parent.scale * self.scale,
        }
    }

    /// The inverse of [`Transform::then`]: what `self` is, seen from `parent`.
    pub fn relative_to(&self, parent: &Transform) -> Transform {
        Transform {
            translation: parent.inverse_transform_point(self.translation),
            rotation: (parent.rotation.inverse() * self.rotation).normalize(),
            scale: self.scale / parent.scale,
        }
    }

    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        self.rotation * (self.scale * p) + self.translation
    }

    pub fn inverse_transform_point(&self, p: Vec3) -> Vec3 {
        (self.rotation.inverse() * (p - self.translation)) / self.scale
    }

    pub fn to_matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    pub fn rotator(&self) -> Rotator {
        Rotator::from_quat(self.rotation)
    }

    pub fn forward(&self) -> Vec3 {
        self.rotation * Vec3::X
    }
}

/// Scene-linear RGB colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl LinearColor {
    pub const WHITE: Self = Self::new(1.0, 1.0, 1.0);
    pub const BLACK: Self = Self::new(0.0, 0.0, 0.0);

    pub const fn new(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b }
    }

    pub fn to_vec3(self) -> Vec3 {
        Vec3::new(self.r, self.g, self.b)
    }
}

impl From<Vec3> for LinearColor {
    fn from(v: Vec3) -> Self {
        Self::new(v.x, v.y, v.z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        a.distance(b) < 1e-3
    }

    #[test]
    fn rotator_axes_follow_unreal_conventions() {
        assert!(close(Rotator::from_yaw(90.0).forward(), Vec3::Y));
        assert!(close(Rotator::from_yaw(90.0).right(), -Vec3::X));
        assert!(close(Rotator::new(90.0, 0.0, 0.0).forward(), Vec3::Z));
        // Positive roll leans right: the right axis dips towards the ground.
        assert!(close(Rotator::new(0.0, 0.0, 90.0).right(), -Vec3::Z));
    }

    #[test]
    fn rotator_survives_a_round_trip_through_a_quaternion() {
        for &(p, y, r) in &[(0.0, 0.0, 0.0), (30.0, 120.0, -45.0), (-80.0, -170.0, 10.0), (12.0, 179.0, 90.0)] {
            let back = Rotator::from_quat(Rotator::new(p, y, r).to_quat());
            assert!((back.pitch - p).abs() < 1e-2, "{back:?}");
            assert!(wrap_degrees(back.yaw - y).abs() < 1e-2, "{back:?}");
            assert!((back.roll - r).abs() < 1e-2, "{back:?}");
        }
    }

    #[test]
    fn attaching_and_detaching_are_inverse_operations() {
        let parent = Transform::new(Vec3::new(100.0, -50.0, 20.0), Rotator::new(10.0, 75.0, 5.0), Vec3::splat(2.0));
        let child = Transform::new(Vec3::new(5.0, 6.0, 7.0), Rotator::new(0.0, 30.0, 0.0), Vec3::new(1.0, 3.0, 0.5));
        let back = child.then(&parent).relative_to(&parent);
        assert!(close(back.translation, child.translation));
        assert!(close(back.scale, child.scale));
        assert!(back.rotation.angle_between(child.rotation) < 1e-3);
    }

    #[test]
    fn turning_takes_the_short_way_round() {
        assert_eq!(turn_towards(170.0, -170.0, 5.0), 175.0);
        assert_eq!(turn_towards(175.0, -170.0, 90.0), -170.0);
    }
}
