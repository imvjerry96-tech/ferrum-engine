// What a particle looks like at its age. The shader that includes this file
// declares `samples`.

fn look_of(e: Emitter, p: Particle) -> Sample {
    let x = saturate(p.age / p.life) * 31.0;
    let i = min(u32(x), 30u);
    let a = samples[e.first_sample + i];
    let b = samples[e.first_sample + i + 1u];
    let t = x - f32(i);
    var s: Sample;
    s.color = mix(a.color, b.color, t) * e.tint;
    s.opacity = mix(a.opacity, b.opacity, t);
    s.size = mix(a.size, b.size, t) * between(e.vary, p.seed, 7u) * e.scale;
    s.glow = mix(a.glow, b.glow, t);
    return s;
}

fn position_of(e: Emitter, p: Particle) -> vec3f {
    if (e.flags & ATTACHED) != 0u {
        return vec4f(p.position, 1.0) * e.place;
    }
    return p.position;
}

fn velocity_of(e: Emitter, p: Particle) -> vec3f {
    if (e.flags & ATTACHED) != 0u {
        return vec4f(p.velocity, 0.0) * e.place + e.velocity;
    }
    return p.velocity;
}

fn angle_of(e: Emitter, p: Particle) -> f32 {
    return radians(between(e.turn, p.seed, 8u) + between(e.spin, p.seed, 9u) * p.age);
}
