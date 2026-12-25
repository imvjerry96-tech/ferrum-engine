//! Turns the relief that a material's pictures only show into real triangles,
//! so that it has an outline and throws shadows.

use std::collections::{HashMap, HashSet};

use ferrum_core::{Vec2, Vec3, vec2, vec3};
use rayon::prelude::*;

use crate::{Geometry, Mapping, Material, Point, Texture, shapes::uv_area};

/// More would take minutes to prepare.
const MOST_TRIANGLES: f32 = 6e6;

/// Says why the pictures of a material cannot be carved into a shape.
pub(crate) fn check(shape: &Geometry, material: &Material, step: f32) -> Result<(), String> {
    if material.textures.height.is_none() || material.textures.relief <= 0.0 || material.depth <= 0.0 {
        return Err(format!("{} has no relief to carve: its texture needs a line `height = ...`", material.name));
    }
    if step <= 0.0 {
        return Err(format!("relief must be above 0, not {step}"));
    }
    let area: f32 = corners(shape).map(|(_, [a, b, c])| (b - a).cross(c - a).length() * 0.5).sum();
    let count = area * 3.0 / (step * step);
    if count > MOST_TRIANGLES {
        let better = (area * 3.0 / MOST_TRIANGLES).sqrt();
        return Err(format!(
            "relief: points {step} cm apart make {:.0} million triangles; {better:.1} would do",
            count / 1e6
        ));
    }
    Ok(())
}

fn corners(shape: &Geometry) -> impl Iterator<Item = ([u32; 3], [Vec3; 3])> {
    shape.indices.as_chunks::<3>().0.iter().map(|t| (*t, t.map(|i| shape.points[i as usize].position)))
}

/// Moves every place of the surface down to where the pictures show it, with
/// points up to `step` centimetres apart where that makes a difference. The
/// highest places stay. Normals stay as they are, too: those in the pictures are
/// finer than any triangle.
pub(crate) fn carve(shape: &mut Geometry, material: &Material, step: f32) {
    let Some(picture) = &material.textures.height else { return };
    let relief = material.textures.relief * material.depth;
    let picture = Heights::of(picture);
    let move_at = |p: &Point, width: f32| match material.mapping {
        Mapping::World { size } => {
            along_axes(p.position / size, p.normal, picture.level_for(step / size)) * relief * size
        }
        Mapping::Uv { repeat } => {
            let height = picture.level_for(step / width).height(p.uv * Vec2::from(repeat));
            p.normal * (height - 1.0) * relief * width
        }
    };
    let mut widths = match material.mapping {
        Mapping::World { .. } => vec![1.0; shape.points.len()],
        Mapping::Uv { repeat } => widths(shape, repeat.into()),
    };
    // Two sides that meet at an edge have points of their own there. They share
    // a place, and have to agree about everything, or a crack would open.
    let mut numbers = HashMap::new();
    let mut places: Vec<u32> = shape
        .points
        .iter()
        .map(|p| {
            let next = numbers.len() as u32;
            *numbers.entry((p.position * 256.0).round().as_ivec3()).or_insert(next)
        })
        .collect();
    let mut place_count = numbers.len() as u32;
    let edge = |places: &[u32], a: u32, b: u32| {
        let (a, b) = (places[a as usize], places[b as usize]);
        (a.min(b), a.max(b))
    };

    let mut moves: Vec<Vec3> = Vec::new();
    loop {
        let new = shape.points[moves.len()..].par_iter().zip(&widths[moves.len()..]);
        moves.par_extend(new.map(|(p, width)| move_at(p, *width)));
        // Triangles that hide something are cut into smaller ones.
        let split: HashSet<(u32, u32)> = shape
            .indices
            .as_chunks::<3>()
            .0
            .par_iter()
            .filter(|triangle| {
                let corners = triangle.map(|i| (shape.points[i as usize], moves[i as usize], widths[i as usize]));
                hides_something(corners, step, move_at)
            })
            .flat_map_iter(|&[a, b, c]| [(a, b), (b, c), (c, a)])
            .filter(|(a, b)| shape.points[*a as usize].position.distance(shape.points[*b as usize].position) > step)
            .map(|(a, b)| edge(&places, a, b))
            .collect();
        if split.is_empty() {
            break;
        }
        let mut middles = HashMap::new();
        for (a, b) in shape.split_edges(|_, a, b| split.contains(&edge(&places, a, b))) {
            widths.push((widths[a as usize] + widths[b as usize]) * 0.5);
            let place = *middles.entry(edge(&places, a, b)).or_insert_with(|| {
                place_count += 1;
                place_count - 1
            });
            places.push(place);
        }
    }

    let mut shared = vec![(Vec3::ZERO, 0.0); place_count as usize];
    for (place, by) in places.iter().zip(&moves) {
        let all = &mut shared[*place as usize];
        *all = (all.0 + by, all.1 + 1.0);
    }
    for (point, place) in shape.points.iter_mut().zip(&places) {
        let (sum, count) = shared[*place as usize];
        point.position += sum / count;
    }
}

