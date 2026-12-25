use std::{collections::HashMap, sync::Arc};

use ferrum_asset::{
    Room,
    reverb::Reverb,
    sound::{Bus, RATE, Take},
};
use ferrum_core::{Quat, Vec3};

use crate::{
    Listener, SoundInstance, SoundScene, Volumes,
    ears::{Aim, Ears, SPEED_OF_SOUND},
};

/// Everything is worked out for so many samples at a time.
const BLOCK: usize = 128;
const BLOCK_SECONDS: f32 = BLOCK as f32 / RATE as f32;
/// So many sources are mixed. The quietest of the others go on unheard.
const MOST: usize = 64;
/// Below this, nobody hears anything.
const SILENCE: f32 = 1e-5;
/// Things that jump further than this at once, in cm, have not flown there.
const JUMP: f32 = 1000.0;
/// Seconds until a layer has come in or gone.
const LAYER_FADE: f32 = 2.0;
/// The loudest there may be.
const CEILING: f32 = 0.95;

/// Share of the way to go per block, to be nearly there after some seconds.
fn glide(seconds: f32) -> f32 {
    1.0 - (-3.0 * BLOCK_SECONDS / seconds).exp()
}

/// Turns descriptions into waves.
pub struct Mixer {
    voices: Vec<Voice>,
    listener: Listener,
    target: Listener,
    room: Room,
    target_room: Room,
    volumes: Volumes,
    /// What the volumes come down to, for each bus.
    levels: [f32; Bus::ALL.len()],
    paused: bool,
    reverb: Reverb,
    /// Music makes room while somebody speaks.
    ducked: f32,
    limiter: Limiter,
    /// Finished samples that nobody has asked for yet.
    ready: Vec<[f32; 2]>,
    has_begun: bool,
}

struct Voice {
    instance: SoundInstance,
    layers: Vec<Playing>,
    /// From 0 to 1 at the start and back at the end.
    fade: f32,
    is_leaving: bool,
}

/// One layer of a sound.
struct Playing {
    take: Take,
    turn: u32,
    /// In samples of the wave. Below zero while it waits.
    at: f64,
    /// How much of the layer is heard, by the intensity.
    level: f32,
    /// Smoothed, so that nothing jumps when the game moves on.
    location: Option<Vec3>,
    /// Where it started, for sounds around the listener.
    origin: Vec3,
    /// Speed of growing distance, in cm per second.
    away: f32,
    ears: Ears,
    is_over: bool,
}

/// Something that can be heard right now.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub name: String,
    /// Compared to the same sound close by.
    pub decibels: f32,
    /// Metres. None if it comes from everywhere.
    pub distance: Option<f32>,
}

impl Default for Mixer {
    fn default() -> Self {
        Self {
            voices: Vec::new(),
            listener: Listener::default(),
            target: Listener::default(),
            room: Room::NONE,
            target_room: Room::NONE,
            volumes: Volumes::default(),
            levels: [0.0; Bus::ALL.len()],
            paused: false,
            reverb: Reverb::new(RATE),
            ducked: 0.0,
            limiter: Limiter::default(),
            ready: Vec::new(),
            has_begun: false,
        }
    }
}

impl Mixer {
    /// Takes in how things are now.
    pub fn update(&mut self, scene: SoundScene) {
        self.target = scene.listener;
        self.target_room = scene.room;
        self.volumes = scene.volumes;
        self.paused = scene.paused;
        if !std::mem::replace(&mut self.has_begun, true) {
            (self.listener, self.room) = (scene.listener, scene.room);
            self.levels = Bus::ALL.map(|bus| scene.volumes.of(bus));
        }
        let mut sounds: HashMap<u64, SoundInstance> = scene.sounds.into_iter().map(|sound| (sound.id, sound)).collect();
        self.voices.retain_mut(|voice| match sounds.remove(&voice.instance.id) {
            Some(now) if Arc::ptr_eq(&now.sound, &voice.instance.sound) => {
                voice.instance = now;
                voice.is_leaving = false;
                true
            }
            // Its file has changed, so it starts over.
            Some(now) => {
                *voice = Voice::new(now);
                true
            }
            None => {
                voice.is_leaving = true;
                !voice.is_over()
            }
        });
        let mut new: Vec<_> = sounds.into_values().collect();
        new.sort_by_key(|sound| sound.id);
        self.voices.extend(new.into_iter().map(Voice::new));
    }

