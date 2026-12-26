// Stands in for rays.wgsl on hardware without ray tracing.

// Shadows without ray queries: walk from the surface toward the light and
// stop at the first sample that sits behind what the depth buffer holds.
// Depth is reversed — 1 at the near plane, 0 far away — so both sides are
// turned into distances before comparing. A ray that leaves the image or
// passes behind the camera proves nothing, and stays lit like open sky.
fn occluded(origin: vec3f, direction: vec3f, distance: f32) -> bool {
    // The sun asks from a million centimetres away; the scene ends sooner.
    let reach = min(distance, 4096.0);
    const STEPS = 32u;
    var t = min(1.0, reach * 0.25);
    let step = (reach - t) / f32(STEPS);
    let screen = vec2i(frame.size);
    for (var i = 0u; i <= STEPS; i++) {
        let clip = frame.view_proj * vec4f(origin + direction * t, 1.0);
        if clip.w <= 0.0 {
            return false;
        }
        let uv = ndc_to_uv(clip.xy / clip.w);
        if uv.x < 0.0 || uv.x >= 1.0 || uv.y < 0.0 || uv.y >= 1.0 {
            return false;
        }
        let pixel = clamp(vec2i(uv * vec2f(screen)), vec2i(0), screen - vec2i(1));
        let held = textureLoad(depth_buffer, pixel, 0);
        // The buffer holds reversed depth directly: 1 at the near plane, 0 far
        // away, so a distance is just `near / held`.
        let there = frame.near / max(held, 1e-6);
        let here = frame.near / max(clip.z / clip.w, 1e-6);
        // Two centimetres of slack keep surfaces from shadowing themselves.
        if here > there + 2.0 {
            return true;
        }
        t += step;
    }
    return false;
}

fn traced_image(origin: vec3f, direction: vec3f, spread: f32, ambient: vec3f) -> vec3f {
    return ambient;
}
