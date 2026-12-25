//! Draws what egui has laid out.

use std::collections::HashMap;

use egui::{
    ClippedPrimitive, ImageData, TextureId, TextureOptions, TexturesDelta,
    epaint::{Primitive, Vertex},
};
use ferrum_render::{
    Gpu,
    wgpu::{self, *},
};

const SHADER: &str = "
struct Screen { size: vec2f }
@group(0) @binding(0) var<uniform> screen: Screen;
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var smooth_sampler: sampler;

struct Corner {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
}

@vertex
fn corner(@location(0) at: vec2f, @location(1) uv: vec2f, @location(2) color: vec4f) -> Corner {
    let place = at / screen.size * vec2f(2, -2) + vec2f(-1, 1);
    return Corner(vec4f(place, 0, 1), uv, color);
}

// Colours stay as they are shown, because that is how egui mixes them.
@fragment
fn paint(in: Corner) -> @location(0) vec4f {
    return in.color * textureSample(picture, smooth_sampler, in.uv);
}
";

struct Picture {
    /// Not there if it belongs to somebody else.
    texture: Option<Texture>,
    group: BindGroup,
}

pub struct Painter {
    pipeline: RenderPipeline,
    screen: (Buffer, BindGroup),
    picture_layout: BindGroupLayout,
    pictures: HashMap<TextureId, Picture>,
    vertices: Buffer,
    indices: Buffer,
}

/// Where to draw, and how big that is.
pub struct Canvas<'a> {
    pub view: &'a TextureView,
    pub size: [u32; 2],
    /// Pixels for every point of the interface.
    pub scale: f32,
}

