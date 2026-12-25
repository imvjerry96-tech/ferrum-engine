//! Small helpers that keep the frame graph in renderer.rs readable.

use std::{
    num::{NonZeroU32, NonZeroU64},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use bytemuck::{Pod, Zeroable};
use wgpu::*;

use crate::content::MAX_PICTURES;

/// Format of everything that is not a depth buffer or a plain colour.
pub(crate) const HDR: TextureFormat = TextureFormat::Rgba16Float;
pub(crate) const DEPTH: TextureFormat = TextureFormat::Depth32Float;
/// Numbers that say which triangle is visible.
pub(crate) const TRIANGLE: TextureFormat = TextureFormat::R32Uint;

/// A few numbers for a single draw or dispatch. What they mean depends on the
/// shader, which declares them as `var<immediate>`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct Order(pub [u32; 8]);

const ORDER_SIZE: u32 = size_of::<Order>() as u32;

/// Inputs that many passes share: group 0 has the frame, group 2 the scene and
/// group 3 all pictures. Passes use either the first or all of them.
pub(crate) struct Shared<'a, T> {
    pub frame: &'a T,
    pub scene: &'a T,
    pub pictures: &'a T,
}

impl<T> Clone for Shared<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Shared<'_, T> {}

/// A kind of shader input. A pass lists its inputs in the order of their
/// `@binding` numbers in group 1.
#[derive(Clone, Copy)]
pub(crate) enum Slot {
    Uniform,
    Buffer,
    BufferOut,
    Texture,
    TextureOut,
    Depth,
    DepthArray,
    /// Several of the same size in one.
    Textures,
    Volume,
    VolumeOut,
    Sampler,
    Compare,
    Scene,
    Triangles,
    Pictures,
}

pub(crate) fn slots(device: &Device, stages: ShaderStages, slots: &[Slot]) -> BindGroupLayout {
    let buffer = |ty| BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None::<NonZeroU64> };
    let texture =
        |sample_type, view_dimension| BindingType::Texture { sample_type, view_dimension, multisampled: false };
    let entries: Vec<_> = slots
        .iter()
        .zip(0..)
        .map(|(slot, binding)| BindGroupLayoutEntry {
            binding,
            visibility: stages,
            ty: match slot {
                Slot::Uniform => buffer(BufferBindingType::Uniform),
                Slot::Buffer => buffer(BufferBindingType::Storage { read_only: true }),
                Slot::BufferOut => buffer(BufferBindingType::Storage { read_only: false }),
                Slot::Texture => texture(TextureSampleType::Float { filterable: true }, TextureViewDimension::D2),
                Slot::TextureOut => BindingType::StorageTexture {
                    access: StorageTextureAccess::WriteOnly,
                    format: HDR,
                    view_dimension: TextureViewDimension::D2,
                },
                Slot::Depth => texture(TextureSampleType::Depth, TextureViewDimension::D2),
                Slot::DepthArray => texture(TextureSampleType::Depth, TextureViewDimension::D2Array),
                Slot::Textures => texture(TextureSampleType::Float { filterable: true }, TextureViewDimension::D2Array),
                Slot::Volume => texture(TextureSampleType::Float { filterable: true }, TextureViewDimension::D3),
                Slot::VolumeOut => BindingType::StorageTexture {
                    access: StorageTextureAccess::WriteOnly,
                    format: HDR,
                    view_dimension: TextureViewDimension::D3,
                },
                Slot::Sampler => BindingType::Sampler(SamplerBindingType::Filtering),
                Slot::Compare => BindingType::Sampler(SamplerBindingType::Comparison),
                Slot::Scene => BindingType::AccelerationStructure { vertex_return: false },
                Slot::Triangles => texture(TextureSampleType::Uint, TextureViewDimension::D2),
                Slot::Pictures => texture(TextureSampleType::Float { filterable: true }, TextureViewDimension::D2),
            },
            count: if matches!(slot, Slot::Pictures) { NonZeroU32::new(MAX_PICTURES) } else { None },
        })
        .collect();
    device.create_bind_group_layout(&BindGroupLayoutDescriptor { label: None, entries: &entries })
}

pub(crate) fn bind(device: &Device, layout: &BindGroupLayout, resources: &[BindingResource]) -> BindGroup {
    let entries: Vec<_> =
        resources.iter().zip(0..).map(|(r, binding)| BindGroupEntry { binding, resource: r.clone() }).collect();
    device.create_bind_group(&BindGroupDescriptor { label: None, layout, entries: &entries })
}

