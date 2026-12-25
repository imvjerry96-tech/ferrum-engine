//! Hardware ray tracing: bounced light, reflections and shadows of lamps.

use std::sync::Arc;

use ferrum_asset::Mesh;
use ferrum_core::Vec3;
use wgpu::*;

use crate::{
    Gpu, MeshInstance,
    content::{Content, ray_sizes},
    fields::Instances,
    frame::{Instance, Rows},
    passes::{Compute, Kernel, Recorder, Shared, Slot, shader},
    renderer::LIGHTING_INPUTS,
    shaders,
    skinning::Skinning,
    still::{ray_mask, ray_reach},
};

/// Everything that may have moved since the last frame.
#[derive(Clone, Copy)]
pub(crate) struct Moving<'a> {
    pub order: &'a [&'a MeshInstance],
    /// One for each in `order`.
    pub instances: &'a [Instance],
    /// The number of the first among all instances.
    pub first: u32,
}

/// Only there when the hardware can trace rays.
pub(crate) struct Rays {
    pub indirect: Compute,
    pub accumulate: Compute,
    pub blurs: [Compute; 4],
    pub lighting: Compute,
    /// First everything that may move, then what never does.
    pub scene: Tlas,
    /// Places for things that may move.
    moving: usize,
    /// Which still things the rest of the places hold, and from where they were
    /// near.
    still: Option<(u64, Vec3)>,
}

/// How far the camera can go before others are near, in cm.
const NEAR_STEP: f32 = 2000.0;

impl<'a> Moving<'a> {
    /// Everything with its number among all instances.
    pub fn items(self) -> impl Iterator<Item = (u32, &'a MeshInstance, &'a Instance)> {
        self.order
            .iter()
            .zip(self.instances)
            .zip(self.first..)
            .map(|((item, instance), number)| (number, *item, instance))
    }
}

impl Rays {
    pub fn new(gpu: &Gpu, shared: Shared<BindGroupLayout>, materials: &shaders::Materials) -> Self {
        use Slot::*;
        let device = &gpu.device;
        let denoise = shader(device, "denoise", shaders::denoise());
        let lighting = shader(device, "lighting with rays", materials.lighting());
        let blur_inputs = [Texture, Texture, Depth, Texture, TextureOut, TextureOut];
        let mut accumulate_inputs = blur_inputs.to_vec();
        accumulate_inputs.extend([Texture, Texture, Depth, Texture]);
        let mut lighting_inputs = LIGHTING_INPUTS.to_vec();
        lighting_inputs.push(Scene);
        let denoiser = |entry_point, step: u32, inputs| {
            let constants = [("STEP", f64::from(step))];
            let constants = if step > 0 { &constants[..] } else { &[] };
            let kernel =
                Kernel { label: "denoise", module: &denoise, entry_point, constants, inputs, with_scene: false };
            Compute::new(device, shared, kernel)
        };
        let lighting = Kernel {
            label: "lighting",
            module: &lighting,
            entry_point: "main",
            constants: &[],
            inputs: &lighting_inputs,
            with_scene: true,
        };
        Self {
            indirect: Self::indirect(device, shared, materials),
            accumulate: denoiser("accumulate", 0, &accumulate_inputs),
            blurs: [1, 2, 4, 8].map(|step| denoiser("blur", step, &blur_inputs)),
            lighting: Compute::new(device, shared, lighting),
            scene: Self::allocate(device, 1024),
            moving: 0,
            still: None,
        }
    }

    fn indirect(device: &Device, shared: Shared<BindGroupLayout>, materials: &shaders::Materials) -> Compute {
        use Slot::*;
        let module = shader(device, "indirect light", materials.indirect());
        let kernel = Kernel {
            label: "indirect light",
            module: &module,
            entry_point: "main",
            constants: &[],
            inputs: &[Scene, Buffer, Buffer, Texture, Depth, Texture, Texture, TextureOut, TextureOut],
            with_scene: true,
        };
        Compute::new(device, shared, kernel)
    }

    /// Takes in the code of new materials.
    pub fn rebuild(&mut self, device: &Device, shared: Shared<BindGroupLayout>, materials: &shaders::Materials) {
        self.indirect = Self::indirect(device, shared, materials);
    }

    fn allocate(device: &Device, max_instances: u32) -> Tlas {
        device.create_tlas(&CreateTlasDescriptor {
            label: Some("scene"),
            max_instances,
            flags: AccelerationStructureFlags::PREFER_FAST_BUILD,
            update_mode: AccelerationStructureUpdateMode::Build,
        })
    }

