//! Sounds: waves that were recorded or worked out from formulas, and files
//! that say how and where they are heard.
//!
//! Every wave is brought to the same loudness when it is loaded. So a volume
//! says how loud something will be, whatever file it comes from.

use std::{
    collections::BTreeMap,
    f32::consts::{FRAC_PI_2, PI},
    fmt,
    io::Cursor,
    sync::Arc,
};

use serde::Deserialize;
use symphonia::core::{
    codecs::audio::AudioDecoderOptions,
    errors::Error,
    formats::{FormatOptions, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
};

use crate::{
    AssetId, Formulas,
    derived::{Origin, Reader, Writer, remember, try_remember},
    formula::{Array, Domain, Value, hash, unit},
};

/// Numbers in a second of every wave.
pub const RATE: u32 = 48_000;
/// How loud a wave is at volume 0, in LUFS: its loudest 0.4 seconds.
const NORMAL: f32 = -14.0;
const LONGEST: f32 = 120.0;

pub fn decibels(volume: f32) -> f32 {
    10_f32.powf(volume / 20.0)
}

/// What microphones record: the pressure of the air over time.
pub struct Wave {
    pub id: AssetId,
    pub name: String,
    /// One for both ears, or one for each.
    pub channels: usize,
    /// All channels of a moment, then the next moment.
    samples: Vec<i16>,
    /// Goes on from the beginning when it is over, without a seam.
    pub looped: bool,
    /// Brings it to normal loudness.
    pub gain: f32,
}

impl fmt::Debug for Wave {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Wave({}, {:.2} s)", self.name, self.seconds())
    }
}

/// What a formula gets to know about the note it plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    /// In hertz.
    pub pitch: f32,
    /// Seconds until the key is let go. Formulas go on for `release` seconds.
    pub hold: Option<f32>,
    /// 1 for a normal one.
    pub strength: f32,
    /// Counts takes of the same sound that differ a little.
    pub variant: u32,
}

impl Default for Note {
    fn default() -> Self {
        Self { pitch: 261.625_58, hold: None, strength: 1.0, variant: 0 }
    }
}

impl Wave {
    pub fn new(name: &str, channels: usize, samples: &[f32], looped: bool) -> Self {
        let peak = samples.iter().fold(1e-6_f32, |peak, x| peak.max(x.abs()));
        let packed = samples.iter().map(|x| (x / peak * f32::from(i16::MAX)).round() as i16).collect();
        // Nothing may get so loud that it breaks up, such as a very short click.
        let gain = (peak * decibels(NORMAL - loudness(samples, channels))).min(0.9);
        Self { id: AssetId::new(), name: name.to_owned(), channels, samples: packed, looped, gain }
    }

