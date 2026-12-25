//! Fire, smoke, sparks, dust: many small things that live for a moment.
//!
//! An effect is a list of emitters. Each gives off particles of one kind. The
//! file says how many, where they start, what pushes them around and what they
//! look like over their life; the graphics card does the rest.

use std::{fmt, sync::Arc};

use bytemuck::{Pod, Zeroable};
use ferrum_core::{Vec2, Vec3, vec2};
use serde::Deserialize;

use crate::{AssetId, Mesh, Texture, TextureSet, material::ColorText};

/// Values over the life of a particle are looked up in this many samples.
pub const SAMPLES: usize = 32;
/// Particles that one emitter may have in the air at once.
pub const MOST_PARTICLES: u32 = 1 << 20;

/// What a file with an effect contains.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectText {
    pub emitters: Vec<EmitterText>,
}

/// A number, or a random one between two.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
pub enum RangeText {
    One(f32),
    Between(f32, f32),
}

/// A number, or keys over the life of a particle: `[(0, 1), (1, 0)]`.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum CurveText {
    One(f32),
    Keys(Vec<(f32, f32)>),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum ColorsText {
    One(ColorText),
    Keys(Vec<(f32, ColorText)>),
}

/// Where particles start, around the place of the emitter.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub enum Origin {
    Point,
    /// Anywhere inside a ball of this radius.
    Ball(f32),
    /// Anywhere inside a box with these sides.
    Box(f32, f32, f32),
    /// Anywhere on a flat disc.
    Disc(f32),
    /// On the edge of a disc.
    Ring(f32),
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub enum LookText {
    /// A disc with soft edges.
    #[default]
    Soft,
    /// A puff with ragged edges that dissolves with age.
    Smoke,
    /// A bright point with a halo.
    Spark,
    /// A band through all particles in the order of their birth.
    Ribbon,
    /// An image, or a texture painted by formulas.
    Picture(String),
    /// Real objects that tumble. `size` counts as a scale.
    Model(String),
}

