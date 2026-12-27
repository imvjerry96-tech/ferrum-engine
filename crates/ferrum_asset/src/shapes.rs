//! Built-in shapes. Each fits a cube of 100 cm around its origin.

use std::{
    collections::HashMap,
    f32::consts::{PI, TAU},
    sync::{Arc, LazyLock},
};

use ferrum_core::{Vec2, Vec3, Vec4, vec2, vec3};

use crate::{Geometry, Mesh, Point};

/// Their names. The capsule is 50 cm thick, the plane is visible from above only.
pub const SHAPES: [&str; 5] = ["Cube", "Sphere", "Cylinder", "Capsule", "Plane"];

static MESHES: LazyLock<[Arc<Mesh>; 5]> =
    LazyLock::new(|| SHAPES.map(|name| Arc::new(Mesh::build(name, vec![geometry(name)], Vec::new(), None))));

pub fn shape(name: &str) -> Option<Arc<Mesh>> {
    let index = SHAPES.iter().position(|shape| shape.eq_ignore_ascii_case(name))?;
    Some(MESHES[index].clone())
}

fn geometry(name: &str) -> Geometry {
    let mut shape = Geometry::default();
    match name {
        "Cube" => shape.add_box(Vec3::ZERO, Vec3::splat(100.0)),
        "Sphere" => shape.surface(64, 32, |p| {
            let n = on_sphere(p.x, p.y * PI);
            (n * 50.0, n)
        }),
        "Cylinder" => {
            shape.surface(64, 1, |p| {
                let n = on_sphere(p.x, PI / 2.0);
                (n * 50.0 + Vec3::Z * (50.0 - 100.0 * p.y), n)
            });
            for side in [-1.0, 1.0] {
                let normal = Vec3::Z * side;
                shape.surface(64, 1, |p| (on_sphere(p.x, PI / 2.0) * 50.0 * p.y + normal * 50.0, normal));
            }
        }
        // The equator appears twice, and the wall spans the space between.
        "Capsule" => shape.surface(48, 25, |p| {
            let row = (p.y * 25.0).round();
            let (angle, offset) = if row <= 12.0 { (row, 25.0) } else { (row - 1.0, -25.0) };
            let n = on_sphere(p.x, angle / 24.0 * PI);
            (n * 25.0 + Vec3::Z * offset, n)
        }),
        _ => shape.surface(1, 1, |p| ((p * 100.0 - Vec2::splat(50.0)).extend(0.0), Vec3::Z)),
    }
    shape.make_pictures_readable();
    shape
}

impl Geometry {
    /// Adds a sheet of quads. `point` maps a position on the unit square to a
    /// position in space and a normal.
    pub fn surface(&mut self, columns: u32, rows: u32, point: impl Fn(Vec2) -> (Vec3, Vec3)) {
        let first = self.points.len() as u32;
        for y in 0..=rows {
            for x in 0..=columns {
                let uv = vec2(x as f32 / columns as f32, y as f32 / rows as f32);
                let (position, normal) = point(uv);
                self.points.push(Point { position, normal, uv, ..Default::default() });
            }
        }
        for y in 0..rows {
            for x in 0..columns {
                let a = first + y * (columns + 1) + x;
                let (b, c, d) = (a + 1, a + columns + 1, a + columns + 2);
                self.triangle(a, b, d);
                self.triangle(a, d, c);
            }
        }
    }

    /// Adds a box. Texture coordinates run once over every side.
    pub fn add_box(&mut self, center: Vec3, size: Vec3) {
        for axis in 0..3 {
            for side in [-1.0, 1.0] {
                let normal = Vec3::AXES[axis] * side;
                // Keeps pictures upright on the four walls.
                let (a, b) = match axis {
                    0 => (Vec3::Y * side, Vec3::NEG_Z),
                    1 => (Vec3::X * -side, Vec3::NEG_Z),
                    _ => (Vec3::Y, Vec3::X * -side),
                };
                self.surface(1, 1, |p| {
                    let p = p - 0.5;
                    (center + (normal * 0.5 + a * p.x + b * p.y) * size, normal)
                });
            }
        }
    }

    /// Adds a triangle facing the way its normals point. Skips triangles
    /// without any area, as they occur at the poles of a sphere.
    pub fn triangle(&mut self, a: u32, b: u32, c: u32) {
        let [p, q, r] = [a, b, c].map(|i| self.points[i as usize]);
        let facing = (q.position - p.position).cross(r.position - p.position);
        if facing.length() > 1e-3 {
            let flip = facing.dot(p.normal + q.normal + r.normal) < 0.0;
            self.indices.extend(if flip { [a, c, b] } else { [a, b, c] });
        }
    }

