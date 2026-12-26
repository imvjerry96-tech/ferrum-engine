//! Fire, smoke, sparks and dust. The processor only counts how many particles
//! are born; everything else about them happens on the graphics card.

use std::{
    collections::HashMap,
    hash::{BuildHasher, BuildHasherDefault, DefaultHasher},
    ops::Range,
    sync::{Arc, Weak},
};

use bytemuck::{Pod, Zeroable};
use ferrum_asset::{
    AssetId, Effect, Emitter,
    effect::{Look, Origin, Sample},
};
use ferrum_core::{Vec2, Vec3};
use wgpu::*;

use crate::{
    EffectInstance, Gpu,
    content::{Content, Free},
    culling::Candidates,
    fields::Instances,
    frame::{self, Instance, Rows, flags},
    heap::Heap,
    passes::{
        Compute, DEPTH, GrowingBuffer, HDR, Image, Kernel, Order, Recorder, Shared, Size, Slot, bind, pipeline_layout,
        scratch_buffer, shader, slots,
    },
    shaders,
    translucent::Inputs,
};

/// Longest step in seconds. Longer times are split up.
const LONGEST_STEP: f64 = 1.0 / 30.0;
/// An effect that is seen for the first time has been going on for a while.
/// It catches up in this many steps at most.
const MOST_STEPS: u32 = 60;
/// Sizes of blocks to merge while sorting: 1024 to 2^20.
const SORT_LEVELS: u32 = 11;

/// Mirrors `Particle` in particles.wgsl. Only the graphics card looks inside.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Particle([f32; 16]);

/// Mirrors `Emitter` in particles.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EmitterUniform {
    place: Rows,
    place_before: Rows,
    tint: Vec3,
    scale: f32,
    direction: Vec3,
    spread: f32,
    origin: Vec3,
    origin_kind: u32,
    life: Vec2,
    speed: Vec2,
    outwards: Vec2,
    vary: Vec2,
    turn: Vec2,
    spin: Vec2,
    velocity: Vec3,
    gravity: f32,
    turbulence: Vec3,
    swirl: f32,
    drag: f32,
    pull: f32,
    bounce: f32,
    friction: f32,
    stretch: f32,
    covers: f32,
    soft: f32,
    first_sample: u32,
    first_particle: u32,
    capacity: u32,
    flags: u32,
    look: u32,
    picture: u32,
    shader: u32,
    seed: u32,
    born: u32,
    first_instance: u32,
    model: u32,
    radius: f32,
    unused: u32,
    parameters: [f32; 8],
}

const ATTACHED: u32 = 1;
const COLLIDES: u32 = 2;
const DIES: u32 = 4;
const LIT: u32 = 8;

/// Mirrors `Job` in particles.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct Job {
    first_thread: u32,
    emitter: u32,
    first_new: u32,
    new_count: u32,
    dt: f32,
    time: f32,
    start: f32,
    end: f32,
}

/// Jobs that are done in one go.
#[derive(Clone, Copy, Debug, Default)]
struct Round {
    first_job: u32,
    jobs: u32,
    threads: u32,
}

impl Round {
    fn start(all: &[Job]) -> Self {
        Self { first_job: all.len() as u32, ..Self::default() }
    }

    fn add(&mut self, all: &mut Vec<Job>, job: Job, threads: u32) {
        all.push(Job { first_thread: self.threads, ..job });
        self.threads += threads;
        self.jobs += 1;
    }

    fn run(&self) -> (Order, Size<'static>) {
        let groups = self.threads.div_ceil(64);
        let size = Size::Groups([groups.min(32_768), groups.div_ceil(32_768), 1]);
        (Order([self.first_job, self.jobs, self.threads, 0, 0, 0, 0, 0]), size)
    }
}

/// An emitter of an effect in the world.
struct State {
    number: u32,
    range: Range<u32>,
    effect: AssetId,
    start: u32,
    time: f64,
    emitted: f64,
    born: u32,
    /// When the last one was born.
    last_birth: f64,
    place: Rows,
    in_use: bool,
}

