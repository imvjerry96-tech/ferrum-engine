// Without ray tracing, particles meet what the camera saw in the last frame.

@group(1) @binding(4) var depth_before: texture_depth_2d;

fn seen_before(uv: vec2f) -> vec3f {
    let texel = clamp(vec2i(uv * frame.size), vec2i(0), vec2i(frame.size) - 1);
    let distance = view_distance(textureLoad(depth_before, texel, 0));
    let ndc = vec2f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let ray = frame.previous_forward + frame.previous_right * ndc.x + frame.previous_up * ndc.y;
    return frame.previous_camera + ray * distance;
}

fn touch_between(start: vec3f, end: vec3f, radius: f32) -> Touch {
    let miss = Touch(false, end, vec3f(0.0, 0.0, 1.0));
    let clip = frame.previous_view_proj * vec4f(end, 1.0);
    let uv = ndc_to_uv(clip.xy / clip.w);
    if frame.history == 0u || clip.w < frame.near || any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) {
        return miss;
    }
    let surface = seen_before(uv);
    let step = 2.0 / frame.size;
    let across = seen_before(uv + vec2f(step.x, 0.0)) - seen_before(uv - vec2f(step.x, 0.0));
    let down = seen_before(uv + vec2f(0.0, step.y)) - seen_before(uv - vec2f(0.0, step.y));
    var normal = normalize(cross(down, across));
    normal = faceForward(normal, frame.previous_forward, normal);
    let height = dot(end - surface, normal);
    // Things far behind the surface may as well be hidden by it.
    let hidden = height < -max(length(end - start) * 3.0, 30.0);
    if height > radius || hidden || dot(end - start, normal) > 0.0 {
        return miss;
    }
    return Touch(true, end - normal * height, normal);
}
