//! Copies of meshes, materials and textures on the graphics card. They are
//! made when something is drawn for the first time and go away with the
//! original.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::{Arc, Weak},
};

use bytemuck::{Pod, Zeroable};
use ferrum_asset::{
    AssetId, Batch, Blend, Cluster, Encoding, Mapping, Material, Mesh, Skin, Texture, Vertex, material::MAX_LAYERS,
};
use ferrum_core::{Vec2, Vec3, Vec4};
use wgpu::{util::DeviceExt, *};

use crate::{
    Gpu,
    fields::Instances,
    heap::Heap,
    passes::{GrowingBuffer, Slot, bind, slots},
    shaders,
};

/// How many pictures shaders can choose from. Also in textures.wgsl.
pub(crate) const MAX_PICTURES: u32 = 1024;
const NO_PICTURE: u32 = u32::MAX;

/// Mirrors `Material` in geometry.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct MaterialUniform {
    color: Vec4,
    emissive: Vec3,
    metallic: f32,
    roughness: f32,
    normal_strength: f32,
    refraction: f32,
    thin: f32,
    uv_scale: Vec2,
    flags: u32,
    shader: u32,
    /// Colour, directions, surface and glow. In layered materials the shares of
    /// the first and the second four layers, and the shape of the ground.
    textures: [u32; 4],
    average_color: Vec4,
    average_surface: Vec4,
    average_emissive: Vec4,
    parameters: [f32; 8],
    sway: f32,
    absorption: f32,
    layer_count: u32,
    variation: f32,
    layers: [u32; MAX_LAYERS],
    relief: f32,
    heights: u32,
    wrap: f32,
    unused: [f32; 1],
}

const PLAIN: u32 = 1;
const MASKED: u32 = 2;
const TRANSLUCENT: u32 = 4;
const TWO_SIDED: u32 = 8;
const WORLD_MAPPING: u32 = 16;

/// Mirrors `SectionSlot` in geometry.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SectionSlot {
    first_index: u32,
    material: u32,
    carved: u32,
}

/// The slots of a mesh, for as long as both it and the material are there.
struct Slots {
    mesh: Weak<Mesh>,
    material: Option<Weak<Material>>,
    range: Range<u32>,
}

impl Slots {
    fn are_gone(&self) -> bool {
        self.mesh.strong_count() == 0 || self.material.as_ref().is_some_and(|m| m.strong_count() == 0)
    }
}

/// Where a mesh lies in the heaps.
pub(crate) struct Uploaded {
    original: Weak<Mesh>,
    pub vertices: Range<u32>,
    pub skin: Range<u32>,
    indices: Range<u32>,
    pub clusters: Range<u32>,
    cluster_vertices: Range<u32>,
    cluster_triangles: Range<u32>,
    pub batches: Range<u32>,
    pub sections: Vec<ferrum_asset::Section>,
    /// For ray tracing. Holds nothing until the first frame that uses it.
    pub blas: Option<Blas>,
    pub blas_is_built: bool,
    /// The triangles for ray tracing use this many of the first vertices.
    pub ray_vertices: u32,
    /// For every joint a sphere around the points that follow it.
    pub joints: Vec<(Vec3, f32)>,
}

/// Something in a table, and its number there.
struct Entry<T> {
    original: Weak<T>,
    index: u32,
}

#[derive(Default)]
pub(crate) struct Free {
    indices: Vec<u32>,
    end: u32,
}

impl Free {
    pub fn take(&mut self) -> u32 {
        self.indices.pop().unwrap_or_else(|| {
            self.end += 1;
            self.end - 1
        })
    }

    pub fn give(&mut self, index: u32) {
        self.indices.push(index);
    }
}

pub(crate) struct Content {
    pub vertices: Heap<Vertex>,
    pub skins: Heap<Skin>,
    indices: Heap<u32>,
    clusters: Heap<Cluster>,
    cluster_vertices: Heap<u32>,
    cluster_triangles: Heap<u32>,
    batches: Heap<Batch>,
    meshes: HashMap<AssetId, Uploaded>,