/// What a step does to an emitter.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    first_new: u32,
    new_count: u32,
    dt: f32,
    time: f32,
    start: f32,
    end: f32,
}

/// Splits the time since the last frame into steps and counts births.
/// `before` and `now` are pairs of the time and of the time spent giving off
/// particles.
fn steps(emitter: &Emitter, before: (f64, f64), now: (f64, f64), born: u32) -> Vec<Step> {
    let passed = now.0 - before.0;
    if passed <= 0.0 {
        return Vec::new();
    }
    // Whatever was born earlier is gone by now.
    let from = before.0.max(now.0 - f64::from(emitter.life.y) - LONGEST_STEP);
    let count = (((now.0 - from) / LONGEST_STEP).ceil() as u32).clamp(1, MOST_STEPS);
    let given_off = now.1 - before.1;
    let capacity = emitter.capacity();
    let at = |i: u32| from + (now.0 - from) * f64::from(i) / f64::from(count);
    // Giving off stops at some point rather than going slower.
    let emitted_at = |time: f64| (before.1 + (time - before.0)).min(before.1 + given_off);
    let mut number = born.wrapping_add((emitter.born_by(emitted_at(from)) - emitter.born_by(before.1)) as u32);
    (0..count)
        .map(|i| {
            let (t0, t1) = (at(i), at(i + 1));
            let new = (emitter.born_by(emitted_at(t1)) - emitter.born_by(emitted_at(t0))) as u32;
            let first_new = number.wrapping_add(new.saturating_sub(capacity));
            number = number.wrapping_add(new);
            Step {
                first_new,
                new_count: new.min(capacity),
                dt: (t1 - t0) as f32,
                time: t1 as f32,
                start: ((t0 - before.0) / passed) as f32,
                end: ((t1 - before.0) / passed) as f32,
            }
        })
        .collect()
}

struct Known {
    original: Weak<Effect>,
    samples: Vec<Range<u32>>,
}

pub(crate) struct Particles {
    particles: Heap<Particle>,
    samples: Heap<Sample>,
    known: HashMap<AssetId, Known>,
    states: HashMap<(u64, u32), State>,
    numbers: Free,
    /// Ranges that hold leftovers.
    dirty: Vec<Range<u32>>,
    codes: Vec<(u32, Arc<str>)>,

    table: Vec<EmitterUniform>,
    jobs: Vec<Job>,
    templates: Vec<Instance>,
    rounds: Vec<Round>,
    models: Round,
    sprites: Round,

    emitter_buffer: GrowingBuffer,
    job_buffer: GrowingBuffer,
    template_buffer: GrowingBuffer,
    list: Buffer,
    count: Buffer,
    /// What to draw, and how often each step of sorting has to run.
    args: Buffer,

    /// Without and with ray tracing. Made when first needed.
    moving: [Option<Compute>; 2],
    listing: [Option<Compute>; 2],
    fixed: Option<Fixed>,
}

/// Shaders that never change.
struct Fixed {
    models: Compute,
    prepare: Compute,
    sort_parts: Compute,
    merge_parts: Compute,
    flip: Compute,
    spread: Compute,
    draw_layout: BindGroupLayout,
    draw: RenderPipeline,
}

/// Which particles to draw where there are see-through surfaces as well.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Part {
    /// In front of all of them.
    Front,
    Behind,
}

/// Particles that are ready to be drawn.
pub(crate) struct Sprites<'a> {
    pipeline: &'a RenderPipeline,
    group: BindGroup,
    args: &'a Buffer,
}

