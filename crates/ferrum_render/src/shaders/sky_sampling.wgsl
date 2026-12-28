// Reads what sky.wgsl computed. The shader that includes this file declares
// `sky_view` and, for the irradiance, `sky_light`.

const SKY_SIZE = vec2f(192.0, 128.0);

// The sky is symmetric around the sun, so half a turn is enough. Rows are
// packed towards the horizon, where the colour changes fastest.
fn sky_coordinates(direction: vec3f) -> vec2f {
    let elevation = asin(clamp(direction.z, -1.0, 1.0)) / (PI / 2.0);
    let v = 0.5 - 0.5 * sign(elevation) * sqrt(abs(elevation));
    let heading = normalize(direction.xy + vec2f(1e-6, 0.0));
    let sun = normalize(frame.sun_direction.xy + vec2f(1e-6, 0.0));
    let u = acos(clamp(dot(heading, sun), -1.0, 1.0)) / PI;
    return (vec2f(u, v) * (SKY_SIZE - 1.0) + 0.5) / SKY_SIZE;
}

fn sky_radiance(direction: vec3f) -> vec3f {
    let air = textureSampleLevel(sky_view, linear_clamp, sky_coordinates(direction), 0.0).rgb;
    // Omega Protocol: the whole sky dome is graded to radioactive crimson.
    // frame.crimson gates it, so the normal sky is untouched.
    let lum = max(dot(air, vec3f(0.2126, 0.7152, 0.0722)), 1e-4);
    return mix(air, vec3f(1.0, 0.30, 0.14) * (lum * 2.0 + 0.45), 0.85 * frame.crimson);
}

fn sh_basis(n: vec3f) -> array<f32, 9> {
    return array(
        0.282095,
        0.488603 * n.y, 0.488603 * n.z, 0.488603 * n.x,
        1.092548 * n.x * n.y, 1.092548 * n.y * n.z, 0.315392 * (3.0 * n.z * n.z - 1.0),
        1.092548 * n.x * n.z, 0.546274 * (n.x * n.x - n.y * n.y),
    );
}