    materials: HashMap<AssetId, Entry<Material>>,
    material_numbers: Free,
    material_table: Vec<MaterialUniform>,
    material_buffer: GrowingBuffer,
    materials_changed: bool,
    /// Code of materials, by number.
    codes: Vec<(u32, Arc<str>)>,
    codes_changed: bool,

    textures: HashMap<AssetId, Entry<Texture>>,
    texture_numbers: Free,
    views: Vec<TextureView>,
    /// What unused places in the list of pictures show.
    blank: TextureView,
    pictures: Option<BindGroup>,
    pub pictures_layout: BindGroupLayout,

    /// Which materials meshes are drawn with. Equal ones share their entries.
    slots: Heap<SectionSlot>,
    known_slots: HashMap<(AssetId, Option<AssetId>), Slots>,
    pub scene_layout: BindGroupLayout,
    complained: HashSet<AssetId>,
}

impl Content {
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let none = BufferUsages::empty();
        let for_rays = if gpu.ray_tracing { BufferUsages::BLAS_INPUT } else { none };
        let stages = ShaderStages::VERTEX_FRAGMENT | ShaderStages::COMPUTE;
        let picture_slots: &[Slot] = if gpu.many_textures { &[Slot::Pictures] } else { &[] };
        let blank = device.create_texture_with_data(
            &gpu.queue,
            &texture_descriptor("blank", 1, 1, 1, TextureFormat::Rgba8Unorm),
            util::TextureDataOrder::MipMajor,
            &[255; 4],
        );
        Self {
            vertices: Heap::new(device, "vertices", for_rays),
            skins: Heap::new(device, "skins", none),
            indices: Heap::new(device, "indices", for_rays | BufferUsages::INDEX),
            clusters: Heap::new(device, "clusters", none),
            cluster_vertices: Heap::new(device, "cluster vertices", none),
            cluster_triangles: Heap::new(device, "cluster triangles", none),
            batches: Heap::new(device, "batches", none),
            meshes: HashMap::new(),
            materials: HashMap::new(),
            material_numbers: Free::default(),
            material_table: Vec::new(),
            material_buffer: GrowingBuffer::new(device, "materials"),
            materials_changed: false,
            codes: Vec::new(),
            codes_changed: false,
            textures: HashMap::new(),
            texture_numbers: Free::default(),
            views: Vec::new(),
            blank: blank.create_view(&Default::default()),
            pictures: None,
            pictures_layout: slots(device, stages, picture_slots),
            slots: Heap::new(device, "slots", none),
            known_slots: HashMap::new(),
            scene_layout: slots(device, stages, &[Slot::Buffer; 11]),
            complained: HashSet::new(),
        }
    }

    /// Finds a mesh on the graphics card, putting it there the first time.
    pub fn mesh(&mut self, gpu: &Gpu, mesh: &Arc<Mesh>) -> &Uploaded {
        if !self.meshes.contains_key(&mesh.id) {
            let uploaded = self.upload(gpu, mesh);
            self.meshes.insert(mesh.id, uploaded);
        }
        &self.meshes[&mesh.id]
    }

    fn upload(&mut self, gpu: &Gpu, mesh: &Arc<Mesh>) -> Uploaded {
        let (device, queue) = (&gpu.device, &gpu.queue);
        let cluster_vertices = self.cluster_vertices.insert(device, queue, &mesh.cluster_vertices);
        let cluster_triangles = self.cluster_triangles.insert(device, queue, &mesh.cluster_triangles);
        let clusters: Vec<Cluster> = mesh
            .clusters
            .iter()
            .map(|c| Cluster {
                first_vertex: c.first_vertex + cluster_vertices.start,
                first_triangle: c.first_triangle + cluster_triangles.start,
                ..*c
            })
            .collect();
        let clusters = self.clusters.insert(device, queue, &clusters);
        let batches: Vec<Batch> =
            mesh.batches.iter().map(|b| Batch { first_cluster: b.first_cluster + clusters.start, ..*b }).collect();
        let vertices = self.vertices.insert(device, queue, &mesh.vertices);
        let indices = self.indices.insert(device, queue, &mesh.indices);
        Uploaded {
            original: Arc::downgrade(mesh),
            skin: self.skins.insert(device, queue, &mesh.skin),
            batches: self.batches.insert(device, queue, &batches),
            blas: gpu.ray_tracing.then(|| create_blas(device, mesh, false)).flatten(),
            blas_is_built: false,
            sections: mesh.sections.clone(),
            ray_vertices: ray_vertices(mesh),
            joints: joint_spheres(mesh),
            vertices,
            indices,
            clusters,
            cluster_vertices,
            cluster_triangles,
        }
    }

    /// The points of a mesh as it was modelled, for [`Content::ray_geometry`].
    pub fn points(&self, mesh: &Uploaded) -> (&Buffer, u32, u64) {
        (self.vertices.buffer(), mesh.vertices.start, size_of::<Vertex>() as u64)
    }

    /// The triangles of a mesh for ray tracing. Its points are in a buffer from
    /// some place on, with so many bytes from one to the next.
    pub fn ray_geometry<'a>(
        &'a self,
        mesh: &Uploaded,
        sizes: &'a [BlasTriangleGeometrySizeDescriptor],
        (vertex_buffer, first_vertex, vertex_stride): (&'a Buffer, u32, u64),
    ) -> BlasGeometries<'a> {
        let geometries = sizes.iter().zip(&mesh.sections).map(|(size, section)| BlasTriangleGeometry {
            size,
            vertex_buffer,
            first_vertex,
            vertex_stride,
            index_buffer: Some(self.indices.buffer()),
            first_index: Some(mesh.indices.start + section.first_index),
            transform_buffer: None,
            transform_buffer_offset: None,
        });
        BlasGeometries::TriangleGeometries(geometries.collect())
    }

    pub fn find(&self, id: AssetId) -> Option<&Uploaded> {
        self.meshes.get(&id)
    }

    pub fn blas_was_built(&mut self, id: AssetId) {
        if let Some(mesh) = self.meshes.get_mut(&id) {
            mesh.blas_is_built = true;
        }
    }

    /// Where the materials of an instance start in the list of slots.
    pub fn slots(&mut self, gpu: &Gpu, mesh: &Arc<Mesh>, material: Option<&Arc<Material>>) -> u32 {
        let key = (mesh.id, material.map(|m| m.id));
        if let Some(known) = self.known_slots.get(&key) {
            return known.range.start;
        }
        let mut slots = Vec::new();
        let first_index = self.mesh(gpu, mesh).indices.start;
        for section in &mesh.sections {
            let own = mesh.materials.get(section.material);
            let material = match material.or(own) {
                Some(material) => self.material(gpu, material),
                None => self.material(gpu, &Material::plain()),
            };
            let carved = u32::from(section.carved);
            slots.push(SectionSlot { first_index: first_index + section.first_index, material, carved });
        }
        let range = self.slots.insert(&gpu.device, &gpu.queue, &slots);
        let first = range.start;
        self.known_slots
            .insert(key, Slots { mesh: Arc::downgrade(mesh), material: material.map(Arc::downgrade), range });
        first
    }

    fn material(&mut self, gpu: &Gpu, material: &Arc<Material>) -> u32 {
        if let Some(entry) = self.materials.get(&material.id) {
            return entry.index;
        }
        let index = self.material_numbers.take();
        let pictures = &material.textures;
        let mut textures = [&pictures.color, &pictures.normal, &pictures.surface, &pictures.emissive]
            .map(|t| t.as_ref().map_or(NO_PICTURE, |t| self.texture(gpu, t)));
        let (mut layers, mut layer_count) = ([0; MAX_LAYERS], 0);
        if let Some(own) = &material.layers {
            for (number, layer) in layers.iter_mut().zip(&own.materials) {
                *number = self.material(gpu, layer);
                layer_count += 1;
            }
            let [first, second] = &own.weights;
            for (texture, to) in [first, second, &own.shape].into_iter().zip(&mut textures) {
                *to = texture.as_ref().map_or(NO_PICTURE, |t| self.texture(gpu, t));
            }
        }
        let average = |t: &Option<Arc<Texture>>| t.as_ref().map_or(Vec4::ONE, |t| t.average);
        let mut flags = 0;
        for (flag, is_set) in [
            (PLAIN, material.is_plain()),
            (MASKED, material.blend == Blend::Masked),
            (TRANSLUCENT, material.blend == Blend::Translucent),
            (TWO_SIDED, material.two_sided),
            (WORLD_MAPPING, matches!(material.mapping, Mapping::World { .. })),
        ] {
            flags |= if is_set { flag } else { 0 };
        }
        let uniform = MaterialUniform {
            color: material.base_color,
            emissive: material.emissive,
            metallic: material.metallic,
            roughness: material.roughness,
            normal_strength: material.normal_strength,
            refraction: material.refraction,
            thin: material.thin,
            wrap: material.wrap,
            uv_scale: material.uv_scale(),
            flags,
            shader: material.shader.as_ref().map_or(0, |code| self.shader(material, code)),
            textures,
            average_color: average(&pictures.color),
            average_surface: average(&pictures.surface),
            average_emissive: average(&pictures.emissive),
            parameters: material.parameters,
            sway: material.sway,
            absorption: material.absorption,
            layer_count,
            variation: material.variation,
            layers,
            relief: pictures.relief * material.depth,
            heights: pictures.height.as_ref().map_or(NO_PICTURE, |t| self.texture(gpu, t)),
            unused: [0.0; 1],
        };
        if self.material_table.len() <= index as usize {
            self.material_table.resize(index as usize + 1, MaterialUniform::zeroed());
        }
        self.material_table[index as usize] = uniform;
        self.materials_changed = true;
        self.materials.insert(material.id, Entry { original: Arc::downgrade(material), index });
        index
    }

    /// Number of a material's own code, or 0 when it has mistakes.
    fn shader(&mut self, material: &Material, code: &Arc<str>) -> u32 {
        if let Some((number, _)) = self.codes.iter().find(|(_, known)| known == code) {
            return *number;
        }
        if let Err(error) = shaders::check_surface(code) {
            ferrum_core::warn!("the shader of material {} is not used:\n{error}", material.name);
            return 0;
        }
        let number = self.codes.last().map_or(1, |(last, _)| last + 1);
        self.codes.push((number, code.clone()));
        self.codes_changed = true;
        number
    }

    pub fn texture(&mut self, gpu: &Gpu, texture: &Arc<Texture>) -> u32 {
        if !gpu.many_textures {
            return NO_PICTURE;
        }
        if let Some(entry) = self.textures.get(&texture.id) {
            return entry.index;
        }
        if self.textures.len() as u32 >= MAX_PICTURES {
            if self.complained.insert(texture.id) {
                ferrum_core::warn!("no room for texture {}: only {MAX_PICTURES} fit in memory at once", texture.name);
            }
            return NO_PICTURE;
        }
        let index = self.texture_numbers.take();
        let format = match (texture.encoding, texture.srgb) {
            (Encoding::One, _) if gpu.blocks => TextureFormat::Bc4RUnorm,
            (Encoding::Two, _) if gpu.blocks => TextureFormat::Bc5RgUnorm,
            (Encoding::Four, false) if gpu.blocks => TextureFormat::Bc7RgbaUnorm,
            (Encoding::Four, true) if gpu.blocks => TextureFormat::Bc7RgbaUnormSrgb,
            (_, false) => TextureFormat::Rgba8Unorm,
            (_, true) => TextureFormat::Rgba8UnormSrgb,
        };
        let count = texture.levels.len();
        let data = if format.is_compressed() {
            texture.levels.concat()
        } else {
            (0..count).flat_map(|level| texture.pixels(level).into_owned()).collect()
        };
        let descriptor = texture_descriptor(&texture.name, texture.width, texture.height, count as u32, format);
        let order = util::TextureDataOrder::MipMajor;
        let view =
            gpu.device.create_texture_with_data(&gpu.queue, &descriptor, order, &data).create_view(&Default::default());
        if self.views.len() <= index as usize {
            self.views.resize(index as usize + 1, self.blank.clone());
        }
        self.views[index as usize] = view;
        self.pictures = None;
        self.textures.insert(texture.id, Entry { original: Arc::downgrade(texture), index });
        index
    }

    /// Call before a frame. Forgets what is no longer used by anyone.
    pub fn begin_frame(&mut self) {
        for (_, known) in self.known_slots.extract_if(|_, known| known.are_gone()) {
            self.slots.remove(known.range);
        }
        let gone = |mesh: &Uploaded| mesh.original.strong_count() == 0;
        for (_, mesh) in self.meshes.extract_if(|_, mesh| gone(mesh)) {
            self.vertices.remove(mesh.vertices);
            self.skins.remove(mesh.skin);
            self.indices.remove(mesh.indices);
            self.clusters.remove(mesh.clusters);
            self.cluster_vertices.remove(mesh.cluster_vertices);
            self.cluster_triangles.remove(mesh.cluster_triangles);
            self.batches.remove(mesh.batches);
        }
        for (_, entry) in self.materials.extract_if(|_, entry| entry.original.strong_count() == 0) {
            self.material_numbers.give(entry.index);
        }
        for (_, entry) in self.textures.extract_if(|_, entry| entry.original.strong_count() == 0) {
            self.texture_numbers.give(entry.index);
            self.views[entry.index as usize] = self.blank.clone();
            self.pictures = None;
        }
    }

    /// Sends what changed since the last frame. New meshes were sent already.
    pub fn finish_uploads(&mut self, device: &Device, queue: &Queue) {
        if self.materials_changed {
            self.material_buffer.write(device, queue, &self.material_table);
            self.materials_changed = false;
        }
    }

    /// The code of all materials, if there is something new since the last call.
    pub fn take_new_code(&mut self) -> Option<String> {
        std::mem::take(&mut self.codes_changed)
            .then(|| shaders::custom_surfaces(self.codes.iter().map(|(number, code)| (*number, &**code))))
    }

    /// Everything that geometry.wgsl declares.
    pub fn scene_group(&self, device: &Device, instances: &Instances, joints: &GrowingBuffer) -> BindGroup {
        let inputs = [
            instances.bind(),
            self.vertices.bind(),
            self.indices.bind(),
            self.clusters.bind(),
            self.cluster_vertices.bind(),
            self.cluster_triangles.bind(),
            self.batches.bind(),
            self.slots.bind(),
            self.material_buffer.bind(),
            self.skins.bind(),
            joints.bind(),
        ];
        bind(device, &self.scene_layout, &inputs)
    }

    pub fn pictures_group(&mut self, gpu: &Gpu) -> BindGroup {
        let create = || {
            let mut views: Vec<&TextureView> = self.views.iter().collect();
            views.resize(MAX_PICTURES as usize, &self.blank);
            let inputs = [BindingResource::TextureViewArray(&views)];
            bind(&gpu.device, &self.pictures_layout, if gpu.many_textures { &inputs } else { &[] })
        };
        self.pictures.get_or_insert_with(create).clone()
    }
}

