//! Boolean cuts between two geometries: what a part becomes when another shape
//! is taken from it, added to it, or crossed with it.
//!
//! Every triangle of one solid is clipped against every plane of the other, so
//! the cutter should be convex — the `Shape` primitives are, and a box or a ball
//! biting a corner is the everyday case. A triangle contributes twice: once as
//! the part inside the cutter and once as a ring around it, so the two together
//! cover the whole triangle and the cut surface closes. What a cut leaves behind,
//! slivers and doubled points alike, is repaired by [`gate`] before any other
//! modifier sees the mesh, so a thin triangle never reaches Subdivide or a skin.

use ferrum_core::Vec3;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

use crate::mesh::{Geometry, Point, Skin};

/// Which of the two solids survives: taken from, added to, or crossed with.
#[derive(Clone, Copy, Debug, Deserialize)]
pub enum CarveOp {
    /// Keeps what the part has outside the cutter, and caps the hole with the
    /// cutter's wall turned inside out.
    Subtract,
    /// Keeps both solids' outer walls: what the two look like together.
    Union,
    /// Keeps only the part of each solid that lies inside the other.
    Intersect,
}

/// One plane of a solid, with the side of it that counts as inside.
#[derive(Clone)]
struct Plane {
    n: Vec3,
    d: f32,
    inside: f32,
}

/// The planes of one solid: every triangle's plane, signed so that the side
/// holding the solid's centre counts as inside. The winding convention never
/// matters here, only which side the solid is on.
fn planes_of(given: &Geometry) -> Vec<Plane> {
    let mut center = Vec3::ZERO;
    for point in &given.points {
        center += point.position;
    }
    if !given.points.is_empty() {
        center /= given.points.len() as f32;
    }
    let mut out = Vec::new();
    for tri in given.indices.chunks_exact(3) {
        let at = |k: usize| given.points[tri[k] as usize].position;
        let n = (at(1) - at(0)).cross(at(2) - at(0));
        let long = n.length();
        if long < 1e-9 {
            continue;
        }
        let n = n / long;
        let d = n.dot(at(0));
        let inside = (n.dot(center) - d).signum();
        if inside != 0.0 {
            out.push(Plane { n, d, inside });
        }
    }
    out
}

/// One corner of a working polygon: where it is, how it is skinned, and which
/// point of the source it was cut from.
type Piece = (Vec3, Skin, usize);

/// A polygon split against one plane: the parts on the inside side and on the
/// outside side. Skin weights travel with the points, blended where a new point
/// is cut in.
fn split(poly: &[Piece], plane: &Plane) -> (Vec<Piece>, Vec<Piece>) {
    let side = |v: &Piece| (plane.n.dot(v.0) - plane.d) * plane.inside;
    let mut keep = Vec::with_capacity(poly.len());
    let mut away = Vec::with_capacity(poly.len());
    if poly.is_empty() {
        return (keep, away);
    }
    let mut prev = poly[0];
    let mut fp = side(&prev);
    for step in 1..=poly.len() {
        let cur = poly[step % poly.len()];
        let fc = side(&cur);
        // A corner sitting exactly on the plane belongs to both halves: the
        // edge it anchors lies in the plane, and giving it to one side only
        // would shave area off the other.
        if fp >= 0.0 {
            keep.push(prev);
        }
        if fp <= 0.0 {
            away.push(prev);
        }
        if (fp > 0.0 && fc < 0.0) || (fp < 0.0 && fc > 0.0) {
            let t = fp / (fp - fc);
            let mut skin = cur.1;
            let mut weights = [0.0f32; 4];
            for slot in 0..4 {
                weights[slot] = prev.1.weights[slot] * (1.0 - t) + cur.1.weights[slot] * t;
                if prev.1.weights[slot] >= cur.1.weights[slot] {
                    skin.joints[slot] = prev.1.joints[slot];
                }
            }
            skin.weights = weights;
            let cut = (prev.0.lerp(cur.0, t), skin, cur.2);
            keep.push(cut);
            away.push(cut);
        }
        prev = cur;
        fp = fc;
    }
    (keep, away)
}

/// The same geometry turned inside out: winding reversed, normals flipped. This
/// is what a cap is made of — the cutter's wall seen from the hole's side.
fn flip(given: &Geometry) -> Geometry {
    let mut out = given.clone();
    for tri in out.indices.chunks_exact_mut(3) {
        tri.swap(0, 2);
    }
    for point in &mut out.points {
        point.normal = -point.normal;
    }
    out
}

