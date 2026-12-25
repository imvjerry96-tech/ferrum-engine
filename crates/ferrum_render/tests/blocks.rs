//! Graphics cards have to read pictures the way this engine writes them.

use ferrum_asset::{Encoding, Texture};
use ferrum_render::Gpu;
use wgpu::{util::DeviceExt, *};

const SIDE: u32 = 256;

/// Loads every pixel of a picture on the graphics card.
fn seen_by(gpu: &Gpu, texture: &Texture, format: TextureFormat) -> Vec<[f32; 4]> {
    let device = &gpu.device;
    let descriptor = TextureDescriptor {
        label: None,
        size: Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::TEXTURE_BINDING,
        texture_binding_view_dimension: None,
        view_formats: &[],
    };
    let order = util::TextureDataOrder::MipMajor;
    let picture = device.create_texture_with_data(&gpu.queue, &descriptor, order, &texture.levels[0]);
    let size = u64::from(SIDE * SIDE * 16);
    let buffer =
        |usage| device.create_buffer(&BufferDescriptor { label: None, size, usage, mapped_at_creation: false });
    let found = buffer(BufferUsages::STORAGE | BufferUsages::COPY_SRC);
    let copy = buffer(BufferUsages::MAP_READ | BufferUsages::COPY_DST);
    let code = "
        @group(0) @binding(0) var picture: texture_2d<f32>;
        @group(0) @binding(1) var<storage, read_write> found: array<vec4f>;
        @compute @workgroup_size(8, 8) fn main(@builtin(global_invocation_id) at: vec3u) {
            found[at.y * textureDimensions(picture).x + at.x] = textureLoad(picture, at.xy, 0);
        }";
    let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &device
            .create_shader_module(ShaderModuleDescriptor { label: None, source: ShaderSource::Wgsl(code.into()) }),
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let view = picture.create_view(&Default::default());
    let group = device.create_bind_group(&BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            BindGroupEntry { binding: 0, resource: BindingResource::TextureView(&view) },
            BindGroupEntry { binding: 1, resource: found.as_entire_binding() },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut pass = encoder.begin_compute_pass(&Default::default());
    pass.set_pipeline(&pipeline);
    pass.set_bind_group(0, &group, &[]);
    pass.dispatch_workgroups(SIDE / 8, SIDE / 8, 1);
    drop(pass);
    encoder.copy_buffer_to_buffer(&found, 0, &copy, 0, size);
    gpu.queue.submit([encoder.finish()]);
    copy.map_async(MapMode::Read, .., |result| result.unwrap());
    device.poll(PollType::wait_indefinitely()).unwrap();
    bytemuck::cast_slice(&copy.get_mapped_range(..).unwrap()).to_vec()
}

struct Random(u32);

impl Random {
    fn next(&mut self, end: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((u64::from(self.0) * u64::from(end)) >> 32) as u32
    }
}

/// Blocks of all kinds: one or two groups of colours, with or without a number
/// that has nothing to do with the others.
fn blocks() -> Vec<u8> {
    let mut random = Random(5);
    let mut pixels = vec![0; (SIDE * SIDE * 4) as usize];
    for block in 0..(SIDE * SIDE / 16) {
        let kind = block % 4;
        let mut color = || [0; 4].map(|_: u32| random.next(256));
        let ends = [color(), color(), color(), color()];
        let mask = random.next(1 << 16) & if kind < 2 { 0xffff } else { 0 };
        for i in 0..16 {
            let group = (mask >> i & 1) as usize;
            let share = random.next(5);
            let mut pixel: [u8; 4] = std::array::from_fn(|k| {
                ((ends[group * 2][k] * (4 - share) + ends[group * 2 + 1][k] * share) / 4) as u8
            });
            match kind {
                0 | 1 => pixel[3] = 255,
                2 => pixel[(block / 4 % 4) as usize] = random.next(256) as u8,
                _ => {}
            }
            let (x, y) = (block % (SIDE / 4) * 4 + i % 4, block / (SIDE / 4) * 4 + i / 4);
            pixels[((y * SIDE + x) * 4) as usize..][..4].copy_from_slice(&pixel);
        }
    }
    pixels
}

#[test]
fn graphics_cards_read_pictures_as_they_were_written() {
    let gpu = Gpu::headless().expect("a graphics card");
    if !gpu.device.features().contains(Features::TEXTURE_COMPRESSION_BC) {
        return;
    }
    let pixels = blocks();
    for (encoding, format, channels) in [
        (Encoding::One, TextureFormat::Bc4RUnorm, 1),
        (Encoding::Two, TextureFormat::Bc5RgUnorm, 2),
        (Encoding::Four, TextureFormat::Bc7RgbaUnorm, 4),
    ] {
        let texture = Texture::new("test", false, SIDE, SIDE, pixels.clone()).packed(encoding);
        if encoding == Encoding::Four {
            // Every way of storing a block is in there somewhere.
            let kinds = texture.levels[0].chunks(16).map(|block| (block[0].trailing_zeros(), block[0]));
            let mut kinds: Vec<_> = kinds.filter(|(mode, _)| *mode != 6).collect();
            kinds.sort_unstable();
            kinds.dedup();
            assert_eq!(kinds.len(), 64 + 4, "splits and rotations: {kinds:?}");
        }
        let ours = texture.pixels(0);
        let theirs = seen_by(&gpu, &texture, format);
        // Only BC7 says exactly how to round. In the others, cards place the six
        // steps between two ends up to 1.5 % of the way off.
        let allowed = if encoding == Encoding::Four { 0.01 } else { 0.015 * 255.0 + 0.5 };
        let mut sum = 0.0;
        for (i, (ours, theirs)) in ours.as_chunks::<4>().0.iter().zip(&theirs).enumerate() {
            for k in 0..channels {
                let difference = f32::from(ours[k]) - theirs[k] * 255.0;
                sum += difference;
                assert!(difference.abs() <= allowed, "{encoding:?}, pixel {i}: {ours:?} is {theirs:?} for the card");
            }
        }
        assert!((sum / (SIDE * SIDE) as f32).abs() < 0.3, "{encoding:?} is brighter or darker by {sum} in total");
    }
}