/// Whether the surface leaves a flat triangle between three points, given with
/// how far each of them moves.
fn hides_something(corners: [(Point, Vec3, f32); 3], step: f32, move_at: impl Fn(&Point, f32) -> Vec3) -> bool {
    let [(a, move_a, width_a), (b, move_b, width_b), (c, move_c, width_c)] = corners;
    let sides = [a.position.distance(b.position), b.position.distance(c.position), c.position.distance(a.position)];
    let count = (sides.into_iter().fold(0.0, f32::max) / step).ceil() as usize;
    if count < 2 {
        return false;
    }
    let middle = 1..count;
    let samples = middle.flat_map(|i| (0..=i).map(move |k| (count - i, i - k, k)));
    let bottom = (1..count).map(|k| (0, count - k, k));
    samples.chain(bottom).any(|(i, j, k)| {
        let w = vec3(i as f32, j as f32, k as f32) / count as f32;
        let point = Point {
            position: a.position * w.x + b.position * w.y + c.position * w.z,
            normal: (a.normal * w.x + b.normal * w.y + c.normal * w.z).normalize_or(a.normal),
            uv: a.uv * w.x + b.uv * w.y + c.uv * w.z,
            ..a
        };
        let flat = move_a * w.x + move_b * w.y + move_c * w.z;
        let there = move_at(&point, width_a * w.x + width_b * w.y + width_c * w.z);
        there.distance_squared(flat) > (step * 0.15) * (step * 0.15)
    })
}

/// The same as in surface.wgsl: pictures are laid on from three sides.
fn along_axes(p: Vec3, normal: Vec3, level: &Level) -> Vec3 {
    let weights = (normal * normal).to_array().map(|n| n.powi(4));
    let sum: f32 = weights.iter().sum();
    let mut out = Vec3::ZERO;
    for axis in 0..3 {
        let weight = weights[axis] / sum;
        if weight < 0.02 {
            continue;
        }
        let side = if normal[axis] >= 0.0 { 1.0 } else { -1.0 };
        let uv = match axis {
            0 => vec2(-p.y * side, -p.z),
            1 => vec2(p.x * side, -p.z),
            _ => vec2(p.y, -p.x * side),
        };
        out[axis] = side * weight * (level.height(uv) - 1.0);
    }
    out
}

/// How many centimetres the picture is wide at every point.
fn widths(shape: &Geometry, repeat: Vec2) -> Vec<f32> {
    let mut sums = vec![(0.0, 0.0); shape.points.len()];
    for (triangle, [a, b, c]) in corners(shape) {
        let area = (b - a).cross(c - a).length();
        let on_picture = uv_area(triangle.map(|i| shape.points[i as usize].uv * repeat)).abs();
        for i in triangle {
            let sum = &mut sums[i as usize];
            *sum = (sum.0 + area, sum.1 + on_picture);
        }
    }
    sums.into_iter().map(|(area, on_picture)| (area / on_picture.max(1e-9)).sqrt().clamp(0.1, 1e5)).collect()
}

/// A picture of heights and its smaller versions.
struct Heights(Vec<Level>);

/// One byte for every pixel.
struct Level {
    pixels: Vec<u8>,
    width: usize,
    height: usize,
}

impl Heights {
    fn of(picture: &Texture) -> Self {
        let level = |index: usize| {
            let (width, height) = picture.size(index);
            let pixels = picture.pixels(index).iter().step_by(4).copied().collect();
            Level { pixels, width: width as usize, height: height as usize }
        };
        Self((0..picture.levels.len()).map(level).collect())
    }

