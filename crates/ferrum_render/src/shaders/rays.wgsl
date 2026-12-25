// Hardware ray tracing. The shader that includes this file declares `scene`.

const FIRST_HIT = 4u;
// Which rays an instance is visible to.
const SHADOW_RAYS = 1u;
const OTHER_RAYS = 2u;

// Only asked for triangles that may have holes or let light through.
fn is_solid(hit: RayIntersection) -> bool {
    let instance = instances[hit.instance_custom_data];
    let slot = slots[instance.first_slot + hit.geometry_index];
    let material = materials[slot.material];
    if (material.flags & TRANSLUCENT) != 0u {
        return false;
    }
    if (material.flags & MASKED) == 0u {
        return true;
    }
    let triangle = slot.first_index + hit.primitive_index * 3u;
    let a = vertices[instance.first_vertex + indices[triangle]].uv;
    let b = vertices[instance.first_vertex + indices[triangle + 1u]].uv;
    let c = vertices[instance.first_vertex + indices[triangle + 2u]].uv;
    let uv = (a + (b - a) * hit.barycentrics.x + (c - a) * hit.barycentrics.y) * material.uv_scale;
    let nothing = vec2f(0.0);
    return picture(material.textures.x, uv, nothing, nothing, material.average_color).a * material.color.a >= 0.5;
}

fn occluded(origin: vec3f, direction: vec3f, distance: f32) -> bool {
    var query: ray_query;
    rayQueryInitialize(&query, scene, RayDesc(FIRST_HIT, SHADOW_RAYS, 0.0, distance, origin, direction));
    while rayQueryProceed(&query) {
        if is_solid(rayQueryGetCandidateIntersection(&query)) {
            rayQueryConfirmIntersection(&query);
        }
    }
    return rayQueryGetCommittedIntersection(&query).kind != RAY_QUERY_INTERSECTION_NONE;
}

fn nearest_hit(origin: vec3f, direction: vec3f, distance: f32) -> RayIntersection {
    var query: ray_query;
    rayQueryInitialize(&query, scene, RayDesc(0u, OTHER_RAYS, 0.0, distance, origin, direction));
    while rayQueryProceed(&query) {
        if is_solid(rayQueryGetCandidateIntersection(&query)) {
            rayQueryConfirmIntersection(&query);
        }
    }
    return rayQueryGetCommittedIntersection(&query);
}

// The way a triangle faces, on the side where the ray came from.
fn hit_normal(hit: RayIntersection, direction: vec3f) -> vec3f {
    let instance = instances[hit.instance_custom_data];
    let triangle = slots[instance.first_slot + hit.geometry_index].first_index + hit.primitive_index * 3u;
    let numbers = vec3u(indices[triangle], indices[triangle + 1u], indices[triangle + 2u]);
    var a = vertices[instance.first_vertex + numbers.x].position;
    var b = vertices[instance.first_vertex + numbers.y].position;
    var c = vertices[instance.first_vertex + numbers.z].position;
    if (instance.flags & DEFORMED) != 0u {
        a = bent_point(instance, numbers.x, a);
        b = bent_point(instance, numbers.y, b);
        c = bent_point(instance, numbers.z, c);
    }
    let normal = normalize(instance.normal * cross(b - a, c - a));
    return faceForward(normal, direction, normal);
}

// What a ray has hit. `width` is the size of the area it stands for.
fn hit_surface(hit: RayIntersection, origin: vec3f, direction: vec3f, width: f32) -> Surface {
    let instance = instances[hit.instance_custom_data];
    let slot = slots[instance.first_slot + hit.geometry_index];
    let material = materials[slot.material];
    let triangle = slot.first_index + hit.primitive_index * 3u;
    let numbers = vec3u(indices[triangle], indices[triangle + 1u], indices[triangle + 2u]);
    let rest = array(
        vertices[instance.first_vertex + numbers.x],
        vertices[instance.first_vertex + numbers.y],
        vertices[instance.first_vertex + numbers.z],
    );
    var a = rest[0];
    var b = rest[1];
    var c = rest[2];
    if (instance.flags & DEFORMED) != 0u {
        a = bent(instance, numbers.x, rest[0]);
        b = bent(instance, numbers.y, rest[1]);
        c = bent(instance, numbers.z, rest[2]);
    }
    let w = vec3f(1.0 - hit.barycentrics.x - hit.barycentrics.y, hit.barycentrics);

    var place: Place;
    place.position = origin + direction * hit.t;
    let axes = transpose(mat3x3f(instance.model[0].xyz, instance.model[1].xyz, instance.model[2].xyz));
    let scale = vec3f(length(axes[0]), length(axes[1]), length(axes[2]));
    place.carved = slot.carved == 1u;
    place.local = on_object(a.position * w.x + b.position * w.y + c.position * w.z, scale, place.carved);
    place.local_normal =
        normalize(unpack_unit(a.normal) * w.x + unpack_unit(b.normal) * w.y + unpack_unit(c.normal) * w.z);
    let normal = normalize(instance.normal * place.local_normal);
    let side = select(1.0, -1.0, dot(normal, direction) > 0.0 && !is_leaf(material));
    place.normal = normal * side;
    place.local_normal *= side;
    let around = tangents(place.normal);
    place.position_dx = around[0] * width;
    place.position_dy = around[1] * width;
    place.uv = a.uv * w.x + b.uv * w.y + c.uv * w.z;
    let ab = vec4f(b.position - a.position, 0.0) * instance.model;
    let ac = vec4f(c.position - a.position, 0.0) * instance.model;
    let uv_ab = b.uv - a.uv;
    let uv_ac = c.uv - a.uv;
    let density = sqrt(abs(uv_ab.x * uv_ac.y - uv_ab.y * uv_ac.x) / max(length(cross(ab, ac)), 1e-6));
    place.uv_dx = vec2f(density * width, 0.0);
    place.uv_dy = vec2f(0.0, density * width);
    let along = vec4f(unpack_unit(a.tangent & 0xfffeffffu), 0.0) * instance.model;
    let mirrored = (instance.flags & MIRRORED) != 0u;
    let flipped = ((a.tangent & 0x10000u) != 0u) != mirrored;
    let level = along - place.normal * dot(along, place.normal) + vec3f(1e-9, 0.0, 0.0);
    place.tangent = vec4f(normalize(level), select(1.0, -1.0, flipped) * side);
    place.color = unpack4x8unorm(a.color) * w.x + unpack4x8unorm(b.color) * w.y + unpack4x8unorm(c.color) * w.z;
    place.seed = instance.seed;
    place.time = frame.time;
    place.parameters = material.parameters;
    if (instance.flags & DEFORMED) != 0u {
        at_rest(&place, rest[0], rest[1], rest[2], w, scale, side);
    }
    return material_surface(place, instance, material);
}
