// All meshes of the scene. The graphics card finds its way around in them on
// its own; content.rs puts them there.

struct Vertex {
    position: vec3f,
    // Octahedral, two signed 16-bit numbers.
    normal: u32,
    uv: vec2f,
    // The same; the lowest bit of the second number flips the third axis.
    tangent: u32,
    color: u32,
}

// Which joints pull at a vertex, and how much.
struct Skin {
    // Two numbers of 16 bits each.
    joints: array<u32, 2>,
    weights: array<f32, 4>,
}

// Up to 128 triangles. See mesh.rs in ferrum_asset for how they are made.
struct Cluster {
    center: vec3f,
    radius: f32,
    lod_center: vec3f,
    lod_radius: f32,
    parent_center: vec3f,
    parent_radius: f32,
    error: f32,
    parent_error: f32,
    cone: u32,
    first_vertex: u32,
    first_triangle: u32,
    triangle_count: u32,
    section: u32,
    unused: u32,
}

struct Batch {
    center: vec3f,
    radius: f32,
    lod_center: vec3f,
    lod_radius: f32,
    smallest_error: f32,
    largest_parent_error: f32,
    first_cluster: u32,
    cluster_count: u32,
}

// Mirrors `Instance` in frame.rs. A mat3x4f holds the three rows of a
// transform, so `vec4f(point, 1.0) * rows` applies it.
struct Instance {
    model: mat3x4f,
    previous: mat3x4f,
    normal: mat3x3f,
    color: vec3f,
    emissive: f32,
    metallic: f32,
    roughness: f32,
    flags: u32,
    first_slot: u32,
    first_vertex: u32,
    // Only for what is DEFORMED: who pulls at its first vertex, and where its
    // joints are now and were in the last frame.
    first_skin: u32,
    first_joint: u32,
    previous_joint: u32,
    // A sphere around it in the world.
    center: vec3f,
    radius: f32,
    // The largest of its three scales.
    scale: f32,
    // How far the triangles for ray tracing may be off, before scaling.
    ray_error: f32,
    // Makes things that are the same differ a little.
    seed: f32,
    // How far away it can be seen. 0 for things that are always there.
    reach: f32,
}

const GRID_WORLD = 1u;
const GRID_OBJECT = 2u;
const MOVES = 4u;
const CASTS_SHADOW = 8u;
const MIRRORED = 16u;
// Bent by a skeleton, so that nothing known about its clusters holds. Its
// vertices are the mesh as it was modelled, see `bent`.
const DEFORMED = 32u;
const UNEVEN_SCALE = 64u;

// One material of an instance: where its triangles for ray tracing start and
// what they look like.
struct SectionSlot {
    first_index: u32,
    material: u32,
    // 1 when it has the shape of its material's pictures.
    carved: u32,
}

// Mirrors `MaterialUniform` in content.rs.
struct Material {
    color: vec4f,
    emissive: vec3f,
    metallic: f32,
    roughness: f32,
    normal_strength: f32,
    refraction: f32,
    thin: f32,
    uv_scale: vec2f,
    flags: u32,
    shader: u32,
    // Colour, normals, surface, glow.
    textures: vec4u,
    // What the pictures look like on average.
    average_color: vec4f,
    average_surface: vec4f,
    average_emissive: vec4f,
    parameters: array<vec4f, 2>,
    // How far, in cm, wind moves a point one metre above the ground.
    sway: f32,
    // Way through it, in cm, after which light has taken on its colour. Zero
    // for things as thin as a window.
    absorption: f32,
    // Materials that share this surface, and their numbers.
    layer_count: u32,
    // How much large patches differ, which hides that pictures repeat.
    variation: f32,
    layers: array<vec4u, 2>,
    // How deep hollows are, compared to the size of the pictures.
    relief: f32,
    // The picture of how much places stand out.
    heights: u32,
    // How much light wraps around the terminator. Skin has some.
    wrap: f32,
}

const PLAIN = 1u;
const MASKED = 2u;
const TRANSLUCENT = 4u;
const TWO_SIDED = 8u;
const WORLD_MAPPING = 16u;

// Leaves and grass are lit by the normals they were made with from both sides,
// because those follow the shape of the whole plant.
fn is_leaf(material: Material) -> bool {
    return (material.flags & TWO_SIDED) != 0u && material.thin > 0.0;
}

