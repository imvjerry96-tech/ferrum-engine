// What a material looks like at one place. Used for what the camera sees and
// for everything rays hit, so that both always agree.

// A place on a surface. The `_dx` and `_dy` say how much things change from one
// pixel to the next, which picks the right size of a picture.
struct Place {
    position: vec3f,
    position_dx: vec3f,
    position_dy: vec3f,
    // Which way the camera looks at it, or zero if a ray came along here.
    eye: vec3f,
    // The same in the space of the object, stretched by its scale.
    local: vec3f,
    // The surface already has the shape that pictures show. They stick to it.
    carved: bool,
    uv: vec2f,
    uv_dx: vec2f,
    uv_dy: vec2f,
    normal: vec3f,
    local_normal: vec3f,
    tangent: vec4f,
    local_tangent: vec4f,
    color: vec4f,
    // Different for every object, from 0 to 1.
    seed: f32,
    time: f32,
    parameters: array<vec4f, 2>,
}

// Area of a pixel covered by lines of the given width around whole numbers.
fn line_coverage(x: vec2f, pixel: vec2f, width: f32) -> vec2f {
    let size = max(pixel, vec2f(1e-4));
    let high = x + (width + size) * 0.5;
    let low = high - size;
    let filled = floor(high) * width + min(fract(high), vec2f(width))
        - floor(low) * width - min(fract(low), vec2f(width));
    return saturate(filled / size);
}

// The two axes of a picture laid on a surface that faces along `axis`.
fn flat_uv(p: vec3f, axis: u32, side: f32) -> vec2f {
    switch axis {
        case 0u: { return vec2f(-p.y * side, -p.z); }
        case 1u: { return vec2f(p.x * side, -p.z); }
        default: { return vec2f(p.y, -p.x * side); }
    }
}

fn axis_normal(axis: u32, side: f32, n: vec3f) -> vec3f {
    switch axis {
        case 0u: { return vec3f(n.z * side, -n.x * side, n.y); }
        case 1u: { return vec3f(n.x * side, n.z * side, n.y); }
        default: { return vec3f(n.y * side, n.x, n.z * side); }
    }
}

// Rougher where the normals of a picture were averaged away (Toksvig).
// `length_` is that of the average.
fn widen(roughness: f32, length_: f32) -> f32 {
    let variance = min((1.0 - length_) / max(length_, 0.1), 0.18);
    let a = roughness * roughness;
    return sqrt(sqrt(saturate(a * a + 2.0 * variance)));
}

// Smooth random numbers from 0 to 1.
fn value_noise(p: vec3f) -> f32 {
    let cell = vec3i(floor(p));
    let f = fract(p);
    let ease = f * f * (3.0 - 2.0 * f);
    var corners: array<f32, 8>;
    for (var i = 0u; i < 8u; i++) {
        let c = vec3u(cell + vec3i(vec3u(i & 1u, (i >> 1u) & 1u, i >> 2u)));
        var h = c.x * 0x9e3779b1u ^ c.y * 0x85ebca77u ^ c.z * 0x27d4eb2fu;
        h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
        corners[i] = f32((h ^ (h >> 12u)) >> 8u) / 16777216.0;
    }
    let x = mix(vec4f(corners[0], corners[2], corners[4], corners[6]),
        vec4f(corners[1], corners[3], corners[5], corners[7]), ease.x);
    let y = mix(x.xz, x.yw, ease.y);
    return mix(y.x, y.y, ease.z);
}

// Patches a few metres wide, lighter or darker and greener or browner.
fn patches(p: vec3f, strength: f32) -> vec3f {
    let light = value_noise(p / 330.0) * 0.4 + value_noise(p / 1130.0 + 9.0) * 0.6 - 0.5;
    let warm = value_noise(p / 790.0 + 31.0) - 0.5;
    return max(vec3f(1.0 + light) + vec3f(0.5, 0.0, -0.35) * warm, vec3f(0.0)) * strength + 1.0 - strength;
}

// The direction that a picture gives to a place. Only two numbers are stored.
fn bump(texture: u32, uv: vec2f, dx: vec2f, dy: vec2f) -> vec3f {
    let xy = picture(texture, uv, dx, dy, vec4f(0.5)).xy * 2.0 - 1.0;
    return vec3f(xy, sqrt(saturate(1.0 - dot(xy, xy))));
}