    /// Moments, not numbers.
    pub fn len(&self) -> usize {
        self.samples.len() / self.channels
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn seconds(&self) -> f32 {
        self.len() as f32 / RATE as f32
    }

    /// For both ears at a moment, from -1 to 1. Silent before and after,
    /// unless it is looped.
    pub fn at(&self, moment: i64) -> [f32; 2] {
        let len = self.len() as i64;
        let moment = if self.looped { moment.rem_euclid(len.max(1)) } else { moment };
        if !(0..len).contains(&moment) {
            return [0.0; 2];
        }
        let first = moment as usize * self.channels;
        [first, first + self.channels - 1].map(|i| f32::from(self.samples[i]) * (1.0 / 32767.0))
    }

    /// Works out a formula file: `length` in seconds, `loop = 1` for sounds that
    /// go on forever, and `sound`, or `left` and `right`. Formulas can read `t`,
    /// `pitch`, `hold`, `strength` and `variant`.
    pub fn from_formulas(name: &str, text: &str, note: Note) -> Result<Self, String> {
        let origin = || {
            let numbers = [note.pitch, note.hold.unwrap_or(-1.0), note.strength, note.variant as f32];
            Origin::new("wave").with(text.as_bytes()).with(&numbers)
        };
        // Mistakes are found quickly in a tenth of a second.
        calculate(text, note, Some(RATE as usize / 10))?;
        Ok(remember(
            origin,
            |reader| Self::read(name, reader),
            |wave, writer| wave.write(writer),
            || {
                let (channels, samples, looped) = calculate(text, note, None).expect("a part of it worked");
                Self::new(name, channels, &samples, looped)
            },
        ))
    }

    /// Reads a WAV, Ogg Vorbis, FLAC or MP3 file.
    pub fn decode(name: &str, data: &[u8], looped: bool) -> Result<Self, String> {
        let origin = || Origin::new("recording").with(data).with(&[u8::from(looped)]);
        try_remember(
            origin,
            |reader| Self::read(name, reader),
            |wave, writer| wave.write(writer),
            || recording(name, data).map(|(channels, samples)| Self::new(name, channels, &samples, looped)),
        )
    }

    pub(crate) fn write(&self, out: &mut Writer) {
        out.put(&[self.channels as u32, u32::from(self.looped)]);
        out.put(&[self.gain]);
        out.put(&self.samples);
    }

    pub(crate) fn read(name: &str, from: &mut Reader) -> Option<Self> {
        let [channels, looped] = from.take::<u32>()?[..] else { return None };
        let [gain] = from.take::<f32>()?[..] else { return None };
        let samples = from.take::<i16>()?;
        let name = name.to_owned();
        Some(Self { id: AssetId::new(), name, channels: channels as usize, samples, looped: looped > 0, gain })
    }
}

/// Channels, samples and whether they are a loop. Only the first few if a
/// limit is given.
pub(crate) fn calculate(text: &str, note: Note, limit: Option<usize>) -> Result<(usize, Vec<f32>, bool), String> {
    let formulas = Formulas::parse(text)?;
    let setting = |name: &str| formulas.constant(name);
    let outputs: &[&str] = match (formulas.defines("sound"), formulas.defines("left") && formulas.defines("right")) {
        (_, true) => &["left", "right"],
        (true, false) => &["sound"],
        _ => return Err("nothing to hear: no line starts with sound, or left and right".to_owned()),
    };
    let release = setting("release")?.unwrap_or(0.5);
    let length = match note.hold {
        Some(hold) => hold + release,
        None => setting("length")?.unwrap_or(1.0),
    };
    if !(0.001..=LONGEST).contains(&length) {
        return Err(format!("length must be between 0.001 and {LONGEST} seconds, not {length}"));
    }
    let looped = note.hold.is_none() && setting("loop")?.unwrap_or(0.0) > 0.5;
    let blend = setting("blend")?.unwrap_or(0.5).min(length * 0.4);
    let samples = |seconds: f32| (seconds * RATE as f32) as usize;
    let (len, blend) = (samples(length).max(1), if looped { samples(blend) } else { 0 });
    let count = limit.unwrap_or(usize::MAX).min(len + blend);
    let same = |x: f32| Array::Same(x);
    let inputs = [
        ("t", Array::new((0..count).map(|i| i as f32 / RATE as f32).collect())),
        ("pitch", same(note.pitch)),
        ("hold", same(note.hold.unwrap_or(length - release.min(length)))),
        ("strength", same(note.strength)),
        ("variant", same(note.variant as f32)),
    ];
    let values = formulas.run(Domain { inputs: &inputs, len: count, rate: RATE as f32 })?;
    let mut sides: Vec<Vec<f32>> = outputs
        .iter()
        .map(|output| values.get(*output).map_or_else(Vec::new, |value: &Value| value.channel(0).to_vec(count)))
        .collect();
    if limit.is_none() {
        for side in &mut sides {
            finish(side, len, blend);
        }
    }
    let samples = (0..sides[0].len()).flat_map(|i| sides.iter().map(move |side| side[i])).collect();
    Ok((outputs.len(), samples, looped))
}

/// Takes away what would be heard as a click: numbers that make no sense and
/// sudden ends. The rest beyond `len` is blended into the beginning.
fn finish(side: &mut Vec<f32>, len: usize, blend: usize) {
    side.iter_mut().filter(|x| !x.is_finite()).for_each(|x| *x = 0.0);
    if blend > 0 {
        for i in 0..blend {
            let angle = (i as f32 + 0.5) / blend as f32 * FRAC_PI_2;
            side[i] = side[i] * angle.sin() + side[len + i] * angle.cos();
        }
        side.truncate(len);
    } else {
        let fade = (RATE as usize / 200).min(len);
        for i in 0..fade {
            side[len - 1 - i] *= i as f32 / fade as f32;
        }
    }
}

fn recording(name: &str, data: &[u8]) -> Result<(usize, Vec<f32>), String> {
    let unreadable = |e: Error| format!("cannot be read as a sound: {e}");
    let source = MediaSourceStream::new(Box::new(Cursor::new(data.to_vec())), Default::default());
    let mut hint = Hint::new();
    if let Some((_, extension)) = name.rsplit_once('.') {
        hint.with_extension(extension);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, source, FormatOptions::default(), MetadataOptions::default())
        .map_err(unreadable)?;
    let track = format.default_track(TrackType::Audio).ok_or("has no sound in it")?;
    let settings = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or("says nothing about its sound")?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(settings, &AudioDecoderOptions::default())
        .map_err(unreadable)?;
    let (track, mut rate, mut channels) = (track.id, RATE, 1);
    let (mut all, mut part): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
    while let Some(packet) = format.next_packet().map_err(unreadable)? {
        if packet.track_id != track {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                (rate, channels) = (decoded.spec().rate(), decoded.spec().channels().count());
                part.clear();
                decoded.copy_to_vec_interleaved(&mut part);
                // Two ears cannot make use of more.
                all.extend(part.chunks(channels.max(1)).flat_map(|moment| moment.iter().take(2)));
            }
            // A damaged piece. The rest may still be fine.
            Err(Error::IoError(_) | Error::DecodeError(_)) => {}
            Err(error) => return Err(unreadable(error)),
        }
    }
    let channels = channels.clamp(1, 2);
    if all.is_empty() {
        return Err("has no sound in it".to_owned());
    }
    Ok((channels, resample(&all, channels, rate)))
}

