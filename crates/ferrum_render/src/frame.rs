//! What the shaders are told about a frame, and what is worth drawing in it.

use bytemuck::{Pod, Zeroable};
use ferrum_core::{Mat3, Mat4, Transform, Vec2, Vec3, Vec4, vec2};

use crate::{Lamp, View};

pub(crate) const NEAR: f32 = 10.0;
pub(crate) const SHADOW_SIZE: u32 = 2048;
/// How far towards the sun things can be and still cast a shadow into view.
const CASTER_DISTANCE: f32 = 20_000.0;

/// Mirrors `Frame` in common.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct FrameUniform {
    pub view_proj: Mat4,
    pub steady_view_proj: Mat4,
    pub previous_view_proj: Mat4,
    pub camera: Vec3,
    pub near: f32,
    pub forward: Vec3,
    pub index: u32,
    pub right: Vec3,
    pub light_count: u32,
    pub up: Vec3,
    pub history: u32,
    pub size: Vec2,
    pub jitter: Vec2,
    pub sun_direction: Vec3,
    pub sun_angle: f32,
    pub sun_color: Vec3,
    pub exposure: f32,
    pub ground_albedo: Vec3,
    pub fog_density: f32,
    pub fog_falloff: f32,
    pub bloom: f32,
    pub ambient_occlusion: f32,
    pub sky_luminance: f32,
    pub debug_view: u32,
    pub ray_tracing: u32,
    pub time: f32,
    pub previous_time: f32,
    pub cascades: [CascadeUniform; 4],
    pub previous_camera: Vec3,
    pub pixel_angle: f32,
    pub previous_forward: Vec3,
    pub pyramid_levels: u32,
    pub previous_right: Vec3,
    /// Whether anything has a line around it.
    pub outlines: u32,
    pub previous_up: Vec3,
    pub fog_reach: f32,
    pub views: [CullView; 17],
    pub pyramid_offsets: [u32; 16],
    pub pyramid_size: [u32; 2],
    pub sun_haze: f32,
    pub fog_spread: f32,
    pub stars: f32,
    /// How far the final image is graded towards the Omega crimson sky.
    pub crimson: f32,
    pub shown_size: Vec2,
}

/// Mirrors `CullView` in common.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct CullView {
    pub planes: [Vec4; 5],
    pub unused: f32,
    pub smallest: f32,
    pub nearest: f32,
    pub detail: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct CascadeUniform {
    pub view_proj: Mat4,
    pub texel: f32,
    pub depth_range: f32,
    pub far: f32,
    pub unused: f32,
}

/// Mirrors `Instance` in geometry.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Instance {
    pub model: Rows,
    pub previous: Rows,
    pub normal: [Vec4; 3],
    pub color: Vec3,
    pub emissive: f32,
    pub metallic: f32,
    pub roughness: f32,
    pub flags: u32,
    pub first_slot: u32,
    pub first_vertex: u32,
    /// Only for what is bent, see `bent` in geometry.wgsl.
    pub first_skin: u32,
    pub first_joint: u32,
    pub previous_joint: u32,
    pub center: Vec3,
    pub radius: f32,
    pub scale: f32,
    pub ray_error: f32,
    pub seed: f32,
    /// How far away it can be seen, in cm. 0 for things that are always there.
    pub reach: f32,
}

/// Values of [`Instance::flags`].
pub(crate) mod flags {
    pub const GRID_WORLD: u32 = 1;
    pub const GRID_OBJECT: u32 = 2;
    pub const MOVES: u32 = 4;
    pub const CASTS_SHADOW: u32 = 8;
    pub const MIRRORED: u32 = 16;
    pub const DEFORMED: u32 = 32;
    pub const UNEVEN_SCALE: u32 = 64;
}

/// Mirrors `Lamp` in common.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct LampUniform {
    position: Vec3,
    radius: f32,
    color: Vec3,
    size: f32,
    axis: Vec3,
    edge: f32,
    haze: f32,
    unused: [f32; 3],
}