/// Points that came without a skin take the skin of the nearest point that has
/// one, so a cut surface follows the same joints as the wall it grew from.
fn fill_missing(target: &mut [Skin], dest: &[Point], source: &[Skin], src: &[Point]) {
    for (i, one) in target.iter_mut().enumerate() {
        if one.weights.iter().sum::<f32>() > f32::EPSILON {
            continue;
        }
        let mut best = Skin::default();
        let mut close = f32::INFINITY;
        for (k, p) in src.iter().enumerate() {
            let d = (p.position - dest[i].position).length_squared();
            if d < close {
                close = d;
                best = source[k];
            }
        }
        *one = best;
    }
}

/// Two geometries into one: the first one's material and flags lead, points and
/// indices of the second follow, skins line up point by point.
fn join(a: &Geometry, b: &Geometry) -> Geometry {
    let mut out = Geometry {
        material: a.material,
        passable: a.passable,
        relief: a.relief,
        ..Default::default()
    };
    let skinned = !a.skin.is_empty() || !b.skin.is_empty();
    let mut skins: Vec<Skin> = Vec::with_capacity(a.points.len() + b.points.len());
    if skinned {
        let mut sa: Vec<Skin> = a.skin.clone();
        sa.resize(a.points.len(), Skin::default());
        let mut sb: Vec<Skin> = b.skin.clone();
        sb.resize(b.points.len(), Skin::default());
        // A cap cut from an unskinned cutter would otherwise arrive weightless.
        if a.skin.is_empty() {
            fill_missing(&mut sa, &a.points, &sb, &b.points);
        }
        if b.skin.is_empty() {
            fill_missing(&mut sb, &b.points, &sa, &a.points);
        }
        skins.extend(sa);
        skins.extend(sb);
    }
    out.points.extend(a.points.iter().cloned());
    out.points.extend(b.points.iter().cloned());
    out.skin = skins;
    out.indices.extend(a.indices.iter().copied());
    let off = a.points.len() as u32;
    out.indices.extend(b.indices.iter().copied().map(|i| i + off));
    out
}

/// One convex chunk of a source triangle, whole: either fully inside the other
/// solid or fully outside it. Cells never straddle a wall, so no triangle is
/// ever half in and half out — that is what keeps the volume exact.
struct Cell {
    piece: Vec<Piece>,
    inside: bool,
}

/// Splits one triangle into the convex cells the other solid's planes cut it
/// into. A cell inside every plane is an inside cell; a cell pushed wholly out
/// of one plane by all of its corners is an outside cell; anything still
/// straddling a plane gets split on that plane and walked again.
fn cells(poly: &[Piece], planes: &[Plane]) -> Vec<Cell> {
    let side = |p: &Piece, pl: &Plane| (pl.n.dot(p.0) - pl.d) * pl.inside;
    let mut out = Vec::new();
    let mut stack: Vec<(Vec<Piece>, Vec<Plane>)> = vec![(poly.to_vec(), planes.to_vec())];
    while let Some((piece, rest)) = stack.pop() {
        if piece.len() < 3 {
            continue;
        }
        // `side` is positive on the inside of the solid, so a cell inside every
        // plane sits on the positive side of all of them.
        if rest.iter().all(|pl| piece.iter().all(|p| side(p, pl) >= 0.0)) {
            out.push(Cell { piece, inside: true });
            continue;
        }
        if rest.iter().any(|pl| piece.iter().all(|p| side(p, pl) < 0.0)) {
            out.push(Cell { piece, inside: false });
            continue;
        }
        let cut = match rest
            .iter()
            .position(|pl| {
                piece.iter().any(|p| side(p, pl) > 0.0)
                    && piece.iter().any(|p| side(p, pl) < 0.0)
            })
        {
            Some(k) => k,
            None => {
                out.push(Cell { piece, inside: false });
                continue;
            }
        };
        let (win, lose) = split(&piece, &rest[cut]);
        let mut fewer = rest.clone();
        fewer.remove(cut);
        if win.len() >= 3 {
            stack.push((win, fewer));
        }
        if lose.len() >= 3 {
            out.push(Cell { piece: lose, inside: false });
        }
    }
    out
}

