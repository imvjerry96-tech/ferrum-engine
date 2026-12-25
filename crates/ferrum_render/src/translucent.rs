//! Glass, water and other things that let light through. They are drawn from
//! far to near over the finished image of everything solid.

use ferrum_asset::{Blend, Cluster};
use ferrum_core::{Vec3, Vec4};
use wgpu::*;

use crate::{
    Gpu, MeshInstance,
    content::Content,
    frame::{Camera, CullView, Instance, NEAR, flags},
    particles::{Part, Particles, see_through_target},
    passes::{DEPTH, GrowingBuffer, HDR, Image, Order, Recorder, Shared, Slot, bind, pipeline_layout, shader, slots},
    shaders,
    still::is_see_through,
};

pub(crate) const TRIANGLE_CORNERS: u32 = 3 * ferrum_asset::mesh::CLUSTER_TRIANGLES as u32;
/// How often light may be bent by things behind one another.
const MOST_COPIES: u32 = 4;

/// What the shader reads besides the scene, in the order of its bindings.
const INPUTS: [Slot; 11] = [
    Slot::Buffer,
    Slot::Depth,
    Slot::Texture,
    Slot::Texture,
    Slot::Texture,
    Slot::Buffer,
    Slot::Texture,
    Slot::Buffer,
    Slot::DepthArray,
    Slot::Compare,
    Slot::Scene,
];

pub(crate) struct Translucent {
    materials: shaders::Materials,
    /// Only made once something needs them. The second one traces rays.
    pipelines: [Option<Pipeline>; 2],
    list: GrowingBuffer,
    layers: Option<Layers>,
    /// Stands for the depth of see-through surfaces where there are none.
    no_front: Image,
}

struct Pipeline {
    layout: BindGroupLayout,
    pipeline: RenderPipeline,
    /// Only writes depth.
    front: RenderPipeline,
}

/// Images as large as the final one.
struct Layers {
    /// A copy of the image so far, for things that bend light.
    behind: Image,
    /// Depth of the nearest see-through surface.
    front: Image,
}

/// Clusters that are drawn together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stretch {
    pub first: u32,
    pub count: u32,
    /// Bends light, so it needs a copy of what is behind.
    pub refracts: bool,
    /// From the camera to its nearest cluster.
    pub distance: f32,
}

/// All see-through clusters in view, far ones first.
#[derive(Default)]
pub(crate) struct Sorted {
    pub clusters: Vec<[u32; 2]>,
    pub stretches: Vec<Stretch>,
}

