// How much light reaches a place. The shader that includes this file declares
// `sky_view`, `sky_light`, `shadow_map` and `shadow_sampler`.

const SHADOW_SIZE = 2048.0;

// Share of the sun's disc that is visible. Shadows get softer with distance
// from whatever casts them.
fn sunlight(position: vec3f, normal: vec3f, distance: f32, noise: f32) -> f32 {
    var i = 0u;
    // The change between cascades is dithered instead of a hard line.
    while i < 3u && distance * (1.0 + 0.1 * noise) > frame.cascades[i].far {
        i++;
    }
    let cascade = frame.cascades[i];
    if distance > cascade.far {
        return 1.0;
    }
    let cosine = saturate(dot(normal, frame.sun_direction));
    let slope = sqrt(1.0 - cosine * cosine);
    let turn = noise * 2.0 * PI;
    let extent = cascade.texel * SHADOW_SIZE;
    let half_angle = max(frame.sun_angle * 0.5, 0.001);

    // How far away are the things that cast a shadow here?
    let start = cascade.view_proj * vec4f(position + normal * cascade.texel * (0.5 + slope), 1.0);
    let search = max(half_angle * 2000.0, cascade.texel * 3.0);
    var gaps = 0.0;
    var blockers = 0.0;
    for (var k = 0u; k < 12u; k++) {
        let offset = disc_point(k, 12u, turn) * search;
        let texel = vec2i((ndc_to_uv(start.xy) + offset / extent) * SHADOW_SIZE);
        let gap = (start.z - textureLoad(shadow_map, texel, i, 0)) * cascade.depth_range;
        if gap > length(offset) * slope / max(cosine, 0.1) {
            gaps += gap;
            blockers += 1.0;
        }
    }
    if blockers == 0.0 {
        return 1.0;
    }

    // Never sharper than two texels, or their corners would show along edges.
    let radius = clamp(gaps / blockers * half_angle, cascade.texel * 2.0, search);
    // Keeping this far off the surface stops it from shadowing itself.
    let lift = normal * (cascade.texel * 0.5 + (radius + cascade.texel) * slope);
    let end = cascade.view_proj * vec4f(position + lift, 1.0);
    var visible = 0.0;
    for (var k = 0u; k < 16u; k++) {
        let uv = ndc_to_uv(end.xy) + disc_point(k, 16u, turn) * radius / extent;
        visible += textureSampleCompareLevel(shadow_map, shadow_sampler, uv, i, end.z) / 16.0;
    }
    return mix(visible, 1.0, saturate((distance / frame.cascades[3].far - 0.9) * 10.0));
}

// Aims at random spots on the lamp, which gives soft shadows once averaged.
fn lamp_visibility(lamp: Lamp, position: vec3f, pixel: vec2i) -> f32 {
    const RAYS = 2u;
    let side = tangents(normalize(lamp.position - position));
    let angle = dither(pixel) * 2.0 * PI;
    let share = dither(pixel + vec2i(37, 17));
    var visible = 0.0;
    for (var i = 0u; i < RAYS; i++) {
        let turn = angle + f32(i) * PI;
        let out = sqrt(fract(share + f32(i) / f32(RAYS))) * lamp.size;
        let offset = lamp.position + (side[0] * cos(turn) + side[1] * sin(turn)) * out - position;
        let distance = length(offset);
        visible += select(1.0, 0.0, occluded(position, offset / distance, distance)) / f32(RAYS);
    }
    return visible;
}

fn sky_irradiance(normal: vec3f) -> vec3f {
    var basis = sh_basis(normal);
    var sum = vec3f(0.0);
    for (var k = 0u; k < 9u; k++) {
        sum += sky_light.irradiance[k].rgb * basis[k];
    }
    return max(sum, vec3f(0.0));
}

// Share of light that fog sends into a direction, when `cosine` is that of the
// angle by which it is turned off its way (Henyey-Greenstein).
fn scattering(cosine: f32) -> f32 {
    let g = frame.fog_spread;
    return (1.0 - g * g) / (4.0 * PI * pow(1.0 + g * g - 2.0 * g * cosine, 1.5));
}

fn sun_in_fog(direction: vec3f) -> vec3f {
    return sky_light.sun.rgb * frame.sun_haze * scattering(dot(direction, frame.sun_direction));
}

// What fog adds on a way that starts at this height, and the share of light
// that makes it through. `far` is how far away the end of the way is.
fn fog(height: f32, direction: vec3f, way: f32, far: f32) -> vec4f {
    let falloff = frame.fog_falloff * 1e-3;
    let density = frame.fog_density * 1e-3 * exp(-falloff * height);
    let climb = falloff * direction.z * way;
    let average = select((1.0 - exp(-climb)) / climb, 1.0 - climb * 0.5, abs(climb) < 1e-3);
    // Fog close by glows in the light of the sun and the whole sky. Only over
    // kilometres does it take the colour of the horizon.
    let horizon = normalize(vec3f(direction.xy, max(direction.z, 0.02)));
    let glow = sky_irradiance(vec3f(0.0, 0.0, 1.0)) / PI + sun_in_fog(direction);
    let colour = mix(sky_radiance(horizon), glow, exp(-far / 150000.0));
    let clear = exp(-density * way * average);
    return vec4f(colour * (1.0 - clear), clear);
}
