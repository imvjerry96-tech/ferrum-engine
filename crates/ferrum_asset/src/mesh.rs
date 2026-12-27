//! Triangle meshes, prepared for a renderer that picks its own level of detail.
//!
//! A mesh is cut into clusters of up to 128 triangles. Groups of clusters are
//! simplified together into coarser ones, again and again, until only a few are
//! left. Any mix of coarse and fine clusters fits together without cracks, so
//! the graphics card can choose for every cluster on its own how much detail a
//! place on screen deserves.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt,
    sync::Arc,
};

use bytemuck::{Pod, Zeroable};
use ferrum_core::{Vec2, Vec3, Vec4, vec3};
use meshopt::{
    ClodGroup, TangentOptions, VertexDataAdapter, clod_local_indices, compute_cluster_bounds, generate_normals,
    generate_tangents,
};
use rayon::prelude::*;

use crate::{
    AssetId, Mapping, Material, Skeleton,
    clusters::{self, Piece},
    derived::{self, Origin, Reader, Writer},
    relief, thinning,
};

pub const CLUSTER_TRIANGLES: usize = 128;
/// Clusters that are considered for drawing in one go.
pub const BATCH_CLUSTERS: usize = 64;
/// Edges sharper than this stay sharp when a file comes without normals.
const CREASE_ANGLE: f32 = 40.0;

/// A point of a mesh in the form artists and code produce it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Point {
    pub position: Vec3,
    /// Zero asks for one to be computed.
    pub normal: Vec3,
    pub uv: Vec2,
    /// Direction of growing u, and which way v grows. Zero asks for one to be computed.
    pub tangent: Vec4,
    pub color: Vec4,
}

impl Default for Point {
    fn default() -> Self {
        Self { position: Vec3::ZERO, normal: Vec3::ZERO, uv: Vec2::ZERO, tangent: Vec4::ZERO, color: Vec4::ONE }
    }
}

/// Which joints a point follows, and how much each.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Skin {
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

/// Triangles of one material, as read from a file or made by code. Counting
/// clockwise around a triangle seen from the front.
#[derive(Clone, Debug, Default)]
pub struct Geometry {
    pub points: Vec<Point>,
    /// Empty, or one per point.
    pub skin: Vec<Skin>,
    pub indices: Vec<u32>,
    /// Number of the material in the mesh's list.
    pub material: usize,
    /// Never stands in the way, like leaves.
    pub passable: bool,
    /// Gives the surface the real shape of its material's pictures, with points
    /// this many centimetres apart.
    pub relief: Option<f32>,
    /// Morph targets of this part: a name and one offset per point, before
    /// any simplification.
    pub morphs: Vec<(String, Vec<Vec3>)>,
    /// The weights the file asked for, one per morph.
    pub weights: Vec<f32>,
}

/// One morph target: a name and one offset per vertex of the mesh it rides.
#[derive(Clone, Debug)]
pub struct Morph {
    pub name: String,
    pub deltas: Vec<Vec3>,
}

/// How a mesh is prepared.
#[derive(Clone, Copy, Debug)]
pub struct BuildOptions {
    /// Ray tracing and collision use a simpler version of meshes with more
    /// triangles than this.
    pub proxy_triangles: usize,
    /// Open edges stay as they are at every level of detail, for meshes that
    /// lie side by side like tiles.
    pub fixed_edges: bool,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self { proxy_triangles: 60_000, fixed_edges: false }
    }
}

/// Mirrors `Vertex` in geometry.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: u32,
    pub uv: Vec2,
    pub tangent: u32,
    pub color: u32,
}

/// Mirrors `Cluster` in geometry.wgsl. Spheres and errors are in the mesh's own space.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Cluster {
    pub center: Vec3,
    pub radius: f32,
    /// Fine enough to be drawn when `error`, seen at this sphere, is too small to notice.
    pub lod_center: Vec3,
    pub lod_radius: f32,
    /// Too fine when the error of the coarser version is too small to notice, too.
    pub parent_center: Vec3,
    pub parent_radius: f32,
    pub error: f32,
    pub parent_error: f32,
    /// Four signed bytes: the average direction it faces, and how far that spreads.
    pub cone: u32,
    /// Start in [`Mesh::cluster_vertices`].
    pub first_vertex: u32,
    /// Start in [`Mesh::cluster_triangles`].
    pub first_triangle: u32,
    pub triangle_count: u32,
    pub section: u32,
    pub unused: u32,
}

/// Mirrors `Batch` in geometry.wgsl: neighbouring clusters of the same level of detail.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Batch {
    pub center: Vec3,
    pub radius: f32,
    pub lod_center: Vec3,
    pub lod_radius: f32,
    pub smallest_error: f32,
    pub largest_parent_error: f32,
    pub first_cluster: u32,
    pub cluster_count: u32,
}

/// The part of a mesh that has one material.
#[derive(Clone, Debug)]
pub struct Section {
    pub material: usize,
    /// Range in [`Mesh::indices`].
    pub first_index: u32,
    pub index_count: u32,
    pub passable: bool,
    /// Has the shape of its material's pictures, which stick to it wherever it goes.
    pub carved: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
    pub center: Vec3,
    pub radius: f32,
}

impl Bounds {
    pub fn of(points: impl Iterator<Item = Vec3> + Clone) -> Self {
        let min = points.clone().fold(Vec3::INFINITY, Vec3::min);
        let max = points.clone().fold(Vec3::NEG_INFINITY, Vec3::max);
        if min.x > max.x {
            return Self::default();
        }
        let center = (min + max) * 0.5;
        Self { min, max, center, radius: points.map(|p| p.distance(center)).fold(0.0, f32::max) }
    }
}