/// Fans one cell into triangles, wound like the source triangle it came from.
fn emit_cell(out: &mut Geometry, given: &Geometry, piece: &[Piece], source: Vec3, skinned: bool) {
    if piece.len() < 3 {
        return;
    }
    let mut normal = source;
    if normal.length_squared() < 1e-8 {
        let a = piece[0].0;
        let b = piece[1].0;
        let c = piece[2].0;
        normal = -(b - a).cross(c - a);
        normal = if normal.length_squared() < 1e-12 {
            Vec3::ZERO
        } else {
            normal.normalize()
        };
    }
    for corner in piece {
        let (position, skin, from) = *corner;
        let mut point = given.points[from];
        point.position = position;
        point.normal = normal;
        out.points.push(point);
        if skinned {
            out.skin.push(skin);
        }
    }
    let base = out.points.len() as u32 - piece.len() as u32;
    for step in 0..piece.len() - 2 {
        let mut tri = [base, base + step as u32 + 1, base + step as u32 + 2];
        // A cell handed back wound the wrong way; the source normal says which
        // way is out (the engine winds counter-clockwise seen from the front).
        if source.length_squared() > 1e-8 {
            let a = out.points[tri[0] as usize].position;
            let b = out.points[tri[1] as usize].position;
            let c = out.points[tri[2] as usize].position;
            if (b - a).cross(c - a).dot(source) < 0.0 {
                tri.swap(1, 2);
            }
        }
        out.indices.extend(tri);
    }
}

/// The two solids combined into one geometry, as `op` says. Every source
/// triangle is cut into whole cells first, so walls and caps meet edge to edge
/// with nothing missing and nothing doubled.
pub fn carve(a: &Geometry, b: &Geometry, op: CarveOp) -> Geometry {
    let b_in = planes_of(b);
    let a_in = planes_of(a);
    let mut walls = Geometry {
        material: a.material,
        passable: a.passable,
        relief: a.relief,
        ..Default::default()
    };
    let mut caps = Geometry::default();
    let a_skin = !a.skin.is_empty();
    let b_skin = !b.skin.is_empty();
    for tri in a.indices.chunks_exact(3) {
        let idx = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let poly: Vec<Piece> = idx
            .iter()
            .map(|i| {
                (
                    a.points[*i].position,
                    if a_skin { a.skin[*i] } else { Skin::default() },
                    *i,
                )
            })
            .collect();
        let source =
            (a.points[idx[0]].normal + a.points[idx[1]].normal + a.points[idx[2]].normal) / 3.0;
        for cell in cells(&poly, &b_in) {
            let keep = match op {
                CarveOp::Subtract | CarveOp::Union => !cell.inside,
                CarveOp::Intersect => cell.inside,
            };
            if keep {
                emit_cell(&mut walls, a, &cell.piece, source, a_skin);
            }
        }
    }
    let cap = matches!(op, CarveOp::Subtract);
    for tri in b.indices.chunks_exact(3) {
        let idx = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let poly: Vec<Piece> = idx
            .iter()
            .map(|i| {
                (
                    b.points[*i].position,
                    if b_skin { b.skin[*i] } else { Skin::default() },
                    *i,
                )
            })
            .collect();
        let source =
            (b.points[idx[0]].normal + b.points[idx[1]].normal + b.points[idx[2]].normal) / 3.0;
        for cell in cells(&poly, &a_in) {
            let keep = match op {
                CarveOp::Subtract => cell.inside,
                CarveOp::Union => !cell.inside,
                CarveOp::Intersect => cell.inside,
            };
            if !keep {
                continue;
            }
            // The cap wants the cutter's wall wound the other way; flipping the
            // target normal does both the winding and the normals at once.
            let target = if cap { -source } else { source };
            emit_cell(&mut caps, b, &cell.piece, target, b_skin);
        }
    }
    join(&walls, &caps)
}

