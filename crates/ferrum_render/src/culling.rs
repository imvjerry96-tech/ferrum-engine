//! Lets the graphics card find out what has to be drawn. See cull.wgsl.

use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use wgpu::*;

use crate::{
    passes::{
        Compute, DEPTH, GrowingBuffer, HDR, Kernel, Order, Recorder, Shared, Size, Slot, TRIANGLE, bind,
        pipeline_layout, read_buffer, scratch_buffer, shader, slots,
    },
    shaders,
};

/// How many clusters fit into one list. Also in cull.wgsl and raster.wgsl.
const REGION: u64 = 262_144;
/// Two lists for the camera, two for what it finds in the second step, and two
/// for each shadow map.
const REGIONS: u64 = 36;
pub(crate) const VIEWS: u32 = 17;
/// Batches of each view that get a closer look. Also in cull.wgsl.
const MOST_WORK: u32 = 1 << 20;
/// No hardware has to run a shader more often than 65,535 times in one
/// direction, so batches are lined up in rows. Also in cull.wgsl.
const WORK_ROW: u32 = 16;
const TRIANGLE_CORNERS: u32 = 3 * ferrum_asset::mesh::CLUSTER_TRIANGLES as u32;

const NO_RETRY: u32 = 0;
const COLLECT: u32 = 1;
const RETRY: u32 = 2;

/// Mirrors `Run` in cull.wgsl: neighbouring instances of the same mesh.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct Run {
    pub first_candidate: u32,
    pub first_instance: u32,
    pub batch_count: u32,
    /// The first one of the mesh.
    pub first_batch: u32,
}

/// All batches of all instances that might be drawn.
#[derive(Default)]
pub(crate) struct Candidates {
    pub runs: Vec<Run>,
    pub count: u32,
}

impl Candidates {
    /// Copies of one mesh that lie next to each other.
    pub fn add_many(&mut self, instances: Range<u32>, batches: &Range<u32>) {
        if !batches.is_empty() && !instances.is_empty() {
            self.begin(instances.start, batches);
            self.count += batches.len() as u32 * instances.len() as u32;
        }
    }

    fn begin(&mut self, first_instance: u32, batches: &Range<u32>) {
        self.runs.push(Run {
            first_candidate: self.count,
            first_instance,
            batch_count: batches.len() as u32,
            first_batch: batches.start,
        });
    }

    /// The same candidates again, with instances that start somewhere else.
    pub fn add_all(&mut self, others: &Self, first_instance: u32) {
        let base = self.count;
        self.runs.extend(others.runs.iter().map(|run| Run {
            first_candidate: run.first_candidate + base,
            first_instance: run.first_instance + first_instance,
            ..*run
        }));
        self.count += others.count;
    }

    /// Instances have to come in order.
    pub fn add(&mut self, instance: u32, batches: &Range<u32>) {
        if batches.is_empty() {
            return;
        }
        let continues = |run: &Run| {
            run.first_batch == batches.start
                && run.first_instance + (self.count - run.first_candidate) / run.batch_count == instance
        };
        if !self.runs.last().is_some_and(continues) {
            self.begin(instance, batches);
        }
        self.count += batches.len() as u32;
    }
}

pub(crate) struct Culling {
    batches: Compute,
    clusters: Compute,
    retry: Compute,
    pyramid_first: Compute,
    pyramid_next: Compute,

    runs: GrowingBuffer,
    work: Buffer,
    work_args: Buffer,
    pub visible: Buffer,
    pub draw_args: Buffer,
    retry_list: Buffer,
    retry_args: Buffer,
}

/// The depth buffer in smaller and smaller sizes. See pyramid.wgsl.
pub(crate) struct Pyramid {
    pub size: [u32; 2],
    pub offsets: [u32; 16],
    pub levels: u32,
    buffer: Buffer,
}

