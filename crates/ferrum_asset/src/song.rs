//! Music written as text.
//!
//! ```text
//! (
//!     tempo: 84,
//!     instruments: {
//!         "harp": (sound: "instruments/harp.txt", pan: -0.2, reverb: 0.4),
//!         "drum": (sound: "instruments/drum.txt", volume: -6, from: 0.5),
//!     },
//!     sections: {
//!         "a": {
//!             "harp": "C4 E4 G4 E4 | [A3 C4] E4+A4 - .",
//!             "drum": "x . x? x*2",
//!         },
//!     },
//!     order: ["a", "a"],
//! )
//! ```
//!
//! `|` separates bars. What stands in a bar shares its time evenly, and what
//! stands in brackets shares the time of one note. `+` joins the notes of a
//! chord, `-` holds the last ones on, `.` is silence, `x` a hit without a
//! pitch. `!` makes a note stronger, `?` weaker, `*3` plays it three times
//! as fast. A line that is shorter than its section starts again.
//!
//! Instruments with the same `from` make up one layer. A game fades layers in
//! and out with the intensity of what is going on.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    f32::consts::FRAC_PI_4,
};

use rayon::prelude::*;
use serde::Deserialize;

use crate::{
    derived::{Origin, remember},
    formula::{hash, unit},
    reverb::{Reverb, Room},
    sound::{Bus, Layer, Note, RATE, Sound, Wave, calculate, decibels},
};

const LONGEST: f32 = 15.0 * 60.0;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SongText {
    /// Beats in a minute.
    pub tempo: f32,
    /// Beats in a bar.
    #[serde(default = "four")]
    pub beats: f32,
    pub instruments: BTreeMap<String, InstrumentText>,
    /// For every section what the instruments play.
    pub sections: BTreeMap<String, BTreeMap<String, String>>,
    pub order: Vec<String>,
    #[serde(default = "yes")]
    pub looped: bool,
    #[serde(default)]
    pub volume: f32,
    /// How far notes are off the beat, in seconds. Nobody plays like a clock.
    #[serde(default = "loose")]
    pub loose: f32,
    /// Seconds an echo lasts in the room where it is played.
    #[serde(default = "hall")]
    pub hall: f32,
}