impl Sorted {
    /// Picks clusters like cull.wgsl does for everything solid.
    pub fn new<'a>(
        items: impl Iterator<Item = (u32, &'a MeshInstance, &'a Instance)>,
        content: &Content,
        camera: &Camera,
        view: &CullView,
    ) -> Self {
        let mut found = Vec::new();
        for (place, item, instance) in items.filter(|(_, item, _)| is_see_through(item)) {
            let mesh = &item.mesh;
            let look = |section: usize| {
                let own = mesh.sections.get(section).and_then(|s| mesh.materials.get(s.material));
                item.material.as_ref().or(own).filter(|m| m.blend == Blend::Translucent)
            };
            let Some(uploaded) = content.find(mesh.id) else { continue };
            for (cluster, number) in mesh.clusters.iter().zip(uploaded.clusters.start..) {
                let Some(material) = look(cluster.section as usize) else { continue };
                if let Some(distance) = visible(cluster, instance, camera, view) {
                    found.push((distance, material.refraction != 1.0, [place, number]));
                }
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        Self::join(&found)
    }

    fn join(found: &[(f32, bool, [u32; 2])]) -> Self {
        let mut stretches: Vec<Stretch> = Vec::new();
        let mut last_instance = u32::MAX;
        for (i, &(distance, refracts, [instance, _])) in found.iter().enumerate() {
            match stretches.last_mut() {
                Some(last) if last_instance == instance && last.refracts == refracts => {
                    last.count += 1;
                    last.distance = distance;
                }
                _ => stretches.push(Stretch { first: i as u32, count: 1, refracts, distance }),
            }
            last_instance = instance;
        }
        Self { clusters: found.iter().map(|f| f.2).collect(), stretches }
    }
}

fn place(instance: &Instance, center: Vec3, radius: f32) -> (Vec3, f32) {
    if instance.flags & flags::DEFORMED != 0 {
        return (instance.center, instance.radius);
    }
    let point = center.extend(1.0);
    (Vec3::from_array(instance.model.map(|row: Vec4| row.dot(point))), radius * instance.scale)
}

/// Distance to a cluster if it is in view and has the right level of detail.
pub(crate) fn visible(cluster: &Cluster, instance: &Instance, camera: &Camera, view: &CullView) -> Option<f32> {
    let detail = view.detail * instance.scale;
    let reach = |center: Vec3, radius: f32| {
        let (center, radius) = place(instance, center, radius);
        (center.distance(camera.position) - radius).max(NEAR)
    };
    if cluster.error * detail > reach(cluster.lod_center, cluster.lod_radius)
        || cluster.parent_error * detail <= reach(cluster.parent_center, cluster.parent_radius)
    {
        return None;
    }
    let (center, radius) = place(instance, cluster.center, cluster.radius);
    let inside = view.planes.iter().all(|plane| plane.dot(center.extend(1.0)) >= -radius);
    inside.then(|| center.distance(camera.position))
}

/// What see-through things and particles get from other passes.
pub(crate) struct Inputs<'a> {
    /// Everything solid, to be drawn over.
    pub image: &'a Image,
    pub depth: &'a Image,
    pub bounced_light: &'a Image,
    pub sky_view: BindingResource<'a>,
    pub sky_light: BindingResource<'a>,
    pub brdf: &'a Image,
    pub lights: BindingResource<'a>,
    pub shadow_map: &'a Image,
    pub shadow_sampler: &'a Sampler,
    pub scene: Option<BindingResource<'a>>,
}

impl Translucent {
    pub fn new(device: &Device, materials: shaders::Materials) -> Self {
        Self {
            materials,
            pipelines: [None, None],
            list: GrowingBuffer::new(device, "see-through clusters"),
            layers: None,
            no_front: Image::new(device, "no front", [1, 1], 1, DEPTH),
        }
    }

    /// Takes in the code of new materials.
    pub fn rebuild(&mut self, materials: shaders::Materials) {
        self.materials = materials;
        self.pipelines = [None, None];
    }

