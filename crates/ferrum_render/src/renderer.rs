use std::collections::HashMap;

use ferrum_core::{Vec2, Vec3, vec2};
use wgpu::*;

use crate::{
    DebugView, Gpu, MeshInstance, RenderScene,
    content::Content,
    culling::{Candidates, Culling, Pyramid, Raster, Resolve, SURFACE_FORMATS, VIEWS},
    fields::Instances,
    fog::{self, Fog},
    frame::{self, Camera, CullView, FrameUniform, Instance, LampUniform, NEAR, Rows, SHADOW_SIZE},

    interface::Interface,
    outline::{Outline, chosen},
    particles::Particles,
    passes::{
        Compute, DEPTH, GrowingBuffer, HDR, Image, Kernel, Recorder, Shared, Slot, TRIANGLE, Timers, bind,
        pipeline_layout, read_buffer, shader, slots,
    },
    rays::{Moving, Rays},
    shaders,
    skinning::Skinning,
    still::describe,
    translucent::{self, Sorted, Translucent},
};

const TRANSMITTANCE_SIZE: [u32; 2] = [256, 64];
const SCATTERING_SIZE: [u32; 2] = [32, 32];
const SKY_SIZE: [u32; 2] = [192, 128];
const BRDF_SIZE: [u32; 2] = [64, 64];
const BLOOM_LEVELS: usize = 6;
/// Makes a grey card in full sun come out as a pleasant middle grey.
const BASE_EXPOSURE: f32 = 0.42;
/// How far simplified meshes may be off, in pixels. It is the same for shadows:
/// a surface would shade itself if the sun saw another version of it.
const PIXEL_ERROR: f32 = 1.0;
/// The most lines that are drawn unless somebody asks for more.
const USUAL_HEIGHT: f32 = 1440.0;

/// Format of screenshots. The shaders themselves convert to what screens show,
/// so that the interface is mixed the same way as on the web.
const CAPTURE: TextureFormat = TextureFormat::Rgba8Unorm;

/// Draws scenes. Keeps what it needs from one frame to the next.
pub struct Renderer {
    gpu: Gpu,
    pub debug_view: DebugView,
    /// Set to false to see what hardware without ray tracing would show.
    pub allow_ray_tracing: bool,
    /// Which share of the pixels is really drawn in each direction: 1 for all
    /// of them, and at least 0.5. The images before fill in the rest. With 0,
    /// large images get as many pixels as a good card can draw in time.
    pub resolution: f32,
    globals_layout: BindGroupLayout,
    globals: BindGroup,
    /// The same for passes that work on the fog itself.
    globals_without_fog: BindGroup,
    fog: Fog,
    frame_buffer: Buffer,
    content: Content,
    passes: Passes,
    culling: Culling,
    skinning: Skinning,
    raster: Raster,
    resolve: Resolve,
    translucent: Translucent,
    particles: Particles,
    screen: Screen,
    interface: Interface,
    outline: Outline,
    rays: Option<Rays>,
    tables: Tables,
    targets: Targets,
    instances: Instances,
    lights: GrowingBuffer,
    timers: Timers,
    previous_rows: HashMap<u64, Rows>,
    previous_camera: Option<Camera>,
    previous_time: f32,
    /// What each page of shadow last saw; equal means nothing moved.
    page_hashes: [u64; 17],
    shadow_passes: u64,
    /// Frames since the last cut.
    age: u32,
    index: u32,
    latest: Latest,
}

/// Which of the alternating textures the last frame ended up in.
#[derive(Clone, Copy, Default)]
struct Latest {
    now: usize,
    bounced: usize,
}

/// An image read back from the graphics card.
pub struct Capture {
    pub width: u32,
    pub height: u32,
    /// Four bytes per pixel, sRGB, top row first.
    pub rgba: Vec<u8>,
}

struct Passes {
    sky_view: Compute,
    sky_light: Compute,
    occlusion: Compute,
    occlusion_blur: Compute,
    lighting: Compute,
    taa: Compute,
    bloom_shrink: Compute,
    bloom_grow: Compute,
}

/// Puts the finished image on something.
struct Screen {
    module: ShaderModule,
    layout: BindGroupLayout,
    pipelines: HashMap<TextureFormat, RenderPipeline>,
}

/// What a page of shadow has to remember: its own quarter of the light box,
/// rounded so a still camera stops asking for new pages.
fn page_hash(view: &CullView, radius: f32) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut feed = |value: f32, scale: f32| {
        for byte in (((value * scale).round() as i64) as u64).to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x1_0000_0001_b3);
        }
    };
    let w = 4.0 / radius;
    for plane in view.planes {
        feed(plane.x, 10_000.0);
        feed(plane.y, 10_000.0);
        feed(plane.z, 10_000.0);
        feed(plane.w, w);
    }
    hash
}

