//! Describes sounds in words and numbers, for those who cannot listen.

use std::{f32::consts::TAU, fmt::Write, sync::Arc};

use ferrum_asset::{
    Sound,
    sound::{RATE, loudness},
};
use ferrum_core::Vec3;

use crate::{Mixer, SoundInstance, SoundScene};

/// Samples in one look at the notes, a power of two.
const WINDOW: usize = 4096;

/// What a sound is like for somebody who stands right beside it.
pub fn play_alone(sound: &Arc<Sound>, seconds: f32, seed: u32) -> Vec<[f32; 2]> {
    let mut instance = SoundInstance::new(1, sound.clone(), Vec3::X * sound.near);
    instance.seed = seed;
    let mut mixer = Mixer::default();
    mixer.update(SoundScene { sounds: vec![instance], ..Default::default() });
    let mut out = vec![[0.0; 2]; (seconds * RATE as f32) as usize];
    mixer.render(&mut out);
    out
}

/// One line for every part of a sound: when, how loud, how bright, and which
/// note stands out.
pub fn describe(moments: &[[f32; 2]], lines: usize) -> String {
    let samples = moments.as_flattened();
    let peak = samples.iter().fold(1e-9_f32, |peak, x| peak.max(x.abs()));
    let mut text = format!(
        "{:.2} s, loudest {:.1} LUFS, peak {:.1} dB\n   time  loudness  brightness  strongest note\n",
        moments.len() as f32 / RATE as f32,
        loudness(samples, 2),
        20.0 * peak.log10(),
    );
    let step = moments.len().div_ceil(lines.max(1)).max(1);
    for (i, part) in moments.chunks(step).enumerate() {
        let level =
            loudness(part.as_flattened(), 2) - 10.0 * (part.len() as f32 / (0.4 * RATE as f32)).min(1.0).log10();
        let time = (i * step) as f32 / RATE as f32;
        if level < -60.0 {
            let _ = writeln!(text, "{time:7.2}    silent");
            continue;
        }
        let (bright, strongest) = spectrum(&moments[i * step..]);
        let _ = writeln!(text, "{time:7.2}  {level:8.1}  {bright:7.0} Hz  {strongest:.0} Hz ({})", note(strongest));
    }
    text
}

/// The middle of all frequencies, and the strongest of them.
fn spectrum(moments: &[[f32; 2]]) -> (f32, f32) {
    let mut numbers: Vec<(f32, f32)> = (0..WINDOW)
        .map(|i| {
            let [left, right] = moments.get(i).copied().unwrap_or_default();
            let fade = 0.5 - 0.5 * (TAU * i as f32 / WINDOW as f32).cos();
            ((left + right) * 0.5 * fade, 0.0)
        })
        .collect();
    transform(&mut numbers);
    let hertz = RATE as f32 / WINDOW as f32;
    let power: Vec<f32> = numbers[..WINDOW / 2].iter().map(|(re, im)| re * re + im * im).collect();
    let all: f32 = power.iter().sum::<f32>().max(1e-20);
    let middle = power.iter().enumerate().map(|(i, p)| i as f32 * p).sum::<f32>() / all;
    let top = (1..WINDOW / 2 - 1).max_by(|a, b| power[*a].total_cmp(&power[*b])).unwrap_or(1);
    // The true top lies between the numbers: that of a parabola through three.
    let [a, b, c] = [top - 1, top, top + 1].map(|i| (power[i] + 1e-20).ln());
    let shift = 0.5 * (a - c) / (a - 2.0 * b + c).min(-1e-6);
    (middle * hertz, (top as f32 + shift.clamp(-0.5, 0.5)) * hertz)
}

/// The fast Fourier transform, in place, after James Cooley and John Tukey.
fn transform(numbers: &mut [(f32, f32)]) {
    let count = numbers.len();
    let bits = count.trailing_zeros();
    for i in 0..count {
        let other = i.reverse_bits() >> (usize::BITS - bits);
        if i < other {
            numbers.swap(i, other);
        }
    }
    let mut size = 2;
    while size <= count {
        for part in numbers.chunks_mut(size) {
            let (even, odd) = part.split_at_mut(size / 2);
            for (k, (a, b)) in even.iter_mut().zip(odd).enumerate() {
                let (sin, cos) = (-TAU * k as f32 / size as f32).sin_cos();
                let turned = (b.0 * cos - b.1 * sin, b.0 * sin + b.1 * cos);
                (*a, *b) = ((a.0 + turned.0, a.1 + turned.1), (a.0 - turned.0, a.1 - turned.1));
            }
        }
        size *= 2;
    }
}

fn note(hertz: f32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let number = (12.0 * (hertz.max(1.0) / 440.0).log2()).round() as i32 + 69;
    format!("{}{}", NAMES[number.rem_euclid(12) as usize], number.div_euclid(12) - 1)
}

#[cfg(test)]
mod tests {
    use ferrum_asset::Assets;

    use super::*;

    #[test]
    fn a_report_finds_the_note() {
        let tone = "length = 1\nsound = sine(440) * (t < 0.5) + sine(261.63) * (t > 0.5)";
        let assets = Assets::from_texts(&[("tone.txt", tone)]);
        let text = describe(&play_alone(&assets.sound("tone.txt").unwrap(), 1.25, 0), 6);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[2].ends_with("440 Hz (A4)"), "{text}");
        assert!(lines[5].ends_with("262 Hz (C4)"), "{text}");
        assert!(lines[7].ends_with("silent"), "{text}");
    }
}