impl From<&Lamp> for LampUniform {
    fn from(lamp: &Lamp) -> Self {
        // The share of light in the cone is `edge + axis · way`, so that lamps
        // without a cone need no special treatment.
        let (axis, edge) = lamp.cone.map_or((Vec3::ZERO, 1.0), |cone| {
            let outer = cone.outer.clamp(0.5, 180.0).to_radians().cos();
            let inner = cone.inner.clamp(0.0, cone.outer.clamp(0.5, 180.0)).to_radians().cos();
            let steepness = 1.0 / (inner - outer).max(1e-4);
            (cone.direction.normalize_or(Vec3::X) * steepness, -outer * steepness)
        });
        Self {
            position: lamp.location,
            radius: lamp.radius,
            color: lamp.color,
            size: lamp.size,
            axis,
            edge,
            haze: lamp.haze.max(0.0),
            unused: [0.0; 3],
        }
    }
}

/// The first three rows of a transform matrix. The fourth is always 0 0 0 1.
pub(crate) type Rows = [Vec4; 3];

pub(crate) fn rows(transform: &Transform) -> Rows {
    let m = transform.to_matrix();
    [m.row(0), m.row(1), m.row(2)]
}

/// Keeps normals at right angles to surfaces that were stretched unevenly.
pub(crate) fn normal_matrix(rows: &Rows) -> [Vec4; 3] {
    let m = Mat3::from_cols(rows[0].truncate(), rows[1].truncate(), rows[2].truncate());
    // `m` holds the transform's rows as columns, so it is transposed already.
    let m = m.inverse();
    [m.x_axis.extend(0.0), m.y_axis.extend(0.0), m.z_axis.extend(0.0)]
}

#[derive(Clone, Copy)]
pub(crate) struct Camera {
    pub position: Vec3,
    pub forward: Vec3,
    /// From the centre of the image to its edge, one unit in front.
    pub right: Vec3,
    pub up: Vec3,
}

impl Camera {
    pub fn new(view: &View, size: Vec2) -> Self {
        let half_width = (view.field_of_view.to_radians() * 0.5).tan();
        Self {
            position: view.location,
            forward: view.rotation.forward(),
            right: view.rotation.right() * half_width,
            up: view.rotation.up() * half_width * size.y / size.x,
        }
    }

    /// World to clip space, with depth going from 1 at the near plane to 0
    /// infinitely far away. That spreads floating point precision evenly.
    pub fn view_proj(&self, jitter: Vec2) -> Mat4 {
        let row = |axis: Vec3| axis.extend(-axis.dot(self.position));
        let x = self.right / self.right.length_squared() + self.forward * jitter.x;
        let y = self.up / self.up.length_squared() + self.forward * jitter.y;
        Mat4::from_cols(row(x), row(y), Vec4::W * NEAR, row(self.forward)).transpose()
    }

    /// The planes that enclose what the camera sees, except for the far one.
    pub fn cull_view(&self, detail: f32) -> CullView {
        let plane = |axis: Vec3, side: f32| {
            let slope = axis.length();
            let normal = (self.forward * slope - axis / slope * side) / (1.0 + slope * slope).sqrt();
            normal.extend(-normal.dot(self.position))
        };
        CullView {
            planes: [
                self.forward.extend(-self.forward.dot(self.position) - NEAR),
                plane(self.right, 1.0),
                plane(self.right, -1.0),
                plane(self.up, 1.0),
                plane(self.up, -1.0),
            ],
            unused: 0.0,
            smallest: 0.0,
            nearest: NEAR,
            detail,
        }
    }

    /// Multiplied with an error and divided by the distance to it, this gives
    /// how many pixels large the error looks. `lines` is the height of the image.
    pub fn detail(&self, lines: f32) -> f32 {
        lines * 0.5 / self.up.length()
    }