    /// Fills `out` with what is heard next, 48,000 times a second for both ears.
    pub fn render(&mut self, mut out: &mut [[f32; 2]]) {
        while !out.is_empty() {
            if self.ready.is_empty() {
                let block = self.block();
                self.ready.extend(block.iter().rev());
            }
            let count = out.len().min(self.ready.len());
            let (now, later) = out.split_at_mut(count);
            now.iter_mut().for_each(|moment| *moment = self.ready.pop().unwrap_or_default());
            out = later;
        }
    }

    /// Everything that can be heard, the loudest first.
    pub fn heard(&self) -> Vec<Heard> {
        let mut heard = Vec::new();
        for voice in &self.voices {
            let layers = || voice.layers.iter().filter(|playing| !playing.is_over && playing.ears.gain() > 0.0);
            // Layers add up like different voices in a choir do.
            let power: f32 = layers().map(|playing| playing.ears.gain().powi(2)).sum();
            if power.sqrt() < SILENCE {
                continue;
            }
            let places = layers().filter_map(|playing| playing.location);
            let distances = places.map(|at| at.distance(self.listener.location) / 100.0);
            heard.push(Heard {
                name: voice.instance.sound.name.clone(),
                decibels: 10.0 * power.log10(),
                distance: distances.min_by(f32::total_cmp),
            });
        }
        heard.sort_by(|a, b| b.decibels.total_cmp(&a.decibels).then_with(|| a.name.cmp(&b.name)));
        heard
    }

    fn block(&mut self) -> [[f32; 2]; BLOCK] {
        self.glide();
        self.voices.retain_mut(|voice| voice.advance(self.paused));

        // First where everything is and how loud, then what is worth mixing.
        let mut sources: Vec<(f32, usize, usize, Option<Aim>)> = Vec::new();
        for (v, voice) in self.voices.iter_mut().enumerate() {
            let level = self.levels[voice.instance.sound.bus as usize];
            for l in 0..voice.layers.len() {
                if voice.layers[l].is_over {
                    continue;
                }
                let aim = voice.aim(l, &self.listener, self.volumes.headphones);
                let loudness = aim.map_or(0.0, |aim| aim.gain[0].max(aim.gain[1]) + aim.echo * self.room.level);
                sources.push((loudness * voice.volume(&voice.layers[l]) * level, v, l, aim));
            }
        }
        sources.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));

        let mut buses = [[[0.0_f32; 2]; BLOCK]; Bus::ALL.len()];
        let mut echoing = [0.0_f32; BLOCK];
        for (i, (loudness, v, l, aim)) in sources.into_iter().enumerate() {
            let voice = &mut self.voices[v];
            let bus = voice.instance.sound.bus as usize;
            match aim {
                Some(aim) if i < MOST && loudness > SILENCE => {
                    let mut echo = [0.0; BLOCK];
                    voice.play(l, aim, &mut buses[bus], &mut echo);
                    let level = self.levels[bus];
                    echoing.iter_mut().zip(echo).for_each(|(sum, x)| *sum += x * level);
                }
                _ => voice.skip(l),
            }
        }

        let speaking = buses[Bus::Voice as usize].iter().flatten().map(|x| x * x).sum::<f32>() / BLOCK as f32;
        let duck = f32::from(speaking > 1e-4);
        self.ducked += (duck - self.ducked) * glide(if duck > self.ducked { 0.15 } else { 1.2 });
        let mut out = [[0.0; 2]; BLOCK];
        for (i, bus) in Bus::ALL.into_iter().enumerate() {
            let before = self.levels[i];
            self.levels[i] += (self.volumes.of(bus) - before) * glide(0.1);
            let room = if matches!(bus, Bus::Music | Bus::Ambience) { 1.0 - 0.65 * self.ducked } else { 1.0 };
            for (t, (sum, moment)) in out.iter_mut().zip(&buses[i]).enumerate() {
                let level = (before + (self.levels[i] - before) * t as f32 / BLOCK as f32) * room;
                (sum[0], sum[1]) = (sum[0] + moment[0] * level, sum[1] + moment[1] * level);
            }
        }
        for (sum, x) in out.iter_mut().zip(echoing) {
            let echo = self.reverb.process([x, x]);
            (sum[0], sum[1]) = (sum[0] + echo[0], sum[1] + echo[1]);
        }
        self.limiter.process(out)
    }

    /// The game describes 60 moments a second or fewer. In between, everything
    /// moves evenly.
    fn glide(&mut self) {
        let share = glide(0.06);
        let ears = self.listener.location;
        let jumped = ears.distance(self.target.location) > JUMP;
        if jumped {
            self.listener = self.target;
        }
        let way = self.target.location - self.listener.location;
        self.listener.location += way * share;
        self.listener.rotation = self.listener.rotation.slerp(self.target.rotation, share);
        for voice in &mut self.voices {
            let place = voice.instance.location;
            for playing in &mut voice.layers {
                let Some(at) = playing.location else { continue };
                let goal = place + playing.origin;
                let new = match voice.instance.sound.everywhere {
                    true => at,
                    false if at.distance(goal) < JUMP => at + (goal - at) * share,
                    false => goal,
                };
                // Waves get longer behind a car and shorter in front of it.
                let away = (new.distance(self.listener.location) - at.distance(ears)) / BLOCK_SECONDS;
                let has_jumped = jumped || at.distance(goal) >= JUMP;
                playing.away = if has_jumped { 0.0 } else { playing.away + (away - playing.away) * glide(0.1) };
                playing.location = Some(new);
            }
        }
        self.room = self.room.mix(self.target_room, glide(0.8));
        self.reverb.set(self.room);
    }
}