/// A finished mesh.
pub struct Mesh {
    pub id: AssetId,
    pub name: String,
    pub vertices: Vec<Vertex>,
    /// Empty, or one per vertex.
    pub skin: Vec<Skin>,
    pub clusters: Vec<Cluster>,
    pub batches: Vec<Batch>,
    /// Which vertices the clusters use.
    pub cluster_vertices: Vec<u32>,
    /// Corners of the clusters' triangles, one byte each, counting within the cluster.
    pub cluster_triangles: Vec<u32>,
    pub sections: Vec<Section>,
    /// Plain triangles for ray tracing, collision and see-through materials.
    pub indices: Vec<u32>,
    /// How far `indices` may be off the full detail.
    pub proxy_error: f32,
    pub materials: Vec<Arc<Material>>,
    pub bounds: Bounds,
    pub skeleton: Option<Arc<Skeleton>>,
    /// Shape keys of the mesh, one per vertex of `vertices`.
    pub morphs: Vec<Morph>,
    /// The current weight of every morph.
    pub weights: Vec<f32>,
}

impl fmt::Debug for Mesh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Mesh({}, {} triangles)", self.name, self.triangle_count())
    }
}

impl Mesh {
    /// The same mesh with a new vertex list: clusters, batches, sections and
    /// indices stay put, the bounds are recomputed. What the sculpt brush
    /// publishes back into the asset cache.
    pub fn with_vertices(&self, vertices: Vec<Vertex>) -> Mesh {
        let bounds = Bounds::of(vertices.iter().map(|v| v.position));
        Mesh {
            id: self.id,
            name: self.name.clone(),
            vertices,
            skin: self.skin.clone(),
            clusters: self.clusters.clone(),
            batches: self.batches.clone(),
            cluster_vertices: self.cluster_vertices.clone(),
            cluster_triangles: self.cluster_triangles.clone(),
            sections: self.sections.clone(),
            indices: self.indices.clone(),
            proxy_error: self.proxy_error,
            materials: self.materials.clone(),
            bounds,
            skeleton: self.skeleton.clone(),
            morphs: self.morphs.clone(),
            weights: self.weights.clone(),
        }
    }

    /// The same mesh with every morph blended in at the given weights: each
    /// vertex moves by the weighted sum of its offsets, before skinning, the
    /// way glTF spells it.
    pub fn morphed(&self, weights: &[f32]) -> Mesh {
        let mut out = self.with_vertices(
            self.vertices
                .iter()
                .enumerate()
                .map(|(index, vertex)| {
                    let mut position = vertex.position;
                    for (morphism, weight) in self.morphs.iter().zip(weights) {
                        if let Some(delta) = morphism.deltas.get(index) {
                            position += *delta * weight;
                        }
                    }
                    Vertex { position, ..*vertex }
                })
                .collect(),
        );
        out.weights = weights.to_vec();
        // The blend is a snapshot, so it gets its own id: the GPU cache keys
        // meshes by id, and sharing the base's id would serve the base's stale
        // upload instead of these vertices. `with_vertices` — the sculpt path —
        // publishes in place and keeps the id.
        out.id = AssetId::new();
        out
    }

    pub fn build(
        name: impl Into<String>,
        parts: Vec<Geometry>,
        materials: Vec<Arc<Material>>,
        skeleton: Option<Arc<Skeleton>>,
    ) -> Self {
        Self::build_with(name, parts, materials, skeleton, BuildOptions::default())
    }

    pub fn build_with(
        name: impl Into<String>,
        parts: Vec<Geometry>,
        materials: Vec<Arc<Material>>,
        skeleton: Option<Arc<Skeleton>>,
        options: BuildOptions,
    ) -> Self {
        let name = name.into();
        let origin = || origin(&parts, &materials, options);
        let made = |mesh: &Self, out: &mut Writer| mesh.write(out);
        let found = |from: &mut Reader| Self::read(from);
        let mesh = derived::remember(origin, found, made, || Self::make(parts.clone(), &materials, options));
        Self { id: AssetId::new(), name, materials, skeleton, ..mesh }
    }

    fn make(mut parts: Vec<Geometry>, materials: &[Arc<Material>], options: BuildOptions) -> Self {
        parts.par_iter_mut().for_each(|part| {
            if let (Some(step), Some(material)) = (part.relief, materials.get(part.material)) {
                relief::carve(part, material, step);
            }
        });
        let mut mesh = Self {
            bounds: Bounds::of(parts.iter().flat_map(|part| part.points.iter().map(|p| p.position))),
            ..Self::empty()
        };
        let all_triangles = parts.iter().map(|part| part.indices.len() / 3).sum::<usize>().max(1);
        // Clusters with the number of simplifications they went through.
        let mut leveled = Vec::new();
        for part in parts {
            let share = part.indices.len() / 3 * options.proxy_triangles / all_triangles;
            mesh.add_section(part, share, options.fixed_edges, &mut leveled);
        }
        // Batches hold clusters of one level only, so that whole batches can be skipped.
        leveled.sort_by_key(|(level, _)| *level);
        for same_level in leveled.chunk_by(|a, b| a.0 == b.0) {
            for chunk in same_level.chunks(BATCH_CLUSTERS) {
                let first_cluster = mesh.clusters.len() as u32;
                mesh.clusters.extend(chunk.iter().map(|(_, cluster)| *cluster));
                mesh.batches.push(Batch::around(&mesh.clusters[first_cluster as usize..], first_cluster));
            }
        }
        mesh
    }