/// Changes the number of samples in a second.
fn resample(samples: &[f32], channels: usize, rate: u32) -> Vec<f32> {
    if rate == RATE {
        return samples.to_vec();
    }
    const REACH: i64 = 24;
    let step = f64::from(rate) / f64::from(RATE);
    // What is too high for the new rate has to go.
    let cutoff = (1.0 / step).min(1.0) as f32 * 0.97;
    let len = samples.len() / channels;
    let reach = (REACH as f32 / cutoff) as i64;
    let mut out = Vec::with_capacity((len as f64 / step) as usize * channels);
    for i in 0..(len as f64 / step) as usize {
        let place = i as f64 * step;
        let (first, part) = (place.floor() as i64, place.fract() as f32);
        for channel in 0..channels {
            let sum: f32 = (1 - reach..=reach)
                .filter(|k| (0..len as i64).contains(&(first + k)))
                .map(|k| {
                    let x = k as f32 - part;
                    let wave = if x.abs() < 1e-5 { cutoff } else { (PI * x * cutoff).sin() / (PI * x) };
                    let window = (FRAC_PI_2 * x / (reach as f32 + 1.0)).cos().powi(2);
                    samples[(first + k) as usize * channels + channel] * wave * window
                })
                .sum();
            out.push(sum);
        }
    }
    out
}

/// Of the loudest 0.4 seconds, in LUFS, as defined in ITU-R BS.1770.
pub fn loudness(samples: &[f32], channels: usize) -> f32 {
    let len = samples.len() / channels.max(1);
    let part = RATE as usize / 10;
    let mut energy = vec![0.0_f64; len.div_ceil(part).max(1)];
    for channel in 0..channels {
        let (mut head, mut high) = ([0.0_f64; 4], [0.0_f64; 4]);
        for i in 0..len {
            let x = f64::from(samples[i * channels + channel]);
            // The effect of a head, and what little is heard of deep sounds.
            let a = 1.535_124_859_586_97 * x - 2.691_696_189_406_38 * head[0]
                + 1.198_392_810_852_85 * head[1]
                + 1.690_659_293_182_41 * head[2]
                - 0.732_480_774_215_85 * head[3];
            head = [x, head[0], a, head[2]];
            let b = a - 2.0 * high[0] + high[1] + 1.990_047_454_833_98 * high[2] - 0.990_072_250_366_21 * high[3];
            high = [a, high[0], b, high[2]];
            energy[i / part] += b * b;
        }
    }
    let windows = (0..energy.len()).map(|i| energy[i..(i + 4).min(energy.len())].iter().sum::<f64>());
    // Both ears hear a sound with a single channel.
    let ears = if channels == 1 { 2.0 } else { 1.0 };
    let loudest = windows.fold(0.0, f64::max) * ears / (4 * part) as f64;
    (10.0 * (loudest + 1e-12).log10() - 0.691) as f32
}

