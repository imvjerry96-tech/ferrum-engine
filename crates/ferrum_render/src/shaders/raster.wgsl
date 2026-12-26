// Draws clusters. For the camera only a number is stored per pixel, which says
// which triangle is visible there; resolve.wgsl works out the rest.

const REGION = 262144u;

struct Order {
    view: u32,
    region: u32,
}
var<immediate> order: Order;

// Lists without anything that bends are drawn faster if this is known.
override BENDS: bool = true;

@group(1) @binding(0) var<storage, read> visible: array<vec2u>;

struct Varyings {
    @builtin(position) clip: vec4f,
    @location(0) @interpolate(flat) id: u32,
    @location(1) @interpolate(flat) material: u32,
    @location(2) uv: vec2f,
    @location(3) alpha: f32,
    // Which side a triangle shows depends on this for mirrored objects.
    @location(4) @interpolate(flat) mirrored: u32,
}

fn cluster_vertex(corner: u32, n: u32) -> Varyings {
    var out: Varyings;
    let index = order.region * REGION + n;
    let entry = visible[index];
    let cluster = clusters[entry.y];
    let triangle = corner / 3u;
    if triangle >= cluster.triangle_count || n >= REGION {
        // Nothing is left of a triangle with all corners in the same place.
        out.clip = vec4f(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    let instance = instances[entry.x];
    let number = cluster_corner(cluster, triangle, corner % 3u);
    let vertex = vertices[instance.first_vertex + number];
    let material_index = slots[instance.first_slot + cluster.section].material;
    let material = materials[material_index];
    var position = vertex.position;
    if BENDS && (instance.flags & DEFORMED) != 0u {
        position = bent_point(instance, number, position);
    }
    let world = vec4f(placed(instance, material, position), 1.0);
    if order.view == 0u {
        out.clip = frame.view_proj * world;
    } else {
        // Pages number views 1 + cascade * 4 + page, so the page divides out
        // to find which cascade this view projects with.
        out.clip = frame.cascades[(order.view - 1u) / 4u].view_proj * world;
    }
    out.id = index << 7u | triangle;
    out.material = material_index;
    out.uv = vertex.uv * material.uv_scale;
    out.alpha = unpack4x8unorm(vertex.color).a * material.color.a;
    out.mirrored = u32((instance.flags & MIRRORED) != 0u);
    return out;
}

@vertex
fn vertex(@builtin(vertex_index) corner: u32, @builtin(instance_index) n: u32) -> Varyings {
    return cluster_vertex(corner, n);
}

@fragment
fn solid(in: Varyings) -> @location(0) u32 {
    return in.id;
}

fn is_there(in: Varyings) -> bool {
    let dx = dpdx(in.uv);
    let dy = dpdy(in.uv);
    let material = materials[in.material];
    if (material.flags & MASKED) == 0u {
        return true;
    }
    return picture(material.textures.x, in.uv, dx, dy, material.average_color).a * in.alpha >= 0.5;
}

@fragment
fn special(in: Varyings, @builtin(front_facing) front: bool) -> @location(0) u32 {
    let there = is_there(in);
    let shows_front = front != (in.mirrored == 1u);
    if !there || (!shows_front && (materials[in.material].flags & TWO_SIDED) == 0u) {
        discard;
    }
    return in.id;
}

@fragment
fn special_shadow(in: Varyings) {
    if !is_there(in) {
        discard;
    }
}
