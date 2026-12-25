//! The echo of a room: eight delays that feed each other, as described by
//! Jean-Marc Jot and Antoine Chaigne ("Digital delay networks for designing
//! artificial reverberators", 1991).

/// What a room does to sounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// Until the echo of a sound has faded away, that is, by 60 decibels.
    pub seconds: f32,
    /// How long high notes last compared to that. Curtains and grass swallow
    /// them, tiles do not.
    pub brightness: f32,
    /// Metres to the walls, which decides when the echo sets in.
    pub size: f32,
    /// How loud the echo is, compared to a sound close by.
    pub level: f32,
}

impl Room {
    /// Under the open sky nothing comes back.
    pub const NONE: Self = Self { seconds: 0.3, brightness: 0.5, size: 10.0, level: 0.0 };
    pub const HALL: Self = Self { seconds: 2.2, brightness: 0.45, size: 12.0, level: 0.3 };

    pub fn mix(self, other: Self, share: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * share;
        Self {
            seconds: mix(self.seconds, other.seconds),
            brightness: mix(self.brightness, other.brightness),
            size: mix(self.size, other.size),
            level: mix(self.level, other.level),
        }
    }
}

const LINES: usize = 8;
/// Without common factors, so that echoes do not pile up.
const DELAYS: [usize; LINES] = [1433, 1601, 1867, 2053, 2251, 2399, 2617, 2797];
/// Spread each sound over many echoes at once.
const SPREADERS: [(usize, f32); 4] = [(229, 0.75), (173, 0.75), (613, 0.625), (449, 0.625)];
/// Delays wander by up to this many samples, against ringing.
const WANDER: f32 = 5.0;
/// Half a second until the first echo is enough for a valley.
const LONGEST_WAIT: usize = 24_000;

struct Delay {
    data: Vec<f32>,
    at: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Self { data: vec![0.0; len], at: 0 }
    }

    /// What went in some samples ago.
    fn read(&self, back: f32) -> f32 {
        let len = self.data.len();
        let whole = back as usize;
        let one = self.data[(self.at + len - whole) % len];
        let two = self.data[(self.at + len - whole - 1) % len];
        one + (two - one) * (back - whole as f32)
    }

    fn write(&mut self, value: f32) {
        self.at = (self.at + 1) % self.data.len();
        self.data[self.at] = value;
    }
}

pub struct Reverb {
    rate: f32,
    wait: [Delay; 2],
    wait_samples: f32,
    spreaders: [[Delay; 4]; 2],
    lines: [Delay; LINES],
    /// Loss per round, and how much of the last value stays.
    loss: [(f32, f32); LINES],
    soft: [f32; LINES],
    phase: f32,
    level: f32,
}

impl Reverb {
    pub fn new(rate: u32) -> Self {
        let mut reverb = Self {
            rate: rate as f32,
            wait: [(); 2].map(|()| Delay::new(LONGEST_WAIT + 2)),
            wait_samples: 0.0,
            spreaders: [(); 2].map(|()| SPREADERS.map(|(len, _)| Delay::new(len + 2))),
            lines: DELAYS.map(|len| Delay::new(len + WANDER as usize + 3)),
            loss: [(0.0, 0.0); LINES],
            soft: [0.0; LINES],
            phase: 0.0,
            level: 1.0,
        };
        reverb.set(Room::NONE);
        reverb
    }

    /// May change at any time, a little at a time.
    pub fn set(&mut self, room: Room) {
        let seconds = room.seconds.max(0.05);
        let mut kept = 0.0;
        for (loss, len) in self.loss.iter_mut().zip(DELAYS) {
            let after = |seconds: f32| 10_f32.powf(-3.0 * len as f32 / (self.rate * seconds));
            let (low, high) = (after(seconds), after(seconds * room.brightness.clamp(0.05, 1.0)));
            let ratio = high / low;
            let stays = (1.0 - ratio) / (1.0 + ratio);
            *loss = (low * (1.0 - stays), stays);
            kept += low * low / LINES as f32;
        }
        // The same loudness however long it lasts.
        self.level = room.level * (1.0 - kept).max(1e-4).sqrt();
        self.wait_samples = (room.size / 343.0 * self.rate).clamp(1.0, LONGEST_WAIT as f32);
    }

    pub fn process(&mut self, input: [f32; 2]) -> [f32; 2] {
        let mut spread = [0.0; 2];
        for side in 0..2 {
            let wait = &mut self.wait[side];
            wait.write(input[side]);
            let mut x = wait.read(self.wait_samples);
            for (delay, (len, strength)) in self.spreaders[side].iter_mut().zip(SPREADERS) {
                let old = delay.read((len - 1) as f32);
                let new = x - strength * old;
                delay.write(new);
                x = old + strength * new;
            }
            spread[side] = x;
        }
        self.phase = (self.phase + 0.7 / self.rate).fract();
        let mut echoes = [0.0; LINES];
        for (i, line) in self.lines.iter().enumerate() {
            let turn = (self.phase + i as f32 / LINES as f32).fract();
            // A triangle is as good as a sine here, and cheaper.
            let wander = (4.0 * (turn - 0.5).abs() - 1.0) * 0.5 * WANDER + WANDER * 0.5;
            let echo = line.read((DELAYS[i] - 1) as f32 + wander);
            let (loss, stays) = self.loss[i];
            self.soft[i] = echo * loss + self.soft[i] * stays;
            echoes[i] = self.soft[i];
        }
        let sum = echoes.iter().sum::<f32>() * (2.0 / LINES as f32);
        let mut out = [0.0; 2];
        for (i, line) in self.lines.iter_mut().enumerate() {
            // The tiny number keeps the processor from slowing down on numbers
            // close to zero.
            line.write(echoes[i] - sum + spread[i % 2] + 1e-20);
            out[i % 2] += if i % 4 < 2 { echoes[i] } else { -echoes[i] };
        }
        out.map(|x| x * self.level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// Decibels of the echo of a click, for every tenth of a second. Either of
    /// everything or only of high notes.
    fn fading(room: Room, high: bool) -> Vec<f32> {
        let mut reverb = Reverb::new(RATE);
        reverb.set(room);
        let mut energy = [0.0_f32; 30];
        let mut last = 0.0;
        for i in 0..RATE as usize * 3 {
            let [out, _] = reverb.process([if i == 0 { 1.0 } else { 0.0 }; 2]);
            energy[i / 4800] += if high { (out - last) * (out - last) } else { out * out };
            last = out;
        }
        energy.iter().map(|e| 10.0 * (e + 1e-20).log10()).collect()
    }

    #[test]
    fn an_echo_fades_as_fast_as_the_room_says() {
        for seconds in [0.8_f32, 2.0] {
            let levels = fading(Room { seconds, brightness: 0.99, size: 3.0, level: 1.0 }, false);
            let (from, to) = (2, 2 + (seconds * 5.0) as usize);
            let per_second = (levels[from] - levels[to]) / ((to - from) as f32 / 10.0);
            assert!((per_second * seconds - 60.0).abs() < 9.0, "{per_second} dB per second for {seconds} s");
        }
    }

    #[test]
    fn soft_walls_swallow_high_notes() {
        let bright = fading(Room { seconds: 2.0, brightness: 1.0, size: 3.0, level: 1.0 }, true);
        let dull = fading(Room { seconds: 2.0, brightness: 0.2, size: 3.0, level: 1.0 }, true);
        assert!(bright[10] > dull[10] + 6.0, "{} and {}", bright[10], dull[10]);
    }
}
