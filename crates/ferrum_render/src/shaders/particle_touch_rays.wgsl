// Particles meet the real triangles of the scene, in view or not.

@group(1) @binding(4) var scene: acceleration_structure;

fn touch_between(start: vec3f, end: vec3f, radius: f32) -> Touch {
    let way = end - start;
    let distance = max(length(way), 1e-4);
    let direction = way / distance;
    let hit = nearest_hit(start, direction, distance + radius);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        return Touch(false, end, -direction);
    }
    return Touch(true, start + direction * hit.t, hit_normal(hit, direction));
}