impl Sprites<'_> {
    pub fn draw(&self, recorder: &mut Recorder, inputs: &Inputs, part: Part) {
        let (scene, pictures) = (recorder.shared.scene, recorder.shared.pictures);
        let (image, depth) = (inputs.image, inputs.depth);
        let mut pass = recorder.draw("particles", &[(&image.view, LoadOp::Load)], Some((&depth.view, None)));
        pass.set_pipeline(self.pipeline);
        pass.set_bind_group(1, &self.group, &[]);
        pass.set_bind_group(2, scene, &[]);
        pass.set_bind_group(3, pictures, &[]);
        pass.set_immediates(0, bytemuck::bytes_of(&Order([part as u32, 0, 0, 0, 0, 0, 0, 0])));
        pass.draw_indirect(self.args, 0);
    }
}

impl Particles {
    pub fn new(device: &Device) -> Self {
        let none = BufferUsages::empty();
        let counting = BufferUsages::INDIRECT | BufferUsages::COPY_DST | BufferUsages::COPY_SRC;
        Self {
            particles: Heap::new(device, "particles", none),
            samples: Heap::new(device, "particle samples", none),
            known: HashMap::new(),
            states: HashMap::new(),
            numbers: Free::default(),
            dirty: Vec::new(),
            codes: Vec::new(),
            table: Vec::new(),
            jobs: Vec::new(),
            templates: Vec::new(),
            rounds: Vec::new(),
            models: Round::default(),
            sprites: Round::default(),
            emitter_buffer: GrowingBuffer::new(device, "emitters"),
            job_buffer: GrowingBuffer::new(device, "particle jobs"),
            template_buffer: GrowingBuffer::new(device, "particle models"),
            list: scratch_buffer(device, "particle list", 1024 * 8, none),
            count: scratch_buffer(device, "particle count", 16, counting),
            args: scratch_buffer(device, "sorting", u64::from(2 + 2 * SORT_LEVELS) * 16, counting),
            moving: [None, None],
            listing: [None, None],
            fixed: None,
        }
    }

    /// There is something to draw as flat pictures.
    pub fn has_sprites(&self) -> bool {
        self.sprites.threads > 0
    }

    fn samples_of(&mut self, gpu: &Gpu, effect: &Arc<Effect>) -> Vec<u32> {
        let known = self.known.entry(effect.id).or_insert_with(|| Known {
            original: Arc::downgrade(effect),
            samples: effect
                .emitters
                .iter()
                .map(|emitter| self.samples.insert(&gpu.device, &gpu.queue, &emitter.samples))
                .collect(),
        });
        known.samples.iter().map(|range| range.start).collect()
    }

    /// Number of an emitter's own code, or 0 when it has mistakes.
    fn code(&mut self, effect: &Effect, code: &Arc<str>) -> u32 {
        if let Some((number, _)) = self.codes.iter().find(|(_, known)| known == code) {
            return *number;
        }
        let last = self.codes.last().map_or(0, |(number, _)| *number);
        if let Err(error) = shaders::check_update(code) {
            ferrum_core::warn!("a shader of the effect {} is not used:\n{error}", effect.name);
            return 0;
        }
        self.codes.push((last + 1, code.clone()));
        self.moving = [None, None];
        last + 1
    }

    /// How many particles are real objects.
    pub fn count_models(effects: &[EffectInstance]) -> u32 {
        let emitters = effects.iter().flat_map(|item| &item.effect.emitters);
        emitters.filter(|emitter| matches!(emitter.look, Look::Model(_))).map(|emitter| emitter.capacity()).sum()
    }