/// Sounds of a kind, which players can turn up and down together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
pub enum Bus {
    #[default]
    Effects,
    Ambience,
    Music,
    /// The others make room for it.
    Voice,
    Interface,
}

impl Bus {
    pub const ALL: [Self; 5] = [Self::Effects, Self::Ambience, Self::Music, Self::Voice, Self::Interface];
}

/// How something sounds, and from how far away.
pub struct Sound {
    pub id: AssetId,
    pub name: String,
    pub layers: Vec<Layer>,
    pub bus: Bus,
    /// Not in one place, but around the listener.
    pub everywhere: bool,
    /// Up to this distance, in cm, it is as loud as it gets.
    pub near: f32,
    /// From this distance on nothing is left of it.
    pub far: f32,
    /// How much of it echoes, compared to other sounds.
    pub reverb: f32,
    /// What is in the way makes it dull.
    pub blocked: bool,
    /// A moment: a fanfare or a crash, not a room tone. Never saved or replayed.
    pub momentary: bool,
    /// So many of them can be heard at once. A new one takes the place of the oldest.
    pub limit: usize,
    /// What is heard instead on some surfaces.
    pub surfaces: BTreeMap<String, Arc<Sound>>,
}

impl fmt::Debug for Sound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sound({})", self.name)
    }
}

/// One of the things that are heard together.
pub struct Layer {
    /// One of them is picked every time.
    pub waves: Vec<Arc<Wave>>,
    /// Multiplied with the waves.
    pub gain: f32,
    /// Up to so many decibels louder or quieter.
    pub vary_volume: f32,
    /// How fast the waves are played.
    pub speed: f32,
    /// Up to so many semitones higher or lower.
    pub vary_pitch: f32,
    /// Seconds until it sets in.
    pub delay: f32,
    /// Starts again and again, after so many seconds of silence.
    pub every: Option<(f32, f32)>,
    /// How far from the sound's place it may be, in cm.
    pub around: f32,
    /// Only heard from this intensity on, with music for example.
    pub from: f32,
}

/// What a layer plays when it starts.
#[derive(Clone, Copy, Debug)]
pub struct Take {
    pub wave: usize,
    pub gain: f32,
    pub speed: f32,
    /// Three numbers from -1 to 1 for where it is heard.
    pub offset: [f32; 3],
    /// Seconds of silence before it.
    pub pause: f32,
}

impl Layer {
    pub fn new(waves: Vec<Arc<Wave>>, volume: f32) -> Self {
        Self {
            waves,
            gain: decibels(volume),
            vary_volume: 0.0,
            speed: 1.0,
            vary_pitch: 0.0,
            delay: 0.0,
            every: None,
            around: 0.0,
            from: 0.0,
        }
    }

    /// Never the same wave twice in a row, and each as often as the others.
    pub fn pick(&self, seed: u32, turn: u32) -> Take {
        let random = |what: u32| unit(hash(turn as i32, what as i32, seed));
        let wave = shuffled(self.waves.len(), seed, turn);
        let gain = self.gain * decibels((random(1) * 2.0 - 1.0) * self.vary_volume);
        let speed = self.speed * ((random(2) * 2.0 - 1.0) * self.vary_pitch / 12.0).exp2();
        let (shortest, longest) = self.every.unwrap_or_default();
        Take {
            wave,
            gain,
            speed,
            offset: [3, 4, 5].map(|what| random(what) * 2.0 - 1.0),
            pause: shortest + (longest - shortest) * random(6),
        }
    }

    fn is_endless(&self) -> bool {
        self.every.is_some() || self.waves.iter().any(|wave| wave.looped)
    }
}

