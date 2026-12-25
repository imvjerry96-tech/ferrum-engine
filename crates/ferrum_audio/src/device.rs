use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use cpal::{
    BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, Stream, StreamConfig, SupportedBufferSize,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use ferrum_asset::sound::RATE;

use crate::{Mixer, SoundScene};

/// How long to wait before looking for loudspeakers again.
const RETRY: Duration = Duration::from_secs(2);
/// Samples worked out at a time. Fewer make sounds follow the game faster, but
/// may lead to gaps.
const BUFFER: u32 = 512;

/// The loudspeakers or headphones of this computer. If they are missing or
/// get lost, the game goes on in silence until there are new ones.
pub struct Speakers {
    device: Option<Device>,
    looked: Instant,
    /// The last problem, so that it is told only once.
    problem: String,
}

struct Device {
    /// Plays until it is dropped.
    _stream: Stream,
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    /// The newest description, unless it has already been picked up.
    next: Mutex<Option<SoundScene>>,
    is_lost: AtomicBool,
    /// How many samples the device asked for the last time.
    count: AtomicUsize,
}

impl Speakers {
    pub fn open() -> Self {
        let mut speakers = Self { device: None, looked: Instant::now(), problem: String::new() };
        speakers.look();
        speakers
    }

    pub fn play(&mut self, scene: SoundScene) {
        if self.device.as_ref().is_some_and(|device| device.shared.is_lost.load(Ordering::Relaxed)) {
            self.device = None;
            self.looked = Instant::now() - RETRY;
        }
        if self.device.is_none() && self.looked.elapsed() >= RETRY {
            self.look();
        }
        if let Some(device) = &self.device {
            *device.shared.next.lock().unwrap() = Some(scene);
        }
    }

    fn look(&mut self) {
        self.looked = Instant::now();
        match Device::open() {
            Ok((device, name)) => {
                ferrum_core::warn!("sound: {name}");
                self.device = Some(device);
                self.problem.clear();
            }
            Err(problem) => {
                if problem != self.problem {
                    ferrum_core::warn!("no sound: {problem}");
                }
                self.problem = problem;
            }
        }
    }
}

impl Device {
    fn open() -> Result<(Self, String), String> {
        let device = cpal::default_host().default_output_device().ok_or("this computer has no loudspeakers")?;
        let name = device.to_string();
        let supported = device.default_output_config().map_err(|e| format!("{name}: {e}"))?;
        let mut config: StreamConfig = supported.config();
        let fits = |range: cpal::SupportedStreamConfigRange| {
            range.channels() == config.channels
                && range.sample_format() == supported.sample_format()
                && (range.min_sample_rate()..=range.max_sample_rate()).contains(&RATE)
        };
        // Otherwise the waves have to be stretched.
        if device.supported_output_configs().is_ok_and(|mut ranges| ranges.any(fits)) {
            config.sample_rate = RATE;
        }
        let buffers = match supported.buffer_size() {
            SupportedBufferSize::Range { min, max } => {
                vec![BufferSize::Fixed(BUFFER.clamp(*min, *max)), BufferSize::Default]
            }
            SupportedBufferSize::Unknown => vec![BufferSize::Default],
        };
        let mut problem = String::new();
        for buffer_size in buffers {
            let config = StreamConfig { buffer_size, ..config };
            let shared = Arc::new(Shared::default());
            let stream = match supported.sample_format() {
                SampleFormat::F32 => start::<f32>(&device, config, &shared),
                SampleFormat::F64 => start::<f64>(&device, config, &shared),
                SampleFormat::I16 => start::<i16>(&device, config, &shared),
                SampleFormat::I32 => start::<i32>(&device, config, &shared),
                SampleFormat::U16 => start::<u16>(&device, config, &shared),
                SampleFormat::U8 => start::<u8>(&device, config, &shared),
                other => return Err(format!("{name} wants {other} numbers, which are not supported")),
            };
            match stream {
                Ok(stream) => return Ok((Self { _stream: stream, shared }, name)),
                Err(error) => problem = format!("{name}: {error}"),
            }
        }
        Err(problem)
    }
}

fn start<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    shared: &Arc<Shared>,
) -> Result<Stream, cpal::Error> {
    let channels = usize::from(config.channels).max(1);
    let mut player = Player { step: f64::from(RATE) / f64::from(config.sample_rate), ..Player::new() };
    let (source, watched) = (shared.clone(), shared.clone());
    let fill = move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
        // Never waits: if the game is just writing, the next one will do.
        if let Some(scene) = source.next.try_lock().ok().and_then(|mut next| next.take()) {
            player.mixer.update(scene);
        }
        player.fill(out.len() / channels);
        source.count.store(out.len() / channels, Ordering::Relaxed);
        for (moment, [left, right]) in out.chunks_mut(channels).zip(&player.out) {
            for (i, sample) in moment.iter_mut().enumerate() {
                *sample = T::from_sample(match (channels, i) {
                    (1, _) => (left + right) * 0.5,
                    (_, 0) => *left,
                    (_, 1) => *right,
                    // Loudspeakers in the back and the like stay silent.
                    _ => 0.0,
                });
            }
        }
    };
    let on_error = move |error: cpal::Error| match error.kind() {
        // It goes on by itself after these.
        ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => {}
        ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated | ErrorKind::HostUnavailable => {
            watched.is_lost.store(true, Ordering::Relaxed);
        }
        _ => {}
    };
    let stream = device.build_output_stream(config, fill, on_error, None)?;
    stream.play()?;
    Ok(stream)
}