    /// Shadow maps for near, middle and far distances. Each covers a sphere
    /// around its slice of the view, so that turning the camera changes nothing.
    /// The last one ends at `distance`.
    pub fn cascades(&self, to_sun: Vec3, distance: f32) -> [Cascade; 4] {
        let forward = -to_sun;
        let helper = if forward.z.abs() < 0.99 { Vec3::Z } else { Vec3::X };
        let right = helper.cross(forward).normalize();
        let up = forward.cross(right);
        let spread = self.right.length_squared() + self.up.length_squared();
        let mut near = NEAR;
        std::array::from_fn(|i| {
            // Between splitting evenly and splitting by equal ratios.
            let share = (i + 1) as f32 / 4.0;
            let by_ratio = 100.0 * (distance / 100.0).powf(share);
            // Far shadows would take too much from near ones if split evenly.
            let even = 0.15 * (20_000.0 / distance).min(1.0);
            let far = by_ratio * (1.0 - even) + distance * share * even;
            let middle = ((near + far) * 0.5 * (1.0 + spread)).min(far);
            let radius = ((far - middle).powi(2) + far * far * spread).sqrt().ceil();
            // They change gradually, see `sunlight` in light.wgsl.
            let begin = near / 1.1;
            near = far;

            // Moving in whole texels keeps shadow edges from crawling.
            let texel = 2.0 * radius / SHADOW_SIZE as f32;
            let center = self.position + self.forward * middle;
            let x = (center.dot(right) / texel).round() * texel;
            let y = (center.dot(up) / texel).round() * texel;
            let z = center.dot(forward);
            let caster_distance = CASTER_DISTANCE.max(distance);
            let depth_range = caster_distance + 2.0 * radius;
            let start = z - radius - caster_distance;
            let view_proj = Mat4::from_cols(
                (right / radius).extend(-x / radius),
                (up / radius).extend(-y / radius),
                (forward / depth_range).extend(-start / depth_range),
                Vec4::W,
            )
            .transpose();
            Cascade {
                uniform: CascadeUniform { view_proj, texel, depth_range, far, unused: 0.0 },
                near: begin,
                axes: [right, up, forward],
                center: Vec3::new(x, y, z),
                radius,
            }
        })
    }
}

pub(crate) struct Cascade {
    pub uniform: CascadeUniform,
    /// No surface that is closer to the camera looks into this shadow map.
    near: f32,
    axes: [Vec3; 3],
    center: Vec3,
    radius: f32,
}

impl Cascade {
    /// Encloses everything that can cast a shadow into this cascade.  The pages
    /// of `page_views` subdivide it; tests still check the whole box.
    #[cfg(test)]
    pub fn cull_view(&self, detail: f32) -> CullView {
        let side = |axis: Vec3, center: f32| axis.extend(self.radius - center);
        let [x, y, z] = self.axes;
        CullView {
            planes: [
                side(x, self.center.x),
                side(-x, -self.center.x),
                side(y, self.center.y),
                side(-y, -self.center.y),
                (-z).extend(self.center.z + self.radius),
            ],
            unused: 0.0,
            smallest: self.uniform.texel,
            nearest: self.near.max(self.uniform.texel * 0.5 * detail),
            detail,
        }
    }

    /// One culling view per quarter of the cascade, so a page can be rendered
    /// and cached on its own.
    pub fn page_views(&self, detail: f32) -> [CullView; 4] {
        let [x, y, z] = self.axes;
        let half = self.radius / 2.0;
        let page = |dx: f32, dy: f32| {
            // `self.center` is already in the cascade's own basis, so a page
            // centre sits `dx` along the first axis and `dy` along the second.
            let center = Vec3::new(self.center.x + dx, self.center.y + dy, self.center.z);
            let side = |axis: Vec3, off: f32| axis.extend(half - off);
            CullView {
                planes: [
                    side(x, center.x),
                    side(-x, -center.x),
                    side(y, center.y),
                    side(-y, -center.y),
                    (-z).extend(center.z + self.radius),
                ],
                unused: 0.0,
                smallest: self.uniform.texel,
                nearest: self.near.max(self.uniform.texel * 0.5 * detail),
                detail,
            }
        };
        [page(-half, -half), page(half, -half), page(-half, half), page(half, half)]
    }

}

/// Sub-pixel offset of a frame, in pixels: so many points spread over the pixel.
pub(crate) fn jitter(index: u32, points: u32) -> Vec2 {
    let halton = |base: u32| {
        let (mut i, mut scale, mut value) = (index % points + 1, 1.0, 0.0);
        while i > 0 {
            scale /= base as f32;
            value += (i % base) as f32 * scale;
            i /= base;
        }
        value
    };
    vec2(halton(2), halton(3)) - 0.5
}

#[cfg(test)]
mod tests {
    use ferrum_core::{Rotator, Transform, vec3};

    use super::*;

    fn camera() -> Camera {
        let view = View { location: vec3(100.0, 200.0, 300.0), rotation: Rotator::from_yaw(90.0), field_of_view: 90.0 };
        Camera::new(&view, vec2(1600.0, 900.0))
    }