impl Voice {
    fn new(instance: SoundInstance) -> Self {
        let layers = &instance.sound.layers;
        let layers = layers.iter().map(|layer| {
            let take = layer.pick(instance.seed, 0);
            // What starts again and again does not start with everything else.
            let wait = if layer.every.is_some() { take.pause } else { 0.0 } + layer.delay;
            Playing {
                take,
                turn: 0,
                at: -f64::from(wait) * f64::from(RATE),
                level: f32::from(instance.intensity >= layer.from),
                location: None,
                origin: Vec3::from(take.offset) * layer.around,
                away: 0.0,
                ears: Ears::new(),
                is_over: false,
            }
        });
        Self { layers: layers.collect(), fade: 0.0, is_leaving: false, instance }
    }

    fn is_over(&self) -> bool {
        (self.is_leaving && self.fade <= 0.0) || self.layers.iter().all(|playing| playing.is_over)
    }

    /// Of a layer, not counting how far away it is.
    fn volume(&self, playing: &Playing) -> f32 {
        // Loudness goes with the square, and so does a pleasant fade.
        self.fade * self.fade * playing.level * self.instance.volume * playing.take.gain
    }

    /// False once it can be forgotten.
    fn advance(&mut self, paused: bool) -> bool {
        let sound = &self.instance.sound;
        let is_held = paused && !matches!(sound.bus, Bus::Music | Bus::Interface);
        let goal = f32::from(!self.is_leaving && !is_held);
        // Even the shortest fade takes a few blocks, which hides the edge.
        let fade = if is_held { 0.05 } else { self.instance.fade };
        let sudden = !self.is_leaving && self.instance.fade <= 0.0 && !is_held;
        let step = if sudden { 1.0 } else { BLOCK_SECONDS / fade.max(0.03) };
        self.fade += (goal - self.fade).clamp(-step, step);
        for (playing, layer) in self.layers.iter_mut().zip(&sound.layers) {
            let goal = f32::from(self.instance.intensity >= layer.from);
            playing.level += (goal - playing.level).clamp(-BLOCK_SECONDS / LAYER_FADE, BLOCK_SECONDS / LAYER_FADE);
        }
        !(self.is_leaving && self.is_over())
    }