    fn empty() -> Self {
        Self {
            id: AssetId::new(),
            name: String::new(),
            vertices: Vec::new(),
            skin: Vec::new(),
            clusters: Vec::new(),
            batches: Vec::new(),
            cluster_vertices: Vec::new(),
            cluster_triangles: Vec::new(),
            sections: Vec::new(),
            indices: Vec::new(),
            proxy_error: 0.0,
            materials: Vec::new(),
            bounds: Bounds::default(),
            skeleton: None,
            morphs: Vec::new(),
            weights: Vec::new(),
        }
    }

    fn write(&self, out: &mut Writer) {
        out.put(&self.vertices);
        out.put(&self.skin);
        out.put(&self.clusters);
        out.put(&self.batches);
        out.put(&self.cluster_vertices);
        out.put(&self.cluster_triangles);
        out.put(&self.indices);
        let sections = self
            .sections
            .iter()
            .map(|s| [s.material as u32, s.first_index, s.index_count, u32::from(s.passable), u32::from(s.carved)]);
        out.put(&sections.collect::<Vec<_>>());
        let Bounds { min, max, center, radius } = self.bounds;
        out.put(&[min, max, center, vec3(radius, self.proxy_error, 0.0)]);
        out.put(&[self.morphs.len() as u32]);
        for morph in &self.morphs {
            out.put(&[morph.name.len() as u32]);
            out.put(morph.name.as_bytes());
            out.put(&morph.deltas);
        }
        out.put(&self.weights);
    }

    fn read(from: &mut Reader) -> Option<Self> {
        let mut mesh = Self {
            vertices: from.take()?,
            skin: from.take()?,
            clusters: from.take()?,
            batches: from.take()?,
            cluster_vertices: from.take()?,
            cluster_triangles: from.take()?,
            indices: from.take()?,
            ..Self::empty()
        };
        let sections = from.take::<[u32; 5]>()?.into_iter();
        let section = |[material, first_index, index_count, passable, carved]: [u32; 5]| Section {
            material: material as usize,
            first_index,
            index_count,
            passable: passable == 1,
            carved: carved == 1,
        };
        mesh.sections = sections.map(section).collect();
        let [min, max, center, more] = from.take::<Vec3>()?.try_into().ok()?;
        mesh.bounds = Bounds { min, max, center, radius: more.x };
        mesh.proxy_error = more.y;
        let count = from.take::<u32>()?.first().copied()? as usize;
        let mut morphs = Vec::with_capacity(count);
        for _ in 0..count {
            let _len = from.take::<u32>()?;
            let bytes: Vec<u8> = from.take()?;
            let name = String::from_utf8(bytes).ok()?;
            morphs.push(Morph { name, deltas: from.take()? });
        }
        mesh.morphs = morphs;
        mesh.weights = from.take()?;
        Some(mesh)
    }

    /// What the triangle nearest to a point is made of.
    pub fn surface_at(&self, point: Vec3) -> &str {
        if self.materials.iter().all(|material| material.surface == self.materials[0].surface) {
            return self.materials.first().map_or("", |material| &material.surface);
        }
        let distance = |triangle: &[u32; 3]| {
            let [a, b, c] = [0, 1, 2].map(|i| self.vertices[triangle[i] as usize].position);
            nearest_on_triangle(point, a, b, c).distance_squared(point)
        };
        let sections = self.sections.iter().filter_map(|section| {
            let triangles = &self.indices[section.first_index as usize..][..section.index_count as usize];
            Some((triangles.as_chunks().0.iter().map(distance).min_by(f32::total_cmp)?, section.material))
        });
        let nearest = sections.min_by(|a, b| a.0.total_cmp(&b.0));
        nearest.map_or("", |(_, material)| &self.materials[material].surface)
    }

    /// How many triangles ray tracing and collision use.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// How many triangles it has at the highest level of detail.
    pub fn finest_triangle_count(&self) -> usize {
        self.clusters.iter().filter(|c| c.error == 0.0).map(|c| c.triangle_count as usize).sum()
    }