    #[test]
    fn projection_follows_unreal_conventions() {
        let camera = camera();
        // Looking along +Y: 500 ahead, 500 to the right (-X) is the edge of a 90 degree view.
        let clip = camera.view_proj(Vec2::ZERO) * vec3(100.0 - 500.0, 700.0, 300.0).extend(1.0);
        assert!((clip.x / clip.w - 1.0).abs() < 1e-4 && (clip.y / clip.w).abs() < 1e-4, "{clip}");
        assert!((clip.z / clip.w - NEAR / 500.0).abs() < 1e-6 && (clip.w - 500.0).abs() < 1e-3, "{clip}");
        let above = camera.view_proj(Vec2::ZERO) * vec3(100.0, 700.0, 400.0).extend(1.0);
        assert!(above.y > 0.0, "up is up");
    }

    /// The same test as in cull.wgsl.
    fn sees(view: &CullView, center: Vec3, radius: f32) -> bool {
        view.planes.iter().all(|plane| plane.dot(center.extend(1.0)) >= -radius)
    }

    #[test]
    fn culling_keeps_what_touches_the_view() {
        let view = camera().cull_view(camera().detail(900.0));
        assert!(sees(&view, vec3(100.0, 1000.0, 300.0), 10.0));
        assert!(!sees(&view, vec3(100.0, -1000.0, 300.0), 100.0), "behind");
        assert!(sees(&view, vec3(100.0, 100.0, 300.0), 200.0), "the camera is inside");
        assert!(!sees(&view, vec3(2000.0, 700.0, 300.0), 100.0) && sees(&view, vec3(700.0, 700.0, 300.0), 100.0));
        // A view 90 degrees wide shows 10 m at a distance of 5 m.
        let pixels = 10.0 * view.detail / 500.0;
        assert!((pixels - 16.0).abs() < 1e-3, "10 cm of 10 m in 1600 pixels: {pixels}");
    }

    #[test]
    fn cascades_cover_their_part_of_the_view() {
        let camera = camera();
        let to_sun = vec3(-0.5, 0.3, 0.8).normalize();
        let mut near = NEAR;
        for cascade in camera.cascades(to_sun, 20_000.0) {
            for distance in [near, cascade.uniform.far] {
                for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    let corner = camera.position + (camera.forward + camera.right * x + camera.up * y) * distance;
                    let p = cascade.uniform.view_proj.project_point3(corner);
                    let texel = 2.0 / SHADOW_SIZE as f32;
                    assert!(p.x.abs() <= 1.0 + texel && p.y.abs() <= 1.0 + texel && (0.0..=1.0).contains(&p.z), "{p}");
                    assert!(sees(&cascade.cull_view(1.0), corner, 1.0));
                }
            }
            near = cascade.uniform.far;
        }
    }

    #[test]
    fn far_shadow_maps_leave_out_what_nobody_sees() {
        let camera = camera();
        let detail = camera.detail(1440.0);
        let mut begin = 0.0;
        for cascade in camera.cascades(Vec3::Z, 60_000.0) {
            let view = cascade.cull_view(detail);
            let texel = cascade.uniform.texel;
            // Whatever looks into the map is at least so far away. Closer
            // things may be simplified as much as they would be there.
            assert!(view.nearest >= begin / 1.1 - 1.0, "{} of {begin}", view.nearest);
            // More than that has to stay invisible in the shadow.
            let error = view.nearest / detail;
            assert!(error <= (texel * 0.5).max(begin / detail) + 1e-3, "{error} cm of {texel}");
            assert_eq!(view.smallest, texel);
            begin = cascade.uniform.far;
        }
        let view = camera.cull_view(detail);
        assert_eq!((view.smallest, view.nearest), (0.0, NEAR), "the camera sees everything");
    }

    #[test]
    fn normals_stay_perpendicular_under_uneven_scale() {
        let transform = Transform::new(Vec3::ZERO, Rotator::new(20.0, 30.0, 40.0), vec3(3.0, 1.0, 0.5));
        let (normal, along) = (vec3(1.0, 1.0, 0.0), vec3(1.0, -1.0, 2.0));
        let m = transform.to_matrix();
        let n = normal_matrix(&[m.row(0), m.row(1), m.row(2)]);
        let moved = n[0].truncate() * normal.x + n[1].truncate() * normal.y + n[2].truncate() * normal.z;
        assert!(moved.normalize().dot(m.transform_vector3(along).normalize()).abs() < 1e-5);
    }
}
