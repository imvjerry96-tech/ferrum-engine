// Decides what has to be drawn: for every cluster whether it has the right
// level of detail, whether it is in view and whether something hides it.
//
// Hidden things are found in two steps. First everything that was visible in
// the last frame is drawn. What seemed hidden is tested again against the
// depth that this gave.

// How many clusters fit into one list.
const REGION = 262144u;
const NO_RETRY = 0u;
const COLLECT = 1u;
const RETRY = 2u;

struct Order {
    view: u32,
    // Lists of this view: solid clusters first, then those that need a closer look.
    region: u32,
    first_run: u32,
    run_count: u32,
    candidates: u32,
    first_work: u32,
    phase: u32,
    level: u32,
}
var<immediate> order: Order;

// Neighbouring instances of the same mesh.
struct Run {
    first_candidate: u32,
    first_instance: u32,
    batch_count: u32,
    // The first one of the mesh.
    first_batch: u32,
}

struct Sphere {
    center: vec3f,
    radius: f32,
}

fn in_view(view: CullView, s: Sphere) -> bool {
    for (var i = 0u; i < 5u; i++) {
        let plane = view.planes[i];
        if dot(plane.xyz, s.center) + plane.w < -s.radius {
            return false;
        }
    }
    return true;
}

fn moved(s: Sphere, instance: Instance) -> Sphere {
    if (instance.flags & DEFORMED) != 0u {
        return Sphere(instance.center, instance.radius);
    }
    let size = presence(instance, frame.camera);
    return Sphere(vec4f(s.center * size, 1.0) * instance.model, s.radius * instance.scale * size);
}

// ---- Batches ----

@group(1) @binding(0) var<storage, read> runs: array<Run>;
@group(1) @binding(1) var<storage, read_write> work_out: array<vec2u>;
@group(1) @binding(2) var<storage, read_write> work_args: array<atomic<u32>>;

// How many batches fit into the list of one view, and into one row of threads.
const MOST_WORK = 1048576u;
const WORK_ROW = 16u;

@compute @workgroup_size(64)
fn cull_batches(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let candidate = (group.x + group.y * 32768u) * 64u + local;
    if candidate >= order.candidates {
        return;
    }
    var low = order.first_run;
    var high = low + order.run_count;
    while high - low > 1u {
        let middle = (low + high) / 2u;
        if runs[middle].first_candidate <= candidate {
            low = middle;
        } else {
            high = middle;
        }
    }
    let run = runs[low];
    let offset = candidate - run.first_candidate;
    let index = run.first_instance + offset / run.batch_count;
    let instance = instances[index];
    let view = frame.views[order.view];
    if order.view > 0u && ((instance.flags & CASTS_SHADOW) == 0u || instance.radius < view.smallest) {
        return;
    }
    if presence(instance, frame.camera) == 0.0 {
        return;
    }
    let batch_index = run.first_batch + offset % run.batch_count;
    let batch = batches[batch_index];
    if !in_view(view, moved(Sphere(batch.center, batch.radius), instance)) {
        return;
    }
    // Skip levels that are too fine or too coarse for all of the batch.
    let reach = moved(Sphere(batch.lod_center, batch.lod_radius), instance);
    let distance = length(reach.center - frame.camera);
    let detail = view.detail * instance.scale;
    if batch.largest_parent_error * detail <= max(distance - reach.radius, view.nearest)
        || batch.smallest_error * detail > max(distance + reach.radius, view.nearest) {
        return;
    }
    let slot = atomicAdd(&work_args[order.view * 4u + 3u], 1u);
    if slot < MOST_WORK {
        work_out[order.first_work + slot] = vec2u(index, batch_index);
        if slot % WORK_ROW == 0u {
            atomicAdd(&work_args[order.view * 4u], 1u);
        }
    }
}

// ---- Clusters ----

@group(1) @binding(0) var<storage, read> work: array<vec2u>;
@group(1) @binding(1) var<storage, read_write> visible_out: array<vec2u>;
@group(1) @binding(2) var<storage, read_write> draw_args: array<atomic<u32>>;
@group(1) @binding(3) var<storage, read> pyramid: array<f32>;
@group(1) @binding(4) var<storage, read_write> retry_out: array<vec2u>;
@group(1) @binding(5) var<storage, read_write> retry_args: array<atomic<u32>>;
@group(1) @binding(6) var<storage, read> work_count: array<u32>;
// For the second step: the number of clusters in `work`.
@group(1) @binding(4) var<storage, read> retry_count: array<u32>;

struct Eye {
    position: vec3f,
    forward: vec3f,
    right: vec3f,
    up: vec3f,
}