// Follows a line of sight into the hollows of a picture, after Tatarchuk,
// "Practical Parallax Occlusion Mapping" (2006). `along` is how far it moves
// over the picture until it reaches the lowest place there can be.
fn look_into(texture: u32, uv: vec2f, dx: vec2f, dy: vec2f, along: vec2f) -> vec2f {
    // In pixels on the screen. What is far away needs no depth.
    let reach = length(along) / max(max(length(dx), length(dy)), 1e-9);
    if reach < 1.0 {
        return uv;
    }
    let way = along * smoothstep(1.0, 3.0, reach);
    let step = 1.0 / ceil(clamp(reach * 0.5, 6.0, 24.0));
    // How far the line is above what the picture shows.
    var above = 1.0 - picture(texture, uv, dx, dy, vec4f(1.0)).x;
    for (var t = step; t < 1.0 + step * 0.5; t += step) {
        let gap = 1.0 - picture(texture, uv + way * t, dx, dy, vec4f(1.0)).x - t;
        if gap <= 0.0 {
            // Somewhere since the last step. Halving finds steep sides, too.
            var ends = vec4f(t - step, above, t, gap);
            for (var i = 0u; i < 4u; i++) {
                let middle = (ends.x + ends.z) * 0.5;
                let there = 1.0 - picture(texture, uv + way * middle, dx, dy, vec4f(1.0)).x - middle;
                ends = select(vec4f(middle, there, ends.zw), vec4f(ends.xy, middle, there), there <= 0.0);
            }
            return uv + way * mix(ends.x, ends.z, ends.y / max(ends.y - ends.w, 1e-6));
        }
        above = gap;
    }
    return uv + way;
}

fn is_deep(place: Place, material: Material) -> bool {
    return !place.carved && material.relief > 0.0 && material.heights != NO_PICTURE && any(place.eye != vec3f(0.0));
}

// Where pictures that are laid over the object start: at the lower corner of a
// cube, or at the origin of a model with a relief that has to fit.
fn on_object(local: vec3f, scale: vec3f, carved: bool) -> vec3f {
    return select(local * scale + scale * 50.0, local, carved);
}