    /// Counts births and describes all emitters. Particles that are real
    /// objects become instances, starting with number `first_instance`.
    pub fn gather(
        &mut self,
        gpu: &Gpu,
        content: &mut Content,
        effects: &[EffectInstance],
        first_instance: u32,
        candidates: &mut Candidates,
    ) {
        for (_, known) in self.known.extract_if(|_, known| known.original.strong_count() == 0) {
            known.samples.into_iter().for_each(|range| self.samples.remove(range));
        }
        self.table.clear();
        self.jobs.clear();
        self.templates.clear();
        self.rounds.clear();
        self.states.values_mut().for_each(|state| state.in_use = false);
        let mut all_steps: Vec<(u32, u32, Vec<Step>)> = Vec::new();
        let (mut models, mut sprites) = (Vec::new(), Vec::new());
        let mut next_instance = first_instance;
        for item in effects {
            let samples = self.samples_of(gpu, &item.effect);
            for (index, (emitter, first_sample)) in item.effect.emitters.iter().zip(samples).enumerate() {
                let capacity = emitter.capacity();
                let place = frame::rows(&item.transform);
                let state = self.state(gpu, item, index as u32, capacity);
                let (number, range) = (state.number, state.range.clone());
                let place_before = state.place;
                let restarted = item.start != state.start;
                let emitted_before = if restarted { 0.0 } else { state.emitted };
                let dt = (item.time - state.time) as f32;
                let steps = steps(emitter, (state.time, emitted_before), (item.time, item.emitted), state.born);
                if let Some(last) = steps.last() {
                    state.born = last.first_new.wrapping_add(last.new_count);
                    if steps.iter().any(|step| step.new_count > 0) {
                        state.last_birth = item.time;
                    }
                }
                (state.start, state.time, state.emitted, state.place) = (item.start, item.time, item.emitted, place);
                let (born, last_birth) = (state.born, state.last_birth);
                if item.time - last_birth > f64::from(emitter.life.y) {
                    // All of them are gone.
                    continue;
                }

                let shader = emitter.shader.as_ref().map_or(0, |code| self.code(&item.effect, code));
                let mut uniform = describe(emitter, item, &place, &place_before, dt);
                (uniform.first_sample, uniform.first_particle, uniform.capacity) =
                    (first_sample, range.start, capacity);
                (uniform.shader, uniform.born) = (shader, born);
                uniform.seed = seed(item.id, index as u32);
                match &emitter.look {
                    Look::Soft => uniform.look = 0,
                    Look::Smoke => uniform.look = 1,
                    Look::Spark => uniform.look = 2,
                    Look::Ribbon => uniform.look = 3,
                    Look::Picture(texture) => {
                        (uniform.look, uniform.picture) = (4, content.texture(gpu, texture));
                    }
                    Look::Model(mesh) => {
                        let first_slot = content.slots(gpu, mesh, None);
                        let uploaded = content.mesh(gpu, mesh);
                        self.templates.push(Instance {
                            metallic: 0.0,
                            roughness: 0.6,
                            flags: flags::MOVES | flags::CASTS_SHADOW,
                            first_slot,
                            first_vertex: uploaded.vertices.start,
                            ..Instance::zeroed()
                        });
                        uniform.look = 5;
                        uniform.model = self.templates.len() as u32 - 1;
                        uniform.first_instance = next_instance;
                        for i in 0..capacity {
                            candidates.add(next_instance + i, &uploaded.batches);
                        }
                        next_instance += capacity;
                        models.push((number, capacity));
                    }
                }
                if !matches!(emitter.look, Look::Model(_)) {
                    sprites.push((number, capacity));
                }
                if self.table.len() <= number as usize {
                    self.table.resize(number as usize + 1, EmitterUniform::zeroed());
                }
                self.table[number as usize] = uniform;
                all_steps.push((number, capacity, steps));
            }
        }
        for (_, state) in self.states.extract_if(|_, state| !state.in_use) {
            self.particles.remove(state.range);
            self.numbers.give(state.number);
        }

        // Emitters that catch up take part in more rounds. All end together.
        let longest = all_steps.iter().map(|(_, _, steps)| steps.len()).max().unwrap_or(0);
        for round in 0..longest {
            let mut this = Round::start(&self.jobs);
            for (emitter, capacity, steps) in &all_steps {
                let Some(step) = (round + steps.len()).checked_sub(longest).map(|i| steps[i]) else { continue };
                let Step { first_new, new_count, dt, time, start, end } = step;
                let job = Job { first_thread: 0, emitter: *emitter, first_new, new_count, dt, time, start, end };
                this.add(&mut self.jobs, job, *capacity);
            }
            self.rounds.push(this);
        }
        for (round, emitters) in [(&mut self.models, models), (&mut self.sprites, sprites)] {
            *round = Round::start(&self.jobs);
            for (emitter, capacity) in emitters {
                round.add(&mut self.jobs, Job { emitter, ..Job::default() }, capacity);
            }
        }
    }

