// Draws particles as small flat pictures that face the camera.

struct Order {
    part: u32,
}
var<immediate> order: Order;

// Only those behind all see-through surfaces. Otherwise only those in front.
const BEHIND = 1u;

@group(1) @binding(0) var<storage, read> particles: array<Particle>;
@group(1) @binding(1) var<storage, read> emitters: array<Emitter>;
@group(1) @binding(2) var<storage, read> samples: array<Sample>;
@group(1) @binding(3) var<storage, read> list: array<vec2u>;
// Depth of the nearest see-through surface.
@group(1) @binding(4) var front_depth: texture_depth_2d;
@group(1) @binding(5) var depth_buffer: texture_depth_2d;
@group(1) @binding(6) var sky_view: texture_2d<f32>;
@group(1) @binding(7) var<storage, read> sky_light: SkyLight;
@group(1) @binding(8) var shadow_map: texture_depth_2d_array;
@group(1) @binding(9) var shadow_sampler: sampler_comparison;

struct Varyings {
    @builtin(position) clip: vec4f,
    // From -1 to 1.
    @location(0) uv: vec2f,
    @location(1) distance: f32,
    @location(2) @interpolate(flat) emitter: u32,
    // Light of the sun on something that faces it, and light from all around.
    @location(3) @interpolate(flat) sun: vec3f,
    @location(4) @interpolate(flat) ambient: vec3f,
    @location(5) @interpolate(flat) glow: vec3f,
    // Opacity, share of its life, random number, cosine of its turn, sine of its turn.
    @location(6) @interpolate(flat) opacity: f32,
    @location(7) @interpolate(flat) age: f32,
    @location(8) @interpolate(flat) seed: f32,
    @location(9) @interpolate(flat) turn: vec2f,
    @location(10) @interpolate(flat) haze: vec4f,
    @location(11) @interpolate(flat) size: f32,
}

const CORNERS = array(
    vec2f(-1.0, -1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0),
    vec2f(-1.0, -1.0), vec2f(1.0, 1.0), vec2f(-1.0, 1.0),
);

struct Neighbour {
    position: vec3f,
    is_there: bool,
}

// The particle born right before or after this one.
fn neighbour(e: Emitter, p: Particle, step: i32) -> Neighbour {
    let number = p.number + bitcast<u32>(step);
    if number == e.born {
        // The band starts where the emitter is now.
        return Neighbour(vec3f(e.place[0].w, e.place[1].w, e.place[2].w), true);
    }
    let other = particles[e.first_particle + number % e.capacity];
    let is_there = other.number == number && other.emitter == p.emitter && other.age < other.life;
    return Neighbour(position_of(e, other), is_there);
}

@vertex
fn vertex(@builtin(vertex_index) corner: u32, @builtin(instance_index) n: u32) -> Varyings {
    var out: Varyings;
    let p = particles[list[n].y];
    let e = emitters[p.emitter];
    var look = look_of(e, p);
    let uv = CORNERS[corner];
    let position = position_of(e, p);
    let to_camera = normalize(frame.camera - position);
    let distance = dot(position - frame.camera, frame.forward);
    // Things smaller than a pixel get fainter instead.
    let pixel = max(distance, frame.near) * frame.pixel_angle;
    let shown = max(look.size, pixel * 1.5);
    var opacity = look.opacity * look.size / shown;
    let half_size = shown * 0.5;

    var world: vec3f;
    var turn = vec2f(1.0, 0.0);
    if e.look == RIBBON {
        let next = neighbour(e, p, 1);
        let last = neighbour(e, p, -1);
        if !next.is_there {
            out.clip = vec4f(0.0, 0.0, 0.0, 1.0);
            return out;
        }
        // Along the band; both ends of a piece lean towards their neighbours.
        var along = next.position - select(position, last.position, last.is_there);
        var center = position;
        if uv.y > 0.0 {
            along = next.position - position;
            center = next.position;
        }
        let side = cross(along, to_camera);
        world = center + side / max(length(side), 1e-4) * uv.x * half_size;
    } else {
        var x = normalize(frame.right);
        var y = normalize(frame.up);
        var center = position;
        var half_length = half_size;
        let velocity = velocity_of(e, p);
        let along = velocity - to_camera * dot(velocity, to_camera);
        if e.stretch > 0.0 && length(along) > 1.0 {
            y = normalize(along);
            x = cross(y, to_camera);
            half_length += length(along) * e.stretch * 0.5;
            center -= along * e.stretch * 0.5;
        } else {
            let angle = angle_of(e, p);
            turn = vec2f(cos(angle), sin(angle));
        }
        world = center + x * uv.x * half_size + y * uv.y * half_length;
    }
    // Nothing should pop up right in front of the eyes.
    opacity *= saturate((distance - frame.near) / max(look.size, 20.0));

    out.clip = frame.view_proj * vec4f(world, 1.0);
    out.uv = uv;
    out.distance = dot(world - frame.camera, frame.forward);
    out.emitter = p.emitter;
    if (e.flags & LIT) != 0u {
        out.sun = look.color * sky_light.sun.rgb * p.sun / PI;
        out.ambient = look.color * p.light;
    }
    out.glow = look.color * look.glow;
    out.opacity = opacity;
    out.age = saturate(p.age / p.life);
    out.seed = chance(p.seed, 18u);
    out.turn = turn;
    let seen_at = frame.view_proj * vec4f(position, 1.0);
    out.haze = fog_in_view(ndc_to_uv(seen_at.xy / seen_at.w), -to_camera, length(position - frame.camera), vec3f(0.0));
    out.size = look.size;
    return out;
}