/// Repairs what a cut leaves behind: coincident points welded into one, doubled
/// and sliver triangles dropped, points no triangle uses dropped. Run right
/// after a carve, before anything else touches the mesh.
pub fn gate(given: &Geometry) -> Geometry {
    let mut keys: HashMap<[i32; 3], u32> = HashMap::new();
    let mut remap = vec![u32::MAX; given.points.len()];
    let mut points: Vec<Point> = Vec::with_capacity(given.points.len());
    let mut skin: Vec<Skin> = Vec::with_capacity(given.skin.len());
    let skinned = !given.skin.is_empty();
    for (i, point) in given.points.iter().enumerate() {
        let key = [
            (point.position.x * 1000.0).round() as i32,
            (point.position.y * 1000.0).round() as i32,
            (point.position.z * 1000.0).round() as i32,
        ];
        let slot = match keys.get(&key) {
            Some(&found) => found,
            None => {
                let slot = points.len() as u32;
                keys.insert(key, slot);
                points.push(point.clone());
                if skinned {
                    skin.push(given.skin[i]);
                }
                slot
            }
        };
        remap[i] = slot;
    }
    let mut out = Geometry {
        material: given.material,
        passable: given.passable,
        relief: given.relief,
        ..Default::default()
    };
    let mut seen: HashSet<[u32; 3]> = HashSet::new();
    for tri in given.indices.chunks_exact(3) {
        let idx = [remap[tri[0] as usize], remap[tri[1] as usize], remap[tri[2] as usize]];
        if idx[0] == idx[1] || idx[1] == idx[2] || idx[0] == idx[2] {
            continue; // the weld collapsed this triangle to a line or a point
        }
        let a = points[idx[0] as usize].position;
        let b = points[idx[1] as usize].position;
        let c = points[idx[2] as usize].position;
        if (b - a).cross(c - a).length() * 0.5 <= 1e-6 {
            continue; // a sliver the cut left behind
        }
        let mut sorted = idx;
        sorted.sort_unstable();
        if seen.insert(sorted) {
            out.indices.extend(idx);
        }
    }
    // Drop the points no triangle uses any more.
    let mut used = vec![false; points.len()];
    for i in &out.indices {
        used[*i as usize] = true;
    }
    let mut keep: HashMap<u32, u32> = HashMap::new();
    for (slot, alive) in used.iter().enumerate() {
        if *alive {
            keep.insert(slot as u32, out.points.len() as u32);
            out.points.push(points[slot].clone());
            if skinned {
                out.skin.push(skin[slot].clone());
            }
        }
    }
    out.indices = out.indices.iter().map(|i| keep[i]).collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Shape;

    fn solid(size: (f32, f32, f32), at: (f32, f32, f32)) -> Geometry {
        let mut g = Shape::Box { size, bevel: 0.0 }.geometry().unwrap();
        let at = Vec3::from(at);
        for point in &mut g.points {
            point.position += at;
        }
        g
    }

    fn volume(given: &Geometry) -> f32 {
        let mut sum = 0.0;
        for tri in given.indices.chunks_exact(3) {
            let a = given.points[tri[0] as usize].position;
            let b = given.points[tri[1] as usize].position;
            let c = given.points[tri[2] as usize].position;
            sum += a.dot(b.cross(c)) / 6.0;
        }
        sum.abs()
    }

    #[test]
    fn cells_split_a_face_around_a_hole() {
        // A 20x20 face at z = 0 (normal +Z), cut by the four planes of a 10x10
        // hole centred on it: one inside cell of 100, outside cells of 300.
        let face = Geometry {
            morphs: Vec::new(),
            weights: Vec::new(),
            points: vec![
                Point { position: Vec3::new(-10.0, -10.0, 0.0), normal: Vec3::Z, ..Default::default() },
                Point { position: Vec3::new(10.0, -10.0, 0.0), normal: Vec3::Z, ..Default::default() },
                Point { position: Vec3::new(10.0, 10.0, 0.0), normal: Vec3::Z, ..Default::default() },
                Point { position: Vec3::new(-10.0, 10.0, 0.0), normal: Vec3::Z, ..Default::default() },
            ],
            skin: vec![],
            indices: vec![0, 1, 2, 0, 2, 3],
            material: Default::default(),
            passable: false,
            relief: Default::default(),
        };
        let cutter = solid((10.0, 10.0, 10.0), (0.0, 0.0, 0.0));
        let planes = planes_of(&cutter);
        let mut in_area = 0.0;
        let mut out_area = 0.0;
        for tri in face.indices.chunks_exact(3) {
            let poly: Vec<Piece> = tri
                .iter()
                .map(|i| {
                    (
                        face.points[*i as usize].position,
                        Skin::default(),
                        *i as usize,
                    )
                })
                .collect();
            for cell in cells(&poly, &planes) {
                let mut area = 0.0;
                for step in 1..cell.piece.len() - 1 {
                    let a = cell.piece[0].0;
                    let b = cell.piece[step].0;
                    let c = cell.piece[step + 1].0;
                    area += (b - a).cross(c - a).length() * 0.5;
                }
                if cell.inside {
                    in_area += area;
                } else {
                    out_area += area;
                }
            }
        }
        println!("cells in {} out {}", in_area, out_area);
        assert!((in_area - 100.0).abs() < 1e-3, "inside {}", in_area);
        assert!((out_area - 300.0).abs() < 1e-3, "outside {}", out_area);
    }

    #[test]
    fn subtract_takes_a_notch_out() {
        let big = solid((20.0, 20.0, 20.0), (0.0, 0.0, 0.0));
        let cutter = solid((10.0, 10.0, 10.0), (10.0, 0.0, 0.0));
        let out = gate(&carve(&big, &cutter, CarveOp::Subtract));
        let whole = volume(&big);
        let notch = 5.0 * 10.0 * 10.0; // the cutter bites 5 cm into the big box
        let left = whole - notch;
        assert!(
            (volume(&out) - left).abs() < whole * 0.01,
            "{} vs {}",
            volume(&out),
            left
        );
    }

    #[test]
    fn union_adds_the_other_solid() {
        let big = solid((20.0, 20.0, 20.0), (0.0, 0.0, 0.0));
        let cutter = solid((10.0, 10.0, 10.0), (10.0, 0.0, 0.0));
        let out = gate(&carve(&big, &cutter, CarveOp::Union));
        let whole = volume(&big);
        let together = whole + 1000.0 - 500.0;
        assert!(
            (volume(&out) - together).abs() < whole * 0.01,
            "{} vs {}",
            volume(&out),
            together
        );
    }

    #[test]
    fn intersect_keeps_only_the_overlap() {
        let big = solid((20.0, 20.0, 20.0), (0.0, 0.0, 0.0));
        let cutter = solid((10.0, 10.0, 10.0), (10.0, 0.0, 0.0));
        let out = gate(&carve(&big, &cutter, CarveOp::Intersect));
        assert!((volume(&out) - 500.0).abs() < 5.0, "{} vs 500", volume(&out));
    }

    #[test]
    fn gate_welds_and_drops_slivers() {
        let mut g = Geometry::default();
        // Two identical triangles at the same place, and one collapsed to a line.
        g.points = vec![
            Point { position: Vec3::ZERO, ..Default::default() },
            Point { position: Vec3::X, ..Default::default() },
            Point { position: Vec3::Y, ..Default::default() },
            Point { position: Vec3::ZERO, ..Default::default() },
            Point { position: Vec3::X, ..Default::default() },
            Point { position: Vec3::Y, ..Default::default() },
            Point { position: Vec3::ZERO, ..Default::default() },
            Point { position: Vec3::ZERO, ..Default::default() },
            Point { position: Vec3::X, ..Default::default() },
        ];
        g.indices = vec![0, 1, 2, 3, 4, 5, 6, 7, 8];
        let out = gate(&g);
        assert_eq!(out.indices.len(), 3, "one triangle left, got {:?}", out.indices);
        assert_eq!(out.points.len(), 3, "coincident points welded, got {}", out.points.len());
    }

    #[test]
    fn carve_keeps_the_skin() {
        let big = solid((20.0, 20.0, 20.0), (0.0, 0.0, 0.0));
        let cutter = solid((10.0, 10.0, 10.0), (10.0, 0.0, 0.0));
        let mut skinned = big.clone();
        let weight = Skin { joints: [0, 1, 0, 0], weights: [0.5, 0.5, 0.0, 0.0] };
        skinned.skin = vec![weight; skinned.points.len()];
        let out = gate(&carve(&skinned, &cutter, CarveOp::Subtract));
        assert_eq!(out.skin.len(), out.points.len());
        for one in &out.skin {
            let total: f32 = one.weights.iter().sum();
            assert!((total - 1.0).abs() < 0.01, "weights sum to {total}");
        }
    }

    #[test]
    fn a_cut_mesh_still_subdivides() {
        let big = solid((20.0, 20.0, 20.0), (0.0, 0.0, 0.0));
        let cutter = solid((10.0, 10.0, 10.0), (10.0, 0.0, 0.0));
        let out = gate(&carve(&big, &cutter, CarveOp::Subtract));
        let fine = crate::model::Modifier::Subdivide { levels: 1 }.applied(&out).unwrap();
        for point in &fine.points {
            assert!(point.position.is_finite() && point.normal.is_finite());
        }
        for tri in fine.indices.chunks_exact(3) {
            let a = fine.points[tri[0] as usize].position;
            let b = fine.points[tri[1] as usize].position;
            let c = fine.points[tri[2] as usize].position;
            assert!((b - a).cross(c - a).length() > 1e-6, "a sliver survived the gate");
        }
    }

    #[test]
    fn carve_parses_inside_a_part() {
        let text: crate::model::ModelText = crate::library::from_ron(
            "(parts: [(shape: Box(size: (4, 4, 4), bevel: 0), modifiers: [Carve(op: Subtract, shape: Box(size: (2, 2, 2), bevel: 0))])])",
        )
        .unwrap();
        assert_eq!(text.parts[0].modifiers.len(), 1);
    }
}