/// Lookup tables and other things that do not depend on the image size.
struct Tables {
    transmittance: Image,
    scattering: Image,
    /// Reflectance of the ground that `scattering` was computed for.
    scattering_albedo: Option<Vec3>,
    sky_view: Image,
    sky_light: Buffer,
    brdf: Image,
    shadow_map: Image,
    shadow_layers: Vec<TextureView>,
    shadow_sampler: Sampler,
}

struct Targets {
    /// How many pixels are drawn, and how many the finished image has.
    size: [u32; 2],
    shown: [u32; 2],
    /// This frame's and the last one's, taking turns.
    depth: [Image; 2],
    pyramid: Pyramid,
    /// Which triangle is visible.
    triangles: Image,
    color: Image,
    normal: Image,
    motion: Image,
    glow: Image,
    /// Pairs of diffuse and reflected light.
    light: [[Image; 2]; 2],
    light_history: [[Image; 2]; 2],
    lit: Image,
    history: [Image; 2],
    shrunk: Vec<(Image, [u32; 2])>,
    grown: Vec<(Image, [u32; 2])>,
}

impl Renderer {
    pub fn new(gpu: Gpu) -> Self {
        let device = &gpu.device;
        let stages = ShaderStages::VERTEX_FRAGMENT | ShaderStages::COMPUTE;
        let globals_layout = slots(device, stages, &[Slot::Uniform, Slot::Sampler, Slot::Sampler, Slot::Volume]);
        let frame_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("frame"),
            size: size_of::<FrameUniform>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let clamping = device.create_sampler(&SamplerDescriptor {
            label: Some("clamping"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let repeating = device.create_sampler(&SamplerDescriptor {
            label: Some("repeating"),
            address_mode_u: AddressMode::Repeat,
            address_mode_v: AddressMode::Repeat,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let globals = |fog: &Image| {
            let inputs = [
                frame_buffer.as_entire_binding(),
                BindingResource::Sampler(&clamping),
                BindingResource::Sampler(&repeating),
                fog.bind(),
            ];
            bind(device, &globals_layout, &inputs)
        };
        let fog = Fog::new(device);
        let globals_without_fog = globals(&Image::volume(device, "nothing", [1; 3]));
        let globals = globals(&fog.sum);
        let content = Content::new(&gpu);
        let shared =
            Shared { frame: &globals_layout, scene: &content.scene_layout, pictures: &content.pictures_layout };
        let materials = shaders::Materials { pictures: gpu.many_textures, custom: shaders::custom_surfaces([]) };
        Self {
            debug_view: DebugView::Lit,
            allow_ray_tracing: true,
            resolution: 1.0,
            passes: Passes::new(device, shared),
            culling: Culling::new(device, shared),
            skinning: Skinning::new(device, shared),
            raster: Raster::new(device, shared, gpu.many_textures),
            resolve: Resolve::new(device, shared, &materials),
            screen: Screen::new(device),
            interface: Interface::new(device),
            outline: Outline::new(device),
            rays: gpu.ray_tracing.then(|| Rays::new(&gpu, shared, &materials)),
            translucent: Translucent::new(device, materials),
            particles: Particles::new(device),
            tables: Tables::new(device),
            targets: Targets::new(device, [8, 8], [8, 8]),
            instances: Instances::new(device),
            lights: GrowingBuffer::new(device, "lights"),
            timers: Timers::new(device, gpu.timestamps),
            previous_rows: HashMap::new(),
            previous_camera: None,
            previous_time: 0.0,
            page_hashes: [u64::MAX; 17],
            shadow_passes: 0,
            age: 0,
            index: 0,
            latest: Latest::default(),
            content,
            globals_layout,
            globals,
            globals_without_fog,
            fog,
            frame_buffer,
            gpu,
        }
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    /// Call when the camera jumps, so that nothing is blended with images from
    /// the old place.
    pub fn cut(&mut self) {
        self.age = 0;
    }

    /// Milliseconds the graphics card spent on each pass of the last frame.
    /// Waits for that frame to finish.
    pub fn gpu_times(&self) -> Vec<(&'static str, f32)> {
        self.timers.read(&self.gpu.device, &self.gpu.queue)
    }

    /// The same without waiting, for asking now and then: tells about the frame
    /// when this was asked before, or about an earlier one.
    pub fn gpu_times_lately(&mut self) -> &[(&'static str, f32)] {
        self.timers.read_later(&self.gpu.device, &self.gpu.queue)
    }

    /// How many clusters of up to 128 triangles the last frame drew: for the
    /// camera, and for the shadows of the sun. Waits for that frame to finish.
    pub fn clusters_drawn(&self) -> [u32; 2] {
        let counts = self.culling.counts(&self.gpu.device, &self.gpu.queue);
        [counts[..4].iter().sum(), counts[4..].iter().sum()]
    }

    /// How many triangles the last frame would have had to draw, had everything
    /// within reach been drawn at the highest level of detail.
    pub fn triangle_count(&self, scene: &RenderScene) -> u64 {
        let meshes = scene.all_meshes().map(|item| item.mesh.finest_triangle_count() as u64);
        meshes.sum::<u64>() + self.instances.triangle_count()
    }

    /// How many pixels are drawn for an image of this size.
    /// How many shadow maps the renderer has drawn so far.
    pub fn shadow_passes(&self) -> u64 {
        self.shadow_passes
    }

    pub fn drawn_size(&self, shown: [u32; 2]) -> [u32; 2] {
        let share = if self.resolution > 0.0 { self.resolution } else { USUAL_HEIGHT / shown[1] as f32 };
        shown.map(|s| ((s as f32 * share.clamp(0.5, 1.0)).round() as u32).max(1))
    }

    /// Computes an image of the scene. [`Renderer::show`] and
    /// [`Renderer::capture`] put it somewhere.
    pub fn render(&mut self, scene: &RenderScene, size: [u32; 2]) {
        let shown = size.map(|s| s.max(1));
        let size = self.drawn_size(shown);
        if [self.targets.size, self.targets.shown] != [size, shown] {
            self.targets = Targets::new(&self.gpu.device, size, shown);
            self.age = 0;
        }
        let camera = Camera::new(&scene.view, extent(shown));

        // Copies of the same mesh are looked at together.
        let mut order: Vec<_> = scene.meshes.iter().collect();
        order.sort_by_key(|item| item.mesh.id);
        self.content.begin_frame();
        self.skinning.begin_frame();
        let count = order.len() as u32;
        let first_instance = self.instances.room(&self.gpu, count + Particles::count_models(&scene.effects));
        let mut candidates = Candidates::default();
        let instances = self.gather(&order, first_instance, &mut candidates);
        let first_flying = first_instance + count;
        self.particles.gather(&self.gpu, &mut self.content, &scene.effects, first_flying, &mut candidates);
        let place = camera.position;
        self.instances.update_groups(&self.gpu, &mut self.content, &scene.still, place, &mut candidates);
        self.instances.update_fields(
            &self.gpu,
            &mut self.content,
            &scene.fields,
            place,
            self.age == 0,
            &mut candidates,
        );
        self.take_in_materials();
        let pictures = self.content.pictures_group(&self.gpu);
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        self.content.finish_uploads(device, queue);
        self.instances.write(queue, &instances);
        let lights: Vec<_> = scene.lights.iter().map(LampUniform::from).collect();
        self.lights.write(device, queue, &lights);
        self.interface.update(&self.gpu, &scene.interface);

        let ray_tracing = self.rays.is_some() && self.allow_ray_tracing && scene.post.ray_tracing;
        let mut uniform = self.uniform(scene, &camera, ray_tracing);
        let moving = Moving { order: &order, instances: &instances, first: first_instance };
        let outlined = chosen(moving.items(), &self.content, &camera, &uniform.views[0]);
        uniform.outlines = u32::from(!outlined.is_empty());
        queue.write_buffer(&self.frame_buffer, 0, bytemuck::bytes_of(&uniform));
        let items = moving.items().chain(self.instances.see_through());
        let see_through = Sorted::new(items, &self.content, &camera, &uniform.views[0]);

        self.timers.reset();
        let scene_group = self.content.scene_group(device, &self.instances, &self.skinning.joints);
        let mut recorder = Recorder {
            device,
            encoder: device.create_command_encoder(&CommandEncoderDescriptor { label: Some("frame") }),
            shared: Shared { frame: &self.globals, scene: &scene_group, pictures: &pictures },
            timers: &mut self.timers,
        };
        let layouts = Shared {
            frame: &self.globals_layout,
            scene: &self.content.scene_layout,
            pictures: &self.content.pictures_layout,
        };
        let (passes, tables, targets) = (&self.passes, &mut self.tables, &self.targets);
        tables.update(uniform.ground_albedo, layouts, &mut recorder);
        let transmittance = tables.transmittance.bind();
        let (sky_view, sky_light) = (tables.sky_view.bind(), tables.sky_light.as_entire_binding());
        recorder.compute(
            &passes.sky_view,
            SKY_SIZE,
            &[transmittance.clone(), tables.scattering.bind(), sky_view.clone()],
        );
        recorder.compute(&passes.sky_light, [1, 1], &[transmittance, sky_view.clone(), sky_light.clone()]);

        let mut rays = self.rays.as_mut().filter(|_| ray_tracing);
        if let Some(rays) = &mut rays {
            let bent = moving.items().filter(|(_, item, _)| !item.pose.is_empty());
            let bent = bent.map(|(_, item, instance)| (instance.center.distance(place) - instance.radius, item));
            self.skinning.run(&self.gpu, &mut recorder, &self.content, bent.collect());
            let (content, skinning) = (&mut self.content, &self.skinning);
            rays.update_scene(&mut recorder, content, skinning, moving, &self.instances, place);
        }
        let layouts = Shared {
            frame: &self.globals_layout,
            scene: &self.content.scene_layout,
            pictures: &self.content.pictures_layout,
        };
        let (now, before) = ((self.index & 1) as usize, (self.index & 1 ^ 1) as usize);
        let ray_scene = rays.as_ref().map(|rays| rays.scene.as_binding());
        let old_depth = &targets.depth[before];
        self.particles.simulate(&self.gpu, &mut recorder, layouts, ray_scene.clone(), old_depth, &self.instances);

        // First what was visible in the last frame, then what turns out to be
        // visible now that something is there to compare with.
        let depth = &targets.depth[now];
        let views = if scene.sun.is_some() { VIEWS } else { 1 };
        let has_history = self.age > 0;
        self.culling.find(&mut recorder, queue, &candidates, &targets.pyramid, views, has_history);
        // A page only changes when its own quarter of the light box moves; a
        // still camera keeps the pages it already rendered.
        for (layer, cascade) in tables.shadow_layers.iter().zip(0..) {
            let radius = uniform.cascades[cascade as usize].texel * 1024.0;
            let changed = (0..4u32).any(|page| {
                let view = 1 + cascade * 4 + page;
                self.page_hashes[view as usize] != page_hash(&uniform.views[view as usize], radius)
            });
            if has_history && !changed {
                continue;
            }
            // A cleared map loses every page of the cascade, so all four redraw.
            for page in 0..4u32 {
                let view = 1 + cascade * 4 + page;
                self.page_hashes[view as usize] = page_hash(&uniform.views[view as usize], radius);
                self.shadow_passes += 1;
                let x = (page % 2) * SHADOW_SIZE / 2;
                // Reading flips NDC y (`ndc_to_uv`), so the first pair of
                // pages lands in the bottom half of the map.
                let y = SHADOW_SIZE / 2 - (page / 2) * SHADOW_SIZE / 2;
                self.raster.draw_shadows(
                    &mut recorder,
                    &self.culling,
                    view,
                    layer,
                    page == 0,
                    [x, y, SHADOW_SIZE / 2, SHADOW_SIZE / 2],
                );
            }
        }
        self.raster.draw(&mut recorder, &self.culling, &targets.triangles.view, &depth.view, 0);
        self.culling.build_pyramid(&mut recorder, &targets.pyramid, &depth.view);
        if has_history {
            self.culling.find_more(&mut recorder, &targets.pyramid);
            self.raster.draw(&mut recorder, &self.culling, &targets.triangles.view, &depth.view, 1);
        }
        let surface = [&targets.color, &targets.normal, &targets.motion, &targets.glow].map(|image| &image.view);
        self.resolve.draw(&mut recorder, &self.culling, &targets.triangles.view, surface);

        if uniform.fog_reach > 0.0 {
            let lights = fog::Lights {
                sky_light: sky_light.clone(),
                sky_view: sky_view.clone(),
                lamps: self.lights.bind(),
                shadow_map: tables.shadow_map.bind(),
                shadow_sampler: BindingResource::Sampler(&tables.shadow_sampler),
                depth: depth.bind(),
                scene: ray_scene.clone(),
            };
            self.fog.update(&self.gpu, &mut recorder, layouts, &self.globals_without_fog, lights, now);
        } else {
            self.fog.skip();
        }

        // Where the light that is not direct ends up.
        let mut bounced = 1;
        let mut lighting = &passes.lighting;
        if let Some(rays) = &rays {
            let [first, second] = &targets.light;
            recorder.compute(
                &rays.indirect,
                size,
                &[
                    rays.scene.as_binding(),
                    self.lights.bind(),
                    sky_light.clone(),
                    sky_view.clone(),
                    depth.bind(),
                    targets.normal.bind(),
                    targets.glow.bind(),
                    first[0].bind(),
                    first[1].bind(),
                ],
            );
            let old = &targets.light_history[before];
            recorder.compute(
                &rays.accumulate,
                size,
                &[
                    first[0].bind(),
                    first[1].bind(),
                    depth.bind(),
                    targets.normal.bind(),
                    second[0].bind(),
                    second[1].bind(),
                    old[0].bind(),
                    old[1].bind(),
                    targets.depth[before].bind(),
                    targets.motion.bind(),
                ],
            );
            // The first, narrowest blur also feeds the next frame's history.
            let kept = &targets.light_history[now];
            for (blur, (from, to)) in
                rays.blurs.iter().zip([(second, kept), (kept, first), (first, second), (second, first)])
            {
                let inputs =
                    [from[0].bind(), from[1].bind(), depth.bind(), targets.normal.bind(), to[0].bind(), to[1].bind()];
                recorder.compute(blur, size, &inputs);
            }
            bounced = 0;
            lighting = &rays.lighting;
        } else {
            let [first, second] = &targets.light;
            recorder.compute(&passes.occlusion, size, &[depth.bind(), targets.normal.bind(), first[0].bind()]);
            recorder.compute(&passes.occlusion_blur, size, &[depth.bind(), first[0].bind(), second[0].bind()]);
        }

        let light = &targets.light[bounced];
        let mut inputs = vec![
            depth.bind(),
            targets.color.bind(),
            targets.normal.bind(),
            light[0].bind(),
            light[1].bind(),
            sky_view,
            sky_light,
            tables.brdf.bind(),
            self.lights.bind(),
            tables.shadow_map.bind(),
            BindingResource::Sampler(&tables.shadow_sampler),
            targets.lit.bind(),
            targets.glow.bind(),
            targets.motion.bind(),
        ];
        inputs.extend(ray_scene.clone());
        recorder.compute(lighting, size, &inputs);

        let inputs = translucent::Inputs {
            image: &targets.lit,
            depth,
            bounced_light: &light[0],
            sky_view: tables.sky_view.bind(),
            sky_light: tables.sky_light.as_entire_binding(),
            brdf: &tables.brdf,
            lights: self.lights.bind(),
            shadow_map: &tables.shadow_map,
            shadow_sampler: &tables.shadow_sampler,
            scene: ray_scene,
        };
        self.particles.sort(&self.gpu, &mut recorder, layouts, &inputs);
        self.translucent.draw(&self.gpu, &mut recorder, layouts, &see_through, &self.particles, &inputs);

        self.outline.draw(&self.gpu, &mut recorder, layouts, &outlined, depth, shown);
        recorder.compute(
            &passes.taa,
            shown,
            &[
                targets.lit.bind(),
                targets.history[before].bind(),
                targets.motion.bind(),
                depth.bind(),
                targets.history[now].bind(),
            ],
        );
        let mut source = &targets.history[now];
        for (image, size) in &targets.shrunk {
            recorder.compute(&passes.bloom_shrink, *size, &[source.bind(), image.bind()]);
            source = image;
        }
        for i in (0..targets.grown.len()).rev() {
            let smaller = targets.grown.get(i + 1).map_or(&targets.shrunk[i + 1].0, |g| &g.0);
            let (image, size) = &targets.grown[i];
            recorder.compute(&passes.bloom_grow, *size, &[targets.shrunk[i].0.bind(), image.bind(), smaller.bind()]);
        }

        queue.submit([recorder.encoder.finish()]);

        self.latest = Latest { now, bounced };
        self.previous_rows = order.iter().zip(&instances).map(|(item, instance)| (item.id, instance.model)).collect();
        self.previous_camera = Some(camera);
        self.previous_time = scene.time;
        self.index = self.index.wrapping_add(1);
        self.age = self.age.saturating_add(1);
    }

    /// Describes everything that may move the way shaders want it.
    fn gather(&mut self, order: &[&MeshInstance], first: u32, candidates: &mut Candidates) -> Vec<Instance> {
        let mut instances = Vec::with_capacity(order.len());
        for item in order {
            let mesh = self.content.mesh(&self.gpu, &item.mesh);
            let bent = if item.pose.is_empty() { None } else { self.skinning.bend(mesh, item) };
            let previous = self.previous_rows.get(&item.id).filter(|_| self.age > 0);
            instances.push(describe(&self.gpu, &mut self.content, item, bent.as_ref(), previous));
            candidates.add(first + instances.len() as u32 - 1, &self.content.mesh(&self.gpu, &item.mesh).batches);
        }
        self.skinning.upload(&self.gpu);
        instances
    }

    /// Rebuilds shaders when materials brought code of their own.
    fn take_in_materials(&mut self) {
        let Some(custom) = self.content.take_new_code() else { return };
        let materials = shaders::Materials { pictures: self.gpu.many_textures, custom };
        self.resolve.rebuild(&self.gpu.device, &materials);
        self.translucent.rebuild(materials.clone());
        if let Some(rays) = &mut self.rays {
            let shared = Shared {
                frame: &self.globals_layout,
                scene: &self.content.scene_layout,
                pictures: &self.content.pictures_layout,
            };
            rays.rebuild(&self.gpu.device, shared, &materials);
        }
    }

    fn uniform(&self, scene: &RenderScene, camera: &Camera, ray_tracing: bool) -> FrameUniform {
        let sun = scene.sun.map_or(Vec3::NEG_Z, |sun| sun.direction.normalize());
        let cascades = camera.cascades(-sun, scene.sun.map_or(20_000.0, |s| s.shadow_distance.max(1000.0)));
        let sky = scene.sky;
        let (size, shown_size) = (extent(self.targets.size), extent(self.targets.shown));
        // The fewer pixels there are, the more often they have to move until
        // they have been everywhere.
        let points = 16.0 * (shown_size.x * shown_size.y) / (size.x * size.y);
        let jitter = frame::jitter(self.index, points.round() as u32) * 2.0 / size;
        let previous = self.previous_camera.as_ref().filter(|_| self.age > 0).unwrap_or(camera);
        let detail = camera.detail(shown_size.y) / PIXEL_ERROR;
        let pyramid = &self.targets.pyramid;
        let foggy = sky.filter(|sky| sky.fog_density > 0.0);
        let fog_reach = foggy.and_then(|sky| sky.fog_reach).map_or(0.0, |reach| reach.max(100.0));
        FrameUniform {
            view_proj: camera.view_proj(jitter),
            steady_view_proj: camera.view_proj(Vec2::ZERO),
            previous_view_proj: previous.view_proj(Vec2::ZERO),
            camera: camera.position,
            near: NEAR,
            forward: camera.forward,
            index: self.index,
            right: camera.right,
            light_count: scene.lights.len() as u32,
            up: camera.up,
            history: self.age,
            size,
            jitter,
            sun_direction: -sun,
            sun_angle: scene.sun.map_or(0.01, |s| s.angle.to_radians()),
            sun_color: scene.sun.map_or(Vec3::ZERO, |s| s.color),
            exposure: BASE_EXPOSURE * scene.post.exposure.exp2(),
            ground_albedo: sky.map_or(Vec3::ZERO, |s| s.ground_albedo),
            fog_density: sky.map_or(0.0, |s| s.fog_density),
            fog_falloff: sky.map_or(0.0, |s| s.fog_falloff),
            bloom: scene.post.bloom,
            ambient_occlusion: scene.post.ambient_occlusion,
            sky_luminance: sky.map_or(0.0, |s| s.luminance),
            debug_view: self.debug_view as u32,
            ray_tracing: u32::from(ray_tracing),
            time: scene.time,
            previous_time: if self.age > 0 { self.previous_time } else { scene.time },
            cascades: cascades.each_ref().map(|c| c.uniform),
            previous_camera: previous.position,
            pixel_angle: 1.0 / camera.detail(size.y),
            previous_forward: previous.forward,
            pyramid_levels: pyramid.levels,
            previous_right: previous.right,
            outlines: 0,
            previous_up: previous.up,
            fog_reach,
            views: {
                let mut views = [camera.cull_view(detail); 17];
                for (i, cascade) in cascades.each_ref().iter().enumerate() {
                    let pages = cascade.page_views(detail);
                    for p in 0..4 {
                        views[1 + i * 4 + p] = pages[p];
                    }
                }
                views
            },
            pyramid_offsets: pyramid.offsets,
            pyramid_size: pyramid.size,
            stars: sky.map_or(0.0, |sky| sky.stars.max(0.0)),
            crimson: scene.post.crimson,
            shown_size,
            sun_haze: if fog_reach > 0.0 { scene.sun.map_or(0.0, |sun| sun.haze.max(0.0)) } else { 0.0 },
            fog_spread: sky.map_or(0.0, |sky| sky.fog_spread.clamp(-0.95, 0.95)),
        }
    }

    /// Puts the image of the last [`Renderer::render`] on a texture of the same
    /// size, usually the window's.
    pub fn show(&mut self, output: &TextureView, format: TextureFormat) {
        let device = &self.gpu.device;
        let layouts = Shared {
            frame: &self.globals_layout,
            scene: &self.content.scene_layout,
            pictures: &self.content.pictures_layout,
        };
        let pipeline = self.screen.pipeline(device, layouts, format);
        let (targets, Latest { now, bounced }) = (&self.targets, self.latest);
        let inputs = [
            targets.history[now].bind(),
            targets.grown[0].0.bind(),
            targets.color.bind(),
            targets.normal.bind(),
            targets.light[bounced][0].bind(),
            targets.light[bounced][1].bind(),
            targets.motion.bind(),
            targets.depth[now].bind(),
            self.outline.mask(),
        ];
        let group = bind(device, &self.screen.layout, &inputs);
        let mut recorder = Recorder {
            device,
            encoder: device.create_command_encoder(&Default::default()),
            // The last two are not used here.
            shared: Shared { frame: &self.globals, scene: &self.globals, pictures: &self.globals },
            timers: &mut self.timers,
        };
        {
            let mut pass = recorder.draw("final image", &[(output, LoadOp::Clear(Color::BLACK))], None);
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(1, &group, &[]);
            pass.draw(0..3, 0..1);
            // About as much out of focus on every screen.
            let blurred = (targets.shown[1] / 180).max(1).ilog2().min(BLOOM_LEVELS as u32 - 2) as usize;
            self.interface.draw(device, layouts, &targets.grown[blurred].0.view, format, &mut pass);
        }
        self.gpu.queue.submit([recorder.encoder.finish()]);
    }

    /// Reads back the image of the last [`Renderer::render`].
    pub fn capture(&mut self) -> Capture {
        let image = Image::new(&self.gpu.device, "capture", self.targets.shown, 1, CAPTURE);
        self.show(&image.view, CAPTURE);
        Capture::of(&self.gpu, &image.texture)
    }
}

fn extent(size: [u32; 2]) -> Vec2 {
    vec2(size[0] as f32, size[1] as f32)
}

impl Capture {
    /// Reads back a texture with four bytes for every pixel, which has to allow
    /// being copied from.
    pub fn of(gpu: &Gpu, texture: &Texture) -> Self {
        let Extent3d { width, height, .. } = texture.size();
        let device = &gpu.device;
        let row = (width * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&BufferDescriptor {
            label: Some("capture"),
            size: u64::from(row) * u64::from(height),
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            texture.size(),
        );
        gpu.queue.submit([encoder.finish()]);
        let mut rgba: Vec<u8> = read_buffer(device, &buffer, |bytes| {
            bytes.chunks(row as usize).flat_map(|line| &line[..width as usize * 4]).copied().collect()
        });
        // Windows often have them the other way around.
        if matches!(texture.format(), TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb) {
            rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
        }
        Self { width, height, rgba }
    }
}

impl Passes {
    fn new(device: &Device, shared: Shared<BindGroupLayout>) -> Self {
        use Slot::*;
        let sky = shader(device, "sky", shaders::sky());
        let occlusion = shader(device, "ambient occlusion", shaders::occlusion());
        let lighting = shader(device, "lighting", shaders::lighting_without_rays());
        let taa = shader(device, "temporal anti-aliasing", shaders::taa());
        let bloom = shader(device, "bloom", shaders::bloom());
        let pass = |label, entry, inputs: &[Slot]| simple_pass(device, shared, label, entry, inputs);
        Self {
            sky_view: pass("sky", (&sky, "view"), &[Texture, Texture, TextureOut]),
            sky_light: pass("sky light", (&sky, "light"), &[Texture, Texture, BufferOut]),
            occlusion: pass("ambient occlusion", (&occlusion, "trace"), &[Depth, Texture, TextureOut]),
            occlusion_blur: pass("ambient occlusion", (&occlusion, "blur"), &[Depth, Texture, TextureOut]),
            lighting: pass("lighting", (&lighting, "main"), LIGHTING_INPUTS),
            taa: pass("temporal anti-aliasing", (&taa, "main"), &[Texture, Texture, Texture, Depth, TextureOut]),
            bloom_shrink: pass("bloom", (&bloom, "shrink"), &[Texture, TextureOut]),
            bloom_grow: pass("bloom", (&bloom, "grow"), &[Texture, TextureOut, Texture]),
        }
    }
}

fn simple_pass(
    device: &Device,
    shared: Shared<BindGroupLayout>,
    label: &'static str,
    (module, entry_point): (&ShaderModule, &str),
    inputs: &[Slot],
) -> Compute {
    let kernel = Kernel { label, module, entry_point, constants: &[], inputs, with_scene: false };
    Compute::new(device, shared, kernel)
}

/// With ray tracing, the scene follows as one more.
pub(crate) const LIGHTING_INPUTS: &[Slot] = &[
    Slot::Depth,
    Slot::Texture,
    Slot::Texture,
    Slot::Texture,
    Slot::Texture,
    Slot::Texture,
    Slot::Buffer,
    Slot::Texture,
    Slot::Buffer,
    Slot::DepthArray,
    Slot::Compare,
    Slot::TextureOut,
    Slot::Texture,
    Slot::Texture,
];

impl Screen {
    fn new(device: &Device) -> Self {
        use Slot::{Depth, Texture};
        let inputs = [Texture, Texture, Texture, Texture, Texture, Texture, Texture, Depth, Texture];
        Self {
            module: shader(device, "final image", shaders::final_image()),
            layout: slots(device, ShaderStages::FRAGMENT, &inputs),
            pipelines: HashMap::new(),
        }
    }

    fn pipeline(&mut self, device: &Device, shared: Shared<BindGroupLayout>, format: TextureFormat) -> RenderPipeline {
        let create = || {
            let options = PipelineCompilationOptions { constants: constants_for(format), ..Default::default() };
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some("final image"),
                layout: Some(&pipeline_layout(device, shared, &self.layout, false)),
                vertex: VertexState {
                    module: &self.module,
                    entry_point: Some("vertex"),
                    compilation_options: options.clone(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(FragmentState {
                    module: &self.module,
                    entry_point: Some("fragment"),
                    compilation_options: options,
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        self.pipelines.entry(format).or_insert_with(create).clone()
    }
}

/// Says whether shaders have to convert to sRGB themselves.
pub(crate) fn constants_for(format: TextureFormat) -> &'static [(&'static str, f64)] {
    match format {
        TextureFormat::Rgba8UnormSrgb | TextureFormat::Bgra8UnormSrgb => &[("ENCODE", 0.0)],
        _ => &[("ENCODE", 1.0)],
    }
}

impl Tables {
    fn new(device: &Device) -> Self {
        let shadow_map = Image::new(device, "shadow map", [SHADOW_SIZE; 2], 4, DEPTH);
        let shadow_layers = (0..4)
            .map(|layer| {
                shadow_map.texture.create_view(&TextureViewDescriptor {
                    dimension: Some(TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        Self {
            transmittance: Image::new(device, "transmittance", TRANSMITTANCE_SIZE, 1, HDR),
            scattering: Image::new(device, "scattering", SCATTERING_SIZE, 1, HDR),
            scattering_albedo: None,
            sky_view: Image::new(device, "sky", SKY_SIZE, 1, HDR),
            sky_light: device.create_buffer(&BufferDescriptor {
                label: Some("sky light"),
                size: 160,
                usage: BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            brdf: Image::new(device, "BRDF", BRDF_SIZE, 1, HDR),
            shadow_map,
            shadow_layers,
            shadow_sampler: device.create_sampler(&SamplerDescriptor {
                label: Some("shadow"),
                mag_filter: FilterMode::Linear,
                min_filter: FilterMode::Linear,
                compare: Some(CompareFunction::LessEqual),
                ..Default::default()
            }),
        }
    }

    /// Fills the tables that rarely change.
    fn update(&mut self, ground_albedo: Vec3, shared: Shared<BindGroupLayout>, recorder: &mut Recorder) {
        use Slot::{Texture, TextureOut};
        if self.scattering_albedo == Some(ground_albedo) {
            return;
        }
        let device = recorder.device;
        let sky = shader(device, "sky", shaders::sky());
        let brdf = shader(device, "BRDF table", shaders::brdf_table());
        let pass = |label, entry, inputs: &[Slot]| simple_pass(device, shared, label, entry, inputs);
        if self.scattering_albedo.is_none() {
            recorder.compute(&pass("BRDF table", (&brdf, "main"), &[TextureOut]), BRDF_SIZE, &[self.brdf.bind()]);
            let transmittance = pass("transmittance table", (&sky, "transmittance"), &[TextureOut]);
            recorder.compute(&transmittance, TRANSMITTANCE_SIZE, &[self.transmittance.bind()]);
        }
        let scattering = pass("scattering table", (&sky, "scattering"), &[Texture, Texture, TextureOut]);
        // The second input is only read by later passes, so anything will do.
        let input = self.transmittance.bind();
        recorder.compute(&scattering, SCATTERING_SIZE, &[input.clone(), input, self.scattering.bind()]);
        self.scattering_albedo = Some(ground_albedo);
    }
}

impl Targets {
    fn new(device: &Device, size: [u32; 2], shown: [u32; 2]) -> Self {
        let image = |label, format| Image::new(device, label, size, 1, format);
        let pair = |label| [image(label, HDR), image(label, HDR)];
        let finished = || Image::new(device, "history", shown, 1, HDR);
        let levels = |label, count| {
            let level = |i: usize| {
                let size = shown.map(|s| (s >> (i + 1)).max(1));
                (Image::new(device, label, size, 1, HDR), size)
            };
            (0..count).map(level).collect()
        };
        Self {
            size,
            shown,
            depth: [image("depth", DEPTH), image("depth", DEPTH)],
            pyramid: Pyramid::new(device, size),
            triangles: image("triangles", TRIANGLE),
            color: image("base color", SURFACE_FORMATS[0]),
            normal: image("normal", SURFACE_FORMATS[1]),
            motion: image("motion", SURFACE_FORMATS[2]),
            glow: image("glow", SURFACE_FORMATS[3]),
            light: [pair("light"), pair("light")],
            light_history: [pair("light history"), pair("light history")],
            lit: image("lit", HDR),
            history: [finished(), finished()],
            shrunk: levels("bloom", BLOOM_LEVELS),
            grown: levels("bloom", BLOOM_LEVELS - 1),
        }
    }
}