fn buffer(device: &Device, label: &str, size: u64, usage: BufferUsages) -> Buffer {
    device.create_buffer(&BufferDescriptor {
        label: Some(label),
        size: size.next_power_of_two().max(4096),
        usage: usage | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Painter {
    /// `format` is that of the canvas, without sRGB.
    pub fn new(gpu: &Gpu, format: TextureFormat) -> Self {
        let device = &gpu.device;
        let entry = |binding, visibility, ty| BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let uniform =
            BindingType::Buffer { ty: BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let screen_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("editor screen"),
            entries: &[entry(0, ShaderStages::VERTEX, uniform)],
        });
        let texture = BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        };
        let picture_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("editor picture"),
            entries: &[
                entry(0, ShaderStages::FRAGMENT, texture),
                entry(1, ShaderStages::FRAGMENT, BindingType::Sampler(SamplerBindingType::Filtering)),
            ],
        });
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("editor"),
            source: ShaderSource::Wgsl(SHADER.into()),
        });
        let mix = |src_factor, dst_factor| BlendComponent { src_factor, dst_factor, operation: BlendOperation::Add };
        let target = ColorTargetState {
            format,
            blend: Some(BlendState {
                color: mix(BlendFactor::One, BlendFactor::OneMinusSrcAlpha),
                alpha: mix(BlendFactor::OneMinusDstAlpha, BlendFactor::One),
            }),
            write_mask: ColorWrites::ALL,
        };
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("editor"),
            layout: Some(&device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some("editor"),
                bind_group_layouts: &[Some(&screen_layout), Some(&picture_layout)],
                immediate_size: 0,
            })),
            vertex: VertexState {
                module: &module,
                entry_point: Some("corner"),
                compilation_options: Default::default(),
                buffers: &[Some(VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4],
                })],
            },
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &module,
                entry_point: Some("paint"),
                compilation_options: Default::default(),
                targets: &[Some(target)],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = buffer(device, "editor screen", 16, BufferUsages::UNIFORM);
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("editor screen"),
            layout: &screen_layout,
            entries: &[BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        Self {
            pipeline,
            screen: (uniform, group),
            picture_layout,
            pictures: HashMap::new(),
            vertices: buffer(device, "editor corners", 1 << 18, BufferUsages::VERTEX),
            indices: buffer(device, "editor triangles", 1 << 18, BufferUsages::INDEX),
        }
    }

    fn group(&self, device: &Device, view: &TextureView, options: TextureOptions) -> BindGroup {
        let filter = |filter| match filter {
            egui::TextureFilter::Nearest => FilterMode::Nearest,
            egui::TextureFilter::Linear => FilterMode::Linear,
        };
        let sampler = device.create_sampler(&SamplerDescriptor {
            mag_filter: filter(options.magnification),
            min_filter: filter(options.minification),
            ..Default::default()
        });
        device.create_bind_group(&BindGroupDescriptor {
            label: Some("editor picture"),
            layout: &self.picture_layout,
            entries: &[
                BindGroupEntry { binding: 0, resource: BindingResource::TextureView(view) },
                BindGroupEntry { binding: 1, resource: BindingResource::Sampler(&sampler) },
            ],
        })
    }

    /// Lets the interface show a texture of the graphics card.
    pub fn set_picture(&mut self, gpu: &Gpu, id: TextureId, view: &TextureView) {
        let group = self.group(&gpu.device, view, TextureOptions::LINEAR);
        self.pictures.insert(id, Picture { texture: None, group });
    }

    fn take_in(&mut self, gpu: &Gpu, id: TextureId, delta: &egui::epaint::ImageDelta) {
        let ImageData::Color(image) = &delta.image;
        let [width, height] = image.resolution().map(|size| size as u32);
        let size = Extent3d { width, height, depth_or_array_layers: 1 };
        if delta.pos.is_none() {
            let texture = gpu.device.create_texture(&TextureDescriptor {
                label: Some("editor picture"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let group = self.group(&gpu.device, &texture.create_view(&Default::default()), delta.options);
            self.pictures.insert(id, Picture { texture: Some(texture), group });
        }
        let Some(texture) = self.pictures.get(&id).and_then(|picture| picture.texture.as_ref()) else { return };
        let [x, y] = delta.pos.unwrap_or_default().map(|at| at as u32);
        gpu.queue.write_texture(
            TexelCopyTextureInfo { origin: Origin3d { x, y, z: 0 }, ..texture.as_image_copy() },
            bytemuck::cast_slice(image.pixels()),
            TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * width), rows_per_image: None },
            size,
        );
    }

    pub fn paint(&mut self, gpu: &Gpu, canvas: &Canvas, primitives: &[ClippedPrimitive], mut pictures: TexturesDelta) {
        let (device, queue) = (&gpu.device, &gpu.queue);
        for (id, deltas) in pictures.set.drain() {
            deltas.iter().for_each(|delta| self.take_in(gpu, id, delta));
        }
        let size = canvas.size.map(|size| size as f32 / canvas.scale);
        queue.write_buffer(&self.screen.0, 0, bytemuck::bytes_of(&size));

        let (mut vertices, mut indices, mut orders) = (Vec::<Vertex>::new(), Vec::<u32>::new(), Vec::new());
        for ClippedPrimitive { clip_rect, primitive } in primitives {
            let Primitive::Mesh(mesh) = primitive else { continue };
            let pixel = |at: f32, end: u32| ((at * canvas.scale).round().max(0.0) as u32).min(end);
            let (left, top) = (pixel(clip_rect.min.x, canvas.size[0]), pixel(clip_rect.min.y, canvas.size[1]));
            let (right, bottom) = (pixel(clip_rect.max.x, canvas.size[0]), pixel(clip_rect.max.y, canvas.size[1]));
            if right > left && bottom > top && !mesh.indices.is_empty() {
                let range = indices.len() as u32..(indices.len() + mesh.indices.len()) as u32;
                orders.push(([left, top, right - left, bottom - top], mesh.texture_id, range, vertices.len() as i32));
                vertices.extend_from_slice(&mesh.vertices);
                indices.extend_from_slice(&mesh.indices);
            }
        }
        let write = |target: &mut Buffer, label, bytes: &[u8], usage| {
            if target.size() < bytes.len() as u64 {
                *target = buffer(device, label, bytes.len() as u64, usage);
            }
            queue.write_buffer(target, 0, bytes);
        };
        write(&mut self.vertices, "editor corners", bytemuck::cast_slice(&vertices), BufferUsages::VERTEX);
        write(&mut self.indices, "editor triangles", bytemuck::cast_slice(&indices), BufferUsages::INDEX);

        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("editor"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: canvas.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations { load: LoadOp::Clear(wgpu::Color::BLACK), store: StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.screen.1, &[]);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint32);
            for ([x, y, width, height], id, range, first) in orders {
                let Some(picture) = self.pictures.get(&id) else { continue };
                pass.set_scissor_rect(x, y, width, height);
                pass.set_bind_group(1, &picture.group, &[]);
                pass.draw_indexed(range, first, 0..1);
            }
        }
        queue.submit([encoder.finish()]);
        for id in pictures.free.drain() {
            self.pictures.remove(&id);
        }
    }
}