impl Pyramid {
    pub fn new(device: &Device, screen: [u32; 2]) -> Self {
        let size = screen.map(|s| (s.max(2) + 1).next_power_of_two() / 2);
        let levels = size[0].max(size[1]).ilog2() + 1;
        let (mut offsets, mut end) = ([0; 16], 0);
        for level in 0..levels {
            offsets[level as usize] = end;
            end += (size[0] >> level).max(1) * (size[1] >> level).max(1);
        }
        let buffer = scratch_buffer(device, "depth pyramid", u64::from(end) * 4, BufferUsages::empty());
        Self { size, offsets, levels, buffer }
    }
}

impl Culling {
    pub fn new(device: &Device, shared: Shared<BindGroupLayout>) -> Self {
        use Slot::{Buffer, BufferOut, Depth};
        let cull = shader(device, "culling", shaders::cull());
        let pyramid = shader(device, "depth pyramid", shaders::pyramid());
        let kernel = |label, module, entry_point, inputs, with_scene| {
            Compute::new(device, shared, Kernel { label, module, entry_point, constants: &[], inputs, with_scene })
        };
        let indirect = BufferUsages::INDIRECT | BufferUsages::COPY_DST;
        Self {
            batches: kernel("culling", &cull, "cull_batches", &[Buffer, BufferOut, BufferOut], true),
            clusters: kernel(
                "culling",
                &cull,
                "cull_clusters",
                &[Buffer, BufferOut, BufferOut, Buffer, BufferOut, BufferOut, Buffer],
                true,
            ),
            retry: kernel("culling", &cull, "retry_clusters", &[Buffer, BufferOut, BufferOut, Buffer, Buffer], true),
            pyramid_first: kernel("depth pyramid", &pyramid, "first", &[Depth, BufferOut], false),
            pyramid_next: kernel("depth pyramid", &pyramid, "next", &[Depth, BufferOut], false),
            runs: GrowingBuffer::new(device, "runs"),
            work: scratch_buffer(device, "batches to cull", 4096, BufferUsages::empty()),
            work_args: scratch_buffer(device, "batch counts", u64::from(VIEWS) * 16, indirect),
            visible: scratch_buffer(device, "visible clusters", REGION * REGIONS * 8, BufferUsages::empty()),
            draw_args: scratch_buffer(device, "cluster counts", REGIONS * 16, indirect | BufferUsages::COPY_SRC),
            retry_list: scratch_buffer(device, "hidden clusters", REGION * 8, BufferUsages::empty()),
            retry_args: scratch_buffer(device, "hidden cluster count", 16, indirect),
        }
    }

    /// Fills the lists of the first step. `views` is 1 without shadows.
    pub fn find(
        &mut self,
        recorder: &mut Recorder,
        queue: &Queue,
        candidates: &Candidates,
        pyramid: &Pyramid,
        views: u32,
        has_history: bool,
    ) {
        let device = recorder.device;
        self.runs.write(device, queue, &candidates.runs);
        let share = candidates.count.min(MOST_WORK);
        let work_size = u64::from(share.max(1)) * u64::from(VIEWS) * 8;
        if self.work.size() < work_size {
            self.work = scratch_buffer(device, "batches to cull", work_size.next_power_of_two(), BufferUsages::empty());
        }
        queue.write_buffer(&self.work_args, 0, bytemuck::cast_slice(&[[0u32, WORK_ROW, 1, 0]; VIEWS as usize]));
        queue.write_buffer(&self.draw_args, 0, bytemuck::cast_slice(&[[TRIANGLE_CORNERS, 0, 0, 0]; REGIONS as usize]));
        queue.write_buffer(&self.retry_args, 0, bytemuck::cast_slice(&[0u32, 1, 1, 0]));

        let order = |view: u32| {
            let phase = if view == 0 && has_history { COLLECT } else { NO_RETRY };
            let region = if view == 0 { 0 } else { 2 + 2 * view };
            let run_count = candidates.runs.len() as u32;
            Order([view, region, 0, run_count, candidates.count, view * share, phase, 0])
        };
        let groups = candidates.count.div_ceil(64);
        let size = Size::Groups([groups.min(32_768), groups.div_ceil(32_768), 1]);
        let runs: Vec<_> = (0..views).map(|view| (order(view), size)).collect();
        if candidates.count > 0 {
            let inputs = [self.runs.bind(), self.work.as_entire_binding(), self.work_args.as_entire_binding()];
            recorder.dispatch(&self.batches, &inputs, &runs);
        }
        let runs: Vec<_> =
            (0..views).map(|view| (order(view), Size::Indirect(&self.work_args, u64::from(view) * 16))).collect();
        let inputs = [
            self.work.as_entire_binding(),
            self.visible.as_entire_binding(),
            self.draw_args.as_entire_binding(),
            pyramid.buffer.as_entire_binding(),
            self.retry_list.as_entire_binding(),
            self.retry_args.as_entire_binding(),
            self.work_args.as_entire_binding(),
        ];
        recorder.dispatch(&self.clusters, &inputs, &runs);
    }

