// Stands in for textures.wgsl on hardware that cannot choose between many
// pictures: every surface shows the average of its picture.
const NO_PICTURE = 0xffffffffu;

fn picture(index: u32, uv: vec2f, dx: vec2f, dy: vec2f, average: vec4f) -> vec4f {
    return average;
}
