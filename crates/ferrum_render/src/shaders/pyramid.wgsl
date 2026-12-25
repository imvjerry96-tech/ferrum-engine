// The depth buffer in smaller and smaller sizes. Every number is the farthest
// depth in its area: whatever lies behind that is hidden there.

@group(1) @binding(0) var depth_buffer: texture_depth_2d;
@group(1) @binding(1) var<storage, read_write> pyramid: array<f32>;

struct Order {
    level: u32,
}
var<immediate> order: Order;

@compute @workgroup_size(8, 8)
fn first(@builtin(global_invocation_id) id: vec3u) {
    let size = frame.pyramid_size;
    if any(id.xy >= size) {
        return;
    }
    let screen = vec2u(frame.size);
    let start = id.xy * screen / size;
    let end = min(((id.xy + 1u) * screen + size - 1u) / size, screen);
    var farthest = 1.0;
    for (var y = start.y; y < end.y; y++) {
        for (var x = start.x; x < end.x; x++) {
            farthest = min(farthest, textureLoad(depth_buffer, vec2u(x, y), 0));
        }
    }
    pyramid[id.y * size.x + id.x] = farthest;
}

@compute @workgroup_size(8, 8)
fn next(@builtin(global_invocation_id) id: vec3u) {
    let level = order.level;
    let size = max(frame.pyramid_size >> vec2u(level), vec2u(1u));
    if any(id.xy >= size) {
        return;
    }
    let finer = max(frame.pyramid_size >> vec2u(level - 1u), vec2u(1u));
    let source = frame.pyramid_offsets[(level - 1u) / 4u][(level - 1u) % 4u];
    let a = min(id.xy * 2u, finer - 1u);
    let b = min(id.xy * 2u + 1u, finer - 1u);
    let farthest = min(
        min(pyramid[source + a.y * finer.x + a.x], pyramid[source + a.y * finer.x + b.x]),
        min(pyramid[source + b.y * finer.x + a.x], pyramid[source + b.y * finer.x + b.x]),
    );
    pyramid[frame.pyramid_offsets[level / 4u][level % 4u] + id.y * size.x + id.x] = farthest;
}
