// Glow around bright spots: shrink the image step by step, then add the steps
// back up. Filters from Jimenez, "Next Generation Post Processing in Call of
// Duty: Advanced Warfare" (2014).

@group(1) @binding(0) var source: texture_2d<f32>;
@group(1) @binding(1) var result: texture_storage_2d<rgba16float, write>;
@group(1) @binding(2) var smaller: texture_2d<f32>;

@compute @workgroup_size(8, 8)
fn shrink(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(result);
    if any(id.xy >= size) {
        return;
    }
    let uv = (vec2f(id.xy) + 0.5) / vec2f(size);
    let texel = 1.0 / vec2f(textureDimensions(source));
    var sum = vec3f(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let weight = select(select(0.03125, 0.0625, x == 0 || y == 0), 0.125, x == 0 && y == 0);
            sum += textureSampleLevel(source, linear_clamp, uv + vec2f(vec2i(x, y)) * 2.0 * texel, 0.0).rgb * weight;
        }
    }
    for (var i = 0; i < 4; i++) {
        let corner = vec2f(vec2i(i & 1, i >> 1u) * 2 - 1);
        sum += textureSampleLevel(source, linear_clamp, uv + corner * texel, 0.0).rgb * 0.125;
    }
    textureStore(result, id.xy, vec4f(sum, 1.0));
}

@compute @workgroup_size(8, 8)
fn grow(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(result);
    if any(id.xy >= size) {
        return;
    }
    let uv = (vec2f(id.xy) + 0.5) / vec2f(size);
    let texel = 1.0 / vec2f(textureDimensions(smaller));
    var sum = vec3f(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let weight = f32((2 - abs(x)) * (2 - abs(y))) / 16.0;
            sum += textureSampleLevel(smaller, linear_clamp, uv + vec2f(vec2i(x, y)) * texel, 0.0).rgb * weight;
        }
    }
    let own = textureLoad(source, id.xy, 0).rgb;
    textureStore(result, id.xy, vec4f(mix(own, sum, 0.65), 1.0));
}