#[derive(Clone, Debug)]
pub enum Look {
    Soft,
    Smoke,
    Spark,
    Ribbon,
    Picture(Arc<Texture>),
    Model(Arc<Mesh>),
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turbulence {
    /// How hard it pushes, in cm/s².
    pub strength: f32,
    /// Size of the whirls in cm.
    pub size: f32,
    /// How fast they change.
    #[serde(default = "one")]
    pub speed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Collide {
    /// Share of the speed kept when bouncing off.
    pub bounce: f32,
    /// Share of the speed along the surface lost with every touch.
    pub friction: f32,
    /// Gone at the first touch, like rain.
    pub dies: bool,
}

impl Default for Collide {
    fn default() -> Self {
        Self { bounce: 0.3, friction: 0.3, dies: false }
    }
}

fn one() -> f32 {
    1.0
}

/// One kind of particle as written in a file. Everything has a default.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EmitterText {
    pub name: String,
    /// New particles per second.
    pub rate: f32,
    /// Many at once: pairs of a time and a number.
    pub bursts: Vec<(f32, u32)>,
    /// Seconds of giving off particles; 0 for as long as it is on.
    pub duration: f32,
    /// Starts over after `duration`.
    pub repeat: bool,
    pub delay: f32,
    /// In seconds.
    pub life: RangeText,

    pub from: Origin,
    pub direction: (f32, f32, f32),
    /// Up to this many degrees off the direction; 180 for all around.
    pub spread: f32,
    /// In cm/s, along the direction.
    pub speed: RangeText,
    /// In cm/s, away from the middle.
    pub outwards: RangeText,
    /// Share of the emitter's own movement.
    pub inherit: f32,

    /// 1 falls like everything else, less than 0 rises.
    pub gravity: f32,
    /// How quickly the air slows it down, per second.
    pub drag: f32,
    pub turbulence: Option<Turbulence>,
    /// Degrees per second around the emitter's Z axis.
    pub swirl: f32,
    /// In cm/s², towards the emitter.
    pub pull: f32,
    pub collide: Option<Collide>,
    /// Particles move along with the emitter.
    pub attached: bool,

    pub look: LookText,
    /// Across, in cm.
    pub size: CurveText,
    /// A random factor on the size.
    pub vary: RangeText,
    /// Drawn out along its way, by as much as it moves in this many seconds.
    pub stretch: f32,
    /// Degrees at birth.
    pub turn: RangeText,
    /// Degrees per second.
    pub spin: RangeText,
    pub color: ColorsText,
    pub opacity: CurveText,
    /// Light given off, as a multiple of the colour.
    pub glow: CurveText,
    /// Share of what is behind that it hides. 0 only adds light. By default
    /// things that glow hide nothing.
    pub covers: Option<f32>,
    /// Fades where it meets surfaces, over this many cm.
    pub soft: f32,
    /// A WGSL file with `fn update(p: Particle, e: Emitter, dt: f32) -> Particle`.
    pub shader: Option<String>,
    pub parameters: Vec<f32>,
}

impl Default for EmitterText {
    fn default() -> Self {
        Self {
            name: String::new(),
            rate: 0.0,
            bursts: Vec::new(),
            duration: 0.0,
            repeat: false,
            delay: 0.0,
            life: RangeText::One(1.0),
            from: Origin::Point,
            direction: (0.0, 0.0, 1.0),
            spread: 0.0,
            speed: RangeText::One(0.0),
            outwards: RangeText::One(0.0),
            inherit: 0.0,
            gravity: 0.0,
            drag: 0.0,
            turbulence: None,
            swirl: 0.0,
            pull: 0.0,
            collide: None,
            attached: false,
            look: LookText::Soft,
            size: CurveText::One(10.0),
            vary: RangeText::One(1.0),
            stretch: 0.0,
            turn: RangeText::One(0.0),
            spin: RangeText::One(0.0),
            color: ColorsText::One(ColorText::Linear(1.0, 1.0, 1.0)),
            opacity: CurveText::One(1.0),
            glow: CurveText::One(0.0),
            covers: None,
            soft: 15.0,
            shader: None,
            parameters: Vec::new(),
        }
    }
}

/// Mirrors `Sample` in particles.wgsl: what a particle looks like at one age.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Sample {
    pub color: Vec3,
    pub opacity: f32,
    pub size: f32,
    pub glow: f32,
    pub unused: [f32; 2],
}

/// One kind of particle, ready to use. See [`EmitterText`] for what things mean.
#[derive(Clone, Debug)]
pub struct Emitter {
    pub name: String,
    pub rate: f32,
    pub bursts: Vec<(f32, u32)>,
    pub duration: f32,
    pub repeat: bool,
    pub delay: f32,
    /// Shortest and longest.
    pub life: Vec2,
    pub from: Origin,
    pub direction: Vec3,
    pub spread: f32,
    pub speed: Vec2,
    pub outwards: Vec2,
    pub inherit: f32,
    pub gravity: f32,
    pub drag: f32,
    pub turbulence: Turbulence,
    pub swirl: f32,
    pub pull: f32,
    pub collide: Option<Collide>,
    pub attached: bool,
    pub look: Look,
    pub vary: Vec2,
    pub stretch: f32,
    pub turn: Vec2,
    pub spin: Vec2,
    pub covers: f32,
    pub soft: f32,
    /// Lit by the world, because it does not glow itself.
    pub lit: bool,
    pub samples: [Sample; SAMPLES],
    pub shader: Option<Arc<str>>,
    pub parameters: [f32; 8],
}

pub struct Effect {
    pub id: AssetId,
    pub name: String,
    pub emitters: Vec<Emitter>,
}

impl fmt::Debug for Effect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Effect({}, {} emitters)", self.name, self.emitters.len())
    }
}

impl Effect {
    /// Seconds until the last particle is gone. None if it never ends.
    pub fn length(&self) -> Option<f32> {
        self.emitters.iter().map(Emitter::length).try_fold(0.0, |longest: f32, length| Some(longest.max(length?)))
    }
}

impl Emitter {
    fn endless(&self) -> bool {
        self.repeat || (self.duration == 0.0 && self.rate > 0.0)
    }

