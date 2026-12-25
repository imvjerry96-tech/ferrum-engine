// Temporal anti-aliasing: every frame is rendered with a slightly different
// sub-pixel offset, and blending them gives smooth edges. If fewer pixels are
// drawn than shown, the same offsets fill in what is between them.

@group(1) @binding(0) var current: texture_2d<f32>;
@group(1) @binding(1) var history: texture_2d<f32>;
@group(1) @binding(2) var motion_buffer: texture_2d<f32>;
@group(1) @binding(3) var depth_buffer: texture_depth_2d;
@group(1) @binding(4) var color_out: texture_storage_2d<rgba16float, write>;

// Compresses highlights, so that a single bright sample cannot dominate.
fn compress(c: vec3f) -> vec3f {
    let e = c * frame.exposure;
    return e / (1.0 + max(e.r, max(e.g, e.b)));
}

fn expand(c: vec3f) -> vec3f {
    return c / max(1.0 - max(c.r, max(c.g, c.b)), 1e-3) / frame.exposure;
}

// Brightness and two colour differences. Clipping works better on these.
fn to_ycocg(c: vec3f) -> vec3f {
    return vec3f(dot(c, vec3f(0.25, 0.5, 0.25)), dot(c, vec3f(0.5, 0.0, -0.5)), dot(c, vec3f(-0.25, 0.5, -0.25)));
}

fn from_ycocg(c: vec3f) -> vec3f {
    return vec3f(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z);
}

// Catmull-Rom interpolation, which stays sharp when repeated every frame.
// Five bilinear reads cover the 4x4 neighbourhood except for its corners.
fn sharp_history(uv: vec2f) -> vec3f {
    let p = uv * frame.shown_size;
    let center = floor(p - 0.5) + 0.5;
    let f = p - center;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let at0 = (center - 1.0) / frame.shown_size;
    let at3 = (center + 2.0) / frame.shown_size;
    let at12 = (center + w2 / w12) / frame.shown_size;
    var sum = vec4f(0.0);
    sum += vec4f(textureSampleLevel(history, linear_clamp, vec2f(at12.x, at0.y), 0.0).rgb, 1.0) * w12.x * w0.y;
    sum += vec4f(textureSampleLevel(history, linear_clamp, vec2f(at0.x, at12.y), 0.0).rgb, 1.0) * w0.x * w12.y;
    sum += vec4f(textureSampleLevel(history, linear_clamp, at12, 0.0).rgb, 1.0) * w12.x * w12.y;
    sum += vec4f(textureSampleLevel(history, linear_clamp, vec2f(at3.x, at12.y), 0.0).rgb, 1.0) * w3.x * w12.y;
    sum += vec4f(textureSampleLevel(history, linear_clamp, vec2f(at12.x, at3.y), 0.0).rgb, 1.0) * w12.x * w3.y;
    return max(sum.rgb / sum.a, vec3f(0.0));
}

// Weights of a quadratic B-spline for the three pixels around a place. Colours
// that change evenly stay as they are, so that no grid shows up.
fn near(d: vec2f) -> vec2f {
    let rest = max(1.5 - d, vec2f(0.0));
    return select(0.5 * rest * rest, 0.75 - d * d, d < vec2f(0.5));
}

// How many images a pixel remembers, at rest and in fast motion, where blur is
// not noticeable anyway.
const LONG = 16.0;
const SHORT = 5.0;
// How much of what seems outdated stays anyway while little moves.
const TRUST = 0.8;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let pixel = vec2i(id.xy);
    if any(vec2f(id.xy) >= frame.shown_size) {
        return;
    }
    let limit = vec2i(frame.size) - 1;
    let uv = (vec2f(id.xy) + 0.5) / frame.shown_size;
    let enlarges = any(frame.size != frame.shown_size);
    let enlarged = frame.shown_size / frame.size;
    // Among the drawn pixels, which are not quite where they seem to be.
    let place = uv * frame.size + frame.jitter * frame.size * vec2f(0.5, -0.5);
    let nearest = clamp(vec2i(place), vec2i(0), limit);
    var mean = vec3f(0.0);
    var square = vec3f(0.0);
    var sharp = vec4f(0.0);
    // Where particles fly, the last frames say little.
    var fresh_share = 0.0;
    var closest = nearest;
    var closest_depth = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let p = clamp(nearest + vec2i(x, y), vec2i(0), limit);
            let found = textureLoad(current, p, 0);
            fresh_share = max(fresh_share, found.a);
            let c = to_ycocg(compress(found.rgb));
            let away = vec2f(p) + 0.5 - place;
            let weights = near(abs(away));
            let weight = select(1.0 / 9.0, weights.x * weights.y, enlarges);
            mean += c * weight;
            square += c * c * weight;
            // Only what is really there, as wide as a shown pixel.
            sharp += vec4f(c, 1.0) * exp(-2.29 * dot(away * enlarged, away * enlarged));
            let depth = textureLoad(depth_buffer, p, 0);
            if depth > closest_depth {
                closest_depth = depth;
                closest = p;
            }
        }
    }
    // Edges move with whatever is in front.
    var motion = textureLoad(motion_buffer, closest, 0).xy;
    if closest_depth == 0.0 {
        let then = frame.previous_view_proj * vec4f(view_ray(uv + frame.jitter * vec2f(0.5, -0.5)), 0.0);
        motion = uv - ndc_to_uv(then.xy / then.w);
    }
    var fresh = to_ycocg(compress(textureLoad(current, nearest, 0).rgb));
    // How much this image says about the pixel: little if nothing close to it
    // was drawn this time.
    var worth = 1.0;
    if enlarges {
        fresh = to_ycocg(compress(textureSampleLevel(current, linear_clamp, place / frame.size, 0.0).rgb));
        worth = min(sharp.a, 1.0);
    }
    let old_uv = uv - motion;
    if frame.history == 0u || any(old_uv < vec2f(0.0)) || any(old_uv > vec2f(1.0)) {
        textureStore(color_out, pixel, vec4f(expand(from_ycocg(fresh)), worth));
        return;
    }
    // Colours that do not occur around here anymore are outdated.
    let deviation = sqrt(max(square - mean * mean, vec3f(0.0))) * 1.25 + 1e-4;
    var old = to_ycocg(compress(sharp_history(old_uv)));
    let distance = abs((old - mean) / deviation);
    var kept = 1.0 / max(1.0, max(distance.x, max(distance.y, distance.z)));
    let moved = length(motion * frame.shown_size);
    if enlarges {
        // Few pixels miss thin things now and then, which are still there.
        kept = mix(kept, 1.0, TRUST * saturate(1.0 - moved / 4.0));
    }
    old = mean + (old - mean) * kept;

    let speed = saturate(moved / 40.0);
    var share = mix(0.06, 0.2, speed);
    var known = 1.0;
    if enlarges {
        // The more there is to remember, the less a single image changes.
        known = textureSampleLevel(history, linear_clamp, old_uv, 0.0).a * kept;
        known = min(known, mix(LONG, SHORT, speed));
        // Without a memory it is better to be smooth than to show the pixels.
        fresh = mix(fresh, sharp.rgb / max(sharp.a, 1e-6), saturate(known / 8.0));
        share = worth / (known + worth);
        known += worth;
    }
    let blended = mix(old, fresh, max(share, fresh_share * 0.7));
    textureStore(color_out, pixel, vec4f(expand(from_ycocg(blended)), known));
}