fn single_surface(place: Place, instance: Instance, material: Material) -> Surface {
    var s: Surface;
    s.position = place.position;
    s.normal = place.normal;
    s.metallic = material.metallic;
    s.roughness = material.roughness;
    s.thin = material.thin;
    s.wrap = material.wrap;
    s.occlusion = 1.0;
    if (material.flags & PLAIN) != 0u {
        s.metallic = instance.metallic;
        s.roughness = instance.roughness;
    }
    var color = material.color * place.color * vec4f(instance.color, 1.0);
    var emissive = material.emissive;

    if (material.flags & WORLD_MAPPING) != 0u {
        // Laid over the world, or over the object if that moves.
        let moves = place.carved || (instance.flags & MOVES) != 0u;
        let p = select(place.position, place.local, moves) * material.uv_scale.x;
        let shape = select(place.normal, place.local_normal, moves);
        let axes = own_axes(instance);
        let dx = select(place.position_dx, place.position_dx * axes, moves) * material.uv_scale.x;
        let dy = select(place.position_dy, place.position_dy * axes, moves) * material.uv_scale.x;
        let eye = select(place.eye, place.eye * axes, moves);
        var weights = pow(abs(shape), vec3f(8.0));
        weights /= weights.x + weights.y + weights.z;
        var picked = vec4f(0.0);
        var packed = vec4f(0.0);
        var glow = vec3f(0.0);
        var bumps = vec3f(0.0);
        var share = 0.0;
        for (var axis = 0u; axis < 3u; axis++) {
            let weight = weights[axis];
            if weight < 0.02 {
                continue;
            }
            share += weight;
            let side = select(-1.0, 1.0, shape[axis] >= 0.0);
            var uv = flat_uv(p, axis, side);
            let uv_dx = flat_uv(dx, axis, side);
            let uv_dy = flat_uv(dy, axis, side);
            if is_deep(place, material) {
                let slope = abs(shape[axis]) / max(-dot(eye, shape), 0.15);
                uv = look_into(material.heights, uv, uv_dx, uv_dy, flat_uv(eye, axis, side) * slope * material.relief);
            }
            picked += picture(material.textures.x, uv, uv_dx, uv_dy, material.average_color) * weight;
            packed += picture(material.textures.z, uv, uv_dx, uv_dy, material.average_surface) * weight;
            glow += picture(material.textures.w, uv, uv_dx, uv_dy, material.average_emissive).rgb * weight;
            if material.textures.y != NO_PICTURE {
                let xy = bump(material.textures.y, uv, uv_dx, uv_dy).xy * material.normal_strength;
                // Added to the real normal, so that round shapes stay round.
                bumps += axis_normal(axis, side, vec3f(xy, 0.0)) * weight;
            }
        }
        color *= picked / share;
        packed /= share;
        emissive *= glow / share;
        s.occlusion = packed.x;
        s.roughness *= packed.y;
        s.metallic *= packed.z;
        if material.textures.y != NO_PICTURE {
            var n = normalize(shape + bumps / share);
            if (instance.flags & DEFORMED) != 0u {
                // From the mesh as modelled to the same place as it is bent now.
                let rest = place.local_tangent;
                let across = cross(place.normal, place.tangent.xyz) * place.tangent.w;
                let side = dot(n, cross(place.local_normal, rest.xyz) * rest.w);
                n = place.tangent.xyz * dot(n, rest.xyz) + across * side + place.normal * dot(n, place.local_normal);
                n = normalize(n);
            } else if moves {
                n = normalize(instance.normal * n);
            }
            s.normal = n;
            s.roughness = widen(s.roughness, packed.w);
        }
    } else {
        var uv = place.uv * material.uv_scale;
        let dx = place.uv_dx * material.uv_scale;
        let dy = place.uv_dy * material.uv_scale;
        if is_deep(place, material) {
            // Which way on the surface the two numbers of `uv` grow, and how fast.
            let r1 = cross(place.position_dy, place.normal);
            let r2 = cross(place.normal, place.position_dx);
            let scale = 1.0 / dot(place.position_dx, r1);
            let along_u = (r1 * dx.x + r2 * dy.x) * scale;
            let along_v = (r1 * dx.y + r2 * dy.y) * scale;
            let way = place.eye / max(-dot(place.eye, place.normal), 0.15) + place.normal;
            let depth = material.relief / max(length(along_u), 1e-6);
            uv = look_into(material.heights, uv, dx, dy, vec2f(dot(way, along_u), dot(way, along_v)) * depth);
        }
        color *= picture(material.textures.x, uv, dx, dy, material.average_color);
        let packed = picture(material.textures.z, uv, dx, dy, material.average_surface);
        s.occlusion = packed.x;
        s.roughness *= packed.y;
        s.metallic *= packed.z;
        emissive *= picture(material.textures.w, uv, dx, dy, material.average_emissive).rgb;
        if material.textures.y != NO_PICTURE {
            let way = bump(material.textures.y, uv, dx, dy);
            let across = cross(place.normal, place.tangent.xyz) * place.tangent.w;
            let xy = way.xy * material.normal_strength;
            s.normal = normalize(place.tangent.xyz * xy.x + across * xy.y + place.normal * max(way.z, 0.05));
            s.roughness = widen(s.roughness, packed.w);
        }
    }

    if material.variation > 0.0 {
        let p = select(place.position, place.local, place.carved || (instance.flags & MOVES) != 0u);
        color = vec4f(color.rgb * patches(p, material.variation), color.a);
    }
    if (instance.flags & (GRID_WORLD | GRID_OBJECT)) != 0u {
        color = vec4f(color.rgb * grid(place, instance), color.a);
    }
    s.color = color.rgb;
    s.opacity = color.a;
    s.emissive = emissive + color.rgb * instance.emissive;
    return s;
}

// How high a material stands out at a place, from 0 to 1.
fn layer_height(place: Place, material: Material) -> f32 {
    if material.heights == NO_PICTURE {
        return 0.5;
    }
    let n = abs(place.normal);
    let axis = select(select(1u, 0u, n.x > n.y), 2u, n.z >= max(n.x, n.y));
    let side = select(-1.0, 1.0, place.normal[axis] >= 0.0);
    let scale = material.uv_scale.x;
    let dx = flat_uv(place.position_dx * scale, axis, side);
    let dy = flat_uv(place.position_dy * scale, axis, side);
    return picture(material.heights, flat_uv(place.position * scale, axis, side), dx, dy, vec4f(0.5)).x;
}

