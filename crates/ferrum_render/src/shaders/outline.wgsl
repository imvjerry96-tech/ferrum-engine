// Marks where chosen objects are, for a line around them in final.wgsl: red
// wherever they would be if nothing was in front, green where they can be seen.

@group(1) @binding(0) var<storage, read> chosen: array<vec2u>;
@group(1) @binding(1) var depth_buffer: texture_depth_2d;

struct Varyings {
    @builtin(position) clip: vec4f,
    @location(0) distance: f32,
}

@vertex
fn vertex(@builtin(vertex_index) corner: u32, @builtin(instance_index) n: u32) -> Varyings {
    var out: Varyings;
    let entry = chosen[n];
    let cluster = clusters[entry.y];
    let triangle = corner / 3u;
    if triangle >= cluster.triangle_count {
        out.clip = vec4f(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    let instance = instances[entry.x];
    let number = cluster_corner(cluster, triangle, corner % 3u);
    var position = vertices[instance.first_vertex + number].position;
    if (instance.flags & DEFORMED) != 0u {
        position = bent_point(instance, number, position);
    }
    let material = materials[slots[instance.first_slot + cluster.section].material];
    // Without the jitter of the image, or the line would tremble.
    out.clip = frame.steady_view_proj * vec4f(placed(instance, material, position), 1.0);
    out.distance = out.clip.w;
    return out;
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4f {
    let seen = view_distance(textureLoad(depth_buffer, vec2i(in.clip.xy * frame.size / frame.shown_size), 0));
    let is_visible = in.distance < seen * 1.01 + 2.0;
    return vec4f(1.0, select(0.0, 1.0, is_visible), 0.0, 1.0);
}
