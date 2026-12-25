// Sorts the list of particles by distance, far ones first: a bitonic sort in
// which all comparisons go the same way, so that any number of them works.

struct Order {
    // Size of the blocks that are merged.
    block: u32,
}
var<immediate> order: Order;

@group(1) @binding(0) var<storage, read_write> list: array<vec2u>;
@group(1) @binding(1) var<storage, read> count: array<u32>;

// What to draw at the end, and before that how often each pass has to run.
struct Args {
    x: u32,
    y: u32,
    z: u32,
    unused: u32,
}
@group(1) @binding(2) var<storage, read_write> args: array<Args>;

const LOCAL = 512u;
const FIRST_LEVEL = 10u;
const LEVELS = 11u;

fn total() -> u32 {
    return min(count[0], arrayLength(&list));
}

@compute @workgroup_size(1)
fn prepare() {
    let n = total();
    // Two triangles for each.
    args[0] = Args(6u, n, 0u, 0u);
    let parts = (n + LOCAL - 1u) / LOCAL;
    args[1] = Args(parts, 1u, 1u, 0u);
    // Blocks of 1024, 2048 and so on, as long as there is something to merge.
    for (var i = 0u; i < LEVELS; i++) {
        let block = 1u << (FIRST_LEVEL + i);
        let needed = n > block / 2u;
        let pairs = (n + block - 1u) / block * (block / 2u);
        args[2u + i * 2u] = Args(select(0u, (pairs + 255u) / 256u, needed), 1u, 1u, 0u);
        args[3u + i * 2u] = Args(select(0u, parts, needed), 1u, 1u, 0u);
    }
}

var<workgroup> part: array<vec2u, 512>;

fn compare_part(a: u32, b: u32) {
    if part[a].x < part[b].x {
        let kept = part[a];
        part[a] = part[b];
        part[b] = kept;
    }
}

fn load(base: u32, i: u32) {
    // Missing ones count as the nearest and stay at the end.
    if base + i < total() {
        part[i] = list[base + i];
    } else {
        part[i] = vec2u(0u);
    }
}

fn store(base: u32, i: u32) {
    if base + i < total() {
        list[base + i] = part[i];
    }
}

@compute @workgroup_size(256)
fn sort_parts(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) t: u32) {
    let base = group.x * LOCAL;
    load(base, t * 2u);
    load(base, t * 2u + 1u);
    for (var block = 2u; block <= LOCAL; block *= 2u) {
        workgroupBarrier();
        let half = block / 2u;
        let start = t / half * block;
        compare_part(start + t % half, start + block - 1u - t % half);
        for (var size = half; size >= 2u; size /= 2u) {
            workgroupBarrier();
            let a = t / (size / 2u) * size + t % (size / 2u);
            compare_part(a, a + size / 2u);
        }
    }
    workgroupBarrier();
    store(base, t * 2u);
    store(base, t * 2u + 1u);
}

@compute @workgroup_size(256)
fn merge_parts(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) t: u32) {
    let base = group.x * LOCAL;
    load(base, t * 2u);
    load(base, t * 2u + 1u);
    for (var size = LOCAL; size >= 2u; size /= 2u) {
        workgroupBarrier();
        let a = t / (size / 2u) * size + t % (size / 2u);
        compare_part(a, a + size / 2u);
    }
    workgroupBarrier();
    store(base, t * 2u);
    store(base, t * 2u + 1u);
}

fn compare_list(a: u32, b: u32) {
    if b >= total() {
        return;
    }
    let first = list[a];
    let second = list[b];
    if first.x < second.x {
        list[a] = second;
        list[b] = first;
    }
}

@compute @workgroup_size(256)
fn flip(@builtin(global_invocation_id) id: vec3u) {
    let half = order.block / 2u;
    let start = id.x / half * order.block;
    compare_list(start + id.x % half, start + order.block - 1u - id.x % half);
}

@compute @workgroup_size(256)
fn spread(@builtin(global_invocation_id) id: vec3u) {
    let half = order.block / 2u;
    let a = id.x / half * order.block + id.x % half;
    compare_list(a, a + half);
}