fn noise_at(x: vec2f) -> f32 {
    let i = vec2i(floor(x));
    let f = fract(x);
    let u = f * f * (3.0 - 2.0 * f);
    let a = f32(hash(u32(i.x) + hash(u32(i.y))) >> 8u);
    let b = f32(hash(u32(i.x + 1) + hash(u32(i.y))) >> 8u);
    let c = f32(hash(u32(i.x) + hash(u32(i.y + 1))) >> 8u);
    let d = f32(hash(u32(i.x + 1) + hash(u32(i.y + 1))) >> 8u);
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y) / 16777216.0;
}

fn billows(x: vec2f) -> f32 {
    return noise_at(x) * 0.5 + noise_at(x * 2.03 + 7.1) * 0.27 + noise_at(x * 4.01 + 3.7) * 0.15
        + noise_at(x * 8.05 + 1.3) * 0.08;
}

@fragment
fn fragment(in: Varyings) -> Output {
    let e = emitters[in.emitter];
    // The picture turns, not the square around it.
    let uv = vec2f(in.uv.x * in.turn.x + in.uv.y * in.turn.y, in.uv.y * in.turn.x - in.uv.x * in.turn.y);
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    let pixel = vec2i(in.clip.xy);
    let front = textureLoad(front_depth, min(pixel, vec2i(textureDimensions(front_depth)) - 1), 0);
    if (in.clip.z < front) != (order.part == BEHIND) {
        discard;
    }
    let r2 = dot(in.uv, in.uv);
    let round_ = saturate(1.0 - r2);
    var tint = vec3f(1.0);
    var alpha: f32;
    switch e.look {
        case SMOKE: {
            // Holes appear and grow while it gets older.
            let thickness = billows(uv * 1.7 + in.seed * 91.0 + vec2f(0.0, in.age * 0.8)) * 1.5 - 0.25 + round_ * 0.5;
            alpha = smoothstep(0.25, 0.95, thickness - in.age * 0.45) * smoothstep(0.0, 0.5, round_);
        }
        case SPARK: {
            alpha = exp(-r2 * 9.0) + 0.12 * round_ * round_;
        }
        case RIBBON: {
            alpha = 1.0 - in.uv.x * in.uv.x;
        }
        case PICTURE: {
            let found = picture(e.picture, uv * vec2f(0.5, -0.5) + 0.5, dx * 0.5, dy * 0.5, vec4f(1.0));
            tint = found.rgb;
            // Corners that turned out of the picture are empty.
            alpha = found.a * f32(all(abs(uv) <= vec2f(1.0)));
        }
        default: {
            alpha = round_ * round_;
        }
    }
    alpha *= in.opacity;
    if e.soft > 0.0 {
        let behind = view_distance(textureLoad(depth_buffer, pixel, 0));
        alpha *= saturate((behind - in.distance) / e.soft);
    }
    if alpha <= 0.001 {
        discard;
    }
    // Lit like a ball, with light creeping around the edge.
    let axis_x = normalize(frame.right);
    let axis_y = normalize(frame.up);
    let normal = axis_x * in.uv.x + axis_y * in.uv.y - frame.forward * sqrt(max(1.0 - r2, 0.0));
    let facing = saturate((dot(normal, frame.sun_direction) + 0.6) / 1.6);
    var color = (in.sun * facing + in.ambient + in.glow) * tint;
    color = color * in.haze.a + in.haze.rgb * e.covers;
    let hidden = saturate(alpha * e.covers);
    return output(Seen(color * alpha, vec3f(1.0 - hidden), saturate(alpha * 3.0)));
}