@group(2) @binding(0) var<storage, read> instances: array<Instance>;
@group(2) @binding(1) var<storage, read> vertices: array<Vertex>;
@group(2) @binding(2) var<storage, read> indices: array<u32>;
@group(2) @binding(3) var<storage, read> clusters: array<Cluster>;
@group(2) @binding(4) var<storage, read> cluster_vertices: array<u32>;
@group(2) @binding(5) var<storage, read> cluster_triangles: array<u32>;
@group(2) @binding(6) var<storage, read> batches: array<Batch>;
@group(2) @binding(7) var<storage, read> slots: array<SectionSlot>;
@group(2) @binding(8) var<storage, read> materials: array<Material>;
@group(2) @binding(9) var<storage, read> skins: array<Skin>;
// From meshes as they were modelled to how they are posed.
@group(2) @binding(10) var<storage, read> joints: array<mat3x4f>;

fn unpack_unit(packed: u32) -> vec3f {
    return decode_normal(max(unpack2x16snorm(packed), vec2f(-1.0)));
}

fn pack_unit(v: vec3f) -> u32 {
    return pack2x16snorm(encode_normal(v));
}

// What the joints of a body do to a vertex.
fn bend(skin_index: u32, first_joint: u32) -> mat3x4f {
    let skin = skins[skin_index];
    var rows = mat3x4f();
    for (var i = 0u; i < 4u; i++) {
        let joint = (skin.joints[i / 2u] >> ((i % 2u) * 16u)) & 0xffffu;
        rows += joints[first_joint + joint] * skin.weights[i];
    }
    return rows;
}

// A vertex of a mesh that is DEFORMED, by its number there, where its joints
// have moved it.
fn bent(instance: Instance, number: u32, rest: Vertex) -> Vertex {
    var vertex = rest;
    let rows = bend(instance.first_skin + number, instance.first_joint);
    vertex.position = vec4f(rest.position, 1.0) * rows;
    vertex.normal = pack_unit(normalize(vec4f(unpack_unit(rest.normal), 0.0) * rows));
    let tangent = normalize(vec4f(unpack_unit(rest.tangent & 0xfffeffffu), 0.0) * rows);
    vertex.tangent = (pack_unit(tangent) & 0xfffeffffu) | (rest.tangent & 0x10000u);
    return vertex;
}

// Only its place, now and in the last frame.
fn bent_point(instance: Instance, number: u32, rest: vec3f) -> vec3f {
    return vec4f(rest, 1.0) * bend(instance.first_skin + number, instance.first_joint);
}

fn bent_point_before(instance: Instance, number: u32, rest: vec3f) -> vec3f {
    return vec4f(rest, 1.0) * bend(instance.first_skin + number, instance.previous_joint);
}

// Number of a vertex within its mesh.
fn cluster_corner(cluster: Cluster, triangle: u32, corner: u32) -> u32 {
    let packed = cluster_triangles[cluster.first_triangle + triangle];
    return cluster_vertices[cluster.first_vertex + ((packed >> (corner * 8u)) & 255u)];
}

// Plants bend more the higher up they are, in gusts that travel with the wind.
fn sway(material: Material, instance: Instance, local: vec3f, world: vec3f, time: f32) -> vec3f {
    if material.sway == 0.0 {
        return vec3f(0.0);
    }
    let height = max(local.z * instance.scale, 0.0) * 0.01;
    let gust = sin(dot(world.xy, vec2f(0.0021, 0.0013)) - time * 1.3) * 0.5 + 0.7;
    let flutter = vec2f(sin(time * 3.1 + instance.seed * 40.0), cos(time * 2.6 + instance.seed * 70.0));
    return vec3f(vec2f(0.8, 0.6) * gust + flutter * 0.25, 0.0) * material.sway * height * height;
}

// Small things shrink into the ground before they are out of reach, each at
// another distance. Returns their size from 0 to 1.
fn presence(instance: Instance, eye: vec3f) -> f32 {
    if instance.reach == 0.0 {
        return 1.0;
    }
    let own = instance.reach * (0.45 + 0.55 * sqrt(instance.seed));
    return saturate((own - length(instance.center - eye)) / (instance.reach * 0.1));
}

fn placed(instance: Instance, material: Material, position: vec3f) -> vec3f {
    let world = vec4f(position * presence(instance, frame.camera), 1.0) * instance.model;
    return world + sway(material, instance, position, world, frame.time);
}

fn placed_before(instance: Instance, material: Material, position: vec3f) -> vec3f {
    let world = vec4f(position * presence(instance, frame.previous_camera), 1.0) * instance.previous;
    return world + sway(material, instance, position, world, frame.previous_time);
}