    /// Tells the hardware where everything is now.
    pub fn update_scene(
        &mut self,
        recorder: &mut Recorder,
        content: &mut Content,
        skinning: &Skinning,
        moving: Moving,
        all: &Instances,
        camera: Vec3,
    ) {
        if moving.order.len() > self.moving {
            (self.moving, self.still) = (moving.order.len().next_power_of_two(), None);
        }
        let mut meshes: Vec<&Arc<Mesh>> = moving.order.iter().map(|item| &item.mesh).collect();
        let is_known =
            |(version, place): (u64, Vec3)| version == all.near_version && place.distance(camera) < NEAR_STEP;
        if !self.still.is_some_and(is_known) {
            self.place_still(recorder.device, content, all, camera);
            meshes.extend(all.near_groups(camera).map(|(_, item, _)| &item.mesh).chain(all.near_meshes()));
            self.still = Some((all.near_version, camera));
        }
        let mut items = moving.items();
        for i in 0..self.moving {
            let is_near = |instance: &Instance| instance.center.distance(camera) < ray_reach(instance);
            let instance =
                items.next().filter(|(.., instance)| is_near(instance)).and_then(|(number, item, instance)| {
                    let is_bent = !item.pose.is_empty() && skinning.is_bent(item.id);
                    let shape =
                        if is_bent { skinning.blas(item.id)? } else { content.find(item.mesh.id)?.blas.as_ref()? };
                    Some(placed(shape, &instance.model, number, ray_mask(item)))
                });
            // Asking is cheap, but writing means that the hardware has to look.
            if instance.is_some() || self.scene.get()[i].is_some() {
                self.scene[i] = instance;
            }
        }

        let is_new = |mesh: &&Arc<Mesh>| content.find(mesh.id).is_some_and(|uploaded| !uploaded.blas_is_built);
        let mut new: Vec<&Mesh> = meshes.into_iter().filter(is_new).map(|mesh| &**mesh).collect();
        new.sort_by_key(|mesh| mesh.id);
        new.dedup_by_key(|mesh| mesh.id);
        // Sizes have to live as long as the descriptions that refer to them.
        let new: Vec<(&Mesh, _)> = new.into_iter().map(|mesh| (mesh, ray_sizes(mesh))).collect();
        let shared = &*content;
        let builds = new.iter().filter_map(|(mesh, sizes)| {
            let uploaded = shared.find(mesh.id)?;
            let geometry = shared.ray_geometry(uploaded, sizes, shared.points(uploaded));
            Some(BlasBuildEntry { blas: uploaded.blas.as_ref()?, geometry })
        });
        let builds: Vec<_> = builds.chain(skinning.ray_updates(shared)).collect();
        recorder.encoder.build_acceleration_structures(&builds, [&self.scene]);
        drop(builds);
        new.iter().for_each(|(mesh, _)| content.blas_was_built(mesh.id));
    }

    /// Puts whatever does not move after everything that may.
    fn place_still(&mut self, device: &Device, content: &Content, all: &Instances, camera: Vec3) {
        let copies = all.near().filter_map(|copy| {
            let shape = content.find(copy.mesh.id)?.blas.as_ref()?;
            let mask = if copy.cast_shadow { 3 } else { 2 };
            Some(Some(placed(shape, copy.model, copy.index, (mask, copy.flags))))
        });
        let others = all.near_groups(camera).filter_map(|(number, item, instance)| {
            let shape = content.find(item.mesh.id)?.blas.as_ref()?;
            Some(Some(placed(shape, &instance.model, number, ray_mask(item))))
        });
        let copies: Vec<Option<TlasInstance>> = copies.chain(others).collect();
        let count = self.moving + copies.len();
        if count > self.scene.get().len() {
            self.scene = Self::allocate(device, (count as u32).next_power_of_two());
        }
        let mut copies = copies.into_iter();
        for i in self.moving..self.scene.get().len() {
            let copy = copies.next().flatten();
            if copy.is_some() || self.scene.get()[i].is_some() {
                self.scene[i] = copy;
            }
        }
    }
}

fn placed(
    shape: &Blas,
    model: &Rows,
    number: u32,
    (mask, flags): (u8, AccelerationStructureInstanceFlags),
) -> TlasInstance {
    let rows = model.map(|row| row.to_array()).concat().try_into().expect("12 numbers");
    TlasInstance::new(shape, rows, number, mask, 0, flags)
}