fn texture_descriptor(
    label: &str,
    width: u32,
    height: u32,
    levels: u32,
    format: TextureFormat,
) -> TextureDescriptor<'_> {
    TextureDescriptor {
        label: Some(label),
        size: Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: levels,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::TEXTURE_BINDING,
        texture_binding_view_dimension: None,
        view_formats: &[],
    }
}

/// Sizes of a mesh for ray tracing, one entry per section.
fn ray_vertices(mesh: &Mesh) -> u32 {
    mesh.indices.iter().max().map_or(0, |last| last + 1)
}

pub(crate) fn ray_sizes(mesh: &Mesh) -> Vec<BlasTriangleGeometrySizeDescriptor> {
    let opaque = |section: &ferrum_asset::Section| {
        mesh.materials.get(section.material).is_none_or(|material| material.blend == Blend::Opaque)
    };
    let sections = mesh.sections.iter().map(|section| BlasTriangleGeometrySizeDescriptor {
        vertex_format: VertexFormat::Float32x3,
        vertex_count: ray_vertices(mesh),
        index_format: Some(IndexFormat::Uint32),
        index_count: Some(section.index_count),
        // Rays stop at other materials to ask whether something is there.
        flags: if opaque(section) {
            AccelerationStructureGeometryFlags::OPAQUE
        } else {
            AccelerationStructureGeometryFlags::empty()
        },
    });
    sections.collect()
}

