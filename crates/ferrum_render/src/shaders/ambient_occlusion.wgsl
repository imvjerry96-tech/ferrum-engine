// How much of the hemisphere above each pixel is open, judged from the depth
// buffer alone. For hardware without ray tracing. The integral is the one from
// "Practical Realtime Strategies for Accurate Indirect Occlusion" (2016).

@group(1) @binding(0) var depth_buffer: texture_depth_2d;
@group(1) @binding(1) var normals: texture_2d<f32>;
@group(1) @binding(2) var occlusion_out: texture_storage_2d<rgba16float, write>;

const REACH = 120.0;
const SLICES = 2u;
const STEPS = 6u;

@compute @workgroup_size(8, 8)
fn trace(@builtin(global_invocation_id) id: vec3u) {
    let pixel = vec2i(id.xy);
    let depth = textureLoad(depth_buffer, pixel, 0);
    if depth == 0.0 {
        textureStore(occlusion_out, pixel, vec4f(1.0));
        return;
    }
    let uv = pixel_uv(pixel);
    let position = world_position(uv, depth);
    let normal = decode_normal(textureLoad(normals, pixel, 0).xy);
    let view = normalize(frame.camera - position);
    let noise = dither(pixel);
    // Size of REACH on screen, in units of the image height.
    let reach = min(REACH / (view_distance(depth) * 2.0 * length(frame.up)), 0.25);

    var open = 0.0;
    for (var i = 0u; i < SLICES; i++) {
        let angle = (f32(i) + noise) / f32(SLICES) * PI;
        let across = vec2f(cos(angle), sin(angle));
        let screen = vec2f(across.x * frame.size.y / frame.size.x, -across.y) * reach;
        let in_world = normalize(frame.right) * across.x + normalize(frame.up) * across.y;
        let side = normalize(in_world - view * dot(in_world, view));
        let axis = cross(side, view);
        let flat_normal = normal - axis * dot(normal, axis);
        let share = length(flat_normal);
        let lean = sign(dot(side, flat_normal)) * acos(clamp(dot(flat_normal, view) / share, -1.0, 1.0));

        var horizon = vec2f(-1.0);
        for (var k = 0u; k < STEPS; k++) {
            let t = (f32(k) + fract(noise * 7.13 + f32(i) * 0.5)) / f32(STEPS);
            let offset = screen * (t * t + 0.5 / (reach * frame.size.y));
            horizon.x = max(horizon.x, horizon_cosine(uv - offset, position, view));
            horizon.y = max(horizon.y, horizon_cosine(uv + offset, position, view));
        }
        let low = lean + max(-acos(horizon.x) - lean, -PI / 2.0);
        let high = lean + min(acos(horizon.y) - lean, PI / 2.0);
        open += share * 0.25 * (2.0 * cos(lean) + 2.0 * (low + high) * sin(lean)
            - cos(2.0 * low - lean) - cos(2.0 * high - lean));
    }
    textureStore(occlusion_out, pixel, vec4f(saturate(open / f32(SLICES))));
}

fn horizon_cosine(uv: vec2f, position: vec3f, view: vec3f) -> f32 {
    if any(uv < vec2f(0.0)) || any(uv >= vec2f(1.0)) {
        return -1.0;
    }
    let pixel = vec2i(uv * frame.size);
    let depth = textureLoad(depth_buffer, pixel, 0);
    let offset = world_position(pixel_uv(pixel), depth) - position;
    let distance = max(length(offset), 1e-3);
    // Fades out with distance, so that a far background does not cast occlusion.
    return mix(-1.0, dot(offset / distance, view), saturate(2.0 - 2.0 * distance / REACH));
}

@group(1) @binding(1) var occlusion: texture_2d<f32>;

@compute @workgroup_size(8, 8)
fn blur(@builtin(global_invocation_id) id: vec3u) {
    let pixel = vec2i(id.xy);
    let center = view_distance(textureLoad(depth_buffer, pixel, 0));
    var sum = 0.0;
    var total = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let p = clamp(pixel + vec2i(x, y), vec2i(0), vec2i(frame.size) - 1);
            let distance = view_distance(textureLoad(depth_buffer, p, 0));
            let weight = exp(-abs(distance - center) / center * 60.0);
            sum += textureLoad(occlusion, p, 0).x * weight;
            total += weight;
        }
    }
    textureStore(occlusion_out, pixel, vec4f(sum / total));
}
