// Turns particles that are real objects into instances of their mesh, which
// are then drawn, shaded and lit like everything else.

@group(1) @binding(0) var<storage, read> particles: array<Particle>;
@group(1) @binding(4) var<storage, read> templates: array<Instance>;
@group(1) @binding(5) var<storage, read_write> instances_out: array<Instance>;

fn rotation(axis: vec3f, angle: f32) -> mat3x3f {
    let c = cos(angle);
    let s = sin(angle);
    let t = axis * (1.0 - c);
    return mat3x3f(
        t * axis.x + vec3f(c, s * axis.z, -s * axis.y),
        t * axis.y + vec3f(-s * axis.z, c, s * axis.x),
        t * axis.z + vec3f(s * axis.y, -s * axis.x, c),
    );
}

// Three rows, as in `Instance`.
fn rows(turn: mat3x3f, scale: f32, position: vec3f) -> mat3x4f {
    let m = transpose(turn) * scale;
    return mat3x4f(vec4f(m[0], position.x), vec4f(m[1], position.y), vec4f(m[2], position.z));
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
    let p = particles[e.first_particle + place];
    var instance = templates[e.model];
    if p.age >= p.life {
        // Out of sight.
        let nowhere = frame.camera - frame.forward * 1e6;
        instance.model = rows(mat3x3f(1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0), 0.0, nowhere);
        instance.previous = instance.model;
        instances_out[e.first_instance + place] = instance;
        return;
    }
    let look = look_of(e, p);
    let axis = on_sphere(vec2f(chance(p.seed, 12u), chance(p.seed, 13u)));
    let dt = frame.time - frame.previous_time;
    let angle = angle_of(e, p);
    let turn = rotation(axis, angle);
    let turn_before = rotation(axis, angle - radians(between(e.spin, p.seed, 9u)) * dt);
    let position = position_of(e, p);
    instance.model = rows(turn, look.size, position);
    instance.previous = rows(turn_before, look.size, position - velocity_of(e, p) * dt);
    instance.normal = turn;
    instance.color = look.color;
    instance.emissive = look.glow;
    instance.scale = look.size;
    instance.seed = chance(p.seed, 14u);
    instances_out[e.first_instance + place] = instance;
}
