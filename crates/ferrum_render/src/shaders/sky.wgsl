// Sky colour from first principles: sunlight scattered by air (Rayleigh), haze
// (Mie) and absorbed by ozone, with light that scatters more than once folded
// into a small table. The method is Hillaire's "A Scalable and Production Ready
// Sky and Atmosphere Rendering Technique" (2020); lengths here are kilometres.

const GROUND = 6360.0;
const TOP = 6460.0;
const TRANSMITTANCE_SIZE = vec2f(256.0, 64.0);
const SCATTERING_SIZE = vec2f(32.0, 32.0);

struct Air {
    rayleigh: vec3f,
    mie: f32,
    extinction: vec3f,
}

fn air_at(height: f32) -> Air {
    let rayleigh = vec3f(5.802e-3, 13.558e-3, 33.1e-3) * exp(-height / 8.0);
    let haze = exp(-height / 1.2);
    let ozone = vec3f(0.650e-3, 1.881e-3, 0.085e-3) * max(0.0, 1.0 - abs(height - 25.0) / 15.0);
    return Air(rayleigh, 3.996e-3 * haze, rayleigh + 8.396e-3 * haze + ozone);
}

// Distance along a ray to a sphere around the planet's centre, or -1.
fn hit_sphere(origin: vec3f, direction: vec3f, radius: f32) -> f32 {
    let r = length(origin);
    let b = dot(origin, direction);
    let c = (r - radius) * (r + radius);
    let d = b * b - c;
    if d < 0.0 || (c > 0.0 && b > 0.0) {
        return -1.0;
    }
    return -b + select(sqrt(d), -sqrt(d), c > 0.0);
}

// The table is indexed by height and by how far along the way through the
// atmosphere a ray is, which spends most of it on the horizon.
const HORIZON = 1132.9607; // sqrt(TOP^2 - GROUND^2)

@group(1) @binding(0) var transmittance_out: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn transmittance(@builtin(global_invocation_id) id: vec3u) {
    let uv = vec2f(id.xy) / (TRANSMITTANCE_SIZE - 1.0);
    let rho = HORIZON * uv.y;
    let r = sqrt(rho * rho + GROUND * GROUND);
    let shortest = TOP - r;
    let distance = shortest + uv.x * (rho + HORIZON - shortest);
    let mu = clamp((HORIZON * HORIZON - rho * rho - distance * distance) / max(2.0 * r * distance, 1e-6), -1.0, 1.0);
    let start = vec3f(0.0, 0.0, r);
    let direction = vec3f(sqrt(1.0 - mu * mu), 0.0, mu);
    var depth = vec3f(0.0);
    for (var i = 0u; i < 40u; i++) {
        let p = start + direction * distance * (f32(i) + 0.5) / 40.0;
        depth += air_at(length(p) - GROUND).extinction * distance / 40.0;
    }
    textureStore(transmittance_out, id.xy, vec4f(exp(-depth), 1.0));
}

@group(1) @binding(0) var transmittance_table: texture_2d<f32>;

// How much sunlight arrives at a point, dimming as the sun's disc sets.
fn sunlight_at(p: vec3f, sun: vec3f) -> vec3f {
    let r = max(length(p), GROUND + 1e-3);
    let mu = dot(p, sun) / r;
    let rho = sqrt((r - GROUND) * (r + GROUND));
    let distance = max(-r * mu + sqrt(max(r * r * (mu * mu - 1.0) + TOP * TOP, 0.0)), 0.0);
    let shortest = TOP - r;
    let uv = vec2f((distance - shortest) / (rho + HORIZON - shortest), rho / HORIZON);
    let table = textureSampleLevel(
        transmittance_table, linear_clamp, (uv * (TRANSMITTANCE_SIZE - 1.0) + 0.5) / TRANSMITTANCE_SIZE, 0.0,
    ).rgb;
    let horizon = -rho / r;
    return table * smoothstep(horizon - 0.0047, horizon + 0.0047, mu);
}

struct Path {
    light: vec3f,
    // Share of the light on the way that was scattered at all.
    scattered: vec3f,
}

