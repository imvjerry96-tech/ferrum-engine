// Small things that live for a moment. These mirror the structs in particles.rs.

struct Particle {
    // In the world, or around the emitter for those that move along with it.
    position: vec3f,
    age: f32,
    velocity: vec3f,
    // Gone once the age has reached this.
    life: f32,
    // Light from all around, averaged over time.
    light: vec3f,
    // Share of the sun that is visible.
    sun: f32,
    seed: u32,
    emitter: u32,
    // How many were born before it.
    number: u32,
    is_lit: u32,
}

struct Sample {
    color: vec3f,
    opacity: f32,
    size: f32,
    glow: f32,
    unused: vec2f,
}

struct Emitter {
    // Three rows of a transform, now and in the last frame.
    place: mat3x4f,
    place_before: mat3x4f,
    tint: vec3f,
    scale: f32,
    direction: vec3f,
    // Cosine of the largest angle off the direction.
    spread: f32,
    origin: vec3f,
    origin_kind: u32,
    // From and to.
    life: vec2f,
    speed: vec2f,
    outwards: vec2f,
    vary: vec2f,
    turn: vec2f,
    spin: vec2f,
    // The share of its own movement that it passes on.
    velocity: vec3f,
    gravity: f32,
    // Strength, size, speed.
    turbulence: vec3f,
    swirl: f32,
    drag: f32,
    pull: f32,
    bounce: f32,
    friction: f32,
    stretch: f32,
    covers: f32,
    soft: f32,
    first_sample: u32,
    first_particle: u32,
    capacity: u32,
    flags: u32,
    look: u32,
    picture: u32,
    shader: u32,
    seed: u32,
    // How many were born so far.
    born: u32,
    first_instance: u32,
    model: u32,
    radius: f32,
    unused: u32,
    parameters: array<vec4f, 2>,
}

const ATTACHED = 1u;
const COLLIDES = 2u;
const DIES = 4u;
const LIT = 8u;

const SOFT = 0u;
const SMOKE = 1u;
const SPARK = 2u;
const RIBBON = 3u;
const PICTURE = 4u;
const MODEL = 5u;

// Work for one emitter, and which threads do it.
struct Job {
    first_thread: u32,
    emitter: u32,
    first_new: u32,
    new_count: u32,
    dt: f32,
    // What time it is at the end.
    time: f32,
    // Which part of the frame this is about.
    start: f32,
    end: f32,
}

fn hash(x: u32) -> u32 {
    let state = x * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// A number from 0 to 1 that stays the same for a particle and a purpose.
fn chance(seed: u32, purpose: u32) -> f32 {
    return f32(hash(seed + purpose * 0x9e3779b9u) >> 8u) / 16777216.0;
}

fn between(range: vec2f, seed: u32, purpose: u32) -> f32 {
    return mix(range.x, range.y, chance(seed, purpose));
}

fn on_sphere(u: vec2f) -> vec3f {
    let z = 1.0 - 2.0 * u.y;
    let angle = 2.0 * PI * u.x;
    return vec3f(sqrt(max(1.0 - z * z, 0.0)) * vec2f(cos(angle), sin(angle)), z);
}
