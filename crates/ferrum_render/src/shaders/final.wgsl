// Turns scene brightness into display colours, or shows one of the buffers.

@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var bloom: texture_2d<f32>;
@group(1) @binding(2) var colors: texture_2d<f32>;
@group(1) @binding(3) var normals: texture_2d<f32>;
@group(1) @binding(4) var diffuse_light: texture_2d<f32>;
@group(1) @binding(5) var reflected_light: texture_2d<f32>;
@group(1) @binding(6) var motion_buffer: texture_2d<f32>;
@group(1) @binding(7) var depth_buffer: texture_depth_2d;
@group(1) @binding(8) var outlines: texture_2d<f32>;

@vertex
fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    // One triangle that is larger than the screen.
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

fn sharpened(pixel: vec2i) -> vec3f {
    let limit = vec2i(frame.shown_size) - 1;
    let c = textureLoad(image, pixel, 0).rgb;
    let n = textureLoad(image, clamp(pixel + vec2i(0, -1), vec2i(0), limit), 0).rgb;
    let s = textureLoad(image, clamp(pixel + vec2i(0, 1), vec2i(0), limit), 0).rgb;
    let e = textureLoad(image, clamp(pixel + vec2i(1, 0), vec2i(0), limit), 0).rgb;
    let w = textureLoad(image, clamp(pixel + vec2i(-1, 0), vec2i(0), limit), 0).rgb;
    let low = min(c, min(min(n, s), min(e, w)));
    let high = max(c, max(max(n, s), max(e, w)));
    // What was put together from several images is a little softer.
    let strength = mix(0.24, 0.12, saturate(frame.size.x / frame.shown_size.x * 2.0 - 1.0));
    return clamp(c + (c * 4.0 - n - s - e - w) * strength, low, high);
}

// A line around whatever outline.wgsl has marked: its strength, less where
// something else is in front.
fn outline(pixel: vec2i) -> f32 {
    if textureLoad(outlines, pixel, 0).r > 0.0 {
        return 0.0;
    }
    let width = clamp(frame.shown_size.y / 540.0, 1.5, 3.0);
    let reach = i32(ceil(width));
    var nearest = 1e3;
    var visible = 0.0;
    for (var y = -reach; y <= reach; y++) {
        for (var x = -reach; x <= reach; x++) {
            let mark = textureLoad(outlines, pixel + vec2i(x, y), 0).rg;
            if mark.r > 0.0 {
                nearest = min(nearest, length(vec2f(f32(x), f32(y))));
                visible = max(visible, mark.g);
            }
        }
    }
    return saturate(width + 0.5 - nearest) * mix(0.35, 1.0, visible);
}

@fragment
fn fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(position.xy);
    let uv = position.xy / frame.shown_size;
    let drawn = vec2i(uv * frame.size);
    var color: vec3f;
    switch frame.debug_view {
        case 1u, 8u, 9u: {
            color = textureLoad(colors, drawn, 0).rgb;
        }
        case 2u: {
            color = decode_normal(textureLoad(normals, drawn, 0).xy) * 0.5 + 0.5;
        }
        case 3u: {
            let packed = textureLoad(normals, drawn, 0);
            color = vec3f(packed.z, textureLoad(colors, drawn, 0).a, packed.w);
        }
        case 4u: {
            color = develop(textureLoad(diffuse_light, drawn, 0).rgb * frame.exposure);
        }
        case 5u: {
            color = develop(textureLoad(reflected_light, drawn, 0).rgb * frame.exposure);
        }
        case 6u: {
            color = vec3f(abs(textureLoad(motion_buffer, drawn, 0).xy) * frame.size / 20.0, 0.0);
        }
        case 7u: {
            color = vec3f(1.0 - exp(-view_distance(textureLoad(depth_buffer, drawn, 0)) / 3000.0));
        }
        default: {
            let glow = textureSampleLevel(bloom, linear_clamp, uv, 0.0).rgb;
            var col = mix(sharpened(pixel), glow, frame.bloom) * frame.exposure;
            // Omega Protocol: past the city, the sky is graded to radioactive
            // crimson. frame.crimson gates it, so the normal look is untouched.
            let vd = view_distance(textureLoad(depth_buffer, drawn, 0));
            if (vd > 550.0 && frame.crimson > 0.0) {
                let lum = max(dot(col, vec3f(0.2126, 0.7152, 0.0722)), 1e-3);
                col = mix(col, vec3f(1.0, 0.30, 0.16) * lum, 0.85 * frame.crimson);
            }
            color = develop(col);
        }
    }
    color = encode(color);
    if frame.outlines == 1u {
        color = mix(color, encode(vec3f(1.0, 0.33, 0.06)), outline(pixel));
    }
    // Hides the steps between the 256 shades of a display.
    return vec4f(color + (dither(pixel) - 0.5) / 255.0, 1.0);
}