    pub fn length(&self) -> Option<f32> {
        let last_burst = self.bursts.iter().map(|burst| burst.0).fold(0.0, f32::max);
        (!self.endless()).then(|| self.delay + self.duration.max(last_burst) + self.life.y)
    }

    /// How many particles were given off before this time. A burst at 0 comes
    /// right after the start.
    pub fn born_by(&self, seconds: f64) -> u64 {
        let time = seconds - f64::from(self.delay);
        if time <= 0.0 {
            return 0;
        }
        let duration = f64::from(self.duration);
        let bursts = |until: f64| -> u64 {
            self.bursts.iter().filter(|(at, _)| f64::from(*at) < until).map(|(_, count)| u64::from(*count)).sum()
        };
        let (rounds, rest) =
            if self.repeat { ((time / duration).floor(), time.rem_euclid(duration)) } else { (0.0, time) };
        let flowing = if duration > 0.0 && !self.repeat { time.min(duration) } else { time };
        (flowing * f64::from(self.rate)) as u64 + rounds as u64 * bursts(f64::INFINITY) + bursts(rest)
    }

    /// The most particles that are ever in the air at once.
    pub fn capacity(&self) -> u32 {
        let life = f64::from(self.life.y);
        let duration = f64::from(self.duration);
        let flowing = if duration > 0.0 && !self.repeat { life.min(duration) } else { life };
        let rounds = if self.repeat { (life / duration).ceil() + 1.0 } else { 1.0 };
        let bursts: f64 = self.bursts.iter().map(|(_, count)| f64::from(*count)).sum();
        (flowing * f64::from(self.rate) + bursts * rounds) as u32 + 2
    }
}

impl RangeText {
    fn to_vec2(self) -> Vec2 {
        match self {
            Self::One(x) => Vec2::splat(x),
            Self::Between(a, b) => vec2(a, b),
        }
    }
}

/// Looks up a value between keys. Before the first and after the last one,
/// these hold.
fn between<T: Copy>(keys: &[(f32, T)], at: f32, mix: impl Fn(T, T, f32) -> T) -> T {
    let next = keys.partition_point(|(t, _)| *t <= at);
    if next == 0 {
        return keys[0].1;
    }
    let (t0, a) = keys[next - 1];
    let Some(&(t1, b)) = keys.get(next) else { return a };
    mix(a, b, (at - t0) / (t1 - t0).max(1e-6))
}

fn check_keys<T>(what: &str, keys: &[(f32, T)]) -> Result<(), String> {
    if keys.is_empty() {
        return Err(format!("{what} needs at least one key"));
    }
    if !keys.is_sorted_by(|a, b| a.0 <= b.0) || keys[0].0 < 0.0 || keys[keys.len() - 1].0 > 1.0 {
        return Err(format!("the keys of {what} go from 0, the birth of a particle, to 1, its end, in order"));
    }
    Ok(())
}

impl CurveText {
    fn keys(&self, what: &str) -> Result<Vec<(f32, f32)>, String> {
        let keys = match self {
            Self::One(x) => vec![(0.0, *x)],
            Self::Keys(keys) => keys.clone(),
        };
        check_keys(what, &keys).map(|()| keys)
    }
}

impl ColorsText {
    fn keys(&self) -> Result<Vec<(f32, Vec3)>, String> {
        let keys = match self {
            Self::One(color) => vec![(0.0, color.to_vec3()?)],
            Self::Keys(keys) => keys.iter().map(|(t, c)| Ok((*t, c.to_vec3()?))).collect::<Result<_, String>>()?,
        };
        check_keys("color", &keys).map(|()| keys)
    }
}

/// How the parts of an effect that are files of their own are loaded.
pub struct Loaders<'a> {
    pub paint: &'a dyn Fn(&str) -> Result<Arc<TextureSet>, String>,
    pub picture: &'a dyn Fn(&str) -> Result<Arc<Texture>, String>,
    pub mesh: &'a dyn Fn(&str) -> Result<Arc<Mesh>, String>,
    pub read: &'a dyn Fn(&str) -> Result<String, String>,
}