/// Brings the samples of the mixer to the rate of the device.
struct Player {
    mixer: Mixer,
    /// Samples of the mixer for one of the device.
    step: f64,
    place: f64,
    mixed: Vec<[f32; 2]>,
    out: Vec<[f32; 2]>,
}

impl Player {
    fn new() -> Self {
        Self { mixer: Mixer::default(), step: 1.0, place: 0.0, mixed: vec![[0.0; 2]; 3], out: Vec::new() }
    }

    fn fill(&mut self, count: usize) {
        self.out.resize(count, [0.0; 2]);
        if self.step == 1.0 {
            self.mixer.render(&mut self.out);
            return;
        }
        // Three samples of the last time are kept for a curve through four.
        let end = self.place + self.step * count as f64;
        let needed = end as usize + 4;
        let old = self.mixed.len();
        self.mixed.resize(needed.max(old), [0.0; 2]);
        self.mixer.render(&mut self.mixed[old..]);
        for (i, out) in self.out.iter_mut().enumerate() {
            let at = self.place + self.step * i as f64;
            let (first, t) = (at as usize, at.fract() as f32);
            for (side, out) in out.iter_mut().enumerate() {
                let [a, b, c, d] = [0, 1, 2, 3].map(|k| self.mixed[first + k][side]);
                let bend = 2.0 * a - 5.0 * b + 4.0 * c - d + (3.0 * (b - c) + d - a) * t;
                *out = b + 0.5 * t * (c - a + t * bend);
            }
        }
        self.mixed.drain(..end as usize);
        self.place = end.fract();
    }
}

#[cfg(test)]
mod tests {
    use ferrum_asset::Assets;
    use ferrum_core::Vec3;

    use super::*;
    use crate::SoundInstance;

    #[test]
    fn devices_with_another_rate_play_the_same_pitch() {
        let assets = Assets::from_texts(&[("tone.txt", "length = 3\nsound = sine(500)")]);
        let sounds = vec![SoundInstance::new(1, assets.sound("tone.txt").unwrap(), Vec3::X * 100.0)];
        for rate in [44_100, 48_000, 96_000] {
            let mut player = Player { step: f64::from(RATE) / f64::from(rate), ..Player::new() };
            player.mixer.update(SoundScene { sounds: sounds.clone(), ..Default::default() });
            let mut all = Vec::new();
            for count in [100, 517, 1024].into_iter().cycle().take(150) {
                player.fill(count);
                all.extend_from_slice(&player.out);
            }
            let ups = all.windows(2).filter(|pair| pair[0][0] < 0.0 && pair[1][0] >= 0.0).count();
            let pitch = ups as f32 / (all.len() as f32 / rate as f32);
            assert!((pitch - 500.0).abs() < 3.0, "{pitch} at {rate}");
            let jump = all.windows(2).map(|pair| (pair[0][0] - pair[1][0]).abs()).fold(0.0, f32::max);
            assert!(jump < 0.02, "no gaps: {jump}");
        }
    }
    /// Needs loudspeakers, but stays silent: `cargo test -p ferrum_audio -- --ignored`.
    #[test]
    #[ignore]
    fn this_computer_can_play_sounds() {
        let (device, name) = Device::open().unwrap();
        let silent = crate::Volumes { all: 0.0, ..Default::default() };
        *device.shared.next.lock().unwrap() = Some(SoundScene { volumes: silent, ..Default::default() });
        std::thread::sleep(Duration::from_millis(500));
        assert!(device.shared.next.lock().unwrap().is_none(), "{name} never asked for samples");
        assert!(!device.shared.is_lost.load(Ordering::Relaxed));
        ferrum_core::note!("{name}, {} samples at a time", device.shared.count.load(Ordering::Relaxed));
    }
}
