//! What a head does to sounds, after C. Phillip Brown and Richard O. Duda, "A
//! Structural Model for Binaural Sound Synthesis" (1998): the ear on the far
//! side hears a sound a little later and duller.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use ferrum_asset::{Sound, sound::RATE};
use ferrum_core::{Quat, Vec3};

/// Metres.
const HEAD: f32 = 0.0875;
/// Metres per second.
pub const SPEED_OF_SOUND: f32 = 343.0;
const HISTORY: usize = 64;

/// What makes the two ears hear the same thing differently.
#[derive(Clone, Copy, Debug)]
pub struct Aim {
    /// For each ear.
    pub gain: [f32; 2],
    /// Samples.
    delay: [f32; 2],
    /// How much of the high notes gets there. 1 for all.
    shine: [f32; 2],
    /// Higher notes than this are lost on the way.
    cutoff: f32,
    /// How much goes into the echo of the room.
    pub echo: f32,
}

impl Aim {
    /// The same for both ears.
    pub fn everywhere(gain: f32) -> Self {
        Self { gain: [gain; 2], delay: [1.0; 2], shine: [1.0; 2], cutoff: 20_000.0, echo: 0.0 }
    }

    pub fn louder(self, volume: f32) -> Self {
        Self { gain: self.gain.map(|gain| gain * volume), echo: self.echo * volume, ..self }
    }

    pub fn at(sound: &Sound, offset: Vec3, rotation: Quat, blocked: f32, headphones: bool) -> Self {
        let distance = offset.length();
        // Half as loud, by pressure, at twice the distance, and gone in the end.
        let rest = ((distance - sound.near) / (sound.far - sound.near)).clamp(0.0, 1.0);
        let direct = (sound.near / distance.max(sound.near)) * (1.0 - rest.powi(4)).powi(2);
        let gain = direct * (1.0 - 0.65 * blocked);
        // Air swallows high notes, walls and corners even more.
        let metres = distance / 100.0;
        let air = 20_000.0 / (1.0 + metres / 45.0);
        let cutoff = air * (900.0_f32 / 20_000.0).powf(blocked);
        let echo = direct.sqrt() * (1.0 - 0.4 * blocked) * sound.reverb;

        let direction = rotation.inverse() * (offset / distance.max(1e-3));
        // Large things are heard from all around when one stands in them.
        let focus = smooth((distance / sound.near - 0.1) / 0.9);
        let behind = (-direction.x).max(0.0) * focus;
        let mut aim =
            Self { gain: [gain; 2], delay: [1.0; 2], shine: [1.0; 2], cutoff: cutoff * (1.0 - 0.5 * behind), echo };
        for (side, ear) in [-1.0, 1.0].into_iter().enumerate() {
            let toward = direction.y * ear * focus;
            if !headphones {
                aim.gain[side] = gain * ((toward + 1.0) * FRAC_PI_4).sin() * std::f32::consts::SQRT_2;
                continue;
            }
            let angle = toward.clamp(-1.0, 1.0).acos();
            let late = if angle < FRAC_PI_2 { -toward } else { angle - FRAC_PI_2 };
            aim.delay[side] = 1.0 + (late + 1.0) * HEAD / SPEED_OF_SOUND * RATE as f32;
            let shine = 1.05 + 0.95 * (angle * 1.2).min(PI).cos();
            aim.shine[side] = 1.0 + (shine - 1.0) * focus;
        }
        aim
    }
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// What is left in the ears of the last few moments of one source.
pub struct Ears {
    before: Option<Aim>,
    history: [f32; HISTORY],
    at: usize,
    dull: [f32; 2],
    /// Last input and output of the filter for each ear.
    head: [(f32, f32); 2],
}

impl Ears {
    pub fn new() -> Self {
        Self { before: None, history: [0.0; HISTORY], at: 0, dull: [0.0; 2], head: [(0.0, 0.0); 2] }
    }

    /// How loud it was in the last block.
    pub fn gain(&self) -> f32 {
        self.before.map_or(0.0, |aim| aim.gain[0].max(aim.gain[1]))
    }

    /// Not heard for a while.
    pub fn forget(&mut self) {
        self.before = None;
    }

    /// Adds a block of a source to what both ears hear, and to the echo.
    pub fn listen(&mut self, input: &[f32], aim: Aim, out: &mut [[f32; 2]], echo: &mut [f32]) {
        let before = self.before.replace(aim).unwrap_or(aim);
        let len = input.len() as f32;
        let stays = (-TAU * aim.cutoff / RATE as f32).exp();
        let (rise, bend) = (2.0 * RATE as f32, 2.0 * SPEED_OF_SOUND / HEAD);
        let scale = 1.0 / (rise + bend);
        for (i, x) in input.iter().enumerate() {
            let t = i as f32 / len;
            let mix = |a: f32, b: f32| a + (b - a) * t;
            // Twice, because once is hardly noticed.
            self.dull[0] = x + (self.dull[0] - x) * stays + 1e-20;
            self.dull[1] = self.dull[0] + (self.dull[1] - self.dull[0]) * stays;
            let x = self.dull[1];
            self.at = (self.at + 1) % HISTORY;
            self.history[self.at] = x;
            echo[i] += x * mix(before.echo, aim.echo);
            for side in 0..2 {
                let back = mix(before.delay[side], aim.delay[side]);
                let whole = back as usize;
                let late = |back: usize| self.history[(self.at + HISTORY - back) % HISTORY];
                let now = late(whole) + (late(whole + 1) - late(whole)) * (back - whole as f32);
                let shine = mix(before.shine[side], aim.shine[side]) * rise;
                let (last_in, last_out) = self.head[side];
                let heard = ((shine + bend) * now + (bend - shine) * last_in - (bend - rise) * last_out) * scale;
                self.head[side] = (now, heard);
                out[i][side] += heard * mix(before.gain[side], aim.gain[side]);
            }
        }
    }
}
