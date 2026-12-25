// What a ray sees, without any noise.

fn traced_image(origin: vec3f, direction: vec3f, spread: f32, ambient: vec3f) -> vec3f {
    let hit = nearest_hit(origin, direction, 1e6);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        return sky_radiance(direction);
    }
    let s = hit_surface(hit, origin, direction, hit.t * (frame.pixel_angle + spread));
    let start = s.position + s.normal * 0.5;
    var light = ambient;
    let facing = dot(s.normal, frame.sun_direction);
    if facing > 0.0 && !occluded(start, frame.sun_direction, 1e6) {
        light += sky_light.sun.rgb * facing / PI;
    }
    for (var i = 0u; i < frame.light_count; i++) {
        let lamp = lights[i];
        let offset = lamp.position - start;
        let distance = length(offset);
        let arriving = lamp_light(lamp, offset / distance, distance) * saturate(dot(s.normal, offset / distance));
        if any(arriving > vec3f(0.0)) && !occluded(start, offset / distance, distance) {
            light += arriving / PI;
        }
    }
    let haze = fog(origin.z, direction, hit.t, hit.t);
    return (s.emissive + s.color * light) * haze.a + haze.rgb;
}
