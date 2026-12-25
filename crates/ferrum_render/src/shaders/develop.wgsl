// Turns scene brightness into display colours.

// Set when the target does not convert to sRGB on its own.
override ENCODE: bool = false;

// Film-like curve with a straight middle and soft ends, after Lottes,
// "Advanced Techniques and Optimization of HDR Color Pipelines" (2016).
fn film(x: vec3f) -> vec3f {
    let contrast = 1.35;
    let shoulder = 0.97;
    let white = 14.0;
    let mid_in = 0.18;
    let mid_out = 0.2;
    let a = pow(mid_in, contrast);
    let b = pow(white, contrast);
    let c = pow(mid_in, contrast * shoulder);
    let d = pow(white, contrast * shoulder);
    let scale = (d - c) * mid_out;
    return pow(x, vec3f(contrast)) / (pow(x, vec3f(contrast * shoulder)) * (b * mid_out - a) / scale + (d * a - b * c * mid_out) / scale);
}

fn develop(scene: vec3f) -> vec3f {
    // Mixing the channels a little beforehand lets bright colours turn white
    // instead of clipping to a garish hue. Afterwards the mix is undone.
    const MIX = 0.12;
    let mixed = mix(scene, vec3f(dot(scene, vec3f(1.0 / 3.0))), MIX);
    let shown = film(mixed);
    return saturate((shown - dot(shown, vec3f(1.0 / 3.0)) * MIX) / (1.0 - MIX));
}

fn encode(color: vec3f) -> vec3f {
    if ENCODE {
        return select(1.055 * pow(color, vec3f(1.0 / 2.4)) - 0.055, color * 12.92, color < vec3f(0.0031308));
    }
    return color;
}