// Ground made of several materials. Where two meet, the one that stands out
// more covers the other, so that grass grows between stones.
fn layered_surface(place_: Place, instance: Instance, material: Material) -> Surface {
    var place = place_;
    let shape = picture(material.textures.z, place.uv, place.uv_dx, place.uv_dy, vec4f(0.5, 0.5, 1.0, 1.0));
    if material.textures.z != NO_PICTURE {
        let level = shape.xy * 2.0 - 1.0;
        let up = vec3f(level, sqrt(max(1.0 - dot(level, level), 0.01)));
        // Seen from below, as in a cave, the ground faces the other way.
        place.normal = normalize(instance.normal * up) * select(1.0, -1.0, dot(place.local_normal, up) < 0.0);
    }
    let first = picture(material.textures.x, place.uv, place.uv_dx, place.uv_dy, vec4f(1.0, 0.0, 0.0, 0.0));
    let second = picture(material.textures.y, place.uv, place.uv_dx, place.uv_dy, vec4f(0.0));
    var levels: array<f32, 8>;
    var highest = 0.0;
    for (var i = 0u; i < material.layer_count; i++) {
        let weight = select(second[i & 3u], first[i & 3u], i < 4u);
        if weight > 0.004 {
            let height = layer_height(place, materials[material.layers[i >> 2u][i & 3u]]);
            levels[i] = weight + height * 0.6 * saturate(weight * 5.0);
            highest = max(highest, levels[i]);
        }
    }
    var s: Surface;
    var normal = vec3f(0.0);
    var sum = 0.0;
    for (var i = 0u; i < material.layer_count; i++) {
        let share = levels[i] - highest + 0.2;
        if levels[i] == 0.0 || share <= 0.0 {
            continue;
        }
        let layer = materials[material.layers[i >> 2u][i & 3u]];
        var own = place;
        own.parameters = layer.parameters;
        let part = custom_surface(layer.shader, single_surface(own, instance, layer), own);
        sum += share;
        normal += part.normal * share;
        s.color += part.color * share;
        s.metallic += part.metallic * share;
        s.roughness += part.roughness * share;
        s.emissive += part.emissive * share;
        s.occlusion += part.occlusion * share;
        s.thin += part.thin * share;
        s.wrap += part.wrap * share;
    }
    sum = max(sum, 1e-4);
    s.position = place.position;
    s.normal = normalize(normal + place.normal * 1e-4);
    s.color *= material.color.rgb / sum;
    s.metallic /= sum;
    s.roughness /= sum;
    s.emissive /= sum;
    s.occlusion *= shape.z / sum;
    s.thin /= sum;
    s.wrap /= sum;
    s.opacity = 1.0;
    return s;
}

fn material_surface(place: Place, instance: Instance, material: Material) -> Surface {
    var s: Surface;
    if material.layer_count > 0u {
        s = layered_surface(place, instance, material);
    } else {
        s = single_surface(place, instance, material);
    }
    s = custom_surface(material.shader, s, place);
    s.roughness = clamp(s.roughness, 0.03, 1.0);
    return s;
}

// Lets patterns stick to skin: replaces what `place` knows about the object's
// own space with the mesh as it was before its joints moved.
fn at_rest(place: ptr<function, Place>, a: Vertex, b: Vertex, c: Vertex, w: vec3f, scale: vec3f, side: f32) {
    let normal = unpack_unit(a.normal) * w.x + unpack_unit(b.normal) * w.y + unpack_unit(c.normal) * w.z;
    let tangent = unpack_unit(a.tangent & 0xfffeffffu);
    let flipped = select(1.0, -1.0, (a.tangent & 0x10000u) != 0u);
    (*place).local = (a.position * w.x + b.position * w.y + c.position * w.z) * scale + scale * 50.0;
    (*place).local_normal = normalize(normal) * side;
    let n = (*place).local_normal;
    (*place).local_tangent = vec4f(normalize(tangent - n * dot(tangent, n) + vec3f(1e-9, 0.0, 0.0)), flipped * side);
}

// The directions of an object's axes. `v * axes` is a direction as the object sees it.
fn own_axes(instance: Instance) -> mat3x3f {
    let axes = transpose(mat3x3f(instance.model[0].xyz, instance.model[1].xyz, instance.model[2].xyz));
    return mat3x3f(normalize(axes[0]), normalize(axes[1]), normalize(axes[2]));
}

// Darker lines, one every metre and a stronger one every five.
fn grid(place: Place, instance: Instance) -> f32 {
    let turned = own_axes(instance);
    var p = place.local;
    if (instance.flags & GRID_WORLD) != 0u {
        // Lined up with the world, along the object's own axes.
        p = place.position * turned;
    }
    let meters = p / 100.0;
    let pixel = (abs(place.position_dx * turned) + abs(place.position_dy * turned)) / 100.0;
    let n = abs(place.local_normal);
    var x = meters.xy;
    var size = pixel.xy;
    if n.x > n.y && n.x > n.z {
        x = meters.yz;
        size = pixel.yz;
    } else if n.y > n.z {
        x = meters.xz;
        size = pixel.xz;
    }
    let fine = line_coverage(x, size, 0.02);
    let coarse = line_coverage(x / 5.0, size / 5.0, 0.012);
    return 1.0 - 0.55 * max(max(fine.x, fine.y) * 0.35, max(coarse.x, coarse.y) * 0.6);
}