// Light that reaches `origin` along a ray, for a sun of unit strength.
fn march(origin: vec3f, direction: vec3f, sun: vec3f, steps: u32, repeated: bool) -> Path {
    let ground = hit_sphere(origin, direction, GROUND);
    let length_ = select(hit_sphere(origin, direction, TOP), ground, ground > 0.0);
    let cosine = dot(direction, sun);
    let rayleigh_phase = 3.0 / (16.0 * PI) * (1.0 + cosine * cosine);
    // Henyey-Greenstein with g = 0.8: haze mostly scatters forwards.
    let mie_phase = (1.0 - 0.64) / (4.0 * PI * pow(1.64 - 1.6 * cosine, 1.5));
    var path = Path(vec3f(0.0), vec3f(0.0));
    var visible = vec3f(1.0);
    var before = 0.0;
    for (var i = 0u; i < steps; i++) {
        // Short steps close to the camera, long ones far away.
        let t = f32(i + 1u) / f32(steps);
        let after = length_ * t * t;
        let step_ = after - before;
        let p = origin + direction * (before + step_ * 0.5);
        before = after;
        let height = max(length(p) - GROUND, 0.0);
        let air = air_at(height);
        let sunlight = sunlight_at(p, sun);
        let scattering = air.rayleigh + air.mie;
        var source: vec3f;
        if repeated {
            source = sunlight * (air.rayleigh * rayleigh_phase + air.mie * mie_phase)
                + scattering * repeated_scattering(height, dot(p, sun) / length(p));
        } else {
            source = sunlight * scattering / (4.0 * PI);
        }
        let passing = exp(-air.extinction * step_);
        let absorbed = (1.0 - passing) / air.extinction;
        path.light += visible * source * absorbed;
        path.scattered += visible * scattering * absorbed;
        visible *= passing;
    }
    if ground > 0.0 {
        let p = origin + direction * ground;
        let incoming = sunlight_at(p, sun) * max(dot(normalize(p), sun), 0.0);
        path.light += visible * incoming * frame.ground_albedo / PI;
    }
    return path;
}

@group(1) @binding(1) var scattering_table: texture_2d<f32>;
@group(1) @binding(2) var table_out: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn scattering(@builtin(global_invocation_id) id: vec3u) {
    let uv = vec2f(id.xy) / (SCATTERING_SIZE - 1.0);
    let mu = uv.x * 2.0 - 1.0;
    let sun = vec3f(sqrt(1.0 - mu * mu), 0.0, mu);
    let origin = vec3f(0.0, 0.0, GROUND + 0.01 + uv.y * (TOP - GROUND - 0.02));
    var light = vec3f(0.0);
    var scattered = vec3f(0.0);
    for (var i = 0u; i < 64u; i++) {
        let path = march(origin, sphere_point(i, 64u), sun, 20u, false);
        light += path.light / 64.0;
        scattered += path.scattered / 64.0;
    }
    // Every further bounce keeps the same share, which makes a geometric series.
    textureStore(table_out, id.xy, vec4f(light / (1.0 - scattered), 1.0));
}

fn repeated_scattering(height: f32, sun_cosine: f32) -> vec3f {
    let uv = vec2f(sun_cosine * 0.5 + 0.5, height / (TOP - GROUND));
    return textureSampleLevel(
        scattering_table, linear_clamp, (saturate(uv) * (SCATTERING_SIZE - 1.0) + 0.5) / SCATTERING_SIZE, 0.0,
    ).rgb;
}

fn viewer() -> vec3f {
    return vec3f(0.0, 0.0, GROUND + clamp(0.2 + frame.camera.z * 1e-5, 0.05, 90.0));
}

@compute @workgroup_size(8, 8)
fn view(@builtin(global_invocation_id) id: vec3u) {
    // The inverse of sky_coordinates().
    let uv = vec2f(id.xy) / (SKY_SIZE - 1.0);
    let s = 1.0 - 2.0 * uv.y;
    let elevation = sign(s) * s * s * PI / 2.0;
    let azimuth = uv.x * PI;
    let direction = vec3f(vec2f(cos(azimuth), sin(azimuth)) * cos(elevation), sin(elevation));
    let sun = vec3f(length(frame.sun_direction.xy), 0.0, frame.sun_direction.z);
    let light = march(viewer(), direction, sun, 40u, true).light;
    textureStore(table_out, id.xy, vec4f(light * frame.sun_color * frame.sky_luminance, 1.0));
}

@group(1) @binding(1) var sky_view: texture_2d<f32>;
@group(1) @binding(2) var<storage, read_write> sky_light_out: SkyLight;

@compute @workgroup_size(1)
fn light(@builtin(global_invocation_id) id: vec3u) {
    const COUNT = 512u;
    // Cosine lobe per band: pi, 2 pi / 3, pi / 4.
    var lobe = array(PI, 2.094395, 2.094395, 2.094395, 0.785398, 0.785398, 0.785398, 0.785398, 0.785398);
    var sum: array<vec3f, 9>;
    for (var i = 0u; i < COUNT; i++) {
        let direction = sphere_point(i, COUNT);
        let radiance = sky_radiance(direction);
        var basis = sh_basis(direction);
        for (var k = 0u; k < 9u; k++) {
            sum[k] += radiance * basis[k];
        }
    }
    for (var k = 0u; k < 9u; k++) {
        sky_light_out.irradiance[k] = vec4f(sum[k] * lobe[k] * 4.0 * PI / f32(COUNT), 0.0);
    }
    let through_air = select(vec3f(1.0), sunlight_at(viewer(), frame.sun_direction), frame.sky_luminance > 0.0);
    sky_light_out.sun = vec4f(through_air * frame.sun_color, 1.0);
}
