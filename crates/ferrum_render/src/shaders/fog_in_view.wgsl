// Reads what fog.wgsl has computed. Only for what the camera itself sees.

@group(0) @binding(3) var fog_cells: texture_3d<f32>;

// Fog between the camera and the end of the cells, or something nearer.
// `shift` moves the place by a part of a cell, which hides their edges.
fn fog_nearby(uv: vec2f, ahead: f32, shift: vec3f) -> vec4f {
    if frame.fog_reach <= 0.0 {
        return vec4f(0.0, 0.0, 0.0, 1.0);
    }
    // Each cell holds what lies in front of its far side.
    let slices = max(fog_slice(min(ahead, frame.fog_reach)) * FOG_CELLS.z + shift.z, 0.0);
    let place = vec3f(uv + shift.xy / FOG_CELLS.xy, (max(slices, 1.0) - 0.5) / FOG_CELLS.z);
    return mix(vec4f(0.0, 0.0, 0.0, 1.0), textureSampleLevel(fog_cells, linear_clamp, place, 0.0), min(slices, 1.0));
}

// What fog adds on the way from something to the camera, and the share of light
// that makes it through. `direction` leads away from the camera.
fn fog_in_view(uv: vec2f, direction: vec3f, distance: f32, shift: vec3f) -> vec4f {
    let along = max(dot(direction, frame.forward), 1e-3);
    let near = fog_nearby(uv, distance * along, shift);
    let covered = frame.fog_reach / along;
    if distance <= covered {
        return near;
    }
    let far = fog(frame.camera.z + direction.z * covered, direction, distance - covered, distance);
    return vec4f(near.rgb + near.a * far.rgb, near.a * far.a);
}
