// Works out where the points of a body are, for ray tracing.

struct Order {
    first_vertex: u32,
    first_skin: u32,
    count: u32,
    first_joint: u32,
    // Where the bent points go.
    output: u32,
}
var<immediate> order: Order;

// Three numbers each.
@group(1) @binding(0) var<storage, read_write> points: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.count {
        return;
    }
    let position = vertices[order.first_vertex + id.x].position;
    let bent = vec4f(position, 1.0) * bend(order.first_skin + id.x, order.first_joint);
    let place = (order.output + id.x) * 3u;
    points[place] = bent.x;
    points[place + 1u] = bent.y;
    points[place + 2u] = bent.z;
}
