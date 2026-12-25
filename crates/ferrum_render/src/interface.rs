//! Draws what lies over the scene: menus, bars and hints.

use std::collections::HashMap;

use ferrum_ui::draw::{Atlas, DrawList, Entry, LAYER, Quad};
use wgpu::*;

use crate::{
    Gpu,
    passes::{GrowingBuffer, Shared, Slot, bind, pipeline_layout, shader, slots},
    renderer::constants_for,
    shaders,
};

pub(crate) struct Interface {
    module: ShaderModule,
    layout: BindGroupLayout,
    pipelines: HashMap<TextureFormat, RenderPipeline>,
    quads: GrowingBuffer,
    count: u32,
    atlas: StoredAtlas,
}

/// The atlas on the graphics card.
struct StoredAtlas {
    /// Which one it is, and how much of it has arrived.
    id: u64,
    count: usize,
    layers: u32,
    texture: Texture,
    view: TextureView,
}

impl StoredAtlas {
    fn new(device: &Device, layers: u32) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("letters and icons"),
            size: Extent3d { width: LAYER, height: LAYER, depth_or_array_layers: layers },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            texture_binding_view_dimension: None,
            view_formats: &[],
        });
        let view = texture.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        });
        Self { id: 0, count: 0, layers, texture, view }
    }

    /// Brings over what is new.
    fn update(&mut self, gpu: &Gpu, atlas: &Atlas) {
        if self.id != atlas.id {
            (self.id, self.count) = (atlas.id, 0);
        }
        let mut new = atlas.after(self.count);
        let layers = new.iter().map(|entry| entry.layer + 1).max().unwrap_or(1);
        if layers > self.layers {
            let id = self.id;
            *self = Self { id, ..Self::new(&gpu.device, layers.next_power_of_two()) };
            new = atlas.after(0);
        }
        self.count += new.len();
        for Entry { layer, x, y, width, height, pixels } in new.iter().map(|entry| &**entry) {
            gpu.queue.write_texture(
                TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin: Origin3d { x: *x, y: *y, z: *layer },
                    aspect: TextureAspect::All,
                },
                pixels,
                TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: None },
                Extent3d { width: *width, height: *height, depth_or_array_layers: 1 },
            );
        }
    }
}

impl Interface {
    pub fn new(device: &Device) -> Self {
        Self {
            module: shader(device, "interface", shaders::interface()),
            layout: slots(device, ShaderStages::VERTEX_FRAGMENT, &[Slot::Buffer, Slot::Textures, Slot::Texture]),
            pipelines: HashMap::new(),
            quads: GrowingBuffer::new(device, "interface"),
            count: 0,
            atlas: StoredAtlas::new(device, 1),
        }
    }

    /// Takes over what is to be drawn from now on.
    pub fn update(&mut self, gpu: &Gpu, list: &DrawList) {
        self.count = list.quads.len() as u32;
        if self.count > 0 {
            self.quads.write::<Quad>(&gpu.device, &gpu.queue, &list.quads);
            self.atlas.update(gpu, &list.atlas);
        }
    }

    /// Adds everything to a pass that draws to a target of this format.
    pub fn draw(
        &mut self,
        device: &Device,
        shared: Shared<BindGroupLayout>,
        behind: &TextureView,
        format: TextureFormat,
        pass: &mut RenderPass,
    ) {
        if self.count == 0 {
            return;
        }
        let inputs =
            [self.quads.bind(), BindingResource::TextureView(&self.atlas.view), BindingResource::TextureView(behind)];
        let group = bind(device, &self.layout, &inputs);
        pass.set_pipeline(self.pipeline(device, shared, format));
        pass.set_bind_group(1, &group, &[]);
        pass.draw(0..4, 0..self.count);
    }

    fn pipeline(&mut self, device: &Device, shared: Shared<BindGroupLayout>, format: TextureFormat) -> &RenderPipeline {
        let (module, layout) = (&self.module, &self.layout);
        self.pipelines.entry(format).or_insert_with(|| {
            let options = PipelineCompilationOptions { constants: constants_for(format), ..Default::default() };
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some("interface"),
                layout: Some(&pipeline_layout(device, shared, layout, false)),
                vertex: VertexState {
                    module,
                    entry_point: Some("vertex"),
                    compilation_options: options.clone(),
                    buffers: &[],
                },
                primitive: PrimitiveState { topology: PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(FragmentState {
                    module,
                    entry_point: Some("fragment"),
                    compilation_options: options,
                    targets: &[Some(ColorTargetState {
                        format,
                        blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }
}
