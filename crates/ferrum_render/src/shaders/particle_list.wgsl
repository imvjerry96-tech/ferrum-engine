// Lists the particles in view with their distance, and works out how much
// light each of them gets.

@group(1) @binding(0) var<storage, read_write> particles: array<Particle>;
@group(1) @binding(4) var<storage, read_write> list: array<vec2u>;
@group(1) @binding(5) var<storage, read_write> count: atomic<u32>;
@group(1) @binding(6) var<storage, read> sky_light: SkyLight;
@group(1) @binding(7) var sky_view: texture_2d<f32>;
@group(1) @binding(8) var<storage, read> lights: array<Lamp>;
@group(1) @binding(9) var shadow_map: texture_depth_2d_array;
@group(1) @binding(10) var shadow_sampler: sampler_comparison;

fn sun_reaches(position: vec3f, seed: u32) -> f32 {
    if frame.ray_tracing != 0u {
        return select(1.0, 0.0, occluded(position, frame.sun_direction, 1e6));
    }
    return sunlight(position, frame.sun_direction, dot(position - frame.camera, frame.forward), chance(seed, 15u));
}

fn light_at(p: Particle, position: vec3f, seed: u32) -> vec3f {
    var sum = (sky_irradiance(vec3f(0.0, 0.0, 1.0)) + sky_irradiance(vec3f(0.0, 0.0, -1.0))) * 0.5 / PI;
    if frame.ray_tracing != 0u {
        let direction = on_sphere(vec2f(chance(seed, 16u), chance(seed, 17u)));
        sum = traced_image(position, direction, 0.3, p.light * 0.5);
    }
    for (var i = 0u; i < frame.light_count; i++) {
        let lamp = lights[i];
        let offset = lamp.position - position;
        let distance = length(offset);
        // Lamps inside their own smoke must not go dark.
        let way = distance - lamp.size - 20.0;
        let arriving = lamp_light(lamp, offset / distance, distance);
        if any(arriving > vec3f(0.0)) && (way <= 0.0 || !occluded(position, offset / distance, way)) {
            sum += arriving * 0.5 / PI;
        }
    }
    return sum;
}

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let thread = (group.x + group.y * 32768u) * 64u + local;
    if thread >= order.threads {
        return;
    }
    let job = jobs[find_job(thread)];
    let e = emitters[job.emitter];
    let index = e.first_particle + thread - job.first_thread;
    var p = particles[index];
    if p.age >= p.life {
        return;
    }
    let position = position_of(e, p);
    let look = look_of(e, p);
    // Bands reach to their neighbour, and fast ones are drawn out.
    let reach = look.size + length(velocity_of(e, p)) * select(e.stretch, 0.2, e.look == RIBBON);
    for (var i = 0u; i < 5u; i++) {
        let plane = frame.views[0].planes[i];
        if dot(plane.xyz, position) + plane.w < -reach {
            return;
        }
    }
    if look.opacity <= 0.0 || look.size <= 0.0 {
        return;
    }
    if (e.flags & LIT) != 0u {
        let seed = hash(p.seed ^ frame.index);
        let sun = sun_reaches(position, seed);
        if p.is_lit == 0u {
            p.is_lit = 1u;
            p.sun = sun;
            p.light = vec3f(0.0);
            for (var i = 0u; i < 4u; i++) {
                p.light += light_at(p, position, hash(seed + i)) / 4.0;
            }
        } else {
            p.sun = mix(p.sun, sun, 0.15);
            p.light = mix(p.light, light_at(p, position, seed), 0.05);
        }
        particles[index] = p;
    }
    let n = atomicAdd(&count, 1u);
    if n < arrayLength(&list) {
        // Larger distances also are larger numbers when read as whole ones.
        list[n] = vec2u(bitcast<u32>(length(position - frame.camera)), index);
    }
}
