// Reflection of a uniform environment, as scale and offset of the surface's
// reflectance, for every view angle (x) and roughness (y).

@group(1) @binding(0) var table_out: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    const COUNT = 1024u;
    let uv = (vec2f(id.xy) + 0.5) / 64.0;
    let n_v = uv.x;
    let a = max(uv.y * uv.y, 0.002);
    let view = vec3f(sqrt(1.0 - n_v * n_v), 0.0, n_v);
    var sum = vec2f(0.0);
    for (var i = 0u; i < COUNT; i++) {
        let u = (f32(i) + 0.5) / f32(COUNT);
        let angle = f32(i) * 2.39996323;
        let cosine = sqrt((1.0 - u) / (1.0 + (a * a - 1.0) * u));
        let sine = sqrt(1.0 - cosine * cosine);
        let half_way = vec3f(sine * cos(angle), sine * sin(angle), cosine);
        let v_h = dot(view, half_way);
        let n_l = 2.0 * v_h * half_way.z - view.z;
        if n_l > 0.0 && v_h > 0.0 {
            let weight = masking(n_v, n_l, a * a) * 4.0 * n_l * v_h / half_way.z;
            let grazing = pow(1.0 - v_h, 5.0);
            sum += vec2f(1.0 - grazing, grazing) * weight;
        }
    }
    textureStore(table_out, id.xy, vec4f(sum / f32(COUNT), 0.0, 1.0));
}
