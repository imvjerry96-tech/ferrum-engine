//! Vertex sculpting: push the vertices near a point along their own normals,
//! with a smooth falloff so the surface bulges instead of tearing.

use ferrum_core::Vec3;

use crate::mesh::{Vertex, unpack_unit};

/// Push every vertex within `radius` of `center` along its own normal by
/// `amount * (1 - (d/radius)^2)`, so the push fades to nothing at the rim.
/// Returns how many vertices moved; a zero radius or amount moves none.
pub fn stroke(vertices: &mut [Vertex], center: Vec3, radius: f32, amount: f32) -> usize {
    if radius <= 0.0 || amount == 0.0 {
        return 0;
    }
    let mut moved = 0;
    for vertex in vertices.iter_mut() {
        let d = vertex.position.distance(center);
        if d >= radius {
            continue;
        }
        let w = 1.0 - (d / radius) * (d / radius);
        let normal = unpack_unit(vertex.normal);
        vertex.position += normal * (amount * w);
        moved += 1;
    }
    moved
}


/// The point where a ray meets the mesh, nearest triangle first: what the
/// editor's drag brush turns a cursor ray into a stroke centre.
pub fn pick(vertices: &[Vertex], indices: &[u32], origin: Vec3, dir: Vec3) -> Option<Vec3> {
    let mut best: Option<(f32, Vec3)> = None;
    for t in indices.chunks_exact(3) {
        let a = vertices[t[0] as usize].position;
        let b = vertices[t[1] as usize].position;
        let c = vertices[t[2] as usize].position;
        let e1 = b - a;
        let e2 = c - a;
        let h = dir.cross(e2);
        let det = e1.dot(h);
        if det.abs() < 1e-9 {
            continue;
        }
        let s = origin - a;
        let u = s.dot(h) / det;
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let q = s.cross(e1);
        let v = dir.dot(q) / det;
        if v < 0.0 || u + v > 1.0 {
            continue;
        }
        let hit = e2.dot(q) / det;
        if hit < 0.0 {
            continue;
        }
        match &best {
            Some((d, _)) if *d <= hit => {}
            _ => best = Some((hit, origin + dir * hit)),
        }
    }
    best.map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::pack_unit;
    use ferrum_core::{Vec2, Vec3};

    fn vertex_at(position: Vec3, normal: Vec3) -> Vertex {
        Vertex {
            position,
            normal: pack_unit(normal),
            uv: Vec2::ZERO,
            tangent: 0,
            color: 0,
        }
    }

    #[test]
    fn a_push_moves_the_centre_fully_and_the_rim_not_at_all() {
        let center = Vec3::new(0.0, 0.0, 0.0);
        let mut vertices = vec![
            vertex_at(Vec3::ZERO, Vec3::Z),
            vertex_at(Vec3::new(5.0, 0.0, 0.0), Vec3::Z),
            vertex_at(Vec3::new(10.0, 0.0, 0.0), Vec3::Z),
        ];
        let moved = stroke(&mut vertices, center, 10.0, 4.0);
        assert_eq!(moved, 2, "the rim vertex is outside the falloff");
        assert!((vertices[0].position - Vec3::Z * 4.0).length() < 1e-4, "{:?}", vertices[0].position);
        // Half the radius out: w = 1 - 0.25 = 0.75, so 3 cm of the 4.
        let expected = Vec3::new(5.0, 0.0, 0.0) + Vec3::Z * 3.0;
        assert!((vertices[1].position - expected).length() < 1e-4, "{:?}", vertices[1].position);
    }

    #[test]
    fn a_zero_amount_or_radius_moves_nothing() {
        let mut vertices = vec![vertex_at(Vec3::ZERO, Vec3::Z)];
        let before = vertices[0].position;
        assert_eq!(stroke(&mut vertices, Vec3::ZERO, 10.0, 0.0), 0);
        assert_eq!(stroke(&mut vertices, Vec3::ZERO, 0.0, 4.0), 0);
        assert_eq!(vertices[0].position, before);
    }

    #[test]
    fn the_push_follows_each_vertices_own_normal() {
        let mut vertices = vec![
            vertex_at(Vec3::ZERO, Vec3::Z),
            vertex_at(Vec3::new(1.0, 0.0, 0.0), Vec3::X),
        ];
        stroke(&mut vertices, Vec3::new(0.5, 0.0, 0.0), 5.0, 2.0);
        assert!(vertices[0].position.z > 0.0, "the Z-normalled vertex rises");
        assert!(vertices[1].position.x > 1.0, "the X-normalled vertex moves sideways");
    }

    #[test]
    fn a_ray_picks_the_nearest_triangle_under_it() {
        let verts = vec![
            Vertex { position: Vec3::new(0.0, 0.0, 0.0), normal: 0, uv: ferrum_core::Vec2::ZERO, tangent: 0, color: 0 },
            Vertex { position: Vec3::new(10.0, 0.0, 0.0), normal: 0, uv: ferrum_core::Vec2::ZERO, tangent: 0, color: 0 },
            Vertex { position: Vec3::new(0.0, 10.0, 0.0), normal: 0, uv: ferrum_core::Vec2::ZERO, tangent: 0, color: 0 },
        ];
        let indices = [0u32, 1, 2];
        let hit = pick(&verts, &indices, Vec3::new(2.0, 2.0, 5.0), Vec3::new(0.0, 0.0, -1.0));
        let hit = hit.expect("the ray meets the sheet");
        assert!((hit - Vec3::new(2.0, 2.0, 0.0)).length() < 1e-4, "{hit:?}");
        assert!(pick(&verts, &indices, Vec3::new(20.0, 20.0, 5.0), Vec3::new(0.0, 0.0, -1.0)).is_none(),
            "a ray beside the sheet picks nothing");
    }
}