pub(crate) fn shader(device: &Device, label: &str, source: String) -> ShaderModule {
    device
        .create_shader_module(ShaderModuleDescriptor { label: Some(label), source: ShaderSource::Wgsl(source.into()) })
}

pub(crate) fn pipeline_layout(
    device: &Device,
    shared: Shared<BindGroupLayout>,
    inputs: &BindGroupLayout,
    with_scene: bool,
) -> PipelineLayout {
    let all = [Some(shared.frame), Some(inputs), Some(shared.scene), Some(shared.pictures)];
    device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &all[..if with_scene { 4 } else { 2 }],
        immediate_size: ORDER_SIZE,
    })
}

/// A compute shader, usually working on tiles of 8x8 pixels.
pub(crate) struct Compute {
    label: &'static str,
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
    with_scene: bool,
}

/// What a compute shader is made from.
pub(crate) struct Kernel<'a> {
    pub label: &'static str,
    pub module: &'a ShaderModule,
    pub entry_point: &'a str,
    pub constants: &'a [(&'a str, f64)],
    pub inputs: &'a [Slot],
    /// Reads the meshes and materials of the scene.
    pub with_scene: bool,
}

/// How often to run a compute shader.
#[derive(Clone, Copy)]
pub(crate) enum Size<'a> {
    /// One thread per pixel, in tiles of 8x8.
    Pixels([u32; 2]),
    Groups([u32; 3]),
    /// As often as the numbers at this place in a buffer say.
    Indirect(&'a Buffer, u64),
}

impl Compute {
    pub fn new(device: &Device, shared: Shared<BindGroupLayout>, kernel: Kernel) -> Self {
        let Kernel { label, module, entry_point, constants, inputs, with_scene } = kernel;
        let layout = slots(device, ShaderStages::COMPUTE, inputs);
        let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some(label),
            layout: Some(&pipeline_layout(device, shared, &layout, with_scene)),
            module,
            entry_point: Some(entry_point),
            compilation_options: PipelineCompilationOptions { constants, ..Default::default() },
            cache: None,
        });
        Self { label, layout, pipeline, with_scene }
    }
}

/// The commands of one frame.
pub(crate) struct Recorder<'a> {
    pub device: &'a Device,
    pub encoder: CommandEncoder,
    pub shared: Shared<'a, BindGroup>,
    pub timers: &'a mut Timers,
}