    /// Splits triangles until no edge is longer than `longest`, so that large
    /// flat sides can bend. Neighbours split a shared edge in the same place.
    pub fn refine(&mut self, longest: f32) {
        let is_long = |points: &[Point], a: u32, b: u32| {
            points[a as usize].position.distance(points[b as usize].position) > longest
        };
        while !self.split_edges(is_long).is_empty() {}
    }

    /// Splits edges in the middle. Returns the ends of the edge that each of the
    /// new points lies on.
    pub(crate) fn split_edges(&mut self, is_split: impl Fn(&[Point], u32, u32) -> bool) -> Vec<(u32, u32)> {
        let mut middles = HashMap::new();
        let mut edges = Vec::new();
        let mut middle = |a: u32, b: u32| -> Option<u32> {
            if !is_split(&self.points, a, b) {
                return None;
            }
            Some(*middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                let [p, q] = [a, b].map(|i| self.points[i as usize]);
                self.points.push(Point {
                    position: (p.position + q.position) * 0.5,
                    normal: (p.normal + q.normal).normalize_or(p.normal),
                    uv: (p.uv + q.uv) * 0.5,
                    tangent: p.tangent,
                    color: (p.color + q.color) * 0.5,
                });
                edges.push((a, b));
                self.points.len() as u32 - 1
            }))
        };
        let mut indices = Vec::with_capacity(self.indices.len());
        for &[a, b, c] in self.indices.as_chunks::<3>().0 {
            // Every case is turned so that the first edges are the split ones.
            let splits = [middle(a, b), middle(b, c), middle(c, a)];
            match splits {
                [None, None, None] => indices.extend([a, b, c]),
                [Some(ab), Some(bc), Some(ca)] => {
                    indices.extend([a, ab, ca, ab, b, bc, ca, bc, c, ab, bc, ca]);
                }
                [Some(x), None, None] => indices.extend([a, x, c, x, b, c]),
                [None, Some(x), None] => indices.extend([b, x, a, x, c, a]),
                [None, None, Some(x)] => indices.extend([c, x, b, x, a, b]),
                [Some(x), Some(y), None] => indices.extend([x, b, y, a, x, y, a, y, c]),
                [None, Some(x), Some(y)] => indices.extend([x, c, y, b, x, y, b, y, a]),
                [Some(y), None, Some(x)] => indices.extend([x, a, y, c, x, y, c, y, b]),
            }
        }
        self.indices = indices;
        edges
    }

    /// Turns around texture coordinates that would show pictures mirrored.
    pub fn make_pictures_readable(&mut self) {
        let mut mirrored = vec![false; self.points.len()];
        for triangle in self.indices.as_chunks::<3>().0 {
            if uv_area(triangle.map(|i| self.points[i as usize].uv)) < 0.0 {
                triangle.iter().for_each(|i| mirrored[*i as usize] = true);
            }
        }
        self.points.iter_mut().zip(mirrored).filter(|(_, m)| *m).for_each(|(p, _)| p.uv.x = 1.0 - p.uv.x);
    }

    /// Paints everything in one colour, which multiplies the material's.
    pub fn painted(mut self, color: Vec3) -> Self {
        self.points.iter_mut().for_each(|p| p.color = color.extend(1.0));
        self
    }

    pub fn transformed(mut self, transform: &ferrum_core::Transform) -> Self {
        let mirrored = transform.scale.element_product() < 0.0;
        for point in &mut self.points {
            point.position = transform.transform_point(point.position);
            // Dividing by the scale keeps normals at right angles.
            point.normal = (transform.rotation * (point.normal / transform.scale)).normalize_or_zero();
            let along = transform.rotation * (point.tangent.truncate() * transform.scale);
            let w = if mirrored { -point.tangent.w } else { point.tangent.w };
            point.tangent = Vec4::from((along.normalize_or_zero(), w));
        }
        // A morph delta is an offset: it turns and scales with the piece.
        for (_, deltas) in &mut self.morphs {
            for delta in deltas.iter_mut() {
                *delta = transform.rotation * (*delta * transform.scale);
            }
        }
        if mirrored {
            self.indices.as_chunks_mut::<3>().0.iter_mut().for_each(|t| t.swap(1, 2));
        }
        self
    }

    /// Appends another piece with the same material.
    pub fn append(&mut self, other: Self) {
        let base = self.points.len();
        let extra = other.points.len();
        // Morphs stay one delta per vertex: pad what is here for the points
        // about to arrive, then carry the other piece's deltas under their
        // names, joining or starting each list.
        for (_, deltas) in self.morphs.iter_mut() {
            deltas.resize(base + extra, Vec3::ZERO);
        }
        for (name, deltas) in other.morphs {
            match self.morphs.iter().position(|(n, _)| *n == name) {
                Some(at) => {
                    let own = &mut self.morphs[at].1;
                    own.truncate(base);
                    own.extend(deltas);
                }
                None => {
                    let mut zeros = vec![Vec3::ZERO; base];
                    zeros.extend(deltas);
                    self.morphs.push((name, zeros));
                }
            }
        }
        let base = base as u32;
        self.points.extend(other.points);
        self.skin.extend(other.skin);
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }
}

