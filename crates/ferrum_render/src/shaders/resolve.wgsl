// Finds out what is visible at every pixel and describes it in a few textures
// that the lighting reads later.

@group(1) @binding(0) var<storage, read> visible: array<vec2u>;
@group(1) @binding(1) var triangles: texture_2d<u32>;

const NOTHING = 0xffffffffu;

struct GBuffer {
    // Base colour; metallic.
    @location(0) color: vec4f,
    // Octahedral normal; roughness; occlusion.
    @location(1) normal: vec4f,
    // Offset from last frame's position on screen; distance back then; share
    // of light that shines through.
    @location(2) motion: vec4f,
    // Light given off; how far off the surface rays should start.
    @location(3) emissive: vec4f,
}

@vertex
fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

// Where a ray from the camera meets the plane of a triangle, as shares of its
// second and third corner. Corners are given relative to the camera.
fn meet(ray: vec3f, a: vec3f, ab: vec3f, ac: vec3f) -> vec2f {
    let p = cross(ray, ac);
    let scale = 1.0 / dot(ab, p);
    return vec2f(-dot(a, p), -dot(ray, cross(a, ab))) * scale;
}

@fragment
fn fragment(@builtin(position) at: vec4f) -> GBuffer {
    let pixel = vec2i(at.xy);
    let id = textureLoad(triangles, pixel, 0).x;
    var out: GBuffer;
    if id == NOTHING {
        return out;
    }
    let entry = visible[id >> 7u];
    let instance = instances[entry.x];
    let cluster = clusters[entry.y];
    let triangle = id & 127u;
    let numbers = vec3u(
        cluster_corner(cluster, triangle, 0u),
        cluster_corner(cluster, triangle, 1u),
        cluster_corner(cluster, triangle, 2u),
    );
    let rest = array(
        vertices[instance.first_vertex + numbers.x],
        vertices[instance.first_vertex + numbers.y],
        vertices[instance.first_vertex + numbers.z],
    );
    var a = rest[0];
    var b = rest[1];
    var c = rest[2];
    var before = array(a.position, b.position, c.position);
    if (instance.flags & DEFORMED) != 0u {
        a = bent(instance, numbers.x, rest[0]);
        b = bent(instance, numbers.y, rest[1]);
        c = bent(instance, numbers.z, rest[2]);
        before[0] = bent_point_before(instance, numbers.x, before[0]);
        before[1] = bent_point_before(instance, numbers.y, before[1]);
        before[2] = bent_point_before(instance, numbers.z, before[2]);
    }
    let slot = slots[instance.first_slot + cluster.section];
    let material = materials[slot.material];
    let pa = placed(instance, material, a.position) - frame.camera;
    let ab = placed(instance, material, b.position) - frame.camera - pa;
    let ac = placed(instance, material, c.position) - frame.camera - pa;

    let uv = pixel_uv(pixel);
    var at_pixel = clamp(meet(view_ray(uv), pa, ab, ac), vec2f(0.0), vec2f(1.0));
    // Textures are as sharp as the finished image can show.
    let to_right = meet(view_ray(uv + vec2f(1.0 / frame.shown_size.x, 0.0)), pa, ab, ac) - at_pixel;
    let below = meet(view_ray(uv + vec2f(0.0, 1.0 / frame.shown_size.y)), pa, ab, ac) - at_pixel;
    let w = vec3f(1.0 - at_pixel.x - at_pixel.y, at_pixel);

    var place: Place;
    place.position = frame.camera + pa + ab * w.y + ac * w.z;
    place.eye = normalize(place.position - frame.camera);
    place.position_dx = ab * to_right.x + ac * to_right.y;
    place.position_dy = ab * below.x + ac * below.y;
    let local = a.position * w.x + b.position * w.y + c.position * w.z;
    let axes = transpose(mat3x3f(instance.model[0].xyz, instance.model[1].xyz, instance.model[2].xyz));
    let scale = vec3f(length(axes[0]), length(axes[1]), length(axes[2]));
    place.carved = slot.carved == 1u;
    place.local = on_object(local, scale, place.carved);
    place.uv = a.uv * w.x + b.uv * w.y + c.uv * w.z;
    place.uv_dx = (b.uv - a.uv) * to_right.x + (c.uv - a.uv) * to_right.y;
    place.uv_dy = (b.uv - a.uv) * below.x + (c.uv - a.uv) * below.y;
    let na = unpack_unit(a.normal);
    let nb = unpack_unit(b.normal);
    let nc = unpack_unit(c.normal);
    place.local_normal = normalize(na * w.x + nb * w.y + nc * w.z);
    var normal = normalize(instance.normal * place.local_normal);
    let mirrored = (instance.flags & MIRRORED) != 0u;
    let facing = select(1.0, -1.0, mirrored) * dot(cross(ab, ac), pa);
    let side = select(1.0, -1.0, facing > 0.0 && !is_leaf(material));
    normal *= side;
    place.local_normal *= side;
    // Distant and dense meshes bend a lot within one pixel.
    let bend_x = (nb - na) * to_right.x + (nc - na) * to_right.y;
    let bend_y = (nb - na) * below.x + (nc - na) * below.y;
    place.normal = normal;
    let ta = unpack_unit(a.tangent & 0xfffeffffu);
    let tb = unpack_unit(b.tangent & 0xfffeffffu);
    let tc = unpack_unit(c.tangent & 0xfffeffffu);
    let along = vec4f(ta * w.x + tb * w.y + tc * w.z, 0.0) * instance.model;
    let flipped = select(1.0, -1.0, (a.tangent & 0x10000u) != 0u) * side * select(1.0, -1.0, mirrored);
    place.tangent = vec4f(normalize(along - normal * dot(along, normal) + vec3f(1e-9, 0.0, 0.0)), flipped);
    place.color = unpack4x8unorm(a.color) * w.x + unpack4x8unorm(b.color) * w.y + unpack4x8unorm(c.color) * w.z;
    place.seed = instance.seed;
    place.time = frame.time;
    place.parameters = material.parameters;
    if (instance.flags & DEFORMED) != 0u {
        at_rest(&place, rest[0], rest[1], rest[2], w, scale, side);
    }

    var s = material_surface(place, instance, material);
    if is_leaf(material) {
        // Rays only know plants nearby (see fields.rs). For others this is about
        // how much of the sky their own leaves hide.
        let unknown = smoothstep(8000.0, 12000.0, distance(place.position, frame.camera));
        s.occlusion *= mix(1.0, 0.55, select(1.0, unknown, frame.ray_tracing == 1u));
    }
    let variance = min(0.5 * (dot(bend_x, bend_x) + dot(bend_y, bend_y)), 0.18);
    let width = s.roughness * s.roughness;
    let roughness = sqrt(sqrt(saturate(width * width + variance)));

    let before_a = placed_before(instance, material, before[0]);
    let before_b = placed_before(instance, material, before[1]);
    let before_c = placed_before(instance, material, before[2]);
    let now = (frame.steady_view_proj * vec4f(place.position, 1.0)).xyw;
    let then = (frame.previous_view_proj * vec4f(before_a * w.x + before_b * w.y + before_c * w.z, 1.0)).xyw;

    out.color = vec4f(s.color, s.metallic);
    out.normal = vec4f(encode_normal(s.normal), roughness, s.occlusion);
    // The last channel carries two numbers: how much light shines through, and
    // (in whole steps of one sixteenth) how much wraps around the terminator.
    out.motion = vec4f(
        ndc_to_uv(now.xy / now.z) - ndc_to_uv(then.xy / then.z),
        then.z,
        min(s.thin, 0.999) + floor(min(s.wrap, 0.999) * 16.0),
    );
    // Rays meet other triangles than the camera, and must not start below them.
    let gap = 0.1 + (cluster.error + instance.ray_error) * instance.scale * 1.5;
    out.emissive = vec4f(s.emissive, gap);
    if frame.debug_view >= 8u {
        // Clusters or triangles, each in a colour that differs from its neighbours'.
        let number = select(id, entry.y * 31u + entry.x, frame.debug_view == 8u);
        let mixed = number * 2654435761u;
        out.color = vec4f(vec3f(vec3u(mixed, mixed >> 8u, mixed >> 16u) & vec3u(255u)) / 255.0 * 0.8 + 0.1, 0.0);
    }
    return out;
}