    pub fn build_pyramid(&self, recorder: &mut Recorder, pyramid: &Pyramid, depth: &TextureView) {
        let inputs = [BindingResource::TextureView(depth), pyramid.buffer.as_entire_binding()];
        recorder.compute(&self.pyramid_first, pyramid.size, &inputs);
        let runs: Vec<_> = (1..pyramid.levels)
            .map(|level| {
                let size = pyramid.size.map(|s| (s >> level).max(1));
                (Order([level, 0, 0, 0, 0, 0, 0, 0]), Size::Pixels(size))
            })
            .collect();
        recorder.dispatch(&self.pyramid_next, &inputs, &runs);
    }

    /// Looks again at what seemed hidden, now that depths are known.
    pub fn find_more(&self, recorder: &mut Recorder, pyramid: &Pyramid) {
        let inputs = [
            self.retry_list.as_entire_binding(),
            self.visible.as_entire_binding(),
            self.draw_args.as_entire_binding(),
            pyramid.buffer.as_entire_binding(),
            self.retry_args.as_entire_binding(),
        ];
        let order = Order([0, 2, 0, 0, 0, 0, RETRY, 0]);
        recorder.dispatch(&self.retry, &inputs, &[(order, Size::Indirect(&self.retry_args, 0))]);
    }

    /// How many clusters each list of the last frame holds.
    pub fn counts(&self, device: &Device, queue: &Queue) -> [u32; REGIONS as usize] {
        let size = self.draw_args.size();
        let usage = BufferUsages::MAP_READ | BufferUsages::COPY_DST;
        let copy = device.create_buffer(&BufferDescriptor { label: None, size, usage, mapped_at_creation: false });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.draw_args, 0, &copy, 0, size);
        queue.submit([encoder.finish()]);
        let numbers: Vec<u32> = read_buffer(device, &copy, bytemuck::pod_collect_to_vec);
        std::array::from_fn(|region| numbers[region * 4 + 1])
    }
}

/// Draws the lists that [`Culling`] makes.
pub(crate) struct Raster {
    layout: BindGroupLayout,
    solid: RenderPipeline,
    special: RenderPipeline,
    solid_shadow: RenderPipeline,
    special_shadow: RenderPipeline,
}

