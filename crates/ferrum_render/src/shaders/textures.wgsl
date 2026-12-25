const NO_PICTURE = 0xffffffffu;

@group(3) @binding(0) var pictures: binding_array<texture_2d<f32>, 1024>;

fn picture(index: u32, uv: vec2f, dx: vec2f, dy: vec2f, average: vec4f) -> vec4f {
    if index == NO_PICTURE {
        return average;
    }
    return textureSampleGrad(pictures[index], repeating, uv, dx, dy);
}
