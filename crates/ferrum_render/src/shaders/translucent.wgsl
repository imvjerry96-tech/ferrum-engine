// Things that let light through, drawn from far to near over the finished image
// of everything solid.

struct Order {
    first: u32,
}
var<immediate> order: Order;

@group(1) @binding(0) var<storage, read> visible: array<vec2u>;
@group(1) @binding(1) var depth_buffer: texture_depth_2d;
// The image so far, for light that is bent on its way through.
@group(1) @binding(2) var background: texture_2d<f32>;
@group(1) @binding(3) var bounced_light: texture_2d<f32>;
@group(1) @binding(4) var sky_view: texture_2d<f32>;
@group(1) @binding(5) var<storage, read> sky_light: SkyLight;
@group(1) @binding(6) var brdf_table: texture_2d<f32>;
@group(1) @binding(7) var<storage, read> lights: array<Lamp>;
@group(1) @binding(8) var shadow_map: texture_depth_2d_array;
@group(1) @binding(9) var shadow_sampler: sampler_comparison;

struct Varyings {
    @builtin(position) clip: vec4f,
    // From the camera, which keeps small numbers small.
    @location(0) offset: vec3f,
    @location(1) normal: vec3f,
    @location(2) tangent: vec4f,
    @location(3) uv: vec2f,
    @location(4) color: vec4f,
    @location(5) local: vec3f,
    @location(6) local_normal: vec3f,
    @location(7) local_tangent: vec4f,
    @location(8) @interpolate(flat) instance: u32,
    @location(9) @interpolate(flat) material: u32,
}

fn unpack_tangent(packed: u32) -> vec4f {
    return vec4f(unpack_unit(packed & 0xfffeffffu), select(1.0, -1.0, (packed & 0x10000u) != 0u));
}