/// Goes through all of `count` in a random order, then again in another one.
fn shuffled(count: usize, seed: u32, turn: u32) -> usize {
    let count = count as u32;
    if count <= 2 {
        return ((turn + (seed & 1)) % count.max(1)) as usize;
    }
    let order = |round: u32| -> Vec<u32> {
        let mut order: Vec<u32> = (0..count).collect();
        order.sort_by_key(|i| hash(*i as i32, round as i32, seed ^ 0x5AFE));
        order
    };
    let round = turn / count;
    let mut now = order(round);
    if round > 0 && order(round - 1)[count as usize - 1] == now[0] {
        now.swap(0, 1);
    }
    now[(turn % count) as usize] as usize
}

impl Sound {
    /// A wave without a file that says more about it.
    pub fn of_wave(wave: Arc<Wave>) -> Self {
        let name = wave.name.clone();
        Self::new(&name, vec![Layer::new(vec![wave], 0.0)])
    }

    pub fn new(name: &str, layers: Vec<Layer>) -> Self {
        Self {
            id: AssetId::new(),
            name: name.to_owned(),
            layers,
            bus: Bus::Effects,
            everywhere: false,
            near: 200.0,
            far: 5000.0,
            reverb: 1.0,
            blocked: true,
            momentary: false,
            limit: 16,
            surfaces: BTreeMap::new(),
        }
    }

    /// How it sounds on a surface.
    pub fn on(self: Arc<Self>, surface: &str) -> Arc<Self> {
        self.surfaces.get(surface).cloned().unwrap_or(self)
    }

