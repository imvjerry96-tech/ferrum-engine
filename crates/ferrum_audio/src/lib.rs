//! What the player hears: the role of Unreal's audio mixer.
//!
//! Like the renderer, the [`Mixer`] gets a complete description of the moment,
//! a [`SoundScene`], as often as the game likes. It compares each with the one
//! before: new sounds start, those that are gone fade out, and everything that
//! has moved glides to its new place. The same descriptions always lead to the
//! same waves, so sound can be recorded and tested without any speakers.

mod device;
mod ears;
mod mixer;
pub mod report;
mod wav;

use std::sync::Arc;

use ferrum_asset::{Room, Sound, sound::Bus};
use ferrum_core::{Quat, Vec3};

pub use device::Speakers;
pub use mixer::{Heard, Mixer};
pub use wav::WavFile;

/// Everything there is to hear at a moment.
#[derive(Clone, Debug)]
pub struct SoundScene {
    pub listener: Listener,
    pub sounds: Vec<SoundInstance>,
    /// What the surroundings do to sounds.
    pub room: Room,
    pub volumes: Volumes,
    /// Holds on to everything but music and the interface.
    pub paused: bool,
}

impl Default for SoundScene {
    fn default() -> Self {
        Self {
            listener: Listener::default(),
            sounds: Vec::new(),
            room: Room::NONE,
            volumes: Volumes::default(),
            paused: false,
        }
    }
}

/// Two ears, usually where the camera is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Listener {
    pub location: Vec3,
    pub rotation: Quat,
}

/// Something that makes a sound.
#[derive(Clone)]
pub struct SoundInstance {
    /// Stays the same for as long as it is heard.
    pub id: u64,
    pub sound: Arc<Sound>,
    /// Decides between variants.
    pub seed: u32,
    /// Not needed for sounds that are heard everywhere.
    pub location: Vec3,
    pub volume: f32,
    pub pitch: f32,
    /// How many of its layers are heard.
    pub intensity: f32,
    /// How much of it is held back by what is in between, from 0 to 1.
    pub blocked: f32,
    /// Seconds for fading in at the start and out at the end.
    pub fade: f32,
}

impl SoundInstance {
    pub fn new(id: u64, sound: Arc<Sound>, location: Vec3) -> Self {
        Self { id, sound, seed: id as u32, location, volume: 1.0, pitch: 1.0, intensity: 1.0, blocked: 0.0, fade: 0.0 }
    }
}

impl std::fmt::Debug for SoundInstance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({}) at {}", self.sound.name, self.id, self.location)
    }
}

/// Set by the player, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volumes {
    pub all: f32,
    pub effects: f32,
    pub ambience: f32,
    pub music: f32,
    pub voice: f32,
    pub interface: f32,
    /// Headphones let one hear where a sound comes from by the small
    /// differences between both ears. Loudspeakers need larger ones.
    pub headphones: bool,
}

impl Default for Volumes {
    fn default() -> Self {
        Self { all: 1.0, effects: 1.0, ambience: 1.0, music: 1.0, voice: 1.0, interface: 1.0, headphones: true }
    }
}

impl Volumes {
    /// The ear hears ratios, so a slider in the middle should not mean half the
    /// pressure but about half as loud.
    fn of(&self, bus: Bus) -> f32 {
        let slider = match bus {
            Bus::Effects => self.effects,
            Bus::Ambience => self.ambience,
            Bus::Music => self.music,
            Bus::Voice => self.voice,
            Bus::Interface => self.interface,
        };
        let curve = |x: f32| x.clamp(0.0, 1.0).powf(1.7);
        curve(slider) * curve(self.all)
    }
}