// The smallest rectangle on screen around a sphere, after Mara and McGuire,
// "2D Polyhedral Bounds of a Clipped, Perspective-Projected 3D Sphere" (2013).
fn hidden(eye: Eye, s: Sphere) -> bool {
    let offset = s.center - eye.position;
    let half_size = vec2f(length(eye.right), length(eye.up));
    let c = vec3f(dot(offset, eye.right) / half_size.x, dot(offset, eye.up) / half_size.y, dot(offset, eye.forward));
    let r = s.radius;
    if c.z < r + frame.near {
        return false;
    }
    let reach = c.z * c.z - r * r;
    let v = sqrt(c.xy * c.xy + reach);
    let low = (v * c.xy - c.z * r) / (v * c.z + c.xy * r) / half_size;
    let high = (v * c.xy + c.z * r) / (v * c.z - c.xy * r) / half_size;
    // Up is the other way round in textures.
    let from_ = clamp(vec2f(low.x, -high.y) * 0.5 + 0.5, vec2f(0.0), vec2f(1.0));
    let to = clamp(vec2f(high.x, -low.y) * 0.5 + 0.5, vec2f(0.0), vec2f(1.0));
    let size = vec2f(frame.pyramid_size);
    let extent = (to - from_) * size;
    let level = min(u32(ceil(log2(max(max(extent.x, extent.y), 1.0)))), frame.pyramid_levels - 1u);
    let level_size = max(frame.pyramid_size >> vec2u(level), vec2u(1u));
    let a = min(vec2u(from_ * vec2f(level_size)), level_size - 1u);
    let b = min(vec2u(to * vec2f(level_size)), level_size - 1u);
    let start = frame.pyramid_offsets[level / 4u][level % 4u];
    let farthest = min(
        min(pyramid[start + a.y * level_size.x + a.x], pyramid[start + a.y * level_size.x + b.x]),
        min(pyramid[start + b.y * level_size.x + a.x], pyramid[start + b.y * level_size.x + b.x]),
    );
    return frame.near / (c.z - r) < farthest;
}

fn cull_cluster(index: u32, cluster_index: u32) {
    let instance = instances[index];
    let cluster = clusters[cluster_index];
    let view = frame.views[order.view];
    let sphere = moved(Sphere(cluster.center, cluster.radius), instance);
    let material = materials[slots[instance.first_slot + cluster.section].material];
    if (material.flags & TRANSLUCENT) != 0u {
        return;
    }
    if order.phase != RETRY {
        // Exactly one of a cluster and its simpler version is fine enough, but
        // not too fine.
        let own = moved(Sphere(cluster.lod_center, cluster.lod_radius), instance);
        let parent = moved(Sphere(cluster.parent_center, cluster.parent_radius), instance);
        let detail = view.detail * instance.scale;
        if cluster.error * detail > max(length(own.center - frame.camera) - own.radius, view.nearest)
            || cluster.parent_error * detail
                <= max(length(parent.center - frame.camera) - parent.radius, view.nearest) {
            return;
        }
        let top = max(cluster.center.z + cluster.radius, 0.0) * instance.scale * 0.01;
        let bend = material.sway * top * top * 1.5;
        if !in_view(view, Sphere(sphere.center, sphere.radius + bend)) {
            return;
        }
        // Skip clusters that turn their back on the camera.
        let one_sided = (material.flags & TWO_SIDED) == 0u && material.sway == 0.0
            && (instance.flags & (DEFORMED | UNEVEN_SCALE | MIRRORED)) == 0u;
        if one_sided && order.view == 0u {
            let cone = unpack4x8snorm(cluster.cone);
            let axis = normalize(instance.normal * cone.xyz);
            let offset = sphere.center - frame.camera;
            if dot(offset, axis) >= cone.w * length(offset) + sphere.radius {
                return;
            }
        }
    }
    if order.phase == COLLECT {
        var before = sphere;
        if (instance.flags & DEFORMED) == 0u {
            before.center = vec4f(cluster.center, 1.0) * instance.previous;
        }
        let eye = Eye(frame.previous_camera, frame.previous_forward, frame.previous_right, frame.previous_up);
        if hidden(eye, before) {
            let n = atomicAdd(&retry_args[3], 1u);
            if n < REGION {
                retry_out[n] = vec2u(index, cluster_index);
                // One more group of 64.
                if n % 64u == 0u {
                    atomicAdd(&retry_args[0], 1u);
                }
            }
            return;
        }
    }
    draw(index, cluster_index, instance, material);
}

fn draw(index: u32, cluster_index: u32, instance: Instance, material: Material) {
    // For shadows, bodies that bend are among the special ones too.
    var special = (material.flags & MASKED) != 0u || (instance.flags & DEFORMED) != 0u;
    if order.view == 0u {
        special = (material.flags & (MASKED | TWO_SIDED)) != 0u || (instance.flags & MIRRORED) != 0u;
    }
    let region = order.region + u32(special);
    let n = atomicAdd(&draw_args[region * 4u + 1u], 1u);
    if n < REGION {
        visible_out[region * REGION + n] = vec2u(index, cluster_index);
    } else {
        // The list is full, and nothing after its end may be drawn.
        atomicSub(&draw_args[region * 4u + 1u], 1u);
    }
}

@compute @workgroup_size(64)
fn cull_clusters(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let slot = group.x * WORK_ROW + group.y;
    if slot >= min(work_count[order.view * 4u + 3u], MOST_WORK) {
        return;
    }
    let entry = work[order.first_work + slot];
    let batch = batches[entry.y];
    if local < batch.cluster_count {
        cull_cluster(entry.x, batch.first_cluster + local);
    }
}

@compute @workgroup_size(64)
fn retry_clusters(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let n = group.x * 64u + local;
    if n >= min(retry_count[3], REGION) {
        return;
    }
    let entry = work[n];
    let instance = instances[entry.x];
    let cluster = clusters[entry.y];
    let sphere = moved(Sphere(cluster.center, cluster.radius), instance);
    if !hidden(Eye(frame.camera, frame.forward, frame.right, frame.up), sphere) {
        draw(entry.x, entry.y, instance, materials[slots[instance.first_slot + cluster.section].material]);
    }
}
