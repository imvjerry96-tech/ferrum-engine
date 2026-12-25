// Stands in for blend_two.wgsl on hardware that dims all colours alike.

struct Seen {
    color: vec3f,
    through: vec3f,
    fresh: f32,
}

struct Output {
    @location(0) color: vec4f,
}

fn output(seen: Seen) -> Output {
    return Output(vec4f(seen.color, 1.0 - dot(seen.through, vec3f(1.0 / 3.0))));
}