/// Twice the area of a triangle on its picture. Negative if it is mirrored.
pub(crate) fn uv_area([a, b, c]: [Vec2; 3]) -> f32 {
    (b - a).perp_dot(c - a)
}

/// `around` counts turns, `down` is the angle from the top.
pub fn on_sphere(around: f32, down: f32) -> Vec3 {
    let (sin, cos) = (around * TAU).sin_cos();
    vec3(cos * down.sin(), sin * down.sin(), down.cos())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morphs_ride_an_append_and_a_mirror() {
        let point = |x: f32| Point { position: vec3(x, 0.0, 0.0), ..Default::default() };
        let mut a = Geometry::default();
        a.points = (0..3).map(|i| point(i as f32)).collect();
        a.morphs.push(("smile".to_owned(), vec![vec3(1.0, 2.0, 3.0); 3]));
        let mut b = Geometry::default();
        b.points = (0..2).map(|i| point(10.0 + i as f32)).collect();
        b.morphs.push(("smile".to_owned(), vec![vec3(0.0, 1.0, 0.0); 2]));
        b.morphs.push(("blink".to_owned(), vec![vec3(0.0, 0.0, 1.0); 2]));
        a.append(b);
        assert_eq!(a.points.len(), 5);
        assert_eq!(a.morphs.len(), 2);
        let smile = a.morphs.iter().find(|(n, _)| n == "smile").unwrap();
        assert_eq!(smile.1.len(), 5);
        assert_eq!(smile.1[0], vec3(1.0, 2.0, 3.0));
        assert_eq!(smile.1[3], vec3(0.0, 1.0, 0.0));
        let blink = a.morphs.iter().find(|(n, _)| n == "blink").unwrap();
        assert_eq!(blink.1.len(), 5);
        assert_eq!(blink.1[0], Vec3::ZERO);
        assert_eq!(blink.1[3], vec3(0.0, 0.0, 1.0));
        // A mirror flips the y of every delta.
        let flipped = a.transformed(&ferrum_core::Transform::IDENTITY.with_scale(vec3(1.0, -1.0, 1.0)));
        let smile = flipped.morphs.iter().find(|(n, _)| n == "smile").unwrap();
        assert_eq!(smile.1[0], vec3(1.0, -2.0, 3.0));
    }

    #[test]
    fn shapes_are_closed_and_face_outwards() {
        for (name, volume) in [
            ("Cube", 1.0e6),
            ("Sphere", 4.0 / 3.0 * PI * 50.0_f32.powi(3)),
            ("Cylinder", PI * 50.0 * 50.0 * 100.0),
            ("Capsule", PI * 25.0 * 25.0 * 50.0 + 4.0 / 3.0 * PI * 25.0_f32.powi(3)),
        ] {
            let mesh = shape(name).unwrap();
            // Signed volume by the divergence theorem: only right if every
            // triangle is there and turned the right way round.
            let sum: f32 = mesh
                .indices
                .chunks(3)
                .map(|t| {
                    let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.vertices[i as usize].position);
                    a.dot(b.cross(c)) / 6.0
                })
                .sum();
            assert!((sum / volume - 1.0).abs() < 0.01, "{name}: {sum} instead of {volume}");
        }
        for name in SHAPES {
            let mesh = shape(name).unwrap();
            let area = |t: &[u32]| uv_area([t[0], t[1], t[2]].map(|i| mesh.vertices[i as usize].uv));
            assert!(mesh.indices.chunks(3).all(|t| area(t) > -1e-6), "writing on a {name} would be mirrored");
        }
        assert_eq!(shape("plane").unwrap().indices.len(), 6);
        assert!(shape("Teapot").is_none());
    }

    #[test]
    fn refined_shapes_keep_their_form() {
        let mut shape = geometry("Cylinder");
        let volume = |shape: &Geometry| -> f32 {
            let corners = shape.indices.as_chunks::<3>().0.iter();
            corners.map(|t| t.map(|i| shape.points[i as usize].position)).map(|[a, b, c]| a.dot(b.cross(c)) / 6.0).sum()
        };
        let before = volume(&shape);
        shape.refine(9.0);
        assert!((volume(&shape) / before - 1.0).abs() < 1e-3);
        let longest = shape.indices.as_chunks::<3>().0.iter().map(|t| {
            let [a, b, c] = t.map(|i| shape.points[i as usize].position);
            a.distance(b).max(b.distance(c)).max(c.distance(a))
        });
        assert!(longest.fold(0.0, f32::max) <= 9.0);
    }
}
