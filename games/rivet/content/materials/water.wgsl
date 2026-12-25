// Waves too small to move the surface, so they only turn it a little.

// How steep one wave is at a place.
fn wave(p: vec2f, angle: f32, length_: f32, height: f32, time: f32) -> vec2f {
    let way = vec2f(cos(angle), sin(angle));
    let k = 2.0 * PI / length_;
    // Longer waves travel faster, as they do in deep water.
    let phase = dot(p, way) * k - time * sqrt(981.0 * k) * 0.45;
    return way * k * height * cos(phase);
}

fn surface(s: Surface, place: Place) -> Surface {
    var out = s;
    let p = place.position.xy;
    let time = place.time * place.parameters[0].y;
    // The wind comes in gusts that wander across.
    let gust = 0.6 + 0.4 * sin(p.x * 0.006 + time * 0.5) * sin(p.y * 0.008 - time * 0.37);
    var steep = vec2f(0.0);
    steep += wave(p, 0.4, 170.0, 0.42, time);
    steep += wave(p, 1.3, 96.0, 0.24, time);
    steep += wave(p, -0.5, 61.0, 0.16, time) * gust;
    steep += wave(p, 2.2, 37.0, 0.09, time) * gust;
    steep += wave(p, 0.9, 23.0, 0.055, time) * gust;
    // Ripples smaller than a pixel would only flicker.
    let pixel = max(length(place.position_dx), length(place.position_dy));
    steep += wave(p, -1.4, 13.0, 0.035, time) * gust * saturate(2.0 - pixel / 3.0);
    let up = sign(place.normal.z);
    out.normal = normalize(vec3f(-steep * place.parameters[0].x, 1.0)) * up;
    return out;
}