    /// Finds what is remembered about an emitter, or starts from nothing.
    fn state(&mut self, gpu: &Gpu, item: &EffectInstance, index: u32, capacity: u32) -> &mut State {
        let key = (item.id, index);
        let outdated = |state: &State| state.effect != item.effect.id || state.time > item.time;
        if self.states.get(&key).is_some_and(outdated)
            && let Some(state) = self.states.remove(&key)
        {
            self.particles.remove(state.range);
            self.numbers.give(state.number);
        }
        let state = self.states.entry(key).or_insert_with(|| {
            let range = self.particles.reserve(&gpu.device, &gpu.queue, capacity);
            self.dirty.push(range.clone());
            State {
                number: self.numbers.take(),
                range,
                effect: item.effect.id,
                start: item.start,
                time: item.time - item.emitted.min(item.time),
                emitted: 0.0,
                born: 0,
                last_birth: f64::NEG_INFINITY,
                place: frame::rows(&item.transform),
                in_use: true,
            }
        });
        state.in_use = true;
        state
    }

    /// Lets time pass for all particles. `scene` is there with ray tracing,
    /// `depth` is what the camera saw in the last frame. Those that are real
    /// objects are written into `instances`.
    pub fn simulate(
        &mut self,
        gpu: &Gpu,
        recorder: &mut Recorder,
        shared: Shared<BindGroupLayout>,
        scene: Option<BindingResource>,
        depth: &Image,
        instances: &Instances,
    ) {
        let device = &gpu.device;
        for range in self.dirty.drain(..) {
            let size = size_of::<Particle>() as u64;
            let (start, length) = (u64::from(range.start) * size, range.len() as u64 * size);
            recorder.encoder.clear_buffer(self.particles.buffer(), start, Some(length));
        }
        if self.jobs.is_empty() {
            return;
        }
        self.emitter_buffer.write(device, &gpu.queue, &self.table);
        self.job_buffer.write(device, &gpu.queue, &self.jobs);

        if !self.rounds.is_empty() {
            let rays = scene.is_some();
            let codes = &self.codes;
            let moving = self.moving[usize::from(rays)].get_or_insert_with(|| {
                let custom = shaders::custom_updates(codes.iter().map(|(number, code)| (*number, &**code)));
                let source = if rays {
                    let materials = shaders::Materials { pictures: gpu.many_textures, custom: String::new() };
                    materials.particle_move(&custom)
                } else {
                    shaders::particle_move_without_rays(&custom)
                };
                let last = if rays { Slot::Scene } else { Slot::Depth };
                let kernel = Kernel {
                    label: "particles",
                    module: &shader(device, "particles", source),
                    entry_point: "main",
                    constants: &[],
                    inputs: &[Slot::BufferOut, Slot::Buffer, Slot::Buffer, Slot::Buffer, last],
                    with_scene: rays,
                };
                Compute::new(device, shared, kernel)
            });
            let inputs = [
                self.particles.bind(),
                self.emitter_buffer.bind(),
                self.samples.bind(),
                self.job_buffer.bind(),
                scene.unwrap_or(depth.bind()),
            ];
            let runs: Vec<_> = self.rounds.iter().filter(|round| round.threads > 0).map(Round::run).collect();
            recorder.dispatch(moving, &inputs, &runs);
        }
        let fixed = self.fixed.get_or_insert_with(|| Fixed::new(gpu, shared));
        if self.models.threads > 0 {
            self.template_buffer.write(device, &gpu.queue, &self.templates);
            let inputs = [
                self.particles.bind(),
                self.emitter_buffer.bind(),
                self.samples.bind(),
                self.job_buffer.bind(),
                self.template_buffer.bind(),
                instances.bind(),
            ];
            recorder.dispatch(&fixed.models, &inputs, &[self.models.run()]);
        }
    }