@vertex
fn vertex(@builtin(vertex_index) corner: u32, @builtin(instance_index) n: u32) -> Varyings {
    var out: Varyings;
    let entry = visible[order.first + n];
    let cluster = clusters[entry.y];
    let triangle = corner / 3u;
    if triangle >= cluster.triangle_count {
        out.clip = vec4f(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    let instance = instances[entry.x];
    let number = cluster_corner(cluster, triangle, corner % 3u);
    let rest = vertices[instance.first_vertex + number];
    var vertex = rest;
    if (instance.flags & DEFORMED) != 0u {
        vertex = bent(instance, number, rest);
    }
    out.instance = entry.x;
    out.material = slots[instance.first_slot + cluster.section].material;
    let world = placed(instance, materials[out.material], vertex.position);
    let axes = transpose(mat3x3f(instance.model[0].xyz, instance.model[1].xyz, instance.model[2].xyz));
    let scale = vec3f(length(axes[0]), length(axes[1]), length(axes[2]));
    let tangent = unpack_tangent(vertex.tangent);
    let mirror = select(1.0, -1.0, (instance.flags & MIRRORED) != 0u);
    out.clip = frame.view_proj * vec4f(world, 1.0);
    out.offset = world - frame.camera;
    out.normal = instance.normal * unpack_unit(vertex.normal);
    out.tangent = vec4f(vec4f(tangent.xyz, 0.0) * instance.model, tangent.w * mirror);
    out.uv = vertex.uv;
    out.color = unpack4x8unorm(vertex.color);
    out.local = rest.position * scale + scale * 50.0;
    out.local_normal = unpack_unit(rest.normal);
    out.local_tangent = unpack_tangent(rest.tangent);
    return out;
}

// What a mirror at this place shows. `ambient` is a guess for the light around
// whatever that is.
fn mirror_image(origin: vec3f, direction: vec3f, spread: f32, ambient: vec3f) -> vec3f {
    if frame.ray_tracing == 0u {
        return sky_radiance(direction);
    }
    return traced_image(origin, direction, spread, ambient);
}

// The image behind, seen from a place that light was bent to.
fn background_at(position: vec3f, own_distance: f32, fallback: vec2f) -> vec3f {
    let clip = frame.view_proj * vec4f(position, 1.0);
    var uv = ndc_to_uv(clip.xy / max(clip.w, 1e-3));
    let texel = vec2i(uv * frame.size);
    let inside = all(uv >= vec2f(0.0)) && all(uv <= vec2f(1.0)) && clip.w > 0.0;
    // Things in front of the glass must not show up in it.
    if !inside || view_distance(textureLoad(depth_buffer, texel, 0)) < own_distance {
        uv = fallback;
    }
    return textureSampleLevel(background, linear_clamp, uv, 0.0).rgb;
}

@fragment
fn fragment(in: Varyings, @builtin(front_facing) front: bool) -> Output {
    let instance = instances[in.instance];
    let material = materials[in.material];
    let shows_front = front != ((instance.flags & MIRRORED) != 0u);
    var place: Place;
    place.position = frame.camera + in.offset;
    place.eye = normalize(in.offset);
    let finer = frame.size / frame.shown_size;
    place.position_dx = dpdx(in.offset) * finer.x;
    place.position_dy = dpdy(in.offset) * finer.y;
    place.uv_dx = dpdx(in.uv) * finer.x;
    place.uv_dy = dpdy(in.uv) * finer.y;
    if !shows_front && (material.flags & TWO_SIDED) == 0u {
        discard;
    }
    let side = select(-1.0, 1.0, shows_front);
    place.local = in.local;
    place.uv = in.uv;
    place.normal = normalize(in.normal) * side;
    place.local_normal = normalize(in.local_normal) * side;
    let level = in.tangent.xyz - place.normal * dot(in.tangent.xyz, place.normal);
    place.tangent = vec4f(normalize(level + vec3f(1e-9, 0.0, 0.0)), in.tangent.w * side);
    let local_level = in.local_tangent.xyz - place.local_normal * dot(in.local_tangent.xyz, place.local_normal);
    place.local_tangent = vec4f(normalize(local_level + vec3f(1e-9, 0.0, 0.0)), in.local_tangent.w * side);
    place.color = in.color;
    place.seed = instance.seed;
    place.time = frame.time;
    place.parameters = material.parameters;
    let s = material_surface(place, instance, material);
    let seen = look_through(s, material, vec2i(in.clip.xy));
    return output(seen);
}

fn look_through(surface: Surface, material: Material, pixel: vec2i) -> Seen {
    var s = surface;
    let uv = pixel_uv(pixel);
    let to_camera = frame.camera - s.position;
    let distance = length(to_camera);
    let view = to_camera / distance;
    // Normal maps may turn surfaces away from the camera, but never fully.
    s.normal = normalize(s.normal + view * max(0.02 - dot(s.normal, view), 0.0));
    let own_distance = dot(-to_camera, frame.forward);
    let behind = view_distance(textureLoad(depth_buffer, pixel, 0));
    let thickness = max(behind - own_distance, 0.0) * distance / own_distance;

    var clear: vec3f;
    if material.absorption > 0.0 {
        // Colour builds up with the way through it.
        clear = pow(max(s.color, vec3f(1e-3)), vec3f(min(thickness / material.absorption, 50.0)));
    } else {
        clear = mix(vec3f(1.0), s.color, s.opacity);
    }
    clear *= 1.0 - s.opacity;

    var ambient = sky_irradiance(s.normal) / PI;
    if frame.ray_tracing != 0u && behind < 1e6 {
        // What lights the things behind lights this as well.
        ambient = textureSampleLevel(bounced_light, linear_clamp, uv, 0.0).rgb;
    }
    // Only the share that is not clear scatters light like other surfaces.
    let murk = 1.0 - (clear.x + clear.y + clear.z) / 3.0;
    let mirror_color = s.color;
    s.color *= select(murk, 1.0, s.metallic > 0.5);
    var light = s.emissive;
    let noise = dither(pixel);
    light += reflect_light(s, view, frame.sun_direction, frame.sun_angle) * sky_light.sun.rgb
        * sunlight(s.position, faceForward(s.normal, -frame.sun_direction, s.normal), own_distance, noise);
    for (var i = 0u; i < frame.light_count; i++) {
        let lamp = lights[i];
        let offset = lamp.position - s.position;
        let far = length(offset);
        let direction = offset / far;
        let arriving = lamp_light(lamp, direction, far);
        if any(arriving > vec3f(0.0)) && dot(s.normal, direction) > 0.0 {
            light += reflect_light(s, view, direction, 2.0 * lamp.size / far) * arriving
                * lamp_visibility(lamp, s.position + s.normal * 0.5, pixel);
        }
    }

    let n_v = saturate(dot(s.normal, view));
    let table = textureSampleLevel(brdf_table, linear_clamp, vec2f(n_v, s.roughness), 0.0).xy;
    let mirrored = mix(vec3f(0.04), mirror_color, s.metallic) * table.x + table.y;
    var reflection = ambient;
    if s.roughness < 0.65 {
        let direction = reflect(-view, s.normal);
        let image = mirror_image(s.position + s.normal * 0.5, direction, s.roughness * s.roughness, ambient);
        reflection = mix(image, ambient, smoothstep(0.35, 0.65, s.roughness));
    }
    light += ambient * albedo(s) + reflection * mirrored;
    clear *= 1.0 - mirrored;

    let haze = fog_in_view(uv, -view, distance, vec3f(0.0));
    light = light * haze.a + haze.rgb * (1.0 - clear);

    if material.refraction != 1.0 {
        let bent = refract(-view, s.normal, 1.0 / max(material.refraction, 1.0));
        let way = min(thickness, 300.0);
        let blur = s.roughness * s.roughness * way * 0.5;
        var image = vec3f(0.0);
        if blur < 0.2 {
            image = background_at(s.position + bent * way, own_distance, uv);
        } else {
            // Frosted glass.
            let across = tangents(bent);
            for (var i = 0u; i < 12u; i++) {
                let shift = disc_point(i, 12u, noise * 2.0 * PI) * blur;
                let position = s.position + bent * way + across[0] * shift.x + across[1] * shift.y;
                image += background_at(position, own_distance, uv) / 12.0;
            }
        }
        light += image * clear;
        clear = vec3f(0.0);
    }
    return Seen(min(light, vec3f(1000.0)), clear, 0.0);
}