    /// The version with pixels about as large as a step.
    fn level_for(&self, step: f32) -> &Level {
        let index = (step * self.0[0].width as f32 / 1.5).max(1.0).log2() as usize;
        &self.0[index.min(self.0.len() - 1)]
    }
}

impl Level {
    /// Between 0 and 1, blended from the four nearest pixels.
    fn height(&self, uv: Vec2) -> f32 {
        let at = uv * vec2(self.width as f32, self.height as f32) - 0.5;
        let (cell, f) = (at.floor(), at - at.floor());
        let pixel = |dx: i32, dy: i32| {
            let x = (cell.x as i32 + dx).rem_euclid(self.width as i32) as usize;
            let y = (cell.y as i32 + dy).rem_euclid(self.height as i32) as usize;
            f32::from(self.pixels[y * self.width + x]) / 255.0
        };
        let upper = pixel(0, 0) + (pixel(1, 0) - pixel(0, 0)) * f.x;
        let lower = pixel(0, 1) + (pixel(1, 1) - pixel(0, 1)) * f.x;
        upper + (lower - upper) * f.y
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{TextureSet, shapes::shape};

    /// Bars of 20 cm with grooves of 20 cm between them, 5 cm deep.
    fn grooves(mapping: Mapping) -> Material {
        let text = "size = 64\nrelief = 0.05\nheight = fract(u * 2.5) < 0.5";
        Material { textures: TextureSet::paint("grooves", text).unwrap(), mapping, ..Default::default() }
    }

    fn cube() -> Geometry {
        let mut cube = Geometry::default();
        cube.add_box(Vec3::ZERO, Vec3::splat(100.0));
        cube.points.iter_mut().for_each(|p| p.uv = vec2(p.position.x, p.position.z) / 100.0);
        cube
    }

    #[test]
    fn grooves_are_as_deep_as_the_picture_says() {
        for mapping in [Mapping::World { size: 100.0 }, Mapping::Uv { repeat: (1.0, 1.0) }] {
            let mut cube = cube();
            carve(&mut cube, &grooves(mapping), 1.0);
            // Points in the middle of the front, away from the corners.
            let used: Vec<Vec3> = corners(&cube).flat_map(|(_, points)| points).collect();
            let front = used.iter().filter(|p| p.y > 40.0 && p.x.abs() < 40.0 && p.z.abs() < 40.0);
            let (low, high) = front.fold((100.0_f32, 0.0_f32), |(low, high), p| (low.min(p.y), high.max(p.y)));
            assert!((low - 45.0).abs() < 0.1 && (high - 50.0).abs() < 0.1, "{mapping:?}: from {low} to {high}");
            assert!(cube.indices.len() / 3 < 40_000, "{} triangles for a few grooves", cube.indices.len() / 3);
        }
    }

    #[test]
    fn carved_shapes_have_no_cracks() {
        let material = Arc::new(grooves(Mapping::World { size: 100.0 }));
        let mut cube = cube();
        carve(&mut cube, &material, 2.0);
        let place = |p: Vec3| (p * 64.0).round().as_ivec3().to_array();
        let mut edges: HashMap<_, i32> = HashMap::new();
        for (_, points) in corners(&cube) {
            for i in 0..3 {
                let (a, b) = (place(points[i]), place(points[(i + 1) % 3]));
                *edges.entry(if a < b { (a, b) } else { (b, a) }).or_default() += if a < b { 1 } else { -1 };
            }
        }
        let open = edges.values().filter(|sum| **sum != 0).count();
        assert_eq!(open, 0, "every edge has a triangle on both sides");
    }

    #[test]
    fn mistakes_are_explained() {
        let plain = Material::plain();
        assert!(check(&cube(), &plain, 1.0).unwrap_err().contains("needs a line `height = ...`"));
        let material = grooves(Mapping::World { size: 100.0 });
        assert!(check(&cube(), &material, 1.0).is_ok());
        let error = check(&cube(), &material, 0.05).unwrap_err();
        assert!(error.contains("72 million triangles; 0.2 would do"), "{error}");
        assert!(shape("Cube").is_some());
    }
}
