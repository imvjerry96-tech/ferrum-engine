//! Finds out what is behind a point of the image.

use ferrum_core::Vec3;
use ferrum_render::{MeshInstance, RenderScene};
use rayon::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub from: Vec3,
    /// One centimetre long.
    pub along: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub struct Touch {
    /// The number of the mesh in the scene.
    pub mesh: usize,
    pub distance: f32,
    pub point: Vec3,
    /// Towards where the ray came from.
    pub normal: Vec3,
}

impl Ray {
    pub fn at(&self, distance: f32) -> Vec3 {
        self.from + self.along * distance
    }

    /// Where it meets a plane, unless it runs along or away from it.
    pub fn meet_plane(&self, point: Vec3, normal: Vec3) -> Option<f32> {
        let towards = self.along.dot(normal);
        let distance = (point - self.from).dot(normal) / towards;
        (towards.abs() > 1e-4 && distance > 0.0).then_some(distance)
    }

    /// The part of the ray that is inside of a box.
    fn meet_box(&self, min: Vec3, max: Vec3) -> bool {
        let (a, b) = ((min - self.from) / self.along, (max - self.from) / self.along);
        // Comparing with NaN, from a ray right on the border, counts as a hit.
        let near = a.min(b).max_element().max(0.0);
        let far = a.max(b).min_element();
        far >= near || near.is_nan() || far.is_nan()
    }

    /// By Möller and Trumbore, "Fast, Minimum Storage Ray/Triangle
    /// Intersection" (1997).
    fn meet_triangle(&self, [a, b, c]: [Vec3; 3]) -> Option<f32> {
        let (ab, ac) = (b - a, c - a);
        let p = self.along.cross(ac);
        let size = ab.dot(p);
        let from = (self.from - a) / size;
        let q = from.cross(ab);
        let (u, v) = (from.dot(p), self.along.dot(q));
        let distance = ac.dot(q);
        (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && distance > 0.0).then_some(distance)
    }
}

/// The first of the wanted meshes that a ray meets, among all of a scene.
pub fn touch(scene: &RenderScene, ray: &Ray, is_wanted: impl Fn(usize) -> bool + Sync) -> Option<Touch> {
    let meshes: Vec<_> = scene.all_meshes().collect();
    let meshes = meshes.into_par_iter().enumerate().filter(|(index, _)| is_wanted(*index));
    let found = meshes.filter_map(|(index, item)| meet(item, ray).map(|(distance, normal)| (index, distance, normal)));
    let (mesh, distance, normal) = found.min_by(|a, b| a.1.total_cmp(&b.1))?;
    let normal = if normal.dot(ray.along) > 0.0 { -normal } else { normal };
    Some(Touch { mesh, distance, point: ray.at(distance), normal })
}

fn meet(item: &MeshInstance, ray: &Ray) -> Option<(f32, Vec3)> {
    let (place, mesh) = (&item.transform, &item.mesh);
    if place.scale.abs().min_element() < 1e-6 {
        return None;
    }
    // Seen from the mesh, the ray has another length, but the same distances.
    let ray = Ray {
        from: place.inverse_transform_point(ray.from),
        along: (place.rotation.inverse() * ray.along) / place.scale,
    };
    let (mut min, mut max) = (mesh.bounds.min, mesh.bounds.max);
    let is_posed = !item.pose.is_empty() && !mesh.skin.is_empty();
    if is_posed {
        // Nobody knows how far a pose reaches out.
        let more = Vec3::splat((max - min).max_element() * 0.5);
        (min, max) = (min - more, max + more);
    }
    if !ray.meet_box(min, max) {
        return None;
    }
    let point = |index: u32| {
        let position = mesh.vertices[index as usize].position;
        if !is_posed {
            return position;
        }
        let skin = &mesh.skin[index as usize];
        let moved = |joint: u16| item.pose.get(usize::from(joint)).map_or(position, |m| m.transform_point3(position));
        skin.joints.into_iter().zip(skin.weights).map(|(joint, weight)| moved(joint) * weight).sum()
    };
    let triangles = mesh.indices.as_chunks::<3>().0.iter().map(|corners| corners.map(point));
    let hits = triangles.filter_map(|corners| Some((ray.meet_triangle(corners)?, corners)));
    let (distance, [a, b, c]) = hits.min_by(|a, b| a.0.total_cmp(&b.0))?;
    let normal = (place.rotation * ((b - a).cross(c - a) / place.scale)).normalize_or(Vec3::Z);
    Some((distance, normal))
}

#[cfg(test)]
mod tests {
    use ferrum_core::{Rotator, Transform};

    use super::*;

    #[test]
    fn a_ray_meets_the_nearest_surface() {
        let place = |x: f32, scale: Vec3| Transform::new(Vec3::new(x, 0.0, 0.0), Rotator::new(0.0, 45.0, 0.0), scale);
        let cube = |id, x, scale| MeshInstance::shape(id, "Cube", place(x, scale), Vec3::ONE);
        let scene = RenderScene {
            meshes: vec![
                cube(1, 900.0, Vec3::ONE),
                cube(2, 500.0, Vec3::new(2.0, 2.0, 1.0)),
                cube(3, 300.0, Vec3::new(1.0, 1.0, 0.0)),
            ],
            ..RenderScene::default()
        };
        let ray = Ray { from: Vec3::new(0.0, 10.0, 0.0), along: Vec3::X };
        let hit = touch(&scene, &ray, |_| true).unwrap();
        // The corner of the turned cube is 141 cm from its middle.
        assert_eq!(hit.mesh, 1);
        assert!((hit.distance - (500.0 - 141.42 + 10.0)).abs() < 0.1, "{hit:?}");
        assert!(hit.normal.distance(Vec3::new(-1.0, 1.0, 0.0).normalize()) < 0.01, "{hit:?}");
        assert_eq!(touch(&scene, &ray, |mesh| mesh != 1).unwrap().mesh, 0);
        let up = Ray { from: Vec3::new(0.0, 10.0, 60.0), along: Vec3::X };
        assert!(touch(&scene, &up, |_| true).is_none(), "it goes over the cubes");
        let away = Ray { from: Vec3::ZERO, along: -Vec3::X };
        assert!(touch(&scene, &away, |_| true).is_none());
        assert_eq!(ray.meet_plane(Vec3::X * 50.0, -Vec3::X), Some(50.0));
        assert!(ray.meet_plane(Vec3::Z, Vec3::Z).is_none() && away.meet_plane(Vec3::X, Vec3::X).is_none());
    }
}