    /// Finds the particles in view, lights them and sorts them by distance.
    pub fn sort(&mut self, gpu: &Gpu, recorder: &mut Recorder, shared: Shared<BindGroupLayout>, light: &Inputs) {
        if !self.has_sprites() {
            return;
        }
        let device = &gpu.device;
        let size = u64::from(self.sprites.threads) * 8;
        if self.list.size() < size {
            self.list = scratch_buffer(device, "particle list", size.next_power_of_two(), BufferUsages::empty());
        }
        recorder.encoder.clear_buffer(&self.count, 0, None);

        let rays = light.scene.is_some();
        let listing = self.listing[usize::from(rays)].get_or_insert_with(|| {
            use Slot::{Buffer, BufferOut, Compare, Depth, DepthArray, Scene, Texture};
            let materials = shaders::Materials { pictures: gpu.many_textures, custom: String::new() };
            let mut inputs = vec![
                BufferOut, Buffer, Buffer, Buffer, BufferOut, BufferOut, Buffer, Texture, Buffer, DepthArray, Compare,
            ];
            inputs.push(if rays { Scene } else { Depth });
            let kernel = Kernel {
                label: "particles",
                module: &shader(device, "light of particles", materials.particle_list(rays)),
                entry_point: "main",
                constants: &[],
                inputs: &inputs,
                with_scene: rays,
            };
            Compute::new(device, shared, kernel)
        });
        let mut inputs = vec![
            self.particles.bind(),
            self.emitter_buffer.bind(),
            self.samples.bind(),
            self.job_buffer.bind(),
            self.list.as_entire_binding(),
            self.count.as_entire_binding(),
            light.sky_light.clone(),
            light.sky_view.clone(),
            light.lights.clone(),
            light.shadow_map.bind(),
            BindingResource::Sampler(light.shadow_sampler),
        ];
        if light.scene.is_some() {
            inputs.extend(light.scene.clone());
        } else {
            inputs.push(light.depth.bind());
        }
        recorder.dispatch(listing, &inputs, &[self.sprites.run()]);

        let fixed = self.fixed.get_or_insert_with(|| Fixed::new(gpu, shared));
        let (list, count) = (self.list.as_entire_binding(), self.count.as_entire_binding());
        let args = &self.args;
        let nothing = Order::default();
        let inputs = [list.clone(), count.clone(), args.as_entire_binding()];
        recorder.dispatch(&fixed.prepare, &inputs, &[(nothing, Size::Groups([1; 3]))]);
        let inputs = [list.clone(), count.clone()];
        recorder.dispatch(&fixed.sort_parts, &inputs, &[(nothing, Size::Indirect(args, 16))]);
        for level in 0..SORT_LEVELS {
            let block = 1024u32 << level;
            if self.sprites.threads <= block / 2 {
                break;
            }
            let order = |block| Order([block, 0, 0, 0, 0, 0, 0, 0]);
            let global = Size::Indirect(args, u64::from(2 + level * 2) * 16);
            recorder.dispatch(&fixed.flip, &inputs, &[(order(block), global)]);
            let smaller: Vec<_> = (0..level).rev().map(|l| (order(1024 << l), global)).collect();
            if !smaller.is_empty() {
                recorder.dispatch(&fixed.spread, &inputs, &smaller);
            }
            let local = Size::Indirect(args, u64::from(3 + level * 2) * 16);
            recorder.dispatch(&fixed.merge_parts, &inputs, &[(nothing, local)]);
        }
    }

    /// What drawing needs, if there is anything to draw. `front` is the depth of
    /// the nearest see-through surface.
    pub fn sprites(&self, device: &Device, light: &Inputs, front: &Image) -> Option<Sprites<'_>> {
        let fixed = self.fixed.as_ref().filter(|_| self.has_sprites())?;
        let inputs = [
            self.particles.bind(),
            self.emitter_buffer.bind(),
            self.samples.bind(),
            self.list.as_entire_binding(),
            front.bind(),
            light.depth.bind(),
            light.sky_view.clone(),
            light.sky_light.clone(),
        ];
        let group = bind(device, &fixed.draw_layout, &inputs);
        Some(Sprites { pipeline: &fixed.draw, group, args: &self.args })
    }
}

