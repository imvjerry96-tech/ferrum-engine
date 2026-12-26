// Puts everything together: sun, lamps, bounced light, reflections, sky, fog.

@group(1) @binding(0) var depth_buffer: texture_depth_2d;
@group(1) @binding(1) var colors: texture_2d<f32>;
@group(1) @binding(2) var normals: texture_2d<f32>;
// Bounced light with ray tracing; without it, ambient occlusion in both.
@group(1) @binding(3) var diffuse_light: texture_2d<f32>;
@group(1) @binding(4) var reflected_light: texture_2d<f32>;
@group(1) @binding(5) var sky_view: texture_2d<f32>;
@group(1) @binding(6) var<storage, read> sky_light: SkyLight;
@group(1) @binding(7) var brdf_table: texture_2d<f32>;
@group(1) @binding(8) var<storage, read> lights: array<Lamp>;
@group(1) @binding(9) var shadow_map: texture_depth_2d_array;
@group(1) @binding(10) var shadow_sampler: sampler_comparison;
@group(1) @binding(11) var color_out: texture_storage_2d<rgba16float, write>;
@group(1) @binding(12) var glow: texture_2d<f32>;
@group(1) @binding(13) var motion_buffer: texture_2d<f32>;

// Three numbers from 0 to 1 that belong to a cell of a grid.
fn numbers_of(cell: vec3u) -> vec3f {
    // Jarzynski and Olano, "Hash Functions for GPU Rendering": pcg3d.
    var v = cell * 1664525u + 1013904223u;
    v += v.yzx * v.zxy;
    v ^= v >> vec3u(16u);
    v += v.yzx * v.zxy;
    return vec3f(v >> vec3u(8u)) / 16777216.0;
}

// Stars on a grid over the six faces of a cube, one in every cell. Most of them
// are faint. More are to be seen along the plane of the galaxy.
fn stars(direction: vec3f) -> vec3f {
    const GRID = 80.0;
    let size = abs(direction);
    // Turns the largest part of the direction into the last one.
    let axis = select(select(2u, 1u, size.y > size.z), 0u, size.x > size.y && size.x > size.z);
    let turned = array(direction.yzx, direction.zxy, direction.xyz)[axis];
    let uv = turned.xy / abs(turned.z);
    let cell = floor((uv * 0.5 + 0.5) * GRID);
    let face = axis * 2u + u32(turned.z > 0.0);
    let random = numbers_of(vec3u(vec2u(cell), face));
    let place = (cell + 0.1 + 0.8 * random.xy) / GRID * 2.0 - 1.0;
    let gap = length(normalize(turned) - normalize(vec3f(place, sign(turned.z))));
    let away = dot(direction, normalize(vec3f(0.5, 0.35, 0.62)));
    let crowd = 1.0 + 2.5 * exp(-away * away * 14.0);
    // Real ones: for every star there are about three that are half as bright.
    let brightness = min(pow(max(random.z, 1e-4), -0.65), 60.0) * crowd;
    // As small as a pixel can show, and brighter ones a little larger.
    let radius = max(frame.pixel_angle, 0.0006) * (0.55 + 0.012 * brightness);
    let color = mix(vec3f(1.0, 0.78, 0.6), vec3f(0.7, 0.84, 1.0), fract(random.z * 977.0));
    return color * brightness * exp(-gap * gap / (radius * radius)) * 0.02;
}