impl Recorder<'_> {
    pub fn compute(&mut self, pass: &Compute, size: [u32; 2], inputs: &[BindingResource]) {
        self.dispatch(pass, inputs, &[(Order::default(), Size::Pixels(size))]);
    }

    /// Runs a shader several times, each time with other orders.
    pub fn dispatch(&mut self, pass: &Compute, inputs: &[BindingResource], runs: &[(Order, Size)]) {
        let group = bind(self.device, &pass.layout, inputs);
        let timer = self.timers.start(pass.label);
        let mut commands = self.encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some(pass.label),
            timestamp_writes: timer.as_ref().map(|(queries, first)| ComputePassTimestampWrites {
                query_set: queries,
                beginning_of_pass_write_index: Some(*first),
                end_of_pass_write_index: Some(first + 1),
            }),
        });
        commands.set_pipeline(&pass.pipeline);
        commands.set_bind_group(0, self.shared.frame, &[]);
        commands.set_bind_group(1, &group, &[]);
        if pass.with_scene {
            commands.set_bind_group(2, self.shared.scene, &[]);
            commands.set_bind_group(3, self.shared.pictures, &[]);
        }
        for (order, size) in runs {
            commands.set_immediates(0, bytemuck::bytes_of(order));
            match *size {
                Size::Pixels([x, y]) => commands.dispatch_workgroups(x.div_ceil(8), y.div_ceil(8), 1),
                Size::Groups([x, y, z]) => commands.dispatch_workgroups(x, y, z),
                Size::Indirect(buffer, offset) => commands.dispatch_workgroups_indirect(buffer, offset),
            }
        }
    }

    /// Starts drawing. Every target is cleared to a value or keeps what it has.
    /// A depth buffer without an operation is only read.
    pub fn draw(
        &mut self,
        label: &'static str,
        colors: &[(&TextureView, LoadOp<Color>)],
        depth: Option<(&TextureView, Option<LoadOp<f32>>)>,
    ) -> RenderPass<'_> {
        let timer = self.timers.start(label);
        let colors: Vec<_> = colors
            .iter()
            .map(|(view, load)| {
                Some(RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations { load: *load, store: StoreOp::Store },
                })
            })
            .collect();
        let mut pass = self.encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some(label),
            color_attachments: &colors,
            depth_stencil_attachment: depth.map(|(view, load)| RenderPassDepthStencilAttachment {
                view,
                depth_ops: load.map(|load| Operations { load, store: StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: timer.as_ref().map(|(queries, first)| RenderPassTimestampWrites {
                query_set: queries,
                beginning_of_pass_write_index: Some(*first),
                end_of_pass_write_index: Some(first + 1),
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, self.shared.frame, &[]);
        pass
    }
}

/// Measures how long each pass takes on the graphics card.
pub(crate) struct Timers {
    queries: Option<QuerySet>,
    labels: Vec<&'static str>,
    /// What [`read_later`](Self::read_later) has asked for.
    coming: Option<Coming>,
    latest: Vec<(&'static str, f32)>,
}

/// Times on their way back from the graphics card.
struct Coming {
    labels: Vec<&'static str>,
    ticks: Buffer,
    is_there: Arc<AtomicBool>,
}

const MAX_TIMERS: u32 = 64;

impl Timers {
    pub fn new(device: &Device, supported: bool) -> Self {
        let queries = supported.then(|| {
            device.create_query_set(&QuerySetDescriptor {
                label: Some("timers"),
                ty: QueryType::Timestamp,
                count: MAX_TIMERS * 2,
            })
        });
        Self { queries, labels: Vec::new(), coming: None, latest: Vec::new() }
    }

    pub fn reset(&mut self) {
        self.labels.clear();
    }

    fn start(&mut self, label: &'static str) -> Option<(QuerySet, u32)> {
        let queries = self.queries.clone().filter(|_| self.labels.len() < MAX_TIMERS as usize)?;
        self.labels.push(label);
        Some((queries, (self.labels.len() as u32 - 1) * 2))
    }

    /// Milliseconds per pass of the last frame. Waits for the frame to finish.
    pub fn read(&self, device: &Device, queue: &Queue) -> Vec<(&'static str, f32)> {
        let Some(ticks) = self.collect(device, queue) else { return Vec::new() };
        let ticks: Vec<u64> = read_buffer(device, &ticks, bytemuck::pod_collect_to_vec);
        in_milliseconds(&self.labels, &ticks, queue)
    }

    /// The same for some earlier frame, without waiting for anything.
    pub fn read_later(&mut self, device: &Device, queue: &Queue) -> &[(&'static str, f32)] {
        // Only lets it say what is there by now.
        let _ = device.poll(PollType::Poll);
        if let Some(coming) = self.coming.take_if(|coming| coming.is_there.load(Ordering::Acquire))
            && let Ok(bytes) = coming.ticks.slice(..).get_mapped_range()
        {
            self.latest = in_milliseconds(&coming.labels, &bytemuck::pod_collect_to_vec::<u8, u64>(&bytes), queue);
        }
        if self.coming.is_none()
            && let Some(ticks) = self.collect(device, queue)
        {
            let is_there = Arc::new(AtomicBool::new(false));
            let arrived = is_there.clone();
            ticks.slice(..).map_async(MapMode::Read, move |result| arrived.store(result.is_ok(), Ordering::Release));
            self.coming = Some(Coming { labels: self.labels.clone(), ticks, is_there });
        }
        &self.latest
    }

    /// Copies what the clocks of the last frame say to where it can be read.
    fn collect(&self, device: &Device, queue: &Queue) -> Option<Buffer> {
        let queries = self.queries.as_ref().filter(|_| !self.labels.is_empty())?;
        let count = self.labels.len() as u32 * 2;
        let size = u64::from(count) * 8;
        let buffer =
            |usage| device.create_buffer(&BufferDescriptor { label: None, size, usage, mapped_at_creation: false });
        let resolved = buffer(BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC);
        let readable = buffer(BufferUsages::MAP_READ | BufferUsages::COPY_DST);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.resolve_query_set(queries, 0..count, &resolved, 0);
        encoder.copy_buffer_to_buffer(&resolved, 0, &readable, 0, size);
        queue.submit([encoder.finish()]);
        Some(readable)
    }
}

fn in_milliseconds(labels: &[&'static str], ticks: &[u64], queue: &Queue) -> Vec<(&'static str, f32)> {
    let to_ms = queue.get_timestamp_period() / 1e6;
    labels.iter().zip(ticks.chunks(2)).map(|(l, t)| (*l, t[1].saturating_sub(t[0]) as f32 * to_ms)).collect()
}

pub(crate) fn read_buffer<T>(device: &Device, buffer: &Buffer, read: impl FnOnce(&[u8]) -> T) -> T {
    let slice = buffer.slice(..);
    slice.map_async(MapMode::Read, |result| result.expect("the buffer can be read"));
    device.poll(PollType::wait_indefinitely()).expect("the graphics card responds");
    let result = read(&slice.get_mapped_range().expect("the buffer is mapped"));
    buffer.unmap();
    result
}

/// A texture that is written by one pass and read by others.
pub(crate) struct Image {
    pub texture: Texture,
    pub view: TextureView,
}

impl Image {
    pub fn new(device: &Device, label: &str, size: [u32; 2], layers: u32, format: TextureFormat) -> Self {
        let depth = format == DEPTH;
        let storage = format == HDR;
        let mut usage = TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT;
        usage.set(TextureUsages::STORAGE_BINDING, storage);
        usage.set(TextureUsages::COPY_SRC | TextureUsages::COPY_DST, !depth);
        let texture = device.create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d { width: size[0], height: size[1], depth_or_array_layers: layers },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage,
            texture_binding_view_dimension: None,
            view_formats: &[],
        });
        let view = texture.create_view(&TextureViewDescriptor {
            dimension: Some(if layers > 1 { TextureViewDimension::D2Array } else { TextureViewDimension::D2 }),
            ..Default::default()
        });
        Self { texture, view }
    }

    /// One with depth.
    pub fn volume(device: &Device, label: &str, size: [u32; 3]) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d { width: size[0], height: size[1], depth_or_array_layers: size[2] },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D3,
            format: HDR,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING,
            texture_binding_view_dimension: None,
            view_formats: &[],
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        Self { texture, view }
    }

    pub fn bind(&self) -> BindingResource<'_> {
        BindingResource::TextureView(&self.view)
    }
}

/// A buffer that only the graphics card writes to.
pub(crate) fn scratch_buffer(device: &Device, label: &str, size: u64, extra: BufferUsages) -> Buffer {
    let usage = BufferUsages::STORAGE | extra;
    device.create_buffer(&BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
}

/// A buffer that is rewritten every frame and replaced when it gets too small.
pub(crate) struct GrowingBuffer {
    label: &'static str,
    buffer: Buffer,
}

impl GrowingBuffer {
    pub fn new(device: &Device, label: &'static str) -> Self {
        Self { label, buffer: Self::allocate(device, label, 4096) }
    }

    fn allocate(device: &Device, label: &str, size: u64) -> Buffer {
        let usage = BufferUsages::STORAGE | BufferUsages::COPY_DST;
        device.create_buffer(&BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
    }

    pub fn write<T: bytemuck::Pod>(&mut self, device: &Device, queue: &Queue, data: &[T]) {
        let bytes: &[u8] = bytemuck::cast_slice(data);
        let needed = bytes.len() as u64;
        if needed > self.buffer.size() {
            self.buffer = Self::allocate(device, self.label, needed.next_power_of_two());
        }
        queue.write_buffer(&self.buffer, 0, bytes);
    }

    /// One after the other.
    pub fn write_both<T: bytemuck::Pod>(&mut self, device: &Device, queue: &Queue, first: &[T], second: &[T]) {
        let [first, second]: [&[u8]; 2] = [bytemuck::cast_slice(first), bytemuck::cast_slice(second)];
        let needed = (first.len() + second.len()) as u64;
        if needed > self.buffer.size() {
            self.buffer = Self::allocate(device, self.label, needed.next_power_of_two());
        }
        queue.write_buffer(&self.buffer, 0, first);
        queue.write_buffer(&self.buffer, first.len() as u64, second);
    }

    pub fn bind(&self) -> BindingResource<'_> {
        self.buffer.as_entire_binding()
    }
}
