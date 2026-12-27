use std::{error, fmt};

use wgpu::{Adapter, Backends, Device, Features, Instance, InstanceDescriptor, Limits, Queue, Surface, SurfaceTarget};

use crate::{content::MAX_PICTURES, passes::Order};

/// A graphics card, ready to use. Copies of this mean the same card, and share
/// what is on it.
#[derive(Clone)]
pub struct Gpu {
    pub adapter: Adapter,
    pub device: Device,
    pub queue: Queue,
    /// The hardware can trace rays.
    pub ray_tracing: bool,
    /// Shaders can choose between many textures.
    pub(crate) many_textures: bool,
    /// Pictures can be stored in blocks.
    pub(crate) blocks: bool,
    /// Blending can dim red, green and blue differently.
    pub(crate) two_sources: bool,
    /// The hardware can measure how long it takes.
    pub(crate) timestamps: bool,
}

#[derive(Debug)]
pub struct GpuError(String);

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "no usable graphics card: {}", self.0)
    }
}

impl error::Error for GpuError {}

impl Gpu {
    /// For rendering without a window.
    pub fn headless() -> Result<Self, GpuError> {
        Self::open(&instance(), None)
    }

    /// For rendering to a window.
    pub fn for_window(window: impl Into<SurfaceTarget<'static>>) -> Result<(Self, Surface<'static>), GpuError> {
        let instance = instance();
        let surface = instance.create_surface(window).map_err(|e| GpuError(e.to_string()))?;
        let gpu = Self::open(&instance, Some(&surface))?;
        Ok((gpu, surface))
    }

    pub fn name(&self) -> String {
        let info = self.adapter.get_info();
        format!("{} ({:?}{})", info.name, info.backend, if self.ray_tracing { ", ray tracing" } else { "" })
    }

    fn open(instance: &Instance, surface: Option<&Surface<'static>>) -> Result<Self, GpuError> {
        let adapter = pick_adapter(instance, surface)?;

        let choosing =
            Features::TEXTURE_BINDING_ARRAY | Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING;
        let supported = adapter.features();
        let best = adapter.limits();
        let many_textures =
            supported.contains(choosing) && best.max_binding_array_elements_per_shader_stage >= MAX_PICTURES;
        let wanted = Features::EXPERIMENTAL_RAY_QUERY
            | Features::TIMESTAMP_QUERY
            | Features::DUAL_SOURCE_BLENDING
            | Features::TEXTURE_COMPRESSION_BC;
        // A low-card run (thirty-two test devices on one busy card) skips the
        // heavy asks: ray query and the maximum limits.
        let low = std::env::var_os("FERRUM_LOW_GPU").is_some();
        let mut wanted = wanted;
        if low {
            wanted.remove(Features::EXPERIMENTAL_RAY_QUERY);
        }
        let mut features = supported & wanted;
        features.set(choosing, many_textures);
        features |= Features::IMMEDIATES | Features::INDIRECT_FIRST_INSTANCE;
        let ray_tracing = features.contains(Features::EXPERIMENTAL_RAY_QUERY);

        // Scenes are large, so take as much memory as there is.
        let mut limits = Limits {
            max_storage_buffers_per_shader_stage: best.max_storage_buffers_per_shader_stage,
            max_storage_buffers_in_vertex_stage: best.max_storage_buffers_in_vertex_stage,
            max_storage_buffers_in_fragment_stage: best.max_storage_buffers_in_fragment_stage,
            max_non_sampler_bindings: best.max_non_sampler_bindings,
            max_immediate_size: size_of::<Order>() as u32,
            max_buffer_size: best.max_buffer_size,
            max_storage_buffer_binding_size: best.max_storage_buffer_binding_size,
            ..Limits::default()
        };
        // The limits above are validation ceilings, not costs: the scenes need
        // more storage-buffer bindings than the wgpu default of 8. What a busy
        // machine can give up is the ray-query feature and picture size.
        if many_textures {
            limits.max_binding_array_elements_per_shader_stage = MAX_PICTURES;
            limits.max_sampled_textures_per_shader_stage =
                best.max_sampled_textures_per_shader_stage.min(MAX_PICTURES + 64);
        }
        if ray_tracing {
            limits = limits.using_minimum_supported_acceleration_structure_values();
            limits.max_buffers_and_acceleration_structures_per_shader_stage =
                best.max_buffers_and_acceleration_structures_per_shader_stage;
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("Ferrum"),
            required_features: features,
            required_limits: limits,
            // SAFETY: opts in to features that wgpu still calls experimental.
            // Ray queries are the only one, and only in trusted shaders of ours.
            experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
            memory_hints: wgpu::MemoryHints::Performance,
            ..Default::default()
        }))
        .map_err(|e| GpuError(e.to_string()))?;
        let timestamps = features.contains(Features::TIMESTAMP_QUERY);
        let two_sources = features.contains(Features::DUAL_SOURCE_BLENDING);
        let blocks = features.contains(Features::TEXTURE_COMPRESSION_BC);
        Ok(Self { adapter, device, queue, ray_tracing, many_textures, blocks, two_sources, timestamps })
    }
}

fn instance() -> Instance {
    let mut descriptor = InstanceDescriptor::new_without_display_handle();
    descriptor.backends = Backends::PRIMARY;
    Instance::new(descriptor.with_env())
}

/// Pick the card: FERRUM_GPU forces one by enumeration index, because the
/// display can hang off a card that is not the high-performance one (a black
/// window when the swapchain presents across GPUs).
fn pick_adapter(instance: &Instance, surface: Option<&Surface<'static>>) -> Result<Adapter, GpuError> {
    if let Ok(want) = std::env::var("FERRUM_GPU") {
        if let Ok(idx) = want.trim().parse::<usize>() {
            let adapters = pollster::block_on(instance.enumerate_adapters(Backends::PRIMARY));
            for (i, a) in adapters.iter().enumerate() {
                let mark = if i == idx { "  <-- forced" } else { "" };
                println!("[gpu] {} {}{}", i, a.get_info().name, mark);
            }
            if let Some(a) = adapters.get(idx) {
                return Ok(a.clone());
            }
        }
    }
    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: surface,
        ..Default::default()
    }))
    .map_err(|e| GpuError(e.to_string()))
}