impl Fixed {
    fn new(gpu: &Gpu, shared: Shared<BindGroupLayout>) -> Self {
        use Slot::{Buffer, BufferOut, Depth, Texture};
        let device = &gpu.device;
        let models = shader(device, "particle models", shaders::particle_models());
        let sort = shader(device, "sorting particles", shaders::particle_sort());
        let kernel = |module, entry_point, inputs: &[Slot]| {
            let kernel = Kernel { label: "particles", module, entry_point, constants: &[], inputs, with_scene: false };
            Compute::new(device, shared, kernel)
        };
        let materials = shaders::Materials { pictures: gpu.many_textures, custom: String::new() };
        let module = shader(device, "drawing particles", materials.particle_draw(gpu.two_sources));
        let inputs = [Buffer, Buffer, Buffer, Buffer, Depth, Depth, Texture, Buffer];
        let draw_layout = slots(device, ShaderStages::VERTEX_FRAGMENT, &inputs);
        let draw = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("particles"),
            layout: Some(&pipeline_layout(device, shared, &draw_layout, true)),
            vertex: VertexState {
                module: &module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(see_through_target(gpu))],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            models: kernel(&models, "main", &[Buffer, Buffer, Buffer, Buffer, Buffer, BufferOut]),
            prepare: kernel(&sort, "prepare", &[BufferOut, Buffer, BufferOut]),
            sort_parts: kernel(&sort, "sort_parts", &[BufferOut, Buffer]),
            merge_parts: kernel(&sort, "merge_parts", &[BufferOut, Buffer]),
            flip: kernel(&sort, "flip", &[BufferOut, Buffer]),
            spread: kernel(&sort, "spread", &[BufferOut, Buffer]),
            draw_layout,
            draw,
        }
    }
}

/// How things that let light through are mixed with what is behind them.
pub(crate) fn see_through_target(gpu: &Gpu) -> ColorTargetState {
    let over = |dst_factor| BlendComponent { src_factor: BlendFactor::One, dst_factor, operation: BlendOperation::Add };
    let (color, alpha, write_mask) = if gpu.two_sources {
        (BlendFactor::Src1, BlendFactor::Src1Alpha, ColorWrites::ALL)
    } else {
        (BlendFactor::OneMinusSrcAlpha, BlendFactor::One, ColorWrites::COLOR)
    };
    ColorTargetState { format: HDR, blend: Some(BlendState { color: over(color), alpha: over(alpha) }), write_mask }
}

fn seed(id: u64, emitter: u32) -> u32 {
    BuildHasherDefault::<DefaultHasher>::new().hash_one((id, emitter)) as u32
}

