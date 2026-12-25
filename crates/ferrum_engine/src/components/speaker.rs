use ferrum_core::Name;
use ferrum_object::Object;

use crate::Component;

/// Gives off a sound for as long as it is there: a fire, a motor, a brook.
#[derive(Object)]
pub struct Speaker {
    /// A wave, a file that says how waves are heard, or a song.
    #[property(category = "Sound", asset = "sound")]
    pub sound: Name,
    #[property(category = "Sound")]
    pub active: bool,
    /// In decibels, on top of what the file says.
    #[property(category = "Sound", min = -60.0, max = 20.0)]
    pub volume: f32,
    /// 2 for twice as fast and high.
    #[property(category = "Sound", min = 0.05, max = 8.0)]
    pub pitch: f32,
    /// From 0 to 1. Decides which layers of the sound are heard.
    #[property(category = "Sound", min = 0.0, max = 1.0)]
    pub intensity: f32,
    /// Seconds for fading in and out.
    #[property(category = "Sound", min = 0.0)]
    pub fade: f32,
    #[state]
    starts: u32,
    is_held: bool,
}

impl Default for Speaker {
    fn default() -> Self {
        Self::new("")
    }
}

impl Speaker {
    pub fn new(sound: &str) -> Self {
        Self {
            sound: sound.into(),
            active: true,
            volume: 0.0,
            pitch: 1.0,
            intensity: 1.0,
            fade: 0.2,
            starts: 0,
            is_held: false,
        }
    }

    /// The same, waiting to be started.
    pub fn off(sound: &str) -> Self {
        Self { active: false, ..Self::new(sound) }
    }

    /// Plays the sound from its beginning.
    pub fn restart(&mut self) {
        if !self.is_held {
            self.active = true;
            self.starts += 1;
        }
    }

    /// How often it was started again.
    pub fn starts(&self) -> u32 {
        self.starts
    }
}

impl Component for Speaker {
    fn hold(&mut self, is_held: bool) {
        self.is_held = is_held;
    }
}
