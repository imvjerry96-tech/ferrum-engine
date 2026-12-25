// Light that bounced before it got here: one diffuse and one mirror-like ray
// per pixel, each followed through one more bounce. The result is noisy;
// denoise.wgsl cleans it up.

@group(1) @binding(0) var scene: acceleration_structure;
@group(1) @binding(1) var<storage, read> lights: array<Lamp>;
@group(1) @binding(2) var<storage, read> sky_light: SkyLight;
@group(1) @binding(3) var sky_view: texture_2d<f32>;
@group(1) @binding(4) var depth_buffer: texture_depth_2d;
@group(1) @binding(5) var normals: texture_2d<f32>;
@group(1) @binding(6) var glow: texture_2d<f32>;
@group(1) @binding(7) var diffuse_out: texture_storage_2d<rgba16float, write>;
@group(1) @binding(8) var reflection_out: texture_storage_2d<rgba16float, write>;

var<private> seed: u32;

fn random() -> f32 {
    seed = seed * 747796405u + 2891336453u;
    let word = ((seed >> ((seed >> 28u) + 4u)) ^ seed) * 277803737u;
    return min(f32((word >> 22u) ^ word) / 4294967296.0, 0.9999999);
}

fn cosine_direction(normal: vec3f, u: vec2f) -> vec3f {
    let z = 1.0 - 2.0 * u.y;
    let angle = 2.0 * PI * u.x;
    let on_sphere = vec3f(sqrt(max(1.0 - z * z, 0.0)) * vec2f(cos(angle), sin(angle)), z);
    return normalize(normal + on_sphere * 0.999);
}

// A microfacet normal that is visible from `view`, picked in proportion to its
// share (Dupuy and Benyoub, "Sampling Visible GGX Normals with Spherical Caps").
fn microfacet(normal: vec3f, view: vec3f, a: f32, u: vec2f) -> vec3f {
    let frame_ = tangents(normal);
    let v = vec3f(dot(view, frame_[0]), dot(view, frame_[1]), dot(view, normal));
    let stretched = normalize(vec3f(v.xy * a, v.z));
    let z = (1.0 - u.y) * (1.0 + stretched.z) - stretched.z;
    let angle = 2.0 * PI * u.x;
    let cap = vec3f(sqrt(saturate(1.0 - z * z)) * vec2f(cos(angle), sin(angle)), z) + stretched;
    let h = normalize(vec3f(cap.xy * a, cap.z));
    return frame_[0] * h.x + frame_[1] * h.y + normal * h.z;
}

fn direct_light(position: vec3f, normal: vec3f) -> vec3f {
    var sum = vec3f(0.0);
    let facing = dot(normal, frame.sun_direction);
    if facing > 0.0 && !occluded(position, frame.sun_direction, 1e6) {
        sum += sky_light.sun.rgb * facing;
    }
    if frame.light_count > 0u {
        // One lamp at random stands for all of them.
        let lamp = lights[min(u32(random() * f32(frame.light_count)), frame.light_count - 1u)];
        let offset = lamp.position - position;
        let distance = length(offset);
        let direction = offset / distance;
        let arriving = lamp_light(lamp, direction, distance) * saturate(dot(normal, direction));
        if any(arriving > vec3f(0.0)) && !occluded(position, direction, distance) {
            sum += arriving * f32(frame.light_count);
        }
    }
    return sum;
}

// `spread` says how quickly the area a ray stands for grows on its way.
fn light_along(start: vec3f, towards: vec3f, spread: f32) -> vec3f {
    var origin = start;
    var direction = towards;
    var widening = spread;
    var share = vec3f(1.0);
    var sum = vec3f(0.0);
    for (var bounce = 0u; bounce < 2u; bounce++) {
        let hit = nearest_hit(origin, direction, 1e6);
        if hit.kind == RAY_QUERY_INTERSECTION_NONE {
            sum += share * sky_radiance(direction);
            break;
        }
        let s = hit_surface(hit, origin, direction, hit.t * widening);
        origin = s.position + s.normal * 0.2;
        // Metal does not scatter light, but its mirror image is about as bright.
        let reflected = s.color;
        sum += share * (s.emissive + reflected * direct_light(origin, s.normal) / PI);
        // Dark surfaces pass on little, so only some rays go on from there.
        // Those stand for the others too.
        let chance = clamp(max(reflected.r, max(reflected.g, reflected.b)), 0.1, 1.0);
        if random() >= chance {
            break;
        }
        share *= reflected / chance;
        direction = cosine_direction(s.normal, vec2f(random(), random()));
        widening = 0.3;
    }
    // A few extremely bright paths would show up as sparkles.
    let brightness = luminance(sum) * frame.exposure;
    return sum / max(brightness / 8.0, 1.0);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let pixel = vec2i(id.xy);
    let depth = textureLoad(depth_buffer, pixel, 0);
    if depth == 0.0 {
        textureStore(diffuse_out, pixel, vec4f(0.0));
        textureStore(reflection_out, pixel, vec4f(0.0));
        return;
    }
    let packed = textureLoad(normals, pixel, 0);
    let normal = decode_normal(packed.xy);
    let roughness = packed.z;
    let position = world_position(pixel_uv(pixel), depth);
    let origin = position + normal * (textureLoad(glow, pixel, 0).a + 0.0005 * view_distance(depth));

    // Every pixel starts somewhere else in a sequence that covers the
    // hemisphere evenly over time.
    seed = u32(pixel.x) * 1973u + u32(pixel.y) * 9277u;
    let u = fract(vec2f(random(), random()) + f32(frame.index % 4096u) * vec2f(0.75487767, 0.56984029));
    let u2 = fract(vec2f(random(), random()) + f32(frame.index % 4096u) * vec2f(0.75487767, 0.56984029));
    seed += frame.index * 26699u;

    textureStore(diffuse_out, pixel, vec4f(light_along(origin, cosine_direction(normal, u), 0.3), 1.0));

    var reflection = vec3f(0.0);
    // Rougher surfaces blur reflections so much that the diffuse light will do.
    if roughness < 0.65 {
        let view = normalize(frame.camera - position);
        let direction = reflect(-view, microfacet(normal, view, max(roughness * roughness, 0.002), u2));
        if dot(direction, normal) > 0.0 {
            reflection = light_along(origin, direction, frame.pixel_angle + roughness * roughness * 0.5);
        }
    }
    textureStore(reflection_out, pixel, vec4f(reflection, 1.0));
}