    fn pipeline(&mut self, gpu: &Gpu, shared: Shared<BindGroupLayout>, rays: bool) -> &Pipeline {
        let materials = &self.materials;
        self.pipelines[usize::from(rays)].get_or_insert_with(|| {
            let device = &gpu.device;
            let inputs = if rays { &INPUTS[..] } else { &INPUTS[..INPUTS.len() - 1] };
            let layout = slots(device, ShaderStages::VERTEX_FRAGMENT, inputs);
            let module = shader(device, "see-through surfaces", materials.translucent(rays, gpu.two_sources));
            let target = [Some(see_through_target(gpu))];
            let pipeline = |only_depth: bool| {
                let depth_compare = if only_depth { CompareFunction::Greater } else { CompareFunction::GreaterEqual };
                device.create_render_pipeline(&RenderPipelineDescriptor {
                    label: Some("see-through surfaces"),
                    layout: Some(&pipeline_layout(device, shared, &layout, true)),
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some("vertex"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: PrimitiveState { front_face: FrontFace::Cw, ..Default::default() },
                    depth_stencil: Some(DepthStencilState {
                        format: DEPTH,
                        depth_write_enabled: Some(only_depth),
                        depth_compare: Some(depth_compare),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: Default::default(),
                    fragment: (!only_depth).then(|| FragmentState {
                        module: &module,
                        entry_point: Some("fragment"),
                        compilation_options: Default::default(),
                        targets: &target,
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            };
            Pipeline { pipeline: pipeline(false), front: pipeline(true), layout }
        })
    }

    /// Draws see-through surfaces and particles over everything solid.
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        recorder: &mut Recorder,
        shared: Shared<BindGroupLayout>,
        sorted: &Sorted,
        particles: &Particles,
        inputs: &Inputs,
    ) {
        let (device, image) = (&gpu.device, inputs.image);
        if sorted.stretches.is_empty() {
            if let Some(sprites) = particles.sprites(device, inputs, &self.no_front) {
                sprites.draw(recorder, inputs, Part::Front);
            }
            return;
        }
        self.list.write(device, &gpu.queue, &sorted.clusters);
        let rays = inputs.scene.is_some();
        self.pipeline(gpu, shared, rays);
        let size = image.texture.size();
        if self.layers.as_ref().is_none_or(|layers| layers.behind.texture.size() != size) {
            let layer = |label, format| Image::new(device, label, [size.width, size.height], 1, format);
            self.layers = Some(Layers { behind: layer("behind", HDR), front: layer("front", DEPTH) });
        }
        let (Some(Pipeline { layout, pipeline, front }), Some(layers)) =
            (&self.pipelines[usize::from(rays)], &self.layers)
        else {
            return;
        };
        let mut resources = vec![
            self.list.bind(),
            inputs.depth.bind(),
            layers.behind.bind(),
            inputs.bounced_light.bind(),
            inputs.sky_view.clone(),
            inputs.sky_light.clone(),
            inputs.brdf.bind(),
            inputs.lights.clone(),
            inputs.shadow_map.bind(),
            BindingResource::Sampler(inputs.shadow_sampler),
        ];
        resources.extend(inputs.scene.clone());
        let group = bind(device, layout, &resources);
        let (scene, pictures) = (recorder.shared.scene, recorder.shared.pictures);
        let draw = |pass: &mut RenderPass, pipeline: &RenderPipeline, stretches: &[Stretch]| {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(1, &group, &[]);
            pass.set_bind_group(2, scene, &[]);
            pass.set_bind_group(3, pictures, &[]);
            for stretch in stretches {
                pass.set_immediates(0, bytemuck::bytes_of(&Order([stretch.first, 0, 0, 0, 0, 0, 0, 0])));
                pass.draw(0..TRIANGLE_CORNERS, 0..stretch.count);
            }
        };

        // Particles behind glass are drawn before it, all others at the end.
        let sprites = particles.sprites(device, inputs, &layers.front);
        if let Some(sprites) = &sprites {
            let depth = Some((&layers.front.view, Some(LoadOp::Clear(0.0))));
            draw(&mut recorder.draw("see-through surfaces", &[], depth), front, &sorted.stretches);
            sprites.draw(recorder, inputs, Part::Behind);
        }

        // Things that bend light start a new part, with what came before them behind.
        let mut parts: Vec<&[Stretch]> = Vec::new();
        let (mut start, mut copies) = (0, 0);
        for (i, stretch) in sorted.stretches.iter().enumerate() {
            if stretch.refracts && copies < MOST_COPIES {
                if i > start {
                    parts.push(&sorted.stretches[start..i]);
                }
                copies += 1;
                start = i;
            }
        }
        parts.push(&sorted.stretches[start..]);
        for stretches in parts {
            if stretches[0].refracts {
                let (from, to) = (image.texture.as_image_copy(), layers.behind.texture.as_image_copy());
                recorder.encoder.copy_texture_to_texture(from, to, size);
            }
            let depth = Some((&inputs.depth.view, None));
            let mut pass = recorder.draw("see-through surfaces", &[(&image.view, LoadOp::Load)], depth);
            draw(&mut pass, pipeline, stretches);
        }
        if let Some(sprites) = &sprites {
            sprites.draw(recorder, inputs, Part::Front);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_of_the_same_object_are_drawn_together() {
        let found = [
            (90.0, false, [4, 0]),
            (80.0, false, [4, 1]),
            (70.0, true, [2, 9]),
            (60.0, false, [4, 2]),
            (50.0, true, [4, 3]),
        ];
        let sorted = Sorted::join(&found);
        let expected = [(0, 2, false, 80.0), (2, 1, true, 70.0), (3, 1, false, 60.0), (4, 1, true, 50.0)]
            .map(|(first, count, refracts, distance)| Stretch { first, count, refracts, distance });
        assert_eq!(sorted.stretches, expected);
        assert_eq!(sorted.clusters[2], [2, 9]);
    }
}