    /// Points and triangles that things collide with.
    pub fn solid(&self) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut moved = vec![u32::MAX; self.vertices.len()];
        let (mut points, mut triangles) = (Vec::new(), Vec::new());
        for section in self.sections.iter().filter(|s| !s.passable) {
            let range = section.first_index as usize..(section.first_index + section.index_count) as usize;
            triangles.extend(self.indices[range].as_chunks::<3>().0.iter().map(|corners| {
                corners.map(|i| {
                    let slot = &mut moved[i as usize];
                    if *slot == u32::MAX {
                        *slot = points.len() as u32;
                        points.push(self.vertices[i as usize].position);
                    }
                    *slot
                })
            }));
        }
        (points, triangles)
    }

    fn add_section(
        &mut self,
        mut part: Geometry,
        proxy_triangles: usize,
        fixed_edges: bool,
        leveled: &mut Vec<(i32, Cluster)>,
    ) {
        let (material, passable, carved) = (part.material, part.passable, part.relief.is_some());
        let before = part.points.len();
        let morphs = std::mem::take(&mut part.morphs);
        let weights = std::mem::take(&mut part.weights);
        let originals: Vec<[u64; 3]> = part
            .points
            .iter()
            .map(|point| [
                point.position.x.to_bits() as u64,
                point.position.y.to_bits() as u64,
                point.position.z.to_bits() as u64,
            ])
            .collect();
        let (mut vertices, mut skin, indices) = prepare(part);
        if indices.is_empty() {
            return;
        }
        let section = self.sections.len() as u32;
        let base = self.vertices.len() as u32;
        let leaves = passable.then(|| thinning::leaves(&vertices, &indices)).flatten();
        let (groups, found) = match leaves {
            Some(leaves) => thinning::build(leaves, &mut vertices, &mut skin),
            None => simplify(&mut vertices, &mut skin, &indices, passable, fixed_edges),
        };
        // Morph deltas ride along only while every vertex survived the build;
        // a simplified mesh loses its shape keys rather than misalign them.
        if vertices.len() == before {
            // The build may reorder vertices; carry every delta to the vertex
            // it was measured on, found by its position.
            let orig_of: std::collections::HashMap<[u64; 3], usize> = originals
                .iter()
                .enumerate()
                .map(|(i, key)| (*key, i))
                .collect();
            for (name, deltas) in morphs {
                let mut aligned = Vec::with_capacity(vertices.len());
                let mut every = true;
                for vertex in &vertices {
                    let key = [
                        vertex.position.x.to_bits() as u64,
                        vertex.position.y.to_bits() as u64,
                        vertex.position.z.to_bits() as u64,
                    ];
                    match orig_of.get(&key) {
                        Some(&original) => aligned.push(deltas[original]),
                        None => {
                            every = false;
                            break;
                        }
                    }
                }
                if !every {
                    continue;
                }
                match self.morphs.iter_mut().find(|m| m.name == name) {
                    Some(morph) => morph.deltas.extend(aligned),
                    None => self.morphs.push(Morph { name, deltas: aligned }),
                }
            }
            if self.weights.is_empty() && !weights.is_empty() {
                self.weights = weights;
            }
        }
        let positions = VertexDataAdapter::new(bytemuck::cast_slice(&vertices), size_of::<Vertex>(), 0)
            .expect("vertices start with their position");

        for cluster in &found {
            let bounds = compute_cluster_bounds(&cluster.indices, &positions);
            let (local, corners) = clod_local_indices(&cluster.indices);
            let own = (cluster.refined >= 0).then(|| groups[cluster.refined as usize].simplified);
            let parent = groups[cluster.group].simplified;
            let axis = bounds.cone_axis_s8.map(|x| x as u8);
            leveled.push((
                groups[cluster.group].depth,
                Cluster {
                    center: bounds.center.into(),
                    radius: bounds.radius,
                    lod_center: own.map_or(bounds.center, |b| b.center).into(),
                    lod_radius: own.map_or(bounds.radius, |b| b.radius),
                    parent_center: parent.center.into(),
                    parent_radius: parent.radius,
                    error: own.map_or(0.0, |b| b.error),
                    parent_error: parent.error.min(1e30),
                    cone: u32::from_le_bytes([axis[0], axis[1], axis[2], bounds.cone_cutoff_s8 as u8]),
                    first_vertex: self.cluster_vertices.len() as u32,
                    first_triangle: self.cluster_triangles.len() as u32,
                    triangle_count: corners.len() as u32 / 3,
                    section,
                    unused: 0,
                },
            ));
            self.cluster_vertices.extend(local.iter().map(|v| v + base));
            self.cluster_triangles
                .extend(corners.chunks(3).map(|t| u32::from(t[0]) | u32::from(t[1]) << 8 | u32::from(t[2]) << 16));
        }

        // The proxy is the finest mix of clusters that stays within the budget.
        let groups = &groups;
        let error_of = |c: &Piece| if c.refined < 0 { 0.0 } else { groups[c.refined as usize].simplified.error };
        let cut =
            |limit: f32| found.iter().filter(move |c| error_of(c) <= limit && groups[c.group].simplified.error > limit);
        let mut errors: Vec<f32> = found.iter().map(error_of).collect();
        errors.sort_by(f32::total_cmp);
        errors.dedup();
        let too_many = |limit: &f32| cut(*limit).map(|c| c.indices.len() / 3).sum::<usize>() > proxy_triangles.max(500);
        let limit = errors[errors.partition_point(too_many).min(errors.len() - 1)];
        let first_index = self.indices.len() as u32;
        self.indices.extend(cut(limit).flat_map(|c| c.indices.iter().map(|i| i + base)));
        self.proxy_error = self.proxy_error.max(limit);

        let index_count = self.indices.len() as u32 - first_index;
        self.sections.push(Section { material, first_index, index_count, passable, carved });
        if !skin.is_empty() || !self.skin.is_empty() {
            self.skin.resize(self.vertices.len(), Skin::default());
            self.skin.extend(skin);
        }
        self.vertices.extend(vertices);
        if !self.skin.is_empty() {
            self.skin.resize(self.vertices.len(), Skin::default());
        }
    }
}

/// Everything that [`Mesh::make`] looks at.
fn origin(parts: &[Geometry], materials: &[Arc<Material>], options: BuildOptions) -> Origin {
    let mut origin = Origin::new("mesh").with(&[options.proxy_triangles, usize::from(options.fixed_edges)]);
    for part in parts {
        origin = origin
            .with(&[part.material, usize::from(part.passable)])
            .with(&part.points)
            .with(&part.skin)
            .with(&part.indices)
            .with(part.relief.as_slice());
        if let (Some(_), Some(material)) = (part.relief, materials.get(part.material)) {
            let (kind, numbers) = match material.mapping {
                Mapping::Uv { repeat } => (0.0, Vec2::from(repeat)),
                Mapping::World { size } => (1.0, Vec2::splat(size)),
            };
            origin = origin.with(&[kind, numbers.x, numbers.y, material.textures.relief, material.depth]);
            if let Some(picture) = &material.textures.height {
                origin = origin.with(&[picture.width, picture.height]).with(&picture.levels[0]);
            }
        }
    }
    origin
}