fn sky(direction: vec3f) -> vec3f {
    let edge = cos(frame.sun_angle * 0.5);
    let disc = smoothstep(edge - 2e-6, edge + 2e-6, dot(direction, frame.sun_direction));
    let solid_angle = 2.0 * PI * (1.0 - edge) + 1e-9;
    let sun = min(sky_light.sun.rgb / solid_angle, vec3f(500.0 / frame.exposure));
    let air = sky_radiance(direction);
    var light = air + sun * disc * f32(direction.z > 0.0);
    if frame.stars > 0.0 && direction.z > 0.0 {
        // Lost in a bright sky, and dimmed by the thick air near the horizon.
        let dark = exp(-dot(air, vec3f(0.2, 0.7, 0.1)) * 120.0) * smoothstep(0.0, 0.25, direction.z);
        light += stars(direction) * frame.stars * dark;
    }
    return light;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let pixel = vec2i(id.xy);
    let uv = pixel_uv(pixel);
    let depth = textureLoad(depth_buffer, pixel, 0);
    let turn = dither(pixel);
    let shift = vec3f(turn, fract(turn * 7.0 + 0.3), fract(turn * 13.0 + 0.6)) - 0.5;
    if depth == 0.0 {
        let haze = fog_nearby(uv, 1e9, shift);
        textureStore(color_out, pixel, vec4f(sky(normalize(view_ray(uv))) * haze.a + haze.rgb, 0.0));
        return;
    }
    let color = textureLoad(colors, pixel, 0);
    let packed = textureLoad(normals, pixel, 0);
    let position = world_position(uv, depth);
    var s: Surface;
    s.position = position;
    s.normal = decode_normal(packed.xy);
    s.color = color.rgb;
    s.metallic = color.a;
    s.roughness = packed.z;
    s.occlusion = packed.w;
    let glowing = textureLoad(glow, pixel, 0);
    s.emissive = glowing.rgb;
    let carried = textureLoad(motion_buffer, pixel, 0).w;
    let steps = floor(carried);
    s.thin = carried - steps;
    s.wrap = steps / 16.0;
    let to_camera = frame.camera - position;
    let view = normalize(to_camera);

    var light = s.emissive;
    if s.thin > 0.0 || dot(s.normal, frame.sun_direction) > 0.0 {
        light += reflect_light(s, view, frame.sun_direction, frame.sun_angle) * sky_light.sun.rgb
            * sunlight(position, faceForward(s.normal, -frame.sun_direction, s.normal), view_distance(depth), dither(pixel));
    }
    for (var i = 0u; i < frame.light_count; i++) {
        let lamp = lights[i];
        let offset = lamp.position - position;
        let distance = length(offset);
        let direction = offset / distance;
        let arriving = lamp_light(lamp, direction, distance);
        if any(arriving > vec3f(0.0)) && (s.thin > 0.0 || dot(s.normal, direction) > 0.0) {
            let lift = glowing.a + 0.4;
            let start = position + s.normal * select(-lift, lift, dot(s.normal, direction) > 0.0);
            light += reflect_light(s, view, direction, 2.0 * lamp.size / distance) * arriving
                * lamp_visibility(lamp, start, pixel);
        }
    }

    var diffuse = textureLoad(diffuse_light, pixel, 0).rgb;
    var reflection = textureLoad(reflected_light, pixel, 0).rgb;
    if frame.ray_tracing == 0u {
        let open = mix(1.0, diffuse.x, frame.ambient_occlusion);
        diffuse = sky_irradiance(s.normal) / PI * open;
        reflection = sky_radiance(reflect(-view, s.normal)) * open;
    }
    reflection = mix(reflection, diffuse, smoothstep(0.45, 0.65, s.roughness));
    let n_v = saturate(dot(s.normal, view));
    let table = textureSampleLevel(brdf_table, linear_clamp, vec2f(n_v, s.roughness), 0.0).xy;
    // Hollows too small for rays to notice still catch less light.
    let mirrored = saturate(pow(n_v + s.occlusion, exp2(-16.0 * s.roughness - 1.0)) - 1.0 + s.occlusion);
    light += diffuse * albedo(s) * s.occlusion + reflection * (reflectance(s) * table.x + table.y) * mirrored * gloss(s);

    let haze = fog_in_view(uv, -view, length(to_camera), shift);
    light = light * haze.a + haze.rgb;
    // See-through things write to the fourth number later.
    textureStore(color_out, pixel, vec4f(min(light, vec3f(1000.0)), 0.0));
}
