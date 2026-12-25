// Every colour of the light from behind is dimmed on its own.

struct Seen {
    color: vec3f,
    // Share of the light from behind that gets through.
    through: vec3f,
    // How little the last frames have to say here, for anti-aliasing.
    fresh: f32,
}

struct Output {
    @location(0) @blend_src(0) color: vec4f,
    @location(0) @blend_src(1) through: vec4f,
}

fn output(seen: Seen) -> Output {
    return Output(vec4f(seen.color, seen.fresh), vec4f(seen.through, 1.0 - seen.fresh));
}