impl EffectText {
    pub fn build(&self, name: &str, loaders: &Loaders) -> Result<Effect, String> {
        if self.emitters.is_empty() {
            return Err("an effect needs at least one emitter".to_owned());
        }
        let build = |(i, emitter): (usize, &EmitterText)| {
            let label = if emitter.name.is_empty() { format!("number {}", i + 1) } else { emitter.name.clone() };
            emitter.build(loaders).map_err(|error| format!("emitter {label}: {error}"))
        };
        let emitters = self.emitters.iter().enumerate().map(build).collect::<Result<_, String>>()?;
        Ok(Effect { id: AssetId::new(), name: name.to_owned(), emitters })
    }
}

impl EmitterText {
    fn build(&self, loaders: &Loaders) -> Result<Emitter, String> {
        let life = self.life.to_vec2();
        if life.x <= 0.0 || life.y < life.x {
            return Err("life goes from a short to a long time, both above 0".to_owned());
        }
        if self.rate <= 0.0 && self.bursts.is_empty() {
            return Err("it needs a rate or bursts to give off anything".to_owned());
        }
        if self.repeat && self.duration <= 0.0 {
            return Err("to repeat, it needs a duration".to_owned());
        }
        if self.parameters.len() > 8 {
            return Err(format!("a shader takes up to 8 parameters, not {}", self.parameters.len()));
        }
        let direction = Vec3::from(self.direction).try_normalize().ok_or("direction must not be zero")?;
        let mut parameters = [0.0; 8];
        parameters[..self.parameters.len()].copy_from_slice(&self.parameters);

        let (size, opacity) = (self.size.keys("size")?, self.opacity.keys("opacity")?);
        let (glow, color) = (self.glow.keys("glow")?, self.color.keys()?);
        let glows = glow.iter().any(|(_, x)| *x > 0.0);
        let number = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let samples = std::array::from_fn(|i| {
            let at = i as f32 / (SAMPLES - 1) as f32;
            Sample {
                color: between(&color, at, Vec3::lerp),
                opacity: between(&opacity, at, number),
                size: between(&size, at, number),
                glow: between(&glow, at, number),
                unused: [0.0; 2],
            }
        });
        let emitter = Emitter {
            name: self.name.clone(),
            rate: self.rate.max(0.0),
            bursts: self.bursts.clone(),
            duration: self.duration,
            repeat: self.repeat,
            delay: self.delay,
            life,
            from: self.from,
            direction,
            spread: self.spread.clamp(0.0, 180.0),
            speed: self.speed.to_vec2(),
            outwards: self.outwards.to_vec2(),
            inherit: self.inherit,
            gravity: self.gravity,
            drag: self.drag.max(0.0),
            turbulence: self.turbulence.unwrap_or(Turbulence { strength: 0.0, size: 100.0, speed: 0.0 }),
            swirl: self.swirl,
            pull: self.pull,
            collide: self.collide,
            attached: self.attached,
            look: match &self.look {
                LookText::Soft => Look::Soft,
                LookText::Smoke => Look::Smoke,
                LookText::Spark => Look::Spark,
                LookText::Ribbon => Look::Ribbon,
                LookText::Model(file) => Look::Model((loaders.mesh)(file)?),
                LookText::Picture(file) if file.ends_with(".txt") => {
                    let painted = (loaders.paint)(file)?;
                    Look::Picture(painted.color.clone().ok_or_else(|| format!("{file} paints no color"))?)
                }
                LookText::Picture(file) => Look::Picture((loaders.picture)(file)?),
            },
            vary: self.vary.to_vec2(),
            stretch: self.stretch,
            turn: self.turn.to_vec2(),
            spin: self.spin.to_vec2(),
            covers: self.covers.unwrap_or(if glows { 0.0 } else { 1.0 }).clamp(0.0, 1.0),
            soft: self.soft.max(0.0),
            lit: !glows,
            samples,
            shader: self.shader.as_deref().map(loaders.read).transpose()?.map(Arc::from),
            parameters,
        };
        if emitter.capacity() > MOST_PARTICLES {
            return Err(format!("{} particles at once are too many; {MOST_PARTICLES} is the most", emitter.capacity()));
        }
        Ok(emitter)
    }
}

