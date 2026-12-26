// Microfacet reflection: GGX distribution, Smith masking, Schlick Fresnel.

struct Surface {
    position: vec3f,
    normal: vec3f,
    color: vec3f,
    metallic: f32,
    roughness: f32,
    emissive: vec3f,
    opacity: f32,
    // Less ambient light gets into small hollows.
    occlusion: f32,
    // Brightness of a side that faces away from the light, compared to the other.
    thin: f32,
    // How much light wraps around the edge of the terminator. Skin has some.
    wrap: f32,
}

fn reflectance(s: Surface) -> vec3f {
    return mix(vec3f(0.04), s.color, s.metallic);
}

// Leaves keep each other from shining at low angles. Their normals follow the
// whole plant and know nothing about that.
fn gloss(s: Surface) -> f32 {
    return 1.0 - 0.8 * saturate(s.thin * 4.0);
}

fn albedo(s: Surface) -> vec3f {
    return s.color * (1.0 - s.metallic);
}

fn masking(n_v: f32, n_l: f32, a2: f32) -> f32 {
    let v = n_l * sqrt(n_v * n_v * (1.0 - a2) + a2);
    let l = n_v * sqrt(n_l * n_l * (1.0 - a2) + a2);
    return 0.5 / max(v + l, 1e-5);
}

// Light reflected towards `view` from a light of unit strength. A light with a
// visible size blurs its own highlight, which `light_angle` accounts for.
fn reflect_light(s: Surface, view: vec3f, light: vec3f, light_angle: f32) -> vec3f {
    let raw = dot(s.normal, light);
    // Skin lets light wrap around the edge of the terminator instead of cutting
    // it flat, so a cheek facing away still carries a little of the sun.
    let n_l = select(raw, (raw + s.wrap) / (1.0 + s.wrap), s.wrap > 0.0);
    if n_l <= 0.0 {
        // Leaves glow when the light is behind them.
        return albedo(s) * s.thin * -n_l / PI;
    }
    let n_v = max(dot(s.normal, view), 1e-3);
    let half_way = normalize(view + light);
    let n_h = saturate(dot(s.normal, half_way));
    let a = max(s.roughness * s.roughness, max(light_angle * 0.5, 0.002));
    let a2 = a * a;
    let d = n_h * n_h * (a2 - 1.0) + 1.0;
    let f = reflectance(s) + (1.0 - reflectance(s)) * pow(1.0 - saturate(dot(view, half_way)), 5.0);
    let specular = f * masking(n_v, n_l, a2) * a2 / (PI * d * d) * gloss(s);
    return (albedo(s) * (1.0 - f) / PI + specular) * n_l;
}

// What arrives of a lamp's light, which lies in this direction: inverse square,
// measured at one metre, and brought smoothly to zero at the lamp's radius and
// at the edge of its cone.
fn lamp_light(lamp: Lamp, direction: vec3f, distance: f32) -> vec3f {
    let edge = saturate(1.0 - pow(distance / lamp.radius, 4.0));
    let cone = saturate(lamp.edge - dot(lamp.axis, direction));
    return lamp.color * (edge * edge * cone * cone * 1e4 / max(distance * distance, 100.0));
}