    /// How both ears hear a layer. None while it waits.
    fn aim(&mut self, layer: usize, listener: &Listener, headphones: bool) -> Option<Aim> {
        let sound = self.instance.sound.clone();
        let playing = &mut self.layers[layer];
        if playing.at + f64::from(playing.take.speed) * (BLOCK as f64) < 0.0 {
            return None;
        }
        let has_place = !sound.everywhere || sound.layers[layer].around > 0.0;
        if !has_place {
            return Some(Aim::everywhere(1.0));
        }
        let start = if sound.everywhere { listener.location } else { self.instance.location };
        let location = *playing.location.get_or_insert(start + playing.origin);
        let offset = location - listener.location;
        let blocked = if sound.blocked { self.instance.blocked.clamp(0.0, 1.0) } else { 0.0 };
        Some(Aim::at(&sound, offset, listener.rotation, blocked, headphones))
    }

    fn speed(&self, playing: &Playing) -> f64 {
        let sound = SPEED_OF_SOUND * 100.0;
        let shift = sound / (sound + playing.away.clamp(-0.4 * sound, 0.4 * sound));
        f64::from((self.instance.pitch * playing.take.speed * shift).clamp(0.05, 8.0))
    }

    /// Moves on without being heard.
    fn skip(&mut self, layer: usize) {
        let speed = self.speed(&self.layers[layer]);
        let playing = &mut self.layers[layer];
        playing.ears.forget();
        if self.fade > 0.0 {
            playing.at += speed * BLOCK as f64;
        }
        self.finish(layer);
    }

    fn play(&mut self, layer: usize, aim: Aim, out: &mut [[f32; 2]; BLOCK], echo: &mut [f32; BLOCK]) {
        let speed = self.speed(&self.layers[layer]);
        let volume = self.volume(&self.layers[layer]);
        let sound = self.instance.sound.clone();
        let playing = &mut self.layers[layer];
        let wave = &sound.layers[layer].waves[playing.take.wave];
        let mut sides = [[0.0_f32; 2]; BLOCK];
        for (i, moment) in sides.iter_mut().enumerate() {
            let at = playing.at + speed * i as f64;
            let first = at.floor();
            let t = (at - first) as f32;
            let first = first as i64;
            if first < -2 {
                continue;
            }
            let [a, b, c, d] = [-1, 0, 1, 2].map(|k| wave.at(first + k));
            for side in 0..2 {
                // A curve through four samples, after Catmull and Rom.
                let (a, b, c, d) = (a[side], b[side], c[side], d[side]);
                let bend = 2.0 * a - 5.0 * b + 4.0 * c - d + (3.0 * (b - c) + d - a) * t;
                moment[side] = (b + 0.5 * t * (c - a + t * bend)) * wave.gain;
            }
        }
        playing.at += speed * BLOCK as f64;
        let has_place = !sound.everywhere || sound.layers[layer].around > 0.0;
        if has_place {
            let mono = sides.map(|[left, right]| (left + right) * 0.5);
            playing.ears.listen(&mono, aim.louder(volume), out, echo);
        } else {
            // Straight into both ears.
            let before = if playing.ears.gain() > 0.0 { playing.ears.gain() } else { volume };
            playing.ears.listen(&[], Aim::everywhere(volume), &mut [], &mut []);
            for (i, (out, moment)) in out.iter_mut().zip(sides).enumerate() {
                let volume = before + (volume - before) * i as f32 / BLOCK as f32;
                (out[0], out[1]) = (out[0] + moment[0] * volume, out[1] + moment[1] * volume);
            }
        }
        self.finish(layer);
    }

