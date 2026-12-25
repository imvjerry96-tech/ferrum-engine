//! Finds the edges of chosen objects, for editors that show what is selected.

use wgpu::*;

use crate::{
    Gpu, MeshInstance,
    content::Content,
    frame::{Camera, CullView, Instance},
    passes::{GrowingBuffer, Image, Recorder, Shared, Slot, bind, pipeline_layout, shader, slots},
    shaders,
    translucent::{TRIANGLE_CORNERS, visible},
};

const MASK: TextureFormat = TextureFormat::Rg8Unorm;

pub(crate) struct Outline {
    pipeline: Option<(BindGroupLayout, RenderPipeline)>,
    list: GrowingBuffer,
    mask: Image,
}

/// The clusters of everything that is `outlined`.
pub(crate) fn chosen<'a>(
    items: impl Iterator<Item = (u32, &'a MeshInstance, &'a Instance)>,
    content: &Content,
    camera: &Camera,
    view: &CullView,
) -> Vec<[u32; 2]> {
    let mut found = Vec::new();
    for (place, item, instance) in items.filter(|(_, item, _)| item.outlined) {
        let Some(uploaded) = content.find(item.mesh.id) else { continue };
        for (cluster, number) in item.mesh.clusters.iter().zip(uploaded.clusters.start..) {
            if visible(cluster, instance, camera, view).is_some() {
                found.push([place, number]);
            }
        }
    }
    found
}

impl Outline {
    pub fn new(device: &Device) -> Self {
        Self {
            pipeline: None,
            list: GrowingBuffer::new(device, "outlined clusters"),
            mask: Image::new(device, "outlines", [1, 1], 1, MASK),
        }
    }

    pub fn mask(&self) -> BindingResource<'_> {
        self.mask.bind()
    }

    pub fn draw(
        &mut self,
        gpu: &Gpu,
        recorder: &mut Recorder,
        shared: Shared<BindGroupLayout>,
        clusters: &[[u32; 2]],
        depth: &Image,
        [width, height]: [u32; 2],
    ) {
        if clusters.is_empty() {
            return;
        }
        let device = &gpu.device;
        if (self.mask.texture.width(), self.mask.texture.height()) != (width, height) {
            self.mask = Image::new(device, "outlines", [width, height], 1, MASK);
        }
        self.list.write(device, &gpu.queue, clusters);
        let (layout, pipeline) = self.pipeline.get_or_insert_with(|| Self::pipeline(device, shared));
        let group = bind(device, layout, &[self.list.bind(), depth.bind()]);
        let (scene, pictures) = (recorder.shared.scene, recorder.shared.pictures);
        let mut pass = recorder.draw("outlines", &[(&self.mask.view, LoadOp::Clear(Color::TRANSPARENT))], None);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(1, &group, &[]);
        pass.set_bind_group(2, scene, &[]);
        pass.set_bind_group(3, pictures, &[]);
        pass.draw(0..TRIANGLE_CORNERS, 0..clusters.len() as u32);
    }

    fn pipeline(device: &Device, shared: Shared<BindGroupLayout>) -> (BindGroupLayout, RenderPipeline) {
        let layout = slots(device, ShaderStages::VERTEX_FRAGMENT, &[Slot::Buffer, Slot::Depth]);
        let module = shader(device, "outlines", shaders::outline());
        let most = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Max,
        };
        let target = ColorTargetState {
            format: MASK,
            blend: Some(BlendState { color: most, alpha: most }),
            write_mask: ColorWrites::ALL,
        };
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("outlines"),
            layout: Some(&pipeline_layout(device, shared, &layout, true)),
            vertex: VertexState {
                module: &module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(target)],
            }),
            multiview_mask: None,
            cache: None,
        });
        (layout, pipeline)
    }
}
