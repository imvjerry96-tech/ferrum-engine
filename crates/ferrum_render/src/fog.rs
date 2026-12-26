//! Fog in which beams of light can be seen. The work is done by fog.wgsl.

use wgpu::*;

use crate::{
    Gpu,
    passes::{Compute, Image, Kernel, Order, Recorder, Shared, Size, Slot, shader},
    shaders,
};

/// Mirrors `FOG_CELLS` in common.wgsl.
const CELLS: [u32; 3] = [160, 90, 64];

pub(crate) struct Fog {
    /// How brightly each cell glows, in this frame and the last one.
    glowing: [Image; 2],
    /// What lies in front of the far side of each cell.
    pub sum: Image,
    /// Without ray tracing and with it.
    passes: [Option<Passes>; 2],
    /// Whether the last frame had any.
    has_history: bool,
}

struct Passes {
    light: Compute,
    sum: Compute,
}

/// What lights the fog.
pub(crate) struct Lights<'a> {
    pub sky_light: BindingResource<'a>,
    pub sky_view: BindingResource<'a>,
    pub lamps: BindingResource<'a>,
    pub shadow_map: BindingResource<'a>,
    pub shadow_sampler: BindingResource<'a>,
    /// The frame's depth, so lamps can shadow the fog without ray tracing.
    pub depth: BindingResource<'a>,
    pub scene: Option<BindingResource<'a>>,
}

impl Fog {
    pub fn new(device: &Device) -> Self {
        let volume = |label| Image::volume(device, label, CELLS);
        Self {
            glowing: [volume("glowing fog"), volume("glowing fog")],
            sum: volume("fog"),
            passes: [None, None],
            has_history: false,
        }
    }

    /// Call instead of [`Fog::update`] in frames without any.
    pub fn skip(&mut self) {
        self.has_history = false;
    }

    /// `now` tells which of the two images this frame writes to. `without_fog`
    /// is what the frame's shared inputs are as long as the fog is not finished.
    pub fn update<'a>(
        &mut self,
        gpu: &Gpu,
        recorder: &mut Recorder<'a>,
        layouts: Shared<BindGroupLayout>,
        without_fog: &'a BindGroup,
        lights: Lights,
        now: usize,
    ) {
        let rays = lights.scene.is_some();
        let passes = self.passes[usize::from(rays)].get_or_insert_with(|| Passes::new(gpu, layouts, rays));
        let mut inputs = vec![
            self.glowing[1 - now].bind(),
            self.glowing[now].bind(),
            lights.sky_light,
            lights.sky_view,
            lights.lamps,
            lights.shadow_map,
            lights.shadow_sampler,
        ];
        if lights.scene.is_some() {
            inputs.extend(lights.scene);
        } else {
            inputs.push(lights.depth);
        }
        let shared = std::mem::replace(&mut recorder.shared.frame, without_fog);
        let order = Order([u32::from(self.has_history), 0, 0, 0, 0, 0, 0, 0]);
        let groups = Size::Groups(CELLS.map(|cells| cells.div_ceil(4)));
        recorder.dispatch(&passes.light, &inputs, &[(order, groups)]);
        let inputs = [self.glowing[now].bind(), self.sum.bind()];
        recorder.compute(&passes.sum, [CELLS[0], CELLS[1]], &inputs);
        recorder.shared.frame = shared;
        self.has_history = true;
    }
}

impl Passes {
    fn new(gpu: &Gpu, shared: Shared<BindGroupLayout>, rays: bool) -> Self {
        use Slot::{Buffer, Compare, Depth, DepthArray, Scene, Texture, Volume, VolumeOut};
        let device = &gpu.device;
        let materials = shaders::Materials { pictures: gpu.many_textures, custom: String::new() };
        let module = shader(device, "fog", materials.fog(rays));
        let mut inputs = vec![Volume, VolumeOut, Buffer, Texture, Buffer, DepthArray, Compare];
        inputs.push(if rays { Scene } else { Depth });
        let kernel = |entry_point, inputs: &[Slot], with_scene| {
            let kernel = Kernel { label: "fog", module: &module, entry_point, constants: &[], inputs, with_scene };
            Compute::new(device, shared, kernel)
        };
        Self { light: kernel("light_cells", &inputs, rays), sum: kernel("sum_up", &[Volume, VolumeOut], false) }
    }
}