    /// Looks whether the wave has ended, and starts the next if there is one.
    fn finish(&mut self, layer: usize) {
        let playing = &mut self.layers[layer];
        let description = &self.instance.sound.layers[layer];
        let wave = &description.waves[playing.take.wave];
        if wave.looped || playing.at < wave.len() as f64 + 64.0 {
            return;
        }
        if description.every.is_some() {
            playing.turn += 1;
            playing.take = description.pick(self.instance.seed, playing.turn);
            playing.at = -f64::from(playing.take.pause) * f64::from(RATE);
            playing.origin = Vec3::from(playing.take.offset) * description.around;
            playing.location = None;
            playing.ears = Ears::new();
        } else {
            playing.is_over = true;
        }
    }
}

/// Turns everything down in time before it gets too loud.
struct Limiter {
    waiting: [[f32; 2]; BLOCK],
    gain: f32,
}

impl Default for Limiter {
    fn default() -> Self {
        Self { waiting: [[0.0; 2]; BLOCK], gain: 1.0 }
    }
}

impl Limiter {
    /// Returns the block before.
    fn process(&mut self, next: [[f32; 2]; BLOCK]) -> [[f32; 2]; BLOCK] {
        let allowed = |block: &[[f32; 2]; BLOCK]| {
            let peak = block.iter().flatten().fold(0.0_f32, |peak, x| peak.max(x.abs()));
            if peak > CEILING { CEILING / peak } else { 1.0 }
        };
        let before = self.gain;
        let recovered = before + (1.0 - before) * glide(0.4);
        self.gain = recovered.min(allowed(&self.waiting)).min(allowed(&next));
        let mut out = std::mem::replace(&mut self.waiting, next);
        for (i, moment) in out.iter_mut().enumerate() {
            let gain = before + (self.gain - before) * (i + 1) as f32 / BLOCK as f32;
            *moment = moment.map(|x| x * gain);
        }
        out
    }
}

impl Listener {
    pub fn new(location: Vec3, rotation: Quat) -> Self {
        Self { location, rotation }
    }
}

#[cfg(test)]
mod tests {
    use ferrum_asset::{Assets, sound::loudness};
    use ferrum_core::vec3;

    use super::*;

