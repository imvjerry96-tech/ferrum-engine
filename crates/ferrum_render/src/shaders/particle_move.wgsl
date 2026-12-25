// Brings particles to life and moves them.

@group(1) @binding(0) var<storage, read_write> particles: array<Particle>;

struct Touch {
    is_there: bool,
    position: vec3f,
    normal: vec3f,
}

fn corner_value(i: vec3i, salt: u32) -> f32 {
    let n = hash(u32(i.x) + hash(u32(i.y) + hash(u32(i.z) + salt)));
    return f32(n >> 8u) / 8388608.0 - 1.0;
}

// The slope of a smooth random hilly field, after Quilez, "Value noise derivatives".
fn slope(x: vec3f, salt: u32) -> vec3f {
    let i = vec3i(floor(x));
    let f = fract(x);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let a = corner_value(i, salt);
    let b = corner_value(i + vec3i(1, 0, 0), salt);
    let c = corner_value(i + vec3i(0, 1, 0), salt);
    let d = corner_value(i + vec3i(1, 1, 0), salt);
    let e = corner_value(i + vec3i(0, 0, 1), salt);
    let g = corner_value(i + vec3i(1, 0, 1), salt);
    let h = corner_value(i + vec3i(0, 1, 1), salt);
    let k = corner_value(i + vec3i(1, 1, 1), salt);
    let k1 = b - a;
    let k2 = c - a;
    let k3 = e - a;
    let k4 = a - b - c + d;
    let k5 = a - c - e + h;
    let k6 = a - b - e + g;
    let k7 = -a + b + c - d + e - g - h + k;
    return du * vec3f(
        k1 + k4 * u.y + k6 * u.z + k7 * u.y * u.z,
        k2 + k5 * u.z + k4 * u.x + k7 * u.z * u.x,
        k3 + k6 * u.x + k5 * u.y + k7 * u.x * u.y,
    );
}

// Air that turns in whirls and never piles up anywhere: slopes of two fields
// give a flow along the lines where both stay the same.
fn whirls(x: vec3f) -> vec3f {
    return cross(slope(x, 1u), slope(x, 2u));
}

fn born(e: Emitter, emitter: u32, number: u32, share: f32) -> Particle {
    var p: Particle;
    p.number = number;
    p.emitter = emitter;
    p.seed = hash(e.seed ^ hash(number));
    p.life = between(e.life, p.seed, 1u);
    let u = vec3f(chance(p.seed, 2u), chance(p.seed, 3u), chance(p.seed, 4u));
    var at = vec3f(0.0);
    let turn = 2.0 * PI * u.x;
    switch e.origin_kind {
        case 1u: { at = on_sphere(u.xy) * pow(u.z, 1.0 / 3.0) * e.origin.x; }
        case 2u: { at = (u - 0.5) * e.origin; }
        case 3u: { at = vec3f(cos(turn), sin(turn), 0.0) * sqrt(u.y) * e.origin.x; }
        case 4u: { at = vec3f(cos(turn), sin(turn), 0.0) * e.origin.x; }
        default: {}
    }
    let side = tangents(e.direction);
    let z = mix(e.spread, 1.0, chance(p.seed, 5u));
    let around = 2.0 * PI * chance(p.seed, 6u);
    let way = e.direction * z + (side[0] * cos(around) + side[1] * sin(around)) * sqrt(max(1.0 - z * z, 0.0));
    let out = select(way, at / max(length(at), 1e-6), length(at) > 1e-3);
    let velocity = way * between(e.speed, p.seed, 10u) + out * between(e.outwards, p.seed, 11u);
    if (e.flags & ATTACHED) != 0u {
        p.position = at;
        p.velocity = velocity;
        return p;
    }
    p.position = mix(vec4f(at, 1.0) * e.place_before, vec4f(at, 1.0) * e.place, share);
    p.velocity = vec4f(velocity, 0.0) * e.place + e.velocity;
    return p;
}

fn turned(v: vec3f, axis: vec3f, angle: f32) -> vec3f {
    return v * cos(angle) + cross(axis, v) * sin(angle) + axis * dot(axis, v) * (1.0 - cos(angle));
}

fn advance(before: Particle, e: Emitter, dt: f32, time: f32) -> Particle {
    var p = before;
    var center = vec3f(0.0);
    var up = vec3f(0.0, 0.0, 1.0);
    if (e.flags & ATTACHED) == 0u {
        center = vec3f(e.place[0].w, e.place[1].w, e.place[2].w);
        up = normalize(vec3f(e.place[0].z, e.place[1].z, e.place[2].z));
    }
    var push = vec3f(0.0, 0.0, -980.0 * e.gravity);
    if e.turbulence.x != 0.0 {
        let drift = vec3f(0.31, 0.17, 0.41) * time * e.turbulence.z;
        push += whirls(p.position / e.turbulence.y + drift) * e.turbulence.x;
    }
    let away = p.position - center;
    push -= away / max(length(away), 1.0) * e.pull;
    p.velocity = (p.velocity + push * dt) * exp(-e.drag * dt);
    p = custom_update(e.shader, p, e, dt);
    p.age += dt;
    if e.swirl != 0.0 {
        let angle = radians(e.swirl) * dt;
        p.position = center + turned(p.position - center, up, angle);
        p.velocity = turned(p.velocity, up, angle);
    }

    var next = p.position + p.velocity * dt;
    if (e.flags & COLLIDES) != 0u {
        let touch = touch_between(p.position, next, e.radius);
        if touch.is_there {
            next = touch.position + touch.normal * e.radius;
            let into = min(dot(p.velocity, touch.normal), 0.0);
            // Slow ones come to rest instead of trembling.
            let back = select(-into * e.bounce, 0.0, into > -40.0);
            let along = p.velocity - touch.normal * dot(p.velocity, touch.normal);
            p.velocity = along * (1.0 - e.friction) + touch.normal * back;
            if (e.flags & DIES) != 0u {
                p.age = p.life;
            }
        }
    }
    p.position = next;
    return p;
}

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let thread = (group.x + group.y * 32768u) * 64u + local;
    if thread >= order.threads {
        return;
    }
    let job = jobs[find_job(thread)];
    let e = emitters[job.emitter];
    let place = thread - job.first_thread;
    // Newborns take the places of the oldest, round and round.
    let offset = (place + e.capacity - job.first_new % e.capacity) % e.capacity;
    var dt = job.dt;
    var p: Particle;
    if offset < job.new_count {
        let share = (f32(offset) + 0.5) / f32(job.new_count);
        p = born(e, job.emitter, job.first_new + offset, mix(job.start, job.end, share));
        dt *= 1.0 - share;
    } else {
        p = particles[e.first_particle + place];
        if p.age >= p.life {
            return;
        }
    }
    particles[e.first_particle + place] = advance(p, e, dt, job.time);
}