    /// Seconds until the last of it is over at normal speed. None if it goes
    /// on forever.
    pub fn length(&self) -> Option<f32> {
        if self.layers.iter().any(Layer::is_endless) {
            return None;
        }
        let longest = |layer: &Layer| layer.waves.iter().map(|wave| wave.seconds()).fold(0.0, f32::max);
        let slowest = |layer: &Layer| layer.speed * (-layer.vary_pitch / 12.0).exp2();
        Some(self.layers.iter().map(|layer| layer.delay + longest(layer) / slowest(layer)).fold(0.0, f32::max))
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SoundText {
    pub waves: Vec<String>,
    /// So many takes of every formula, which can read `variant`.
    pub variants: u32,
    /// In decibels. 10 less sounds half as loud.
    pub volume: f32,
    pub vary_volume: f32,
    /// In semitones.
    pub pitch: f32,
    pub vary_pitch: f32,
    pub layers: Vec<LayerText>,
    pub bus: Bus,
    pub everywhere: bool,
    pub near: f32,
    pub far: f32,
    pub reverb: f32,
    pub blocked: bool,
    /// A moment: a fanfare or a crash, never saved or replayed.
    pub momentary: bool,
    pub limit: usize,
    /// Other files for some surfaces, by the `surface` of their materials.
    pub surfaces: BTreeMap<String, String>,
}

impl Default for SoundText {
    fn default() -> Self {
        Self {
            waves: Vec::new(),
            variants: 1,
            volume: 0.0,
            vary_volume: 0.0,
            pitch: 0.0,
            vary_pitch: 0.0,
            layers: Vec::new(),
            bus: Bus::Effects,
            everywhere: false,
            near: 200.0,
            far: 5000.0,
            reverb: 1.0,
            blocked: true,
            momentary: false,
            limit: 16,
            surfaces: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LayerText {
    pub waves: Vec<String>,
    pub variants: u32,
    pub volume: f32,
    pub vary_volume: f32,
    pub pitch: f32,
    pub vary_pitch: f32,
    pub delay: f32,
    pub every: Option<(f32, f32)>,
    pub around: f32,
    pub from: f32,
}

impl Default for LayerText {
    fn default() -> Self {
        Self {
            waves: Vec::new(),
            variants: 1,
            volume: 0.0,
            vary_volume: 0.0,
            pitch: 0.0,
            vary_pitch: 0.0,
            delay: 0.0,
            every: None,
            around: 0.0,
            from: 0.0,
        }
    }
}

impl SoundText {
    /// `wave` loads a variant of a wave, `sound` another file like this one.
    pub fn build(
        self,
        name: &str,
        wave: impl Fn(&str, u32) -> Result<Arc<Wave>, String>,
        sound: impl Fn(&str) -> Result<Arc<Sound>, String>,
    ) -> Result<Sound, String> {
        let mut parts = self.layers.clone();
        if !self.waves.is_empty() {
            parts.insert(
                0,
                LayerText {
                    waves: self.waves.clone(),
                    variants: self.variants,
                    vary_volume: self.vary_volume,
                    vary_pitch: self.vary_pitch,
                    ..Default::default()
                },
            );
        }
        if parts.is_empty() {
            return Err("nothing to hear: neither waves nor layers are given".to_owned());
        }
        if self.near <= 0.0 || self.far <= self.near {
            return Err(format!("far ({}) has to be more than near ({}), and near more than 0", self.far, self.near));
        }
        let mut layers = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            let mut waves = Vec::new();
            for file in &part.waves {
                // Takes of a recording would all be the same.
                let takes = if file.ends_with(".txt") { part.variants.max(1) } else { 1 };
                for variant in 0..takes {
                    waves.push(wave(file, variant)?);
                }
            }
            if waves.is_empty() {
                return Err(format!("layer {i} has no waves"));
            }
            if part.every.is_some_and(|(shortest, longest)| shortest < 0.0 || longest < shortest) {
                return Err(format!("layer {i}: every takes the shortest and the longest pause in seconds"));
            }
            layers.push(Layer {
                waves,
                gain: decibels(self.volume + part.volume),
                vary_volume: part.vary_volume,
                speed: ((self.pitch + part.pitch) / 12.0).exp2(),
                vary_pitch: part.vary_pitch,
                delay: part.delay.max(0.0),
                every: part.every,
                around: part.around,
                from: part.from,
            });
        }
        Ok(Sound {
            bus: self.bus,
            everywhere: self.everywhere,
            near: self.near,
            far: self.far,
            reverb: self.reverb.max(0.0),
            blocked: self.blocked,
            momentary: self.momentary,
            limit: self.limit.max(1),
            surfaces: self
                .surfaces
                .iter()
                .map(|(surface, file)| Ok((surface.clone(), sound(file)?)))
                .collect::<Result<_, String>>()?,
            ..Sound::new(name, layers)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Assets;

    fn wave(text: &str) -> Wave {
        Wave::from_formulas("test.txt", text, Note::default()).unwrap()
    }

    /// Waves per second, counted where they go up through zero.
    fn pitch(wave: &Wave) -> f32 {
        let ups = (1..wave.len() as i64).filter(|i| wave.at(i - 1)[0] < 0.0 && wave.at(*i)[0] >= 0.0).count();
        ups as f32 / wave.seconds()
    }

    /// A WAV file with one channel of 16 bit numbers.
    fn wav(rate: u32, samples: &[i16]) -> Vec<u8> {
        let bytes = samples.len() as u32 * 2;
        let mut file = b"RIFF".to_vec();
        file.extend((36 + bytes).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16_u32.to_le_bytes());
        for number in [1_u16, 1] {
            file.extend(number.to_le_bytes());
        }
        file.extend(rate.to_le_bytes());
        file.extend((rate * 2).to_le_bytes());
        for number in [2_u16, 16] {
            file.extend(number.to_le_bytes());
        }
        file.extend(b"data");
        file.extend(bytes.to_le_bytes());
        samples.iter().for_each(|x| file.extend(x.to_le_bytes()));
        file
    }

    #[test]
    fn formulas_become_waves() {
        let tone = wave("length = 0.5\nsound = sine(440) * 0.1");
        assert_eq!((tone.channels, tone.len(), tone.looped), (1, 24_000, false));
        assert!((pitch(&tone) - 440.0).abs() < 5.0, "{}", pitch(&tone));
        let sides = wave("left = sine(100)\nright = sine(200)");
        assert_eq!(sides.channels, 2);
        assert_ne!(sides.at(100)[0], sides.at(100)[1]);
        let error = Wave::from_formulas("a.txt", "tone = sine(440)", Note::default()).unwrap_err();
        assert_eq!(error, "nothing to hear: no line starts with sound, or left and right");
        let note = Note { pitch: 220.0, hold: Some(1.0), ..Note::default() };
        let played = Wave::from_formulas("a.txt", "release = 0.25\nsound = sine(pitch)", note).unwrap();
        assert!((played.seconds() - 1.25).abs() < 1e-3 && (pitch(&played) - 220.0).abs() < 3.0);
    }

    #[test]
    fn all_waves_are_equally_loud() {
        let level = |wave: &Wave| {
            let samples: Vec<f32> = (0..wave.len() as i64).map(|i| wave.at(i)[0] * wave.gain).collect();
            loudness(&samples, 1)
        };
        for text in ["sound = sine(1000) * 0.01", "sound = sine(1000) * 5", "sound = white(1) * 0.3"] {
            assert!((level(&wave(text)) - NORMAL).abs() < 0.2, "{text}: {}", level(&wave(text)));
        }
        // A tone of 1000 hertz in one ear has the loudness of its strength.
        let tone: Vec<f32> =
            (0..RATE).flat_map(|i| [(i as f32 * 1000.0 / RATE as f32 * 2.0 * PI).sin(), 0.0]).collect();
        assert!((loudness(&tone, 2) + 3.0).abs() < 0.1, "{}", loudness(&tone, 2));
    }

    #[test]
    fn loops_have_no_seam() {
        let hum = wave("length = 1\nloop = 1\nsound = lowpass(white(3), 200, 0.7)");
        let step = |i: i64| (hum.at(i + 1)[0] - hum.at(i)[0]).abs();
        let usual = (1000..2000).map(step).fold(0.0, f32::max);
        let len = hum.len() as i64;
        assert!(step(len - 1) <= usual * 1.5, "{} at the seam, {usual} elsewhere", step(len - 1));
        assert_eq!(hum.at(len + 5), hum.at(5));
    }

    #[test]
    fn reads_recordings_of_any_rate() {
        let tone = |rate: u32| -> Vec<i16> {
            (0..rate).map(|i| ((i as f32 * 500.0 / rate as f32 * 2.0 * PI).sin() * 9000.0) as i16).collect()
        };
        for rate in [22_050, 44_100, 48_000, 96_000] {
            let wave = Wave::decode("a.wav", &wav(rate, &tone(rate)), false).unwrap();
            assert!((wave.seconds() - 1.0).abs() < 0.01, "{rate}: {}", wave.seconds());
            assert!((pitch(&wave) - 500.0).abs() < 3.0, "{rate}: {}", pitch(&wave));
        }
        let error = Wave::decode("a.ogg", b"nonsense", false).unwrap_err();
        assert!(error.starts_with("cannot be read as a sound"), "{error}");
    }

    #[test]
    fn a_file_says_how_waves_are_heard() {
        let assets = Assets::from_texts(&[
            ("sounds/step.txt", "length = 0.1\nsound = white(variant) * decay(0.05)"),
            ("sounds/step.ron", r#"(waves: ["sounds/step.txt"], variants: 4, volume: -6, vary_pitch: 2, far: 900)"#),
            ("sounds/none.ron", "(volume: 3)"),
            ("sounds/hum.txt", "loop = 1\nsound = sine(50)"),
        ]);
        let step = assets.sound("sounds/step.ron").unwrap();
        assert_eq!((step.layers[0].waves.len(), step.far), (4, 900.0));
        assert!((step.layers[0].gain - 0.5).abs() < 0.01);
        assert!((0.1..0.13).contains(&step.length().unwrap()));
        assert_eq!(assets.sound("sounds/hum.txt").unwrap().length(), None, "it never ends");
        let error = assets.sound("sounds/none.ron").err().unwrap();
        assert!(error.ends_with("nothing to hear: neither waves nor layers are given"), "{error}");
        let error = assets.sound("sounds/stp.txt").err().unwrap();
        assert!(
            error.ends_with("there is no sounds/stp.txt; sounds has hum.txt, none.ron, step.ron, step.txt"),
            "{error}"
        );
    }

    #[test]
    fn takes_change_without_repeating() {
        for count in 2..6 {
            let picks: Vec<usize> = (0..200).map(|turn| shuffled(count, 9, turn)).collect();
            assert!(picks.windows(2).all(|pair| pair[0] != pair[1]), "{count}: {picks:?}");
            assert!((0..count).all(|i| picks.iter().filter(|p| **p == i).count() >= 200 / count - 2));
        }
    }
}
