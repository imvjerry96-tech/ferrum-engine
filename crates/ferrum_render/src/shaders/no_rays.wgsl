// Stands in for rays.wgsl on hardware without ray tracing.

fn occluded(origin: vec3f, direction: vec3f, distance: f32) -> bool {
    return false;
}

fn traced_image(origin: vec3f, direction: vec3f, spread: f32, ambient: vec3f) -> vec3f {
    return ambient;
}