/// `changing` is for meshes that move every frame.
pub(crate) fn create_blas(device: &Device, mesh: &Mesh, changing: bool) -> Option<Blas> {
    if mesh.sections.is_empty() {
        return None;
    }
    let (flags, update_mode) = if changing {
        (
            AccelerationStructureFlags::PREFER_FAST_BUILD | AccelerationStructureFlags::ALLOW_UPDATE,
            AccelerationStructureUpdateMode::PreferUpdate,
        )
    } else {
        (AccelerationStructureFlags::PREFER_FAST_TRACE, AccelerationStructureUpdateMode::Build)
    };
    Some(device.create_blas(
        &CreateBlasDescriptor { label: Some(&mesh.name), flags, update_mode },
        BlasGeometrySizeDescriptors::Triangles { descriptors: ray_sizes(mesh) },
    ))
}

fn joint_spheres(mesh: &Mesh) -> Vec<(Vec3, f32)> {
    let joints = mesh.skeleton.as_ref().map_or(0, |skeleton| skeleton.joints.len());
    let mut points = vec![Vec::new(); if mesh.skin.is_empty() { 0 } else { joints }];
    for (vertex, skin) in mesh.vertices.iter().zip(&mesh.skin) {
        for (joint, weight) in skin.joints.iter().zip(skin.weights) {
            if weight > 0.0
                && let Some(points) = points.get_mut(*joint as usize)
            {
                points.push(vertex.position);
            }
        }
    }
    let sphere = |points: Vec<Vec3>| {
        let bounds = ferrum_asset::Bounds::of(points.iter().copied());
        // Joints without points of their own do not count.
        (bounds.center, if points.is_empty() { -1.0 } else { bounds.radius })
    };
    points.into_iter().map(sphere).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::Gpu;
    use ferrum_asset::{Geometry, Mesh, Point};
    use ferrum_core::{vec3, Vec3};

    /// A one-triangle mesh with a shape key, built the way a game loads one.
    fn mesh_with_a_morph() -> Mesh {
        let mut part = Geometry::default();
        part.points = vec![
            Point { position: Vec3::ZERO, ..Default::default() },
            Point { position: vec3(1.0, 0.0, 0.0), ..Default::default() },
            Point { position: vec3(0.0, 1.0, 0.0), ..Default::default() },
        ];
        part.indices = vec![0, 1, 2];
        part.morphs.push(("squash".to_owned(), vec![Vec3::new(0.0, 0.0, -2.0); 3]));
        Mesh::build("morph", vec![part], vec![Material::plain()], None)
    }

    #[test]
    #[ignore] // needs a graphics card
    fn a_morphed_mesh_does_not_hit_the_base_mesh_cache() {
        let gpu = Gpu::headless().expect("a graphics card");
        let mut content = Content::new(&gpu);
        let base = Arc::new(mesh_with_a_morph());
        let morphed = Arc::new(base.morphed(&[1.0]));
        let base_at = content.mesh(&gpu, &base).vertices.clone();
        let morphed_at = content.mesh(&gpu, &morphed).vertices.clone();
        // Before the fresh id both shared one cache entry, and the morph drew
        // the base's stale vertices.
        assert_ne!(base_at, morphed_at);
        // The base stays cached while its Arc lives.
        assert_eq!(content.mesh(&gpu, &base).vertices, base_at);
        // The dead snapshot is forgotten at the next frame, its buffers freed
        // instead of leaking.
        let morphed_id = morphed.id;
        drop(morphed);
        content.begin_frame();
        assert!(!content.meshes.contains_key(&morphed_id));
    }
}