fn four() -> f32 {
    4.0
}
fn yes() -> bool {
    true
}
fn loose() -> f32 {
    0.006
}
fn hall() -> f32 {
    2.4
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstrumentText {
    /// A file with formulas that read `pitch`, `hold` and `strength`.
    pub sound: String,
    #[serde(default)]
    pub volume: f32,
    /// From -1 for left to 1 for right.
    #[serde(default)]
    pub pan: f32,
    /// How much of it echoes in the hall, from 0 to 1.
    #[serde(default)]
    pub reverb: f32,
    /// Repeats after so many beats, each time with this share of the strength.
    #[serde(default)]
    pub echo: Option<(f32, f32)>,
    /// The intensity from which it plays along.
    #[serde(default)]
    pub from: f32,
    #[serde(default)]
    pub octave: i32,
}

#[derive(Clone, Debug, PartialEq)]
enum Item {
    Rest,
    Hold,
    Play(Vec<f32>, f32),
    Group(Vec<Item>),
}

/// Something an instrument plays. Times are in beats.
#[derive(Clone, Debug, PartialEq)]
struct Played {
    start: f32,
    hold: f32,
    pitches: Vec<f32>,
    strength: f32,
}

/// The frequency of a note such as `A4`, `F#3` or `Bb2`.
fn pitch(name: &str) -> Option<f32> {
    let mut letters = name.chars();
    let step = match letters.next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = letters.as_str();
    let (shift, octave) = match rest.strip_prefix('#') {
        Some(octave) => (1, octave),
        None => rest.strip_prefix('b').map_or((0, rest), |octave| (-1, octave)),
    };
    let octave: i32 = octave.parse().ok().filter(|octave| (0..=9).contains(octave))?;
    Some(440.0 * ((octave * 12 + step + shift - 57) as f32 / 12.0).exp2())
}

fn word(text: &str) -> Result<Item, String> {
    let (text, times) = match text.split_once('*') {
        Some((text, times)) => {
            let times = times.parse::<usize>().ok().filter(|times| (1..=32).contains(times));
            (text, times.ok_or_else(|| format!("`{text}*` needs a number from 1 to 32"))?)
        }
        None => (text, 1),
    };
    let item = match text {
        "." => Item::Rest,
        "-" => Item::Hold,
        _ => {
            let (notes, strength) = match (text.strip_suffix('!'), text.strip_suffix('?')) {
                (Some(notes), _) => (notes, 1.35),
                (_, Some(notes)) => (notes, 0.6),
                _ => (text, 1.0),
            };
            let one = |name: &str| if name == "x" { Some(Note::default().pitch) } else { pitch(name) };
            let pitches: Option<Vec<f32>> = notes.split('+').map(one).collect();
            Item::Play(
                pitches.ok_or_else(|| {
                    format!("`{text}` is not a note; there are C4, F#3, Bb2, C4+E4, x for a hit, . and -")
                })?,
                strength,
            )
        }
    };
    Ok(if times > 1 { Item::Group(vec![item; times]) } else { item })
}

fn bar(text: &str) -> Result<Vec<Item>, String> {
    let mut open = vec![Vec::new()];
    let spaced = text.replace('[', " [ ").replace(']', " ] ");
    let mut words = spaced.split_whitespace().peekable();
    while let Some(next) = words.next() {
        match next {
            "[" => open.push(Vec::new()),
            "]" => {
                let group = Item::Group(open.pop().unwrap_or_default());
                let times = words.next_if(|next| next.starts_with('*')).map(|times| word(&format!("x{times}")));
                let item = match times.transpose()? {
                    Some(Item::Group(times)) => Item::Group(vec![group; times.len()]),
                    _ => group,
                };
                open.last_mut().ok_or("there is a ] without a [")?.push(item);
            }
            _ => open.last_mut().ok_or("there is a ] without a [")?.push(word(next)?),
        }
    }
    if open.len() > 1 {
        return Err("a [ is never closed".to_owned());
    }
    Ok(open.remove(0))
}

/// Gives every note its time.
fn spread(items: &[Item], start: f32, length: f32, played: &mut Vec<Played>) {
    let share = length / items.len().max(1) as f32;
    for (i, item) in items.iter().enumerate() {
        let start = start + share * i as f32;
        match item {
            Item::Rest => {}
            Item::Hold => {
                if let Some(last) = played.last_mut().filter(|last| (last.start + last.hold - start).abs() < 1e-3) {
                    last.hold += share;
                }
            }
            Item::Play(pitches, strength) => {
                played.push(Played { start, hold: share, pitches: pitches.clone(), strength: *strength });
            }
            Item::Group(items) => spread(items, start, share, played),
        }
    }
}

impl SongText {
    /// Everything an instrument plays, and how many beats the song has.
    fn score(&self) -> Result<(BTreeMap<&str, Vec<Played>>, f32), String> {
        if !(20.0..=400.0).contains(&self.tempo) || !(1.0..=32.0).contains(&self.beats) {
            return Err("tempo has to be between 20 and 400, and beats between 1 and 32".to_owned());
        }
        let known = |names: Vec<&String>| names.into_iter().map(String::as_str).collect::<Vec<_>>().join(", ");
        let mut sections = BTreeMap::new();
        for (section, lines) in &self.sections {
            let mut bars = BTreeMap::new();
            for (instrument, text) in lines {
                if !self.instruments.contains_key(instrument) {
                    let known = known(self.instruments.keys().collect());
                    return Err(format!("section {section}: there is no instrument {instrument}; there are {known}"));
                }
                let read =
                    |(i, text)| bar(text).map_err(|e| format!("section {section}, {instrument}, bar {}: {e}", i + 1));
                let text = text.trim().trim_end_matches('|');
                bars.insert(instrument.as_str(), text.split('|').enumerate().map(read).collect::<Result<Vec<_>, _>>()?);
            }
            let longest = bars.values().map(Vec::len).max().unwrap_or(1);
            sections.insert(section, (bars, longest));
        }
        let mut score: BTreeMap<&str, Vec<Played>> = BTreeMap::new();
        let mut start = 0;
        for name in &self.order {
            let Some((lines, longest)) = sections.get(name) else {
                return Err(format!(
                    "order: there is no section {name}; there are {}",
                    known(self.sections.keys().collect())
                ));
            };
            for (instrument, bars) in lines {
                let played = score.entry(instrument).or_default();
                for (i, bar) in bars.iter().cycle().take(*longest).enumerate() {
                    spread(bar, (start + i) as f32 * self.beats, self.beats, played);
                }
            }
            start += longest;
        }
        if start == 0 {
            return Err("order names no section, so there is nothing to play".to_owned());
        }
        Ok((score, start as f32 * self.beats))
    }

    /// Plays the song. `read` gives the texts of the instruments.
    pub fn build(self, name: &str, text: &str, read: impl Fn(&str) -> Result<String, String>) -> Result<Sound, String> {
        let (score, beats) = self.score()?;
        let seconds = beats * 60.0 / self.tempo;
        if seconds > LONGEST {
            return Err(format!(
                "the song would take {:.0} minutes; {:.0} are allowed",
                seconds / 60.0,
                LONGEST / 60.0
            ));
        }
        let mut instruments = BTreeMap::new();
        for (name, instrument) in &self.instruments {
            let text = read(&instrument.sound)?;
            let trial = Note { hold: Some(0.5), ..Note::default() };
            calculate(&text, trial, Some(RATE as usize / 10)).map_err(|e| format!("{}: {e}", instrument.sound))?;
            instruments.insert(name.as_str(), text);
        }
        // Numbers cannot be compared or sorted as they are, their bits can.
        let layers: BTreeSet<u32> = self.instruments.values().map(|i| i.from.max(0.0).to_bits()).collect();
        let origin = || {
            instruments.values().fold(Origin::new("song").with(text.as_bytes()), |all, text| all.with(text.as_bytes()))
        };
        let waves = remember(
            origin,
            |reader| (0..layers.len()).map(|_| Wave::read(name, reader)).collect::<Option<Vec<_>>>(),
            |waves, writer| waves.iter().for_each(|wave| wave.write(writer)),
            || self.play(name, &score, &instruments, seconds, &layers),
        );
        let layers = waves
            .into_iter()
            .zip(layers)
            .map(|(wave, from)| Layer { from: f32::from_bits(from), ..Layer::new(vec![wave.into()], self.volume) });
        Ok(Sound {
            bus: Bus::Music,
            everywhere: true,
            reverb: 0.0,
            blocked: false,
            ..Sound::new(name, layers.collect())
        })
    }

    fn play(
        &self,
        name: &str,
        score: &BTreeMap<&str, Vec<Played>>,
        texts: &BTreeMap<&str, String>,
        seconds: f32,
        layers: &BTreeSet<u32>,
    ) -> Vec<Wave> {
        let beat = 60.0 / self.tempo;
        let tail = if self.looped { 0.0 } else { self.hall + 1.0 };
        let len = ((seconds + tail) * RATE as f32).round() as usize;
        let parts: Vec<Vec<[f32; 2]>> = layers
            .par_iter()
            .map(|layer| {
                let mut dry = vec![[0.0; 2]; len];
                let mut echoing = vec![[0.0; 2]; len];
                for (name, played) in score {
                    let instrument = &self.instruments[*name];
                    if instrument.from.max(0.0).to_bits() != *layer {
                        continue;
                    }
                    let line = self.line(instrument, &texts[name], played, len, beat);
                    for ((dry, echoing), one) in dry.iter_mut().zip(&mut echoing).zip(&line) {
                        for side in 0..2 {
                            dry[side] += one[side];
                            echoing[side] += one[side] * instrument.reverb;
                        }
                    }
                }
                let mut hall = Reverb::new(RATE);
                hall.set(Room { seconds: self.hall, ..Room::HALL });
                // The end of a loop still echoes in its beginning.
                let rounds = if self.looped { 2 } else { 1 };
                for round in 0..rounds {
                    for (dry, input) in dry.iter_mut().zip(&echoing) {
                        let echo = hall.process(*input);
                        if round + 1 == rounds {
                            (dry[0], dry[1]) = (dry[0] + echo[0] / 0.3, dry[1] + echo[1] / 0.3);
                        }
                    }
                }
                dry
            })
            .collect();
        // One loudness for all, or quiet layers would come out too loud.
        let together: Vec<f32> = (0..len)
            .into_par_iter()
            .flat_map_iter(|i| [0, 1].map(|side| parts.iter().map(|part| part[i][side]).sum()))
            .collect();
        let all = Wave::new(name, 2, &together, self.looped);
        let loudest = |samples: &[[f32; 2]]| samples.iter().flatten().fold(1e-6_f32, |peak, x| peak.max(x.abs()));
        let peak = together.iter().fold(1e-6_f32, |peak, x| peak.max(x.abs()));
        parts
            .par_iter()
            .map(|part| {
                let mut wave = Wave::new(name, 2, part.as_flattened(), self.looped);
                wave.gain = all.gain / peak * loudest(part);
                wave
            })
            .collect()
    }

    /// Everything that one instrument plays.
    fn line(&self, instrument: &InstrumentText, text: &str, played: &[Played], len: usize, beat: f32) -> Vec<[f32; 2]> {
        let sound = |note: Note| {
            let (channels, samples, _) = calculate(text, note, None).expect("a part of it worked");
            (channels, samples)
        };
        let (channels, trial) = sound(Note { hold: Some(0.5), ..Note::default() });
        let peak = trial.iter().fold(1e-6_f32, |peak, x| peak.max(x.abs()));
        let gain = Wave::new("", channels, &trial, false).gain / peak * decibels(instrument.volume);

        // Many notes are the same and only have to be worked out once.
        let mut notes = Vec::new();
        for (i, chord) in played.iter().enumerate() {
            let random = |what: u32| unit(hash(i as i32, what as i32, 77)) * 2.0 - 1.0;
            let start = (chord.start * beat + random(0) * self.loose).max(0.0);
            for pitch in &chord.pitches {
                let note = Note {
                    pitch: pitch * (instrument.octave as f32).exp2(),
                    hold: Some((chord.hold * beat * 1000.0).round() / 1000.0),
                    strength: chord.strength,
                    variant: i as u32 % 4,
                };
                notes.push((start, note, chord.strength * (1.0 + 0.12 * random(1)) * gain));
            }
        }
        let key = |note: &Note| {
            (note.pitch.to_bits(), note.hold.unwrap_or(0.0).to_bits(), note.strength.to_bits(), note.variant)
        };
        let different: BTreeMap<_, Note> = notes.iter().map(|(_, note, _)| (key(note), *note)).collect();
        let sounds: HashMap<_, _> = different.into_par_iter().map(|(key, note)| (key, sound(note))).collect();

        let mut line = vec![[0.0_f32; 2]; len];
        // Equally loud wherever it stands.
        let angle = (instrument.pan.clamp(-1.0, 1.0) + 1.0) * FRAC_PI_4;
        let sides = [angle.cos(), angle.sin()].map(|side| side * std::f32::consts::SQRT_2);
        for (start, note, gain) in &notes {
            let (channels, samples) = &sounds[&key(note)];
            let first = (start * RATE as f32) as usize;
            for (i, moment) in samples.chunks(*channels).enumerate() {
                let at = first + i;
                let at = if self.looped { at % len } else { at };
                let Some(out) = line.get_mut(at) else { break };
                for side in 0..2 {
                    out[side] += moment[side.min(channels - 1)] * gain * sides[side];
                }
            }
        }
        if let Some((beats, share)) = instrument.echo {
            let wait = ((beats * beat * RATE as f32) as usize).clamp(1, len.max(2) - 1);
            let share = share.clamp(0.0, 0.95);
            for i in 0..if self.looped { len * 2 } else { len } {
                // From one side to the other. In the second round a loop
                // already contains what is left of its end.
                let from = (i + len - wait) % len;
                if !self.looped && i < wait {
                    continue;
                }
                let [left, right] = line[from];
                let out = &mut line[i % len];
                if i < len {
                    (out[0], out[1]) = (out[0] + right * share, out[1] + left * share);
                } else if i - len < wait {
                    let faded = share * share;
                    (out[0], out[1]) = (out[0] + left * faded, out[1] + right * faded);
                }
            }
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Assets;

    fn played(text: &str) -> Vec<(f32, f32, usize)> {
        let mut played = Vec::new();
        spread(&bar(text).unwrap(), 0.0, 4.0, &mut played);
        played.iter().map(|note| (note.start, note.hold, note.pitches.len())).collect()
    }

    #[test]
    fn notes_have_the_right_pitch() {
        let close = |name: &str, hertz: f32| assert!((pitch(name).unwrap() - hertz).abs() < 0.01, "{name}");
        close("A4", 440.0);
        close("C4", 261.63);
        close("F#3", 185.0);
        close("Bb2", 116.54);
        assert_eq!((pitch("H4"), pitch("C"), pitch("C99")), (None, None, None));
    }

    #[test]
    fn a_bar_shares_its_time() {
        assert_eq!(played("C4 . E4+G4 -"), [(0.0, 1.0, 1), (2.0, 2.0, 2)]);
        assert_eq!(played("[C4 D4] x*2"), [(0.0, 1.0, 1), (1.0, 1.0, 1), (2.0, 1.0, 1), (3.0, 1.0, 1)]);
        assert_eq!(played("[x .]*2"), [(0.0, 1.0, 1), (2.0, 1.0, 1)]);
        assert!(bar("C4 [D4").unwrap_err().contains("never closed"));
        assert!(bar("C4 D4]").unwrap_err().contains("without a ["));
        assert!(bar("Q7").unwrap_err().starts_with("`Q7` is not a note"));
    }

    const SONG: &str = r#"(
        tempo: 120,
        instruments: {
            "bell": (sound: "bell.txt", reverb: 0.3, echo: (0.5, 0.4)),
            "drum": (sound: "drum.txt", from: 0.5, pan: 1),
        },
        sections: { "a": { "bell": "C4 E4 | G4 -", "drum": "x x x x" } },
        order: ["a", "a"],
    )"#;

    #[test]
    fn songs_become_layers_of_the_same_length() {
        let bell = "release = 0.6\nsound = sine(pitch) * decay(0.8)";
        let drum = "release = 0.1\nsound = white(variant) * decay(0.1)";
        let assets = Assets::from_texts(&[("a.song", SONG), ("bell.txt", bell), ("drum.txt", drum)]);
        let song = assets.sound("a.song").unwrap();
        assert_eq!((song.bus, song.everywhere, song.length()), (Bus::Music, true, None));
        assert_eq!(song.layers.iter().map(|layer| layer.from).collect::<Vec<_>>(), [0.0, 0.5]);
        // Four bars of four beats, two beats in a second.
        assert!(song.layers.iter().all(|layer| (layer.waves[0].seconds() - 8.0).abs() < 1e-3));
        let drums = &song.layers[1].waves[0];
        let level = |from: f32, ear: usize| {
            let from = (from * RATE as f32) as i64;
            (from..from + 2400).map(|i| drums.at(i)[ear].abs()).fold(0.0, f32::max)
        };
        assert!(level(0.5, 1) > 0.2 && level(0.5, 0) < 0.01, "drums are on the right");
        assert!(level(0.5, 1) > 5.0 * level(0.35, 1), "and on the beat");

        let wrong = SONG.replace("x x x x", "x x y");
        let assets = Assets::from_texts(&[("a.song", &wrong), ("bell.txt", bell), ("drum.txt", drum)]);
        let error = assets.sound("a.song").err().unwrap();
        assert!(error.starts_with("a.song: section a, drum, bar 1: `y` is not a note"), "{error}");
    }
}