/// Merges triangles step by step, and keeps all steps.
fn simplify(
    vertices: &mut Vec<Vertex>,
    skin: &mut Vec<Skin>,
    indices: &[u32],
    passable: bool,
    fixed_edges: bool,
) -> (Vec<ClodGroup>, Vec<Piece>) {
    // Changes of the normal count as errors, and seams between pieces of a
    // texture stay where they are. So do places where joints take over from
    // each other: a side may be flat now and bent later.
    let attributes: Vec<[f32; 8]> = vertices
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let n = unpack_unit(v.normal);
            let j = skin.get(i).map_or(Vec3::ZERO, joint_mark);
            [n.x, n.y, n.z, v.uv.x, v.uv.y, j.x, j.y, j.z]
        })
        .collect();
    let bends = bending(vertices, skin);
    let mut positions: Vec<[f32; 3]> = vertices.iter().map(|v| v.position.to_array()).collect();
    let fixed = if fixed_edges { open_edges(indices, vertices.len()) } else { Vec::new() };
    let input = clusters::Input {
        indices,
        positions: &mut positions,
        attributes: attributes.as_flattened(),
        weights: &[0.5, 0.5, 0.5, 0.0, 0.0, bends, bends, bends],
        seams: 0b11000,
        fixed: &fixed,
        widen: passable,
    };

    let mut groups = Vec::new();
    let mut found: Vec<Piece> = Vec::new();
    let mut widened = HashMap::new();
    clusters::build(CLUSTER_TRIANGLES, input, |group, clusters, positions| {
        let id = groups.len();
        groups.push(group);
        for cluster in clusters {
            let mut indices = cluster.indices.to_vec();
            // Coarser leaves are larger, so they have points of their own.
            for i in indices.iter_mut().filter(|_| passable) {
                let (old, now) = (*i as usize, positions[*i as usize]);
                if vertices[old].position.to_array() != now {
                    *i = *widened.entry((*i, now.map(f32::to_bits))).or_insert_with(|| {
                        vertices.push(Vertex { position: now.into(), ..vertices[old] });
                        if let Some(joints) = skin.get(old).copied() {
                            skin.push(joints);
                        }
                        vertices.len() as u32 - 1
                    });
                }
            }
            found.push(Piece { group: id, refined: cluster.refined, indices });
        }
        id as i32
    });
    (groups, found)
}

impl Batch {
    fn around(clusters: &[Cluster], first_cluster: u32) -> Self {
        let (center, radius) = enclose(clusters.iter().map(|c| (c.center, c.radius)));
        let (lod_center, lod_radius) = enclose(clusters.iter().map(|c| (c.parent_center, c.parent_radius)));
        Self {
            center,
            radius,
            lod_center,
            lod_radius,
            smallest_error: clusters.iter().map(|c| c.error).fold(f32::INFINITY, f32::min),
            largest_parent_error: clusters.iter().map(|c| c.parent_error).fold(0.0, f32::max),
            first_cluster,
            cluster_count: clusters.len() as u32,
        }
    }
}

/// Marks all points at the end of a surface, where triangles have no neighbour.
fn open_edges(indices: &[u32], points: usize) -> Vec<u8> {
    let edges = || indices.as_chunks::<3>().0.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]);
    let known: HashSet<(u32, u32)> = edges().collect();
    let mut open = vec![0; points];
    for (a, b) in edges().filter(|(a, b)| !known.contains(&(*b, *a))) {
        (open[a as usize], open[b as usize]) = (1, 1);
    }
    open
}

/// How far a point can be off, in cm, if it follows the wrong joint: about as
/// far as points that two joints share are from the axis of what they bend.
fn bending(vertices: &[Vertex], skin: &[Skin]) -> f32 {
    let mut shared: BTreeMap<(u16, u16), Vec<Vec3>> = BTreeMap::new();
    for (vertex, skin) in vertices.iter().zip(skin) {
        let mut pulls: Vec<_> = skin.joints.into_iter().zip(skin.weights).collect();
        pulls.sort_by(|a, b| b.1.total_cmp(&a.1));
        if pulls[1].1 > 0.1 {
            let (a, b) = (pulls[0].0, pulls[1].0);
            shared.entry((a.min(b), a.max(b))).or_default().push(vertex.position);
        }
    }
    let count: usize = shared.values().map(Vec::len).sum();
    let spread = |points: &Vec<Vec3>| -> f32 {
        let middle = points.iter().sum::<Vec3>() / points.len() as f32;
        points.iter().map(|point| point.distance(middle)).sum()
    };
    shared.values().map(spread).sum::<f32>() / count.max(1) as f32
}

/// A place that differs between joints and moves steadily from one to the next
/// where they share a point.
fn joint_mark(skin: &Skin) -> Vec3 {
    let mark = |joint: u16| {
        let around = f32::from(joint) * 0.618_034;
        crate::shapes::on_sphere(around, (1.0 - 2.0 * (f32::from(joint) * 0.754_877_7).fract()).acos())
    };
    skin.joints.iter().zip(skin.weights).map(|(joint, weight)| mark(*joint) * weight).sum()
}

/// A sphere around spheres.
pub(crate) fn enclose(spheres: impl Iterator<Item = (Vec3, f32)> + Clone) -> (Vec3, f32) {
    let min = spheres.clone().fold(Vec3::INFINITY, |m, (c, r)| m.min(c - r));
    let max = spheres.clone().fold(Vec3::NEG_INFINITY, |m, (c, r)| m.max(c + r));
    let center = (min + max) * 0.5;
    (center, spheres.map(|(c, r)| c.distance(center) + r).fold(0.0, f32::max))
}