/// Everything about an emitter that does not depend on where things are kept.
fn describe(emitter: &Emitter, item: &EffectInstance, place: &Rows, place_before: &Rows, dt: f32) -> EmitterUniform {
    let scale = item.transform.scale.abs().max_element();
    let mut flags = 0;
    for (flag, is_set) in [
        (ATTACHED, emitter.attached),
        (COLLIDES, emitter.collide.is_some() && !emitter.attached),
        (DIES, emitter.collide.is_some_and(|c| c.dies)),
        (LIT, emitter.lit),
    ] {
        flags |= if is_set { flag } else { 0 };
    }
    let (origin_kind, origin) = match emitter.from {
        Origin::Point => (0, Vec3::ZERO),
        Origin::Ball(radius) => (1, Vec3::splat(radius)),
        Origin::Box(x, y, z) => (2, Vec3::new(x, y, z)),
        Origin::Disc(radius) => (3, Vec3::splat(radius)),
        Origin::Ring(radius) => (4, Vec3::splat(radius)),
    };
    let largest = emitter.samples.iter().map(|sample| sample.size).fold(0.0, f32::max) * scale;
    let radius = match &emitter.look {
        Look::Model(mesh) => mesh.bounds.radius * largest * 0.5,
        _ => largest * 0.25,
    };
    let [now, before] = [place, place_before].map(|rows| Vec3::from_array(rows.map(|row| row.w)));
    let velocity = if dt > 1e-6 { (now - before) / dt } else { Vec3::ZERO };
    let whirls = emitter.turbulence;
    let collide = emitter.collide.unwrap_or_default();
    EmitterUniform {
        place: *place,
        place_before: *place_before,
        tint: item.tint,
        scale,
        direction: emitter.direction,
        spread: emitter.spread.to_radians().cos(),
        origin,
        origin_kind,
        life: emitter.life,
        speed: emitter.speed,
        outwards: emitter.outwards,
        vary: emitter.vary,
        turn: emitter.turn,
        spin: emitter.spin,
        velocity: velocity * emitter.inherit,
        gravity: emitter.gravity,
        turbulence: Vec3::new(whirls.strength, (whirls.size * scale).max(0.1), whirls.speed),
        swirl: emitter.swirl,
        drag: emitter.drag,
        pull: emitter.pull,
        bounce: collide.bounce,
        friction: collide.friction,
        stretch: emitter.stretch,
        covers: emitter.covers,
        soft: emitter.soft * scale,
        radius,
        flags,
        parameters: emitter.parameters,
        ..EmitterUniform::zeroed()
    }
}

#[cfg(test)]
mod tests {
    use ferrum_asset::Assets;

    use super::*;

    fn emitter(text: &str) -> Emitter {
        let assets = Assets::from_texts(&[("e.ron", &format!("(emitters: [({text})])"))]);
        assets.effect("e.ron").unwrap().emitters[0].clone()
    }

    #[test]
    fn time_is_split_into_steps_that_miss_no_birth() {
        let steady = emitter("rate: 100, life: 1");
        let one = steps(&steady, (2.0, 2.0), (2.016, 2.016), 200);
        assert_eq!((one.len(), one[0].first_new, one[0].new_count, one[0].start, one[0].end), (1, 200, 1, 0.0, 1.0));
        // Half a second without a frame.
        let many = steps(&steady, (2.0, 2.0), (2.5, 2.5), 200);
        assert_eq!((many.len(), many.iter().map(|s| s.new_count).sum::<u32>()), (15, 50));
        assert!(many.windows(2).all(|w| w[1].first_new == w[0].first_new + w[0].new_count && w[1].start == w[0].end));
        assert!(steps(&steady, (2.0, 2.0), (2.0, 2.0), 200).is_empty(), "time stands still");
    }

    #[test]
    fn catching_up_skips_what_is_gone_already() {
        let steady = emitter("rate: 100, life: 1");
        let late = steps(&steady, (0.0, 0.0), (1000.0, 1000.0), 0);
        let total: u32 = late.iter().map(|s| s.new_count).sum();
        assert!(late.len() as u32 <= MOST_STEPS && (100..110).contains(&total), "{total} in {}", late.len());
        assert_eq!(late.last().unwrap().first_new + late.last().unwrap().new_count, 100_000);
    }

    #[test]
    fn an_emitter_that_is_off_only_ages() {
        let steady = emitter("rate: 60, life: 1");
        // Switched off a tenth of a second ago.
        let off = steps(&steady, (1.0, 1.0), (1.2, 1.1), 60);
        assert_eq!(off.iter().map(|s| s.new_count).sum::<u32>(), 6);
        assert_eq!(off.last().unwrap().new_count, 0);
        assert!((off.iter().map(|s| s.dt).sum::<f32>() - 0.2).abs() < 1e-5);
    }

    #[test]
    fn mirrored_structs_have_the_size_that_shaders_expect() {
        assert_eq!((size_of::<EmitterUniform>(), size_of::<Job>(), size_of::<Particle>()), (336, 32, 64));
    }
}