#[cfg(test)]
mod tests {
    use crate::Assets;

    use super::*;

    fn effect(text: &str) -> Result<Arc<Effect>, String> {
        Assets::from_texts(&[("e.ron", text), ("dot.txt", "size = 8\ncolor = #ffffff")]).effect("e.ron")
    }

    #[test]
    fn particles_are_counted_the_same_at_any_frame_rate() {
        let fire = effect("(emitters: [(rate: 30, life: (0.5, 2), delay: 0.5, bursts: [(0, 10), (1, 5)])])").unwrap();
        let fire = &fire.emitters[0];
        assert_eq!([0.0, 0.5, 0.51, 1.5, 1.51, 2.5].map(|t| fire.born_by(t)), [0, 0, 10, 40, 45, 75]);
        assert_eq!((fire.capacity(), fire.length()), (77, None));
        let mut total = 0;
        let mut last = 0;
        for frame in 1..=600 {
            let now = fire.born_by(f64::from(frame) / 144.0);
            total += now - last;
            last = now;
        }
        assert_eq!(total, fire.born_by(600.0 / 144.0));
    }

    #[test]
    fn bursts_repeat_and_effects_end() {
        let pulse = effect("(emitters: [(bursts: [(0.2, 7)], duration: 1, repeat: true, life: 3)])").unwrap();
        let pulse = &pulse.emitters[0];
        assert_eq!([0.2, 0.21, 1.1, 1.21, 9.5].map(|t| pulse.born_by(t)), [0, 7, 7, 14, 70]);
        assert_eq!(pulse.capacity(), 7 * 4 + 2);
        let puff =
            effect("(emitters: [(rate: 10, duration: 2, life: (1, 1.5)), (bursts: [(0.5, 3)], life: 4, delay: 1)])")
                .unwrap();
        assert_eq!(puff.length(), Some(5.5));
        assert_eq!(puff.emitters[0].born_by(100.0), 20);
        assert!(effect("(emitters: [(rate: 10)])").unwrap().length().is_none());
    }

    #[test]
    fn looks_change_over_life() {
        let text = r##"(emitters: [(rate: 5, size: [(0, 0), (0.5, 10), (1, 4)], opacity: 0.5, glow: 2,
            color: [(0.25, "#ff0000"), (0.75, (0, 0, 1))], look: Picture("dot.txt"))])"##;
        let effect = effect(text).unwrap();
        let emitter = &effect.emitters[0];
        let sample = |t: f32| emitter.samples[(t * (SAMPLES - 1) as f32).round() as usize];
        assert!((sample(0.5).size - 10.0).abs() < 0.4 && (sample(1.0).size - 4.0).abs() < 1e-4);
        assert!(sample(0.0).color == Vec3::X && sample(1.0).color == Vec3::Z);
        assert!((sample(0.5).color - Vec3::new(0.5, 0.0, 0.5)).length() < 0.05);
        assert!(emitter.covers == 0.0 && !emitter.lit, "what glows adds light");
        assert!(matches!(&emitter.look, Look::Picture(picture) if picture.width == 8));
    }

    #[test]
    fn mistakes_name_the_emitter() {
        for (text, expected) in [
            ("(emitters: [])", "at least one emitter"),
            ("(emitters: [(name: \"smoke\")])", "emitter smoke: it needs a rate or bursts"),
            ("(emitters: [(rate: 1), (rate: 1, life: (2, 1))])", "emitter number 2: life goes from"),
            ("(emitters: [(rate: 1, size: [(0.5, 1), (0, 1)])])", "the keys of size go from 0"),
            ("(emitters: [(rate: 1, look: Picture(\"no.txt\"))])", "there is no no.txt"),
            ("(emitters: [(rate: 9000, life: 1000)])", "too many"),
            ("(emitters: [(rate: 1, colour: 5)])", "Unexpected field named `colour`"),
        ] {
            let error = effect(text).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }
}