/// Fills in missing normals and tangents and merges equal points.
fn prepare(mut part: Geometry) -> (Vec<Vertex>, Vec<Skin>, Vec<u32>) {
    let count = part.points.len() as u32;
    assert!(part.skin.is_empty() || part.skin.len() == part.points.len(), "skin data for every point");
    part.indices.truncate(part.indices.len() / 3 * 3);
    let in_range = part.indices.as_chunks::<3>().0.iter().filter(|t| t.iter().all(|i| *i < count));
    let solid = in_range.filter(|t| {
        let [a, b, c] = t.map(|i| part.points[i as usize].position);
        (b - a).cross(c - a).length_squared() > 0.0
    });
    let mut indices: Vec<u32> = solid.flatten().copied().collect();
    if indices.is_empty() {
        return Default::default();
    }

    if part.points.iter().any(|p| p.normal.length_squared() < 1e-12) {
        let positions: Vec<[f32; 3]> = part.points.iter().map(|p| p.position.to_array()).collect();
        let adapter = VertexDataAdapter::new(bytemuck::cast_slice(&positions), size_of::<[f32; 3]>(), 0)
            .expect("three numbers per point");
        let normals = generate_normals(Some(&indices), &adapter, CREASE_ANGLE.to_radians(), 0.0);
        split_corners(&mut part, &mut indices, |i, point| point.normal = normals[i].into());
    }
    for point in &mut part.points {
        point.normal = point.normal.normalize_or(Vec3::Z);
    }
    if part.points.iter().any(|p| p.tangent.truncate().length_squared() < 1e-12) {
        let positions: Vec<[f32; 3]> = part.points.iter().map(|p| p.position.to_array()).collect();
        let normals: Vec<[f32; 3]> = part.points.iter().map(|p| p.normal.to_array()).collect();
        let uvs: Vec<[f32; 2]> = part.points.iter().map(|p| p.uv.to_array()).collect();
        let tangents = generate_tangents(Some(&indices), &positions, &normals, &uvs, TangentOptions::Compatible);
        split_corners(&mut part, &mut indices, |i, point| point.tangent = tangents[i].into());
    }

    // Welding compares what is stored, after rounding.
    let vertices: Vec<Vertex> = part.points.iter().map(Vertex::from).collect();
    let key = |i: usize| (vertices[i], part.skin.get(i).copied().unwrap_or_default());
    let keys: Vec<WeldKey> = (0..vertices.len()).map(|i| WeldKey::from(key(i))).collect();
    let (unique, remap) = meshopt::generate_vertex_remap(&keys, Some(&indices));
    let indices = meshopt::remap_index_buffer(Some(&indices), keys.len(), &remap);
    let mut welded = vec![Vertex::zeroed(); unique];
    let mut skin = vec![Skin::default(); if part.skin.is_empty() { 0 } else { unique }];
    for (i, target) in remap.iter().enumerate().filter(|(_, target)| **target != u32::MAX) {
        welded[*target as usize] = vertices[i];
        if !part.skin.is_empty() {
            skin[*target as usize] = part.skin[i];
        }
    }
    (welded, skin, indices)
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct WeldKey([u32; 14]);

impl From<(Vertex, Skin)> for WeldKey {
    fn from((vertex, skin): (Vertex, Skin)) -> Self {
        let mut key = [0; 14];
        key[..8].copy_from_slice(bytemuck::cast_slice(&[vertex]));
        key[8..].copy_from_slice(bytemuck::cast_slice(&[skin]));
        Self(key)
    }
}

/// Gives every corner of every triangle a point of its own and changes it.
fn split_corners(part: &mut Geometry, indices: &mut [u32], change: impl Fn(usize, &mut Point)) {
    let corners = indices.iter().map(|i| *i as usize);
    if !part.skin.is_empty() {
        part.skin = corners.clone().map(|i| part.skin[i]).collect();
    }
    let mut points: Vec<Point> = corners.map(|i| part.points[i]).collect();
    points.iter_mut().enumerate().for_each(|(i, point)| change(i, point));
    part.points = points;
    indices.iter_mut().zip(0..).for_each(|(index, i)| *index = i);
}

impl From<&Point> for Vertex {
    fn from(point: &Point) -> Self {
        let flipped = u32::from(point.tangent.w < 0.0);
        let tangent = point.tangent.truncate().normalize_or(point.normal.any_orthonormal_vector());
        Self {
            position: point.position,
            normal: pack_unit(point.normal),
            uv: point.uv,
            // The lowest bit of y tells which way the third axis points.
            tangent: pack_unit(tangent) & !(1 << 16) | flipped << 16,
            color: u32::from_le_bytes(point.color.to_array().map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)),
        }
    }
}

/// The point of a triangle that is nearest to another one.
fn nearest_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let normal = (b - a).cross(c - a);
    let inside = |from: Vec3, to: Vec3| (to - from).cross(p - from).dot(normal) >= 0.0;
    if normal != Vec3::ZERO && inside(a, b) && inside(b, c) && inside(c, a) {
        return p - normal * ((p - a).dot(normal) / normal.length_squared());
    }
    let on_edge = |from: Vec3, to: Vec3| {
        let way = to - from;
        from + way * ((p - from).dot(way) / way.length_squared().max(1e-12)).clamp(0.0, 1.0)
    };
    let edges = [on_edge(a, b), on_edge(b, c), on_edge(c, a)];
    edges.into_iter().min_by(|x, y| x.distance_squared(p).total_cmp(&y.distance_squared(p))).unwrap_or(a)
}