impl Raster {
    pub fn new(device: &Device, shared: Shared<BindGroupLayout>, pictures: bool) -> Self {
        let layout = slots(device, ShaderStages::VERTEX, &[Slot::Buffer]);
        let pipeline_layout = pipeline_layout(device, shared, &layout, true);
        let source = shaders::Materials { pictures, custom: String::new() }.raster();
        let module = shader(device, "raster", source);
        let target = [Some(TRIANGLE.into())];
        let pipeline = |entry: Option<&'static str>, for_shadow: bool, cull_mode| {
            // The first list of shadows has nothing that bends, see `draw` in cull.wgsl.
            let constants = [("BENDS", if entry.is_none() { 0.0 } else { 1.0 })];
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(entry.unwrap_or("shadow")),
                layout: Some(&pipeline_layout),
                vertex: VertexState {
                    module: &module,
                    entry_point: Some("vertex"),
                    compilation_options: PipelineCompilationOptions { constants: &constants, ..Default::default() },
                    buffers: &[],
                },
                primitive: PrimitiveState {
                    // Unreal's axes are left-handed, which turns windings around.
                    front_face: FrontFace::Cw,
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(if for_shadow { CompareFunction::Less } else { CompareFunction::Greater }),
                    stencil: Default::default(),
                    bias: DepthBiasState { constant: 0, slope_scale: if for_shadow { 1.5 } else { 0.0 }, clamp: 0.0 },
                }),
                multisample: Default::default(),
                fragment: entry.map(|entry| FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: if for_shadow { &[] } else { &target },
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            solid: pipeline(Some("solid"), false, Some(Face::Back)),
            special: pipeline(Some("special"), false, None),
            solid_shadow: pipeline(None, true, None),
            special_shadow: pipeline(Some("special_shadow"), true, None),
            layout,
        }
    }

    /// What the camera sees. The second step adds to the first.
    pub fn draw(&self, recorder: &mut Recorder, culling: &Culling, ids: &TextureView, depth: &TextureView, step: u32) {
        let nothing = Color { r: f64::from(u32::MAX), g: 0.0, b: 0.0, a: 0.0 };
        let (color_op, depth_op) =
            if step == 0 { (LoadOp::Clear(nothing), LoadOp::Clear(0.0)) } else { (LoadOp::Load, LoadOp::Load) };
        let pipelines = [&self.solid, &self.special];
        self.lists(recorder, culling, [0, 0, 0, 0], "geometry", &[(ids, color_op)], (depth, depth_op), 0, step * 2, pipelines);
    }

    pub fn draw_shadows(
        &self,
        recorder: &mut Recorder,
        culling: &Culling,
        view: u32,
        layer: &TextureView,
        first: bool,
        rect: [u32; 4],
    ) {
        let pipelines = [&self.solid_shadow, &self.special_shadow];
        // The first page of a cascade clears the whole map; the rest load it and
        // draw inside their own rectangle.
        let depth = (layer, if first { LoadOp::Clear(1.0) } else { LoadOp::Load });
        self.lists(recorder, culling, rect, "shadows", &[], depth, view, 2 + 2 * view, pipelines);
    }

    #[allow(clippy::too_many_arguments)]
    fn lists(
        &self,
        recorder: &mut Recorder,
        culling: &Culling,
        rect: [u32; 4],
        label: &'static str,
        colors: &[(&TextureView, LoadOp<Color>)],
        depth: (&TextureView, LoadOp<f32>),
        view: u32,
        first_region: u32,
        pipelines: [&RenderPipeline; 2],
    ) {
        let group = bind(recorder.device, &self.layout, &[culling.visible.as_entire_binding()]);
        let (scene, pictures) = (recorder.shared.scene, recorder.shared.pictures);
        let mut pass = recorder.draw(label, colors, Some((depth.0, Some(depth.1))));
        if rect != [0, 0, 0, 0] {
            let [x, y, w, h] = rect;
            // NDC maps like the whole cascade; the scissor keeps only this
            // page's quarter of the map, so lookups land where they should.
            pass.set_scissor_rect(x, y, w, h);
        }
        pass.set_bind_group(1, &group, &[]);
        pass.set_bind_group(2, scene, &[]);
        pass.set_bind_group(3, pictures, &[]);
        for (pipeline, region) in pipelines.into_iter().zip(first_region..) {
            pass.set_pipeline(pipeline);
            pass.set_immediates(0, bytemuck::bytes_of(&Order([view, region, 0, 0, 0, 0, 0, 0])));
            pass.draw_indirect(&culling.draw_args, u64::from(region) * 16);
        }
    }
}

