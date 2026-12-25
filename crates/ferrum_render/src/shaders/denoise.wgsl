// Turns one noisy sample per pixel into a smooth image by averaging, first
// over past frames and then over neighbours on the same surface.

@group(1) @binding(0) var diffuse_in: texture_2d<f32>;
@group(1) @binding(1) var reflection_in: texture_2d<f32>;
@group(1) @binding(2) var depth_buffer: texture_depth_2d;
@group(1) @binding(3) var normals: texture_2d<f32>;
@group(1) @binding(4) var diffuse_out: texture_storage_2d<rgba16float, write>;
@group(1) @binding(5) var reflection_out: texture_storage_2d<rgba16float, write>;
@group(1) @binding(6) var diffuse_history: texture_2d<f32>;
@group(1) @binding(7) var reflection_history: texture_2d<f32>;
@group(1) @binding(8) var previous_depth: texture_depth_2d;
@group(1) @binding(9) var motion_buffer: texture_2d<f32>;

const LONGEST_HISTORY = 40.0;

@compute @workgroup_size(8, 8)
fn accumulate(@builtin(global_invocation_id) id: vec3u) {
    let pixel = vec2i(id.xy);
    let depth = textureLoad(depth_buffer, pixel, 0);
    if depth == 0.0 {
        textureStore(diffuse_out, pixel, vec4f(0.0));
        textureStore(reflection_out, pixel, vec4f(0.0));
        return;
    }
    let packed = textureLoad(normals, pixel, 0);
    let motion = textureLoad(motion_buffer, pixel, 0);
    let ray = normalize(view_ray(pixel_uv(pixel)));
    // Neighbouring pixels of a surface seen edge-on lie far apart.
    let tolerance = motion.z * 0.01 / max(abs(dot(ray, decode_normal(packed.xy))), 0.02);

    // Blend the four pixels around the old position by hand, leaving out those
    // that showed something else.
    let old = (pixel_uv(pixel) - motion.xy) * frame.size - 0.5;
    let corner = floor(old);
    let part = old - corner;
    var diffuse = vec4f(0.0);
    var reflection = vec4f(0.0);
    var total = 0.0;
    for (var i = 0; i < 4; i++) {
        let step_ = vec2i(i & 1, i >> 1u);
        let p = vec2i(corner) + step_;
        if any(p < vec2i(0)) || any(p >= vec2i(frame.size)) {
            continue;
        }
        if abs(view_distance(textureLoad(previous_depth, p, 0)) - motion.z) > tolerance {
            continue;
        }
        let sides = mix(1.0 - part, part, vec2f(step_));
        let weight = sides.x * sides.y;
        diffuse += textureLoad(diffuse_history, p, 0) * weight;
        reflection += textureLoad(reflection_history, p, 0) * weight;
        total += weight;
    }
    var count = 0.0;
    if total > 0.01 && frame.history != 0u {
        diffuse /= total;
        reflection /= total;
        count = diffuse.a;
    }
    let new_diffuse = textureLoad(diffuse_in, pixel, 0).rgb;
    let new_reflection = textureLoad(reflection_in, pixel, 0).rgb;
    count = min(count + 1.0, LONGEST_HISTORY);
    // Old reflections do not follow the camera correctly, so sharp ones have to
    // be forgotten sooner.
    let reflection_count = min(count, mix(4.0, LONGEST_HISTORY, saturate(packed.z * 2.0)));
    textureStore(diffuse_out, pixel, vec4f(mix(diffuse.rgb, new_diffuse, 1.0 / count), count));
    textureStore(reflection_out, pixel, vec4f(mix(reflection.rgb, new_reflection, 1.0 / reflection_count), count));
}

// Run several times with a growing STEP, which covers a wide area with few
// samples (the "a-trous" wavelet transform).
override STEP: i32 = 1;

@compute @workgroup_size(8, 8)
fn blur(@builtin(global_invocation_id) id: vec3u) {
    let pixel = vec2i(id.xy);
    let depth = textureLoad(depth_buffer, pixel, 0);
    if depth == 0.0 {
        textureStore(diffuse_out, pixel, vec4f(0.0));
        textureStore(reflection_out, pixel, vec4f(0.0));
        return;
    }
    let packed = textureLoad(normals, pixel, 0);
    let normal = decode_normal(packed.xy);
    let position = world_position(pixel_uv(pixel), depth);
    let distance = view_distance(depth);
    let count = textureLoad(diffuse_in, pixel, 0).a;
    let mirror = 1.0 / max(packed.z * packed.z * 40.0, 0.01);

    var kernel = array(0.375, 0.25, 0.0625);
    var diffuse = vec3f(0.0);
    var reflection = vec3f(0.0);
    var totals = vec2f(0.0);
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let p = pixel + vec2i(x, y) * STEP;
            if any(p < vec2i(0)) || any(p >= vec2i(frame.size)) {
                continue;
            }
            let other_depth = textureLoad(depth_buffer, p, 0);
            if other_depth == 0.0 {
                continue;
            }
            let other_normal = decode_normal(textureLoad(normals, p, 0).xy);
            let offset = world_position(pixel_uv(p), other_depth) - position;
            let off_plane = abs(dot(offset, normal)) / (0.5 + 0.002 * distance);
            let bend = pow(saturate(dot(normal, other_normal)), 32.0);
            let weight = kernel[abs(x)] * kernel[abs(y)] * bend * exp(-off_plane);
            // Sharp reflections only blend with their closest neighbours.
            let reach = f32((x * x + y * y) * STEP * STEP) * mirror * 0.05;
            let weights = vec2f(weight, weight * exp(-reach));
            diffuse += textureLoad(diffuse_in, p, 0).rgb * weights.x;
            reflection += textureLoad(reflection_in, p, 0).rgb * weights.y;
            totals += weights;
        }
    }
    textureStore(diffuse_out, pixel, vec4f(diffuse / totals.x, count));
    textureStore(reflection_out, pixel, vec4f(reflection / totals.y, count));
}