/// A unit vector as two signed 16-bit numbers (octahedral mapping).
pub fn pack_unit(n: Vec3) -> u32 {
    let sum = n.x.abs() + n.y.abs() + n.z.abs();
    let (mut x, mut y) = (n.x / sum, n.y / sum);
    if n.z < 0.0 {
        (x, y) = ((1.0 - y.abs()) * sign(x), (1.0 - x.abs()) * sign(y));
    }
    let number = |v: f32| u32::from((v.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16);
    number(x) | number(y) << 16
}

pub fn unpack_unit(packed: u32) -> Vec3 {
    let number = |v: u32| (f32::from(v as u16 as i16) / 32767.0).max(-1.0);
    let (x, y) = (number(packed), number(packed >> 16));
    let z = 1.0 - x.abs() - y.abs();
    let folded = if z < 0.0 { vec3((1.0 - y.abs()) * sign(x), (1.0 - x.abs()) * sign(y), z) } else { vec3(x, y, z) };
    folded.normalize_or(Vec3::Z)
}

fn sign(v: f32) -> f32 {
    if v >= 0.0 { 1.0 } else { -1.0 }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use ferrum_core::vec2;

    use super::*;

    /// A bumpy sheet of `n` by `n` squares, one metre wide.
    fn sheet(n: u32) -> Geometry {
        let mut part = Geometry::default();
        for y in 0..=n {
            for x in 0..=n {
                let p = vec2(x as f32, y as f32) / n as f32;
                let z = (p.x * 9.0).sin() * (p.y * 7.0).cos() * 5.0;
                part.points.push(Point { position: (p * 100.0).extend(z), uv: p, ..Default::default() });
            }
        }
        for y in 0..n {
            for x in 0..n {
                let i = y * (n + 1) + x;
                part.indices.extend([i, i + 1, i + n + 2, i, i + n + 2, i + n + 1]);
            }
        }
        part
    }

    #[test]
    fn unit_vectors_survive_packing() {
        for i in 0..200 {
            let angle = i as f32 * 2.4;
            let z = 1.0 - i as f32 / 100.0;
            let n = vec3((1.0 - z * z).max(0.0).sqrt() * angle.cos(), (1.0 - z * z).max(0.0).sqrt() * angle.sin(), z);
            assert!(unpack_unit(pack_unit(n)).distance(n) < 1e-4, "{n}");
        }
    }

    #[test]
    fn parts_of_a_model_know_what_they_are_made_of() {
        let assets = crate::Assets::from_texts(&[
            ("oak.ron", r#"(surface: "wood")"#),
            ("tin.ron", r#"(surface: "metal")"#),
            (
                "stool.ron",
                r#"(
                    materials: {"seat": "oak.ron", "leg": "tin.ron"},
                    parts: [
                        (shape: Box(size: (40, 40, 4)), material: "seat", at: (0, 0, 40)),
                        (shape: Cylinder(radius: 3, height: 38), material: "leg", at: (0, 0, 19)),
                    ],
                )"#,
            ),
        ]);
        let stool = assets.mesh("stool.ron").unwrap();
        assert_eq!(stool.surface_at(vec3(15.0, -12.0, 42.0)), "wood");
        assert_eq!(stool.surface_at(vec3(3.0, 0.0, 10.0)), "metal");
        assert_eq!(assets.mesh("Cube").unwrap().surface_at(Vec3::ZERO), "", "nothing is known about it");
    }

    #[test]
    fn every_level_of_detail_is_a_closed_replacement() {
        let mesh = Mesh::build("sheet", vec![sheet(100)], Vec::new(), None);
        assert_eq!(mesh.vertices.len(), 101 * 101);
        assert_eq!(mesh.triangle_count(), 20_000);
        assert!(mesh.clusters.iter().all(|c| c.triangle_count as usize <= CLUSTER_TRIANGLES));
        let largest = mesh.clusters.iter().map(|c| c.error).fold(0.0, f32::max);
        let mut counts = Vec::new();
        for limit in [0.0, largest * 0.05, largest * 0.3, largest] {
            let drawn: Vec<_> = mesh.clusters.iter().filter(|c| c.error <= limit && c.parent_error > limit).collect();
            // In a sheet without holes only edges on the outline belong to one triangle.
            let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
            for cluster in &drawn {
                let first = cluster.first_triangle as usize;
                for t in &mesh.cluster_triangles[first..first + cluster.triangle_count as usize] {
                    let corner = |k: u32| mesh.cluster_vertices[(cluster.first_vertex + (t >> (8 * k) & 255)) as usize];
                    for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                        let (a, b) = (corner(a), corner(b));
                        *edges.entry((a.min(b), a.max(b))).or_default() += 1;
                    }
                }
            }
            for ((a, b), _) in edges.iter().filter(|(_, count)| **count == 1) {
                let on_outline = |v: &u32| {
                    let p = mesh.vertices[*v as usize].position;
                    p.x < 0.01 || p.y < 0.01 || p.x > 99.99 || p.y > 99.99
                };
                assert!(on_outline(a) && on_outline(b), "a crack at error {limit}");
            }
            counts.push(drawn.iter().map(|c| c.triangle_count).sum::<u32>());
        }
        assert!(counts.is_sorted_by(|a, b| a > b), "coarser means fewer triangles: {counts:?}");
        assert!(counts[3] < 1500, "{counts:?}");
    }

    /// Triangles of the clusters that are drawn when errors up to `limit` do not matter.
    fn drawn(mesh: &Mesh, limit: f32) -> Vec<[Vec3; 3]> {
        let clusters = mesh.clusters.iter().filter(|c| c.error <= limit && c.parent_error > limit);
        let triangles = clusters.flat_map(|c| {
            let range = c.first_triangle as usize..(c.first_triangle + c.triangle_count) as usize;
            mesh.cluster_triangles[range].iter().map(move |t| (c.first_vertex, t))
        });
        triangles
            .map(|(first, t)| {
                [0, 8, 16].map(|shift| {
                    let vertex = mesh.cluster_vertices[(first + (t >> shift & 255)) as usize];
                    mesh.vertices[vertex as usize].position
                })
            })
            .collect()
    }

    #[test]
    fn tiles_fit_together_at_every_level_of_detail() {
        let options = BuildOptions { proxy_triangles: 2000, fixed_edges: true };
        let mesh = Mesh::build_with("tile", vec![sheet(100)], Vec::new(), None, options);
        assert!(mesh.triangle_count() < 2000 && mesh.proxy_error > 0.0, "{}", mesh.triangle_count());
        let largest = mesh.clusters.iter().map(|c| c.error).fold(0.0, f32::max);
        let coarse = drawn(&mesh, largest);
        assert!(coarse.len() < 2000, "{}", coarse.len());
        let proxy = mesh.indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| mesh.vertices[i as usize].position));
        for triangles in [coarse, proxy.collect()] {
            let on_outline = triangles.iter().flatten().filter(|p| p.y == 0.0);
            let points: HashSet<u32> = on_outline.map(|p| p.x.to_bits()).collect();
            assert_eq!(points.len(), 101, "no point of the edge is missing");
        }
    }

    #[test]
    fn leaves_cover_as_much_from_far_away() {
        let mut leaves = Geometry { passable: true, ..Default::default() };
        for i in 0..4000 {
            let random = |k: u32| crate::formula::unit(crate::formula::hash(i, k as i32, 5));
            let at = vec3(random(0), random(1), random(2)) * 300.0;
            let along = crate::shapes::on_sphere(random(3), random(4) * 3.0) * 6.0;
            let across = along.any_orthonormal_vector() * 3.0;
            let first = leaves.points.len() as u32;
            let corners = [at - along, at - across, at + along, at + across];
            leaves.points.extend(corners.map(|position| Point { position, ..Default::default() }));
            leaves.indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        }
        let area = |triangles: Vec<[Vec3; 3]>| -> (usize, f32) {
            let areas = triangles.iter().map(|[a, b, c]| (b - a).cross(c - a).length() * 0.5);
            (triangles.len(), areas.sum())
        };
        let measure = |passable: bool| {
            let mesh = Mesh::build("leaves", vec![Geometry { passable, ..leaves.clone() }], Vec::new(), None);
            let largest = mesh.clusters.iter().map(|c| c.error).fold(0.0, f32::max);
            [0.0, largest * 0.3, largest].map(|limit| area(drawn(&mesh, limit)))
        };
        let (stiff, leafy) = (measure(false), measure(true));
        assert_eq!(leafy[0].0, 8000);
        for (triangles, covered) in &leafy[1..] {
            let share = covered / leafy[0].1;
            assert!(*triangles < 1100 && (0.9..1.1).contains(&share), "{triangles} triangles cover {share}");
        }
        assert!(stiff[2].1 < stiff[0].1 * 0.1, "other things just get smoother: {stiff:?}");
    }

    #[test]
    fn batches_know_the_extremes_of_their_clusters() {
        let mesh = Mesh::build("sheet", vec![sheet(150)], Vec::new(), None);
        assert_eq!(mesh.batches.iter().map(|b| b.cluster_count as usize).sum::<usize>(), mesh.clusters.len());
        for batch in &mesh.batches {
            for cluster in &mesh.clusters[batch.first_cluster as usize..][..batch.cluster_count as usize] {
                assert!(cluster.center.distance(batch.center) + cluster.radius <= batch.radius * 1.001 + 0.01);
                assert!(cluster.error >= batch.smallest_error && cluster.parent_error <= batch.largest_parent_error);
                assert!(cluster.parent_error >= cluster.error, "coarser is never more exact");
            }
        }
    }

    #[test]
    fn large_meshes_get_a_simpler_proxy() {
        let mesh = Mesh::build("sheet", vec![sheet(250)], Vec::new(), None);
        let budget = BuildOptions::default().proxy_triangles;
        assert!((5000..=budget).contains(&mesh.triangle_count()), "{}", mesh.triangle_count());
        assert!(mesh.proxy_error > 0.0 && mesh.proxy_error < 1.0, "{}", mesh.proxy_error);
    }

    #[test]
    fn missing_normals_and_tangents_are_computed() {
        let mesh = Mesh::build("sheet", vec![sheet(4)], Vec::new(), None);
        for vertex in &mesh.vertices {
            let (n, t) = (unpack_unit(vertex.normal), unpack_unit(vertex.tangent));
            assert!(n.z > 0.5, "clockwise from above faces up: {n}");
            assert!(t.x > 0.7 && t.dot(n).abs() < 0.1, "along u: {t}");
        }
        assert_eq!(mesh.vertices.len(), 25, "smooth surfaces share their points");
    }

    #[test]
    fn with_vertices_keeps_the_topology_and_recomputes_the_bounds() {
        let mesh = Mesh::build("sheet", vec![sheet(2)], Vec::new(), None);
        let before = mesh.bounds.max.z;
        let mut moved = mesh.vertices.clone();
        moved[0].position += ferrum_core::Vec3::Z * 50.0;
        let again = mesh.with_vertices(moved);
        assert_eq!(again.indices, mesh.indices, "the topology stays");
        assert_eq!(again.vertices.len(), mesh.vertices.len());
        assert!(again.bounds.max.z > before, "the bounds follow the push");
        assert_eq!(mesh.bounds.max.z, before, "the old mesh is untouched");
    }
}
