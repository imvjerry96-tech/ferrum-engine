// Put in front of every other shader. Lengths are in centimetres and Z is up.

const PI = 3.14159265;

struct Cascade {
    view_proj: mat4x4f,
    // Side of one texel and length of the depth range, in cm.
    texel: f32,
    depth_range: f32,
    // Distance from the camera at which the next cascade takes over.
    far: f32,
    unused: f32,
}

// What a view can see, for deciding what to draw. Mirrors `CullView` in frame.rs.
struct CullView {
    // Points with dot(plane.xyz, point) + plane.w below zero are outside.
    planes: array<vec4f, 5>,
    unused: f32,
    // Things with a smaller radius do not matter.
    smallest: f32,
    // Things that are closer to the camera need no more detail than this far away.
    nearest: f32,
    // Turns an error in cm divided by the distance into a share of what is
    // just about noticeable.
    detail: f32,
}

// Mirrors `FrameUniform` in frame.rs.
struct Frame {
    view_proj: mat4x4f,
    // Without the sub-pixel jitter, for this frame and the last one.
    steady_view_proj: mat4x4f,
    previous_view_proj: mat4x4f,
    camera: vec3f,
    near: f32,
    forward: vec3f,
    index: u32,
    // `right` and `up` reach from the centre to the edge of the image.
    right: vec3f,
    light_count: u32,
    up: vec3f,
    // Zero right after a camera cut, when nothing old can be reused.
    history: u32,
    // How many pixels are drawn, which can be fewer than are shown.
    size: vec2f,
    jitter: vec2f,
    sun_direction: vec3f,
    // Angle across the sun's disc, in radians.
    sun_angle: f32,
    sun_color: vec3f,
    exposure: f32,
    ground_albedo: vec3f,
    fog_density: f32,
    fog_falloff: f32,
    bloom: f32,
    ambient_occlusion: f32,
    // Zero without a sky.
    sky_luminance: f32,
    debug_view: u32,
    ray_tracing: u32,
    // Seconds, now and in the last frame.
    time: f32,
    previous_time: f32,
    cascades: array<Cascade, 4>,
    // The camera of the last frame, in the same form as above.
    previous_camera: vec3f,
    // Angle covered by one pixel, in radians.
    pixel_angle: f32,
    previous_forward: vec3f,
    pyramid_levels: u32,
    previous_right: vec3f,
    // Whether anything has a line around it.
    outlines: u32,
    previous_up: vec3f,
    // How far the cells of fog reach, or zero without them.
    fog_reach: f32,
    // The camera and the four shadow maps.
    views: array<CullView, 17>,
    // Where the levels of the depth pyramid start.
    pyramid_offsets: array<vec4u, 4>,
    pyramid_size: vec2u,
    // How brightly the sun makes fog glow, and how much more so towards the sun.
    sun_haze: f32,
    fog_spread: f32,
    // How bright the stars are.
    stars: f32,
    // How far the final image is graded towards the Omega crimson sky.
    crimson: f32,
    // How many pixels the finished image has.
    shown_size: vec2f,
}

// Light from the whole sky, summed up for surfaces that see all of it.
struct SkyLight {
    // Spherical harmonics, already convolved with a cosine lobe.
    irradiance: array<vec4f, 9>,
    // Sunlight that makes it through the atmosphere.
    sun: vec4f,
}

struct Lamp {
    position: vec3f,
    radius: f32,
    color: vec3f,
    // Radius of the lamp itself.
    size: f32,
    // The way a spotlight shines, the longer the harder the edge of its cone.
    // Nothing for lamps that shine in all directions.
    axis: vec3f,
    edge: f32,
    // How brightly it makes fog glow.
    haze: f32,
    unused_1: f32,
    unused_2: f32,
    unused_3: f32,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var linear_clamp: sampler;
@group(0) @binding(2) var repeating: sampler;

// ---- Camera ----

fn pixel_uv(pixel: vec2i) -> vec2f {
    return (vec2f(pixel) + 0.5) / frame.size;
}

fn ndc_to_uv(ndc: vec2f) -> vec2f {
    return vec2f(ndc.x, -ndc.y) * 0.5 + 0.5;
}

// Not normalised: its component along the view direction is 1.
fn view_ray(uv: vec2f) -> vec3f {
    let ndc = vec2f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0) - frame.jitter;
    return frame.forward + frame.right * ndc.x + frame.up * ndc.y;
}

// Depth is reversed: 1 at the near plane, 0 infinitely far away.
fn view_distance(depth: f32) -> f32 {
    return frame.near / max(depth, 1e-9);
}

fn world_position(uv: vec2f, depth: f32) -> vec3f {
    return frame.camera + view_ray(uv) * view_distance(depth);
}

// ---- Cells of fog, which get longer with the distance ----

const FOG_CELLS = vec3f(160.0, 90.0, 64.0);
const FOG_CURVE = 4.0;

// How far along the view direction a place is, given as a share of all slices.
fn fog_distance(slice: f32) -> f32 {
    return frame.fog_reach * (exp(slice * FOG_CURVE) - 1.0) / (exp(FOG_CURVE) - 1.0);
}

fn fog_slice(distance: f32) -> f32 {
    return log(distance / frame.fog_reach * (exp(FOG_CURVE) - 1.0) + 1.0) / FOG_CURVE;
}

// ---- Unit vectors in two numbers (octahedral mapping) ----

fn encode_normal(n: vec3f) -> vec2f {
    let p = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    let folded = (1.0 - abs(p.yx)) * select(vec2f(-1.0), vec2f(1.0), p >= vec2f(0.0));
    return select(folded, p, n.z >= 0.0);
}

fn decode_normal(e: vec2f) -> vec3f {
    let z = 1.0 - abs(e.x) - abs(e.y);
    let folded = (1.0 - abs(e.yx)) * select(vec2f(-1.0), vec2f(1.0), e >= vec2f(0.0));
    return normalize(vec3f(select(folded, e, z >= 0.0), z));
}

// ---- Noise and sampling ----

// Interleaved gradient noise, moved along every frame so that temporal
// filtering averages it out.
fn dither(pixel: vec2i) -> f32 {
    let p = vec2f(pixel) + 5.588238 * f32(frame.index % 64u);
    return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715))));
}

// Points spread evenly over a unit disc, along a spiral with the golden angle.
fn disc_point(i: u32, count: u32, turn: f32) -> vec2f {
    let angle = f32(i) * 2.39996323 + turn;
    return sqrt((f32(i) + 0.5) / f32(count)) * vec2f(cos(angle), sin(angle));
}

fn sphere_point(i: u32, count: u32) -> vec3f {
    let z = 1.0 - (2.0 * f32(i) + 1.0) / f32(count);
    let angle = f32(i) * 2.39996323;
    return vec3f(sqrt(1.0 - z * z) * vec2f(cos(angle), sin(angle)), z);
}

// Two directions at right angles to `n`.
fn tangents(n: vec3f) -> mat2x3f {
    let helper = select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0), abs(n.z) < 0.9);
    let t = normalize(cross(helper, n));
    return mat2x3f(t, cross(n, t));
}

fn luminance(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}