    fn assets() -> Assets {
        Assets::from_texts(&[
            ("tone.txt", "length = 4\nsound = sine(400)"),
            ("high.txt", "loop = 1\nsound = sine(6000)"),
            ("hiss.txt", "loop = 1\nlength = 2\nsound = white(1)"),
            ("click.txt", "length = 0.05\nsound = sine(800) * decay(0.05)"),
            ("music.ron", r#"(waves: ["tone.txt"], bus: Music, everywhere: true)"#),
            ("speech.ron", r#"(waves: ["hiss.txt"], bus: Voice, everywhere: true)"#),
            ("stems.ron", r#"(everywhere: true, layers: [(waves: ["hiss.txt"]), (waves: ["high.txt"], from: 0.5)])"#),
            ("birds.ron", r#"(layers: [(waves: ["click.txt"], every: (0.1, 0.3), around: 500)])"#),
        ])
    }

    fn scene(assets: &Assets, sounds: &[(&str, Vec3)]) -> SoundScene {
        let instance = |(i, (name, at)): (usize, &(&str, Vec3))| {
            SoundInstance::new(i as u64 + 1, assets.sound(name).unwrap(), *at)
        };
        SoundScene { sounds: sounds.iter().enumerate().map(instance).collect(), ..Default::default() }
    }

    fn seconds(mixer: &mut Mixer, seconds: f32) -> Vec<[f32; 2]> {
        let mut out = vec![[0.0; 2]; (seconds * RATE as f32) as usize];
        mixer.render(&mut out);
        out
    }

    fn level(sound: &[[f32; 2]], ear: usize) -> f32 {
        loudness(&sound.iter().map(|moment| moment[ear]).collect::<Vec<_>>(), 1)
    }

    /// Plays a scene and returns the loudness in both ears.
    fn listen(scene: SoundScene) -> [f32; 2] {
        let mut mixer = Mixer::default();
        mixer.update(scene);
        let sound = seconds(&mut mixer, 1.0);
        [0, 1].map(|ear| level(&sound[RATE as usize / 4..], ear))
    }

    #[test]
    fn a_sound_on_the_right_is_louder_and_earlier_on_the_right() {
        let assets = assets();
        let beside = scene(&assets, &[("hiss.txt", vec3(0.0, 300.0, 0.0))]);
        let [left, right] = listen(beside.clone());
        assert!(right > left + 6.0, "{left} and {right}");
        let ahead = listen(scene(&assets, &[("hiss.txt", vec3(300.0, 0.0, 0.0))]));
        assert!((ahead[0] - ahead[1]).abs() < 0.1, "{ahead:?}");
        // Turned to the right, one has it ahead.
        let mut turned = beside;
        turned.listener.rotation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let turned = listen(turned);
        assert!((turned[0] - turned[1]).abs() < 0.1, "{turned:?}");

        let mut mixer = Mixer::default();
        mixer.update(scene(&assets, &[("click.txt", vec3(0.0, 300.0, 0.0))]));
        let sound = seconds(&mut mixer, 0.1);
        let first = |ear: usize| sound.iter().position(|moment| moment[ear].abs() > 0.01).unwrap() as f32 / 48.0;
        assert!((0.4..0.9).contains(&(first(0) - first(1))), "{} ms later", first(0) - first(1));
    }

    #[test]
    fn distance_and_walls_make_quieter_and_duller() {
        let assets = assets();
        let at = |name: &str, x: f32, blocked: f32| {
            let mut scene = scene(&assets, &[(name, vec3(x, 0.0, 0.0))]);
            scene.sounds[0].blocked = blocked;
            listen(scene)[0]
        };
        let (near, twice) = (at("tone.txt", 200.0, 0.0), at("tone.txt", 400.0, 0.0));
        assert!((near - twice - 6.0).abs() < 0.3, "half the pressure at twice the distance: {near}, {twice}");
        assert!(at("tone.txt", 6000.0, 0.0) < -100.0, "nothing is left beyond `far`");
        let (low, high) = (at("tone.txt", 300.0, 1.0), at("high.txt", 300.0, 1.0));
        let lost = [at("tone.txt", 300.0, 0.0) - low, at("high.txt", 300.0, 0.0) - high];
        assert!(lost[0] < 15.0 && lost[1] > lost[0] + 15.0, "a wall takes {lost:?} decibels");
    }

    #[test]
    fn sounds_start_once_and_fade_when_they_are_gone() {
        let assets = assets();
        let mut mixer = Mixer::default();
        let click = scene(&assets, &[("click.txt", Vec3::ZERO)]);
        let loudest = |sound: &[[f32; 2]]| sound.iter().flatten().fold(0.0_f32, |peak, x| peak.max(x.abs()));
        mixer.update(click.clone());
        assert!(loudest(&seconds(&mut mixer, 0.3)) > 0.01);
        mixer.update(click);
        assert!(loudest(&seconds(&mut mixer, 0.3)) < 1e-4, "a finished sound stays finished");

        let mut hum = scene(&assets, &[("tone.txt", Vec3::ZERO)]);
        hum.sounds[0].fade = 0.2;
        mixer.update(hum);
        let start = seconds(&mut mixer, 0.4);
        assert!(loudest(&start[..960]) < 0.2 * loudest(&start[14_400..]), "it fades in");
        mixer.update(SoundScene::default());
        let end = seconds(&mut mixer, 0.4);
        assert!(loudest(&end[..2400]) > 0.3 * loudest(&start) && loudest(&end[14_400..]) < 1e-4, "and out");
        assert!(mixer.voices.is_empty() && mixer.heard().is_empty());
        let jumps = end.windows(2).map(|pair| (pair[0][0] - pair[1][0]).abs()).fold(0.0, f32::max);
        assert!(jumps < 0.1 * loudest(&start), "without a click: {jumps}");
    }

    #[test]
    fn it_never_gets_too_loud_and_is_always_the_same() {
        let assets = assets();
        let all: Vec<_> = (0..200).map(|i| (["hiss.txt", "tone.txt"][i % 2], vec3(i as f32, 0.0, 0.0))).collect();
        let run = || {
            let mut mixer = Mixer::default();
            mixer.update(scene(&assets, &all));
            seconds(&mut mixer, 0.5)
        };
        let sound = run();
        assert!(sound.iter().flatten().all(|x| x.abs() <= 1.0));
        assert!(level(&sound, 0) > -12.0);
        assert_eq!(sound, run());
    }

    #[test]
    fn music_makes_room_for_speech_and_follows_the_intensity() {
        let assets = assets();
        let mut mixer = Mixer::default();
        mixer.update(scene(&assets, &[("music.ron", Vec3::ZERO)]));
        seconds(&mut mixer, 0.5);
        mixer.update(scene(&assets, &[("music.ron", Vec3::ZERO), ("speech.ron", Vec3::ZERO)]));
        seconds(&mut mixer, 0.5);
        assert!(mixer.ducked > 0.9);

        // Turns only the high layer of the sound on.
        let high = |sound: &[[f32; 2]]| {
            let turn = std::f32::consts::TAU * 6000.0 / RATE as f32;
            let sums = sound.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, x)| {
                (a + x[0] * (turn * i as f32).cos(), b + x[0] * (turn * i as f32).sin())
            });
            sums.0.hypot(sums.1) / sound.len() as f32
        };
        let mut mixer = Mixer::default();
        let mut stems = scene(&assets, &[("stems.ron", Vec3::ZERO)]);
        stems.sounds[0].intensity = 0.2;
        mixer.update(stems.clone());
        let calm = high(&seconds(&mut mixer, 1.0));
        stems.sounds[0].intensity = 0.7;
        mixer.update(stems);
        seconds(&mut mixer, 2.0);
        let exciting = high(&seconds(&mut mixer, 1.0));
        assert!(exciting > 10.0 * calm, "{calm} and {exciting}");
    }

    #[test]
    fn some_sounds_come_again_and_again_from_other_places() {
        let assets = assets();
        let mut mixer = Mixer::default();
        mixer.update(scene(&assets, &[("birds.ron", Vec3::ZERO)]));
        let mut starts = 0;
        let mut quiet = true;
        let mut sides = [0; 2];
        for block in seconds(&mut mixer, 5.0).chunks(480) {
            let peak = [0, 1].map(|ear| block.iter().map(|x| x[ear].abs()).fold(0.0, f32::max));
            let is_quiet = peak[0].max(peak[1]) < 1e-3;
            if quiet && !is_quiet {
                starts += 1;
                sides[usize::from(peak[1] > peak[0])] += 1;
            }
            quiet = is_quiet;
        }
        assert!((14..40).contains(&starts), "{starts} birds");
        assert!(sides[0] > 2 && sides[1] > 2, "{sides:?} on the left and on the right");
    }

    #[test]
    fn things_that_come_closer_sound_higher() {
        let assets = assets();
        let pitch = |speed: f32| {
            let mut mixer = Mixer::default();
            let mut sound = Vec::new();
            for frame in 0..60 {
                let x = 3000.0 + speed * frame as f32 / 60.0;
                mixer.update(scene(&assets, &[("tone.txt", vec3(x, 0.0, 0.0))]));
                sound.extend(seconds(&mut mixer, 1.0 / 60.0));
            }
            let sound = &sound[sound.len() / 2..];
            let ups = sound.windows(2).filter(|pair| pair[0][0] < 0.0 && pair[1][0] >= 0.0).count();
            ups as f32 * 2.0
        };
        // 20 metres per second are 6 percent of the speed of sound.
        assert!((pitch(0.0) - 400.0).abs() < 4.0, "{}", pitch(0.0));
        assert!((pitch(-2000.0) - 425.0).abs() < 8.0, "{}", pitch(-2000.0));
        assert!((pitch(2000.0) - 378.0).abs() < 8.0, "{}", pitch(2000.0));
    }
}
