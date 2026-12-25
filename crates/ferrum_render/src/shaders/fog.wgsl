// Fog in which beams of light can be seen (Wronski, "Volumetric Fog: Unified
// compute shader based solution to atmospheric scattering"; Hillaire,
// "Physically Based and Unified Volumetric Rendering in Frostbite"). The space
// in front of the camera is divided into cells. The first step finds out how
// brightly the fog in each of them glows, and the second one adds up what lies
// between them and the camera.

struct Order {
    // Zero when the cells of the last frame are of no use.
    history: u32,
}
var<immediate> order: Order;

@group(1) @binding(0) var cells_in: texture_3d<f32>;
@group(1) @binding(1) var cells_out: texture_storage_3d<rgba16float, write>;
@group(1) @binding(2) var<storage, read> sky_light: SkyLight;
@group(1) @binding(3) var sky_view: texture_2d<f32>;
@group(1) @binding(4) var<storage, read> lights: array<Lamp>;
@group(1) @binding(5) var shadow_map: texture_depth_2d_array;
@group(1) @binding(6) var shadow_sampler: sampler_comparison;

var<private> seed: u32;

fn random() -> f32 {
    seed = seed * 747796405u + 2891336453u;
    let word = ((seed >> ((seed >> 28u) + 4u)) ^ seed) * 277803737u;
    return min(f32((word >> 22u) ^ word) / 4294967296.0, 0.9999999);
}

// Along the view direction it is 1 long.
fn cell_ray(uv: vec2f) -> vec3f {
    return frame.forward + frame.right * (uv.x * 2.0 - 1.0) + frame.up * (1.0 - uv.y * 2.0);
}

// Whether the sun can be seen from a place in the air.
fn sun_reaches(position: vec3f, distance: f32) -> f32 {
    var i = 0u;
    while i < 3u && distance > frame.cascades[i].far {
        i++;
    }
    let cascade = frame.cascades[i];
    if distance > cascade.far {
        return 1.0;
    }
    let place = cascade.view_proj * vec4f(position, 1.0);
    return textureSampleCompareLevel(shadow_map, shadow_sampler, ndc_to_uv(place.xy), i, place.z);
}

// How brightly fog glows here, seen along `direction`. `size` is about how wide
// the cell is.
fn glow_at(position: vec3f, direction: vec3f, distance: f32, size: f32) -> vec3f {
    var light = sky_irradiance(vec3f(0.0, 0.0, 1.0)) / PI;
    if any(sky_light.sun.rgb > vec3f(0.0)) {
        light += sun_in_fog(direction) * sun_reaches(position, distance);
    }
    // One lamp stands for all of them, the more likely the brighter it is.
    var total = 0.0;
    var color = vec3f(0.0);
    var way = vec3f(0.0);
    for (var i = 0u; i < frame.light_count; i++) {
        let lamp = lights[i];
        let offset = lamp.position - position;
        let far = max(length(offset), 1e-3);
        // Lamps inside of a cell must not outshine everything.
        let arriving = lamp_light(lamp, offset / far, max(far, size)) * lamp.haze * scattering(dot(offset / far, direction));
        let share = luminance(arriving);
        total += share;
        if share > 0.0 && random() * total < share {
            color = arriving / share;
            way = offset * max(1.0 - lamp.size / far, 0.0);
        }
    }
    let distance_to_lamp = length(way);
    if total > 0.0 && (distance_to_lamp < 1.0 || !occluded(position, way / distance_to_lamp, distance_to_lamp)) {
        light += color * total;
    }
    return light;
}

@compute @workgroup_size(4, 4, 4)
fn light_cells(@builtin(global_invocation_id) cell: vec3u) {
    if any(cell >= vec3u(FOG_CELLS)) {
        return;
    }
    seed = cell.x + (cell.y << 9u) + (cell.z << 18u) + frame.index * 0x9e3779b9u;
    // Every frame looks at other places, and all of them together are smooth.
    let shift = fract(vec3f(0.5) + f32(frame.index % 1024u) * vec3f(0.8191725134, 0.6710436067, 0.5497004779));
    let ray = cell_ray((vec2f(cell.xy) + shift.xy) / FOG_CELLS.xy);
    let distance = fog_distance((f32(cell.z) + shift.z) / FOG_CELLS.z);
    let position = frame.camera + ray * distance;
    let size = distance * 2.0 * length(frame.right) / FOG_CELLS.x;
    let falloff = frame.fog_falloff * 1e-3;
    let density = frame.fog_density * exp(-falloff * position.z);
    var now = vec4f(min(glow_at(position, normalize(ray), distance, size), vec3f(5000.0)), density);

    if order.history != 0u {
        let middle = (vec3f(cell) + 0.5) / FOG_CELLS;
        let offset = frame.camera + cell_ray(middle.xy) * fog_distance(middle.z) - frame.previous_camera;
        let ahead = dot(offset, frame.previous_forward);
        let right = dot(offset, frame.previous_right) / dot(frame.previous_right, frame.previous_right);
        let up = dot(offset, frame.previous_up) / dot(frame.previous_up, frame.previous_up);
        let old = vec3f(ndc_to_uv(vec2f(right, up) / max(ahead, 1e-3)), fog_slice(max(ahead, 0.0)));
        if ahead > 0.0 && all(old >= vec3f(0.0)) && all(old <= vec3f(1.0)) {
            let share = min(1.0 - 1.0 / f32(frame.history + 1u), 0.94);
            now = mix(now, textureSampleLevel(cells_in, linear_clamp, old, 0.0), share);
        }
    }
    textureStore(cells_out, cell, now);
}

@compute @workgroup_size(8, 8)
fn sum_up(@builtin(global_invocation_id) cell: vec3u) {
    if any(cell.xy >= vec2u(FOG_CELLS.xy)) {
        return;
    }
    let widening = length(cell_ray((vec2f(cell.xy) + 0.5) / FOG_CELLS.xy));
    var light = vec3f(0.0);
    var clear = 1.0;
    var start = 0.0;
    for (var z = 0u; z < u32(FOG_CELLS.z); z++) {
        let fog = textureLoad(cells_in, vec3u(cell.xy, z), 0);
        let end = fog_distance(f32(z + 1u) / FOG_CELLS.z);
        let passing = exp(-fog.a * 1e-3 * (end - start) * widening);
        light += clear * (1.0 - passing) * fog.rgb;
        clear *= passing;
        start = end;
        textureStore(cells_out, vec3u(cell.xy, z), vec4f(light, clear));
    }
}