/// Works out materials for every pixel. See resolve.wgsl.
pub(crate) struct Resolve {
    layout: BindGroupLayout,
    pipeline_layout: PipelineLayout,
    pipeline: RenderPipeline,
}

/// Formats of what [`Resolve`] writes: colour, normal, motion, glow.
pub(crate) const SURFACE_FORMATS: [TextureFormat; 4] = [TextureFormat::Rgba8UnormSrgb, HDR, HDR, HDR];

impl Resolve {
    pub fn new(device: &Device, shared: Shared<BindGroupLayout>, materials: &shaders::Materials) -> Self {
        let layout = slots(device, ShaderStages::FRAGMENT, &[Slot::Buffer, Slot::Triangles]);
        let pipeline_layout = pipeline_layout(device, shared, &layout, true);
        let pipeline = Self::pipeline(device, &pipeline_layout, materials);
        Self { layout, pipeline_layout, pipeline }
    }

    /// Takes in the code of new materials.
    pub fn rebuild(&mut self, device: &Device, materials: &shaders::Materials) {
        self.pipeline = Self::pipeline(device, &self.pipeline_layout, materials);
    }

    fn pipeline(device: &Device, layout: &PipelineLayout, materials: &shaders::Materials) -> RenderPipeline {
        let module = shader(device, "materials", materials.resolve());
        device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("materials"),
            layout: Some(layout),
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
                targets: &SURFACE_FORMATS.map(|format| Some(format.into())),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    pub fn draw(&self, recorder: &mut Recorder, culling: &Culling, ids: &TextureView, outputs: [&TextureView; 4]) {
        let inputs = [culling.visible.as_entire_binding(), BindingResource::TextureView(ids)];
        let group = bind(recorder.device, &self.layout, &inputs);
        let (scene, pictures) = (recorder.shared.scene, recorder.shared.pictures);
        let clear = LoadOp::Clear(Color::TRANSPARENT);
        let mut pass = recorder.draw("materials", &outputs.map(|view| (view, clear)), None);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(1, &group, &[]);
        pass.set_bind_group(2, scene, &[]);
        pass.set_bind_group(3, pictures, &[]);
        pass.set_immediates(0, bytemuck::bytes_of(&Order::default()));
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same search as in cull.wgsl.
    fn find(candidates: &Candidates, index: u32) -> (u32, u32) {
        let run = candidates.runs[candidates.runs.partition_point(|run| run.first_candidate <= index) - 1];
        let offset = index - run.first_candidate;
        (run.first_instance + offset / run.batch_count, offset % run.batch_count)
    }

    #[test]
    fn every_batch_of_every_instance_is_a_candidate_once() {
        let mut candidates = Candidates::default();
        // Instances with the first batch and number of batches of their mesh.
        let instances = [(10, 2), (10, 2), (10, 2), (0, 1), (0, 1), (99, 0), (20, 3)];
        for (i, (first, count)) in instances.iter().enumerate() {
            candidates.add(i as u32, &(*first..first + count));
        }
        assert_eq!((candidates.count, candidates.runs.len()), (11, 3));
        candidates.add_many(40..42, &(5..8));
        assert_eq!(find(&candidates, 11), (40, 0));
        assert_eq!(find(&candidates, 16), (41, 2));
        candidates.runs.pop();
        candidates.count = 11;
        let found: Vec<_> = (0..candidates.count).map(|i| find(&candidates, i)).collect();
        let expected: Vec<_> =
            instances.iter().zip(0..).flat_map(|((_, count), i)| (0..*count).map(move |batch| (i, batch))).collect();
        assert_eq!(found, expected);

        let mut both = Candidates::default();
        both.add(0, &(7..9));
        both.add_all(&candidates, 100);
        assert_eq!((both.count, find(&both, 1), find(&both, 2), find(&both, 12)), (13, (0, 1), (100, 0), (106, 2)));
    }
}
