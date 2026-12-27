//! Recorded movements of a skeleton.

use std::{collections::BTreeMap, ops::Mul};

use ferrum_core::{Quat, Rotator, Vec3};
use serde::Deserialize;

use crate::{AssetId, Pose, Skeleton, model::other_side, skeleton::mix};

/// Values at points in time.
#[derive(Clone, Debug, Default)]
pub struct Track<T> {
    pub times: Vec<f32>,
    pub values: Vec<T>,
    /// Jumps from value to value instead of moving smoothly.
    pub stepped: bool,
}

/// The movement of one joint. Empty tracks leave it as it is at rest.
#[derive(Clone, Debug, Default)]
pub struct JointTrack {
    pub joint: String,
    pub translation: Track<Vec3>,
    pub rotation: Track<Quat>,
    pub scale: Track<Vec3>,
}

/// The weight of one morph target over time. Empty tracks leave the weight
/// at whatever the component or the file sets it to.
#[derive(Clone, Debug, Default)]
pub struct MorphTrack {
    /// The morph's name, as it came out of the file: `morph_0`, `smile`, ...
    pub morph: String,
    pub weight: Track<f32>,
}

#[derive(Clone)]
pub struct Clip {
    pub id: AssetId,
    pub name: String,
    /// Seconds.
    pub duration: f32,
    pub tracks: Vec<JointTrack>,
    /// Weight curves for the mesh's morph targets, by name.
    pub morphs: Vec<MorphTrack>,
    /// Names of moments, such as a foot touching the ground.
    pub events: Vec<(f32, String)>,
}

pub trait Blend: Copy {
    fn between(self, other: Self, t: f32) -> Self;
}

impl Blend for Vec3 {
    fn between(self, other: Self, t: f32) -> Self {
        self.lerp(other, t)
    }
}

impl Blend for Quat {
    fn between(self, other: Self, t: f32) -> Self {
        self.slerp(other, t)
    }
}

impl<T: Blend> Track<T> {
    pub fn sample(&self, time: f32) -> Option<T> {
        let next = self.times.partition_point(|t| *t <= time);
        if next == 0 || next == self.times.len() {
            return if next == 0 { self.values.first() } else { self.values.last() }.copied();
        }
        let (a, b) = (self.times[next - 1], self.times[next]);
        let t = if self.stepped { 0.0 } else { (time - a) / (b - a).max(1e-6) };
        Some(self.values[next - 1].between(self.values[next], t))
    }
}

impl Clip {
    /// Poses the skeleton as it is `time` seconds into the clip.
    pub fn sample(&self, skeleton: &Skeleton, time: f32, looping: bool) -> Pose {
        let time = if looping && self.duration > 0.0 { time.rem_euclid(self.duration) } else { time };
        let mut pose = skeleton.rest_pose();
        self.apply(&mut pose, &self.bind(skeleton), time);
        pose
    }

    /// Finds the joint that every track moves. Looking up names takes a while,
    /// so this is worth remembering.
    pub fn bind(&self, skeleton: &Skeleton) -> Vec<Option<usize>> {
        self.tracks.iter().map(|track| skeleton.find(&track.joint)).collect()
    }

    /// Moves the joints of a pose that this clip has something to say about.
    pub fn apply(&self, pose: &mut Pose, bound: &[Option<usize>], time: f32) {
        for (track, joint) in self.tracks.iter().zip(bound) {
            let Some(joint) = joint else { continue };
            let own = &mut pose.0[*joint];
            own.translation = track.translation.sample(time).unwrap_or(own.translation);
            own.rotation = track.rotation.sample(time).unwrap_or(own.rotation);
            own.scale = track.scale.sample(time).unwrap_or(own.scale);
        }
    }

    /// The weight of every morph this clip moves at one moment in time.
    /// Morphs the clip says nothing about are absent, so a caller can blend
    /// them over its own values.
    pub fn sample_morphs(&self, time: f32) -> Vec<(&str, f32)> {
        self.morphs
            .iter()
            .filter_map(|track| {
                let next = track.weight.times.partition_point(|t| *t <= time);
                let value = match next {
                    0 => track.weight.values.first().copied()?,
                    n if n == track.weight.times.len() => track.weight.values.last().copied()?,
                    n => {
                        let (a, b) = (track.weight.times[n - 1], track.weight.times[n]);
                        let t = if track.weight.stepped {
                            0.0
                        } else {
                            (time - a) / (b - a).max(1e-6)
                        };
                        track.weight.values[n - 1] + (track.weight.values[n] - track.weight.values[n - 1]) * t
                    }
                };
                Some((track.morph.as_str(), value))
            })
            .collect()
    }

    /// Joints it moves that the skeleton does not have.
    pub fn missing_joints(&self, skeleton: &Skeleton) -> Vec<&str> {
        let missing = |track: &&JointTrack| skeleton.find(&track.joint).is_none();
        self.tracks.iter().filter(missing).map(|track| track.joint.as_str()).collect()
    }

    /// Names of the moments that lie between two points in time.
    pub fn events_between(&self, from: f32, to: f32, looping: bool) -> Vec<&str> {
        if !looping || self.duration <= 0.0 {
            return self.events.iter().filter(|(t, _)| *t > from && *t <= to).map(|(_, name)| name.as_str()).collect();
        }
        let first_round = (from / self.duration).floor() as i32;
        let last_round = (to / self.duration).floor() as i32;
        let rounds = first_round..=last_round;
        rounds
            .flat_map(|round| {
                let start = round as f32 * self.duration;
                self.events.iter().filter(move |(t, _)| start + t > from && start + t <= to)
            })
            .map(|(_, name)| name.as_str())
            .collect()
    }
}

/// A time in seconds and what is reached by then.
pub type Key = (f32, (f32, f32, f32));

/// An animation written by hand: for every joint, turns in degrees at points
/// in time, compared to the pose at rest.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipText {
    pub duration: f32,
    /// Joins the end smoothly to the start.
    #[serde(default)]
    pub looping: bool,
    /// Pitch, yaw, roll.
    #[serde(default)]
    pub turn: BTreeMap<String, Vec<Key>>,
    /// Centimetres.
    #[serde(default)]
    pub shift: BTreeMap<String, Vec<Key>>,
    #[serde(default)]
    pub scale: BTreeMap<String, Vec<Key>>,
    #[serde(default)]
    pub events: Vec<(f32, String)>,
    /// Weight curves for morph targets, by name: `morph: {smile: [(0, 0), (1, 1)]}`.
    #[serde(default)]
    pub morph: BTreeMap<String, Vec<(f32, f32)>>,
    /// Moves the joints on the other side of the body the same way, this share
    /// of the duration later: 0.5 makes a gait, 0 a jump with both legs.
    #[serde(default)]
    pub other_side: Option<f32>,
}

/// How a layer meets the pose underneath: added on top, blended in, or
/// taking over.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BlendMode {
    /// The layer's turn multiplies the base and its translation adds.
    #[default]
    Additive,
    /// The sampled layer pose blends into the base by the weight.
    Mixed,
    /// The masked joints take the layer pose whole; the weight only gates
    /// the strip on and off.
    Replace,
}

/// One additive pose layer: a clip folded into a base pose, joint by joint.
/// The window makes it an NLA strip: it plays only between `start` and `end`.
#[derive(Clone)]
pub struct Layer {
    pub name: String,
    pub weight: f32,
    /// Which joint each slot of the pose belongs to; None means untouched.
    pub mask: Vec<Option<usize>>,
    pub clip: Clip,
    /// Seconds into the base clip the strip starts.
    pub start: f32,
    /// Seconds into the base clip the strip ends; 0 runs to the end.
    pub end: f32,
    /// How the layer meets the pose underneath.
    pub mode: BlendMode,
}

impl Layer {
    /// Whether the strip plays at `time`, and the local time within it.
    pub fn strip(&self, time: f32) -> Option<f32> {
        if time < self.start {
            return None;
        }
        if self.end > self.start && time >= self.end {
            return None;
        }
        Some(time - self.start)
    }
}

impl Layer {
    /// Folds the layer into `pose` according to its mode. Additive multiplies
    /// the layer's turn into the base and adds its translation, both scaled by
    /// the weight; mixed blends the sampled layer pose in by the weight;
    /// replace takes the masked joints over whole, the weight only gating the
    /// strip on and off.
    pub fn fold(&self, pose: &mut Pose, skeleton: &Skeleton, time: f32, weight: f32) {
        let Some(local) = self.strip(time) else {
            return;
        };
        let w = (self.weight * weight).clamp(0.0, 1.0);
        if w <= 0.0 {
            return;
        }
        let delta = self.clip.sample(skeleton, local, true);
        for (slot, held) in self.mask.iter().enumerate() {
            if held.is_none() {
                continue;
            }
            let d = &delta.0[slot];
            match self.mode {
                BlendMode::Additive => {
                    let rest = &skeleton.joints[slot].rest;
                    // A sampled clip carries the joint's rest in it; the layer
                    // only means to add what the rest does not already say.
                    let turn = Quat::slerp(Quat::IDENTITY, rest.rotation.conjugate() * d.rotation, w);
                    pose.0[slot].rotation = pose.0[slot].rotation * turn;
                    pose.0[slot].translation += (d.translation - rest.translation) * w;
                }
                BlendMode::Mixed => {
                    pose.0[slot] = mix(&pose.0[slot], d, w);
                }
                BlendMode::Replace => {
                    pose.0[slot] = d.clone();
                }
            }
        }
    }
}

/// A layer as written in a model file.
#[derive(Clone, Debug, Deserialize)]
pub struct LayerText {
    pub name: String,
    #[serde(default = "layer_weight")]
    pub weight: f32,
    /// Joint names the layer touches; empty means every joint.
    #[serde(default)]
    pub joints: Vec<String>,
    /// When the strip plays, in seconds into the base clip.
    #[serde(default)]
    pub start: f32,
    #[serde(default)]
    pub end: f32,
    /// How the layer meets the pose underneath; additive when unset.
    #[serde(default)]
    pub mode: BlendMode,
    pub clip: ClipText,
}

fn layer_weight() -> f32 {
    1.0
}

impl LayerText {
    pub fn build(&self, skeleton: &Skeleton) -> Result<Layer, String> {
        for name in &self.joints {
            if skeleton.find(name).is_none() {
                return Err(format!("layer {}: there is no joint {name}", self.name));
            }
        }
        let mask: Vec<Option<usize>> = skeleton
            .joints
            .iter()
            .enumerate()
            .map(|(i, joint)| {
                if self.joints.is_empty() || self.joints.iter().any(|n| n == &joint.name) {
                    Some(i)
                } else {
                    None
                }
            })
            .collect();
        let clip = self.clip.build(&self.name, skeleton)?;
        Ok(Layer {
            name: self.name.clone(),
            weight: self.weight,
            mask,
            clip,
            start: self.start,
            end: self.end,
            mode: self.mode,
        })
    }
}

/// Pictures per second that curves are turned into.
const RATE: f32 = 30.0;

impl ClipText {
    pub fn build(&self, name: &str, skeleton: &Skeleton) -> Result<Clip, String> {
        if self.duration <= 0.0 {
            return Err(format!("{name}: a duration of {} seconds is too short", self.duration));
        }
        let mut tracks: BTreeMap<String, JointTrack> = BTreeMap::new();
        for (written, kind) in [(&self.turn, 0), (&self.shift, 1), (&self.scale, 2)] {
            for (joint, keys) in &self.both_sides(written, kind) {
                let index = skeleton.find(joint).ok_or_else(|| {
                    let known: Vec<&str> = skeleton.joints.iter().map(|j| j.name.as_str()).collect();
                    format!("{name}: there is no joint {joint}; there are {}", known.join(", "))
                })?;
                if keys.is_empty() || !keys.is_sorted_by(|a, b| a.0 < b.0) {
                    return Err(format!("{name}, {joint}: times must go up"));
                }
                let rest = skeleton.joints[index].rest;
                let new = || JointTrack { joint: joint.clone(), ..Default::default() };
                let track = tracks.entry(joint.clone()).or_insert_with(new);
                let steps = (self.duration * RATE).ceil() as usize;
                let times: Vec<f32> = (0..=steps).map(|i| i as f32 * self.duration / steps as f32).collect();
                let curve: Vec<Vec3> = times.iter().map(|t| self.curve(keys, *t)).collect();
                match kind {
                    0 => {
                        let turn = |v: &Vec3| rest.rotation.mul(Rotator::new(v.x, v.y, v.z).to_quat()).normalize();
                        track.rotation = Track { times, values: curve.iter().map(turn).collect(), stepped: false };
                    }
                    1 => {
                        let values = curve.iter().map(|v| rest.translation + *v).collect();
                        track.translation = Track { times, values, stepped: false };
                    }
                    _ => track.scale = Track { times, values: curve, stepped: false },
                }
            }
        }
        let mut morphs: Vec<MorphTrack> = Vec::new();
        for (morph, keys) in &self.morph {
            if keys.is_empty() || !keys.is_sorted_by(|a, b| a.0 < b.0) {
                return Err(format!("{name}, {morph}: times must go up"));
            }
            let steps = (self.duration * RATE).ceil() as usize;
            let times: Vec<f32> = (0..=steps).map(|i| i as f32 * self.duration / steps as f32).collect();
            let values: Vec<f32> = times.iter().map(|t| self.weight_curve(keys, *t)).collect();
            morphs.push(MorphTrack {
                morph: morph.clone(),
                weight: Track { times, values, stepped: false },
            });
        }
        Ok(Clip {
            id: AssetId::new(),
            name: name.to_owned(),
            duration: self.duration,
            tracks: tracks.into_values().collect(),
            morphs,
            events: self.events.clone(),
        })
    }

    /// Adds the keys of joints that are only written for one side.
    fn both_sides(&self, written: &BTreeMap<String, Vec<Key>>, kind: u32) -> BTreeMap<String, Vec<Key>> {
        let mut all = written.clone();
        let Some(later) = self.other_side else { return all };
        for (joint, keys) in written {
            let other = other_side(joint);
            if other == *joint || written.contains_key(&other) {
                continue;
            }
            let mut moved: Vec<Key> = keys
                .iter()
                // A key at the very end of a loop repeats the first one.
                .filter(|(t, _)| !self.looping || *t < self.duration - 1e-4 || keys.len() == 1)
                .map(|(t, (x, y, z))| {
                    let t = t + later * self.duration;
                    let t = if self.looping { t.rem_euclid(self.duration) } else { t };
                    (
                        t,
                        if kind == 0 {
                            (*x, -y, -z)
                        } else if kind == 1 {
                            (*x, -y, *z)
                        } else {
                            (*x, *y, *z)
                        },
                    )
                })
                .collect();
            moved.sort_by(|a, b| a.0.total_cmp(&b.0));
            all.insert(other, moved);
        }
        all
    }

    /// A smooth curve through the keys that never swings past them.
    /// Linear weight between two keys, clamped at both ends.
    fn weight_curve(&self, keys: &[(f32, f32)], time: f32) -> f32 {
        let mut i = keys.partition_point(|(t, _)| *t <= time) as i32 - 1;
        if i < 0 {
            return keys.first().map(|(_, w)| *w).unwrap_or(0.0);
        }
        if i as usize >= keys.len() - 1 {
            return keys.last().map(|(_, w)| *w).unwrap_or(0.0);
        }
        let (ta, wa) = keys[i as usize];
        let (tb, wb) = keys[i as usize + 1];
        let t = if tb > ta { (time - ta) / (tb - ta) } else { 0.0 };
        wa + (wb - wa) * t.clamp(0.0, 1.0)
    }

    fn curve(&self, keys: &[Key], time: f32) -> Vec3 {
        let count = keys.len() as i32;
        let key = |i: i32| -> (f32, Vec3) {
            if self.looping && count > 1 {
                let round = i.div_euclid(count);
                let (t, v) = keys[i.rem_euclid(count) as usize];
                (t + round as f32 * self.duration, v.into())
            } else {
                let (t, v) = keys[i.clamp(0, count - 1) as usize];
                (t, v.into())
            }
        };
        let mut i = keys.partition_point(|(t, _)| *t <= time) as i32 - 1;
        // A last key right at the end of a loop stands for the first one again.
        if self.looping && count > 1 && (keys[count as usize - 1].0 - self.duration).abs() < 1e-4 {
            i = i.min(count - 2);
        }
        let (before, a, b, after) = (key(i - 1), key(i), key(i + 1), key(i + 2));
        if b.0 - a.0 < 1e-5 || (!self.looping && i < 0) {
            return if i < 0 { b.1 } else { a.1 };
        }
        // Monotone cubic interpolation after Fritsch and Carlson, per axis.
        let t = ((time - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
        let span = b.0 - a.0;
        let slope = |p: (f32, Vec3), q: (f32, Vec3)| (q.1 - p.1) / (q.0 - p.0).max(1e-5);
        let (left, middle, right) = (slope(before, a), slope(a, b), slope(b, after));
        let tangent = |p: Vec3, q: Vec3| {
            Vec3::from_array(std::array::from_fn(|k| {
                if p[k] * q[k] <= 0.0 { 0.0 } else { 2.0 * p[k] * q[k] / (p[k] + q[k]) }
            }))
        };
        let (start, end) = (tangent(left, middle), tangent(middle, right));
        let (t2, t3) = (t * t, t * t * t);
        a.1 * (2.0 * t3 - 3.0 * t2 + 1.0)
            + start * span * (t3 - 2.0 * t2 + t)
            + b.1 * (3.0 * t2 - 2.0 * t3)
            + end * span * (t3 - t2)
    }
}

#[cfg(test)]
mod tests {
    use ferrum_core::{Transform, vec3};

    use super::*;

    fn arm() -> Skeleton {
        Skeleton::new(vec![
            ("shoulder".to_owned(), None, Transform::IDENTITY),
            ("elbow".to_owned(), Some(0), Transform::at(vec3(30.0, 0.0, 0.0))),
        ])
    }

    fn clip(text: &str) -> Result<Clip, String> {
        ron::from_str::<ClipText>(text).map_err(|e| e.to_string())?.build("wave", &arm())
    }

    #[test]
    fn a_ron_clip_carries_morph_weight_curves() {
        let built = clip(r#"(duration: 2, morph: {"smile": [(0, 0), (1, 1), (2, 0)]})"#).expect("the clip builds");
        let at = |t: f32| {
            built.sample_morphs(t).iter().find(|(n, _)| *n == "smile").map(|(_, w)| *w)
        };
        assert_eq!(at(0.0), Some(0.0));
        let half = at(0.5).expect("half way in");
        assert!((half - 0.5).abs() < 0.05, "{half}");
        assert_eq!(at(1.0), Some(1.0));
        assert_eq!(at(2.0), Some(0.0));
    }

    #[test]
    fn two_strips_overlap_on_one_arm() {
        let skeleton = arm();
        let strip = |name: &str, start: f32, end: f32, dur: f32| -> Layer {
            let text = format!(
                "(name: \"{name}\", weight: 1.0, start: {start}, end: {end}, clip: (duration: {dur}, turn: {{\"elbow\": [(0, (0, 0, 0)), ({dur}, (0, 90, 0))]}}))"
            );
            ron::from_str::<LayerText>(&text).expect("the text parses").build(&skeleton).expect("the layer builds")
        };
        let wave = strip("wave", 0.0, 1.0, 1.0);
        let nod = strip("nod", 0.5, 2.0, 1.5);

        // A 90-degree yaw bends the elbow's quat z component to sin(45 deg).
        let bend_at = |time: f32| -> f32 {
            let mut pose = skeleton.rest_pose();
            for layer in [&wave, &nod] {
                layer.fold(&mut pose, &skeleton, time, 1.0);
            }
            pose.0[1].rotation.z
        };

        // Before wave starts and before nod starts: straight arm.
        assert!(bend_at(0.0).abs() < 1e-3, "nothing plays before the first strip");
        // Wave alone bends the elbow partway.
        let alone = bend_at(0.25);
        assert!(alone.abs() > 1e-3, "wave bends the elbow alone, got {alone}");
        // In the overlap both fold — a different mix than wave alone.
        let overlap = bend_at(0.75);
        assert!((overlap - alone).abs() > 1e-3, "the overlap folds both strips, got {overlap} vs {alone}");
        // Past wave's window only nod plays — it bends the arm on its own
        // timeline, to a different angle than the overlap moment.
        let after = bend_at(1.5);
        assert!(after > alone, "nod alone bends past the wave window, got {after} vs {alone}");
        assert!((after - overlap).abs() > 1e-3, "nod samples its own timeline, got {after} vs {overlap}");
        // Nod keeps bending as it nears its own end (local 1.4 of 1.5s).
        let near_end = bend_at(1.9);
        assert!(near_end > after, "nod bends further near its end, got {near_end} vs {after}");
        // The windows themselves:
        assert_eq!(wave.strip(1.5), None);
        assert_eq!(wave.strip(0.5), Some(0.5));
        assert_eq!(nod.strip(0.4), None);
        assert_eq!(nod.strip(1.0), Some(0.5));
        assert_eq!(nod.strip(2.0), None);
    }

    #[test]
    fn a_mixed_layer_blends_while_a_replace_layer_takes_over() {
        let skeleton = arm();
        let layer = |mode: &str, weight: f32| -> Layer {
            let text = format!(
                "(name: \"w\", weight: {weight}, mode: {mode}, clip: (duration: 1, turn: {{\"elbow\": [(0, (0, 0, 0)), (1, (0, 90, 0))]}}))"
            );
            ron::from_str::<LayerText>(&text).expect("the text parses").build(&skeleton).expect("the layer builds")
        };
        // Halfway through a 90-degree turn the elbow sits at 45 degrees: a
        // quat z of sin(22.5 deg).
        let bend = |l: &Layer, weight: f32| -> f32 {
            let mut pose = skeleton.rest_pose();
            l.fold(&mut pose, &skeleton, 0.5, weight);
            pose.0[1].rotation.z
        };
        let additive = bend(&layer("additive", 1.0), 1.0);
        let replace = bend(&layer("replace", 0.5), 1.0);
        let mixed = bend(&layer("mixed", 0.5), 1.0);
        assert!(additive > 0.3 && additive < 0.45, "additive takes the full turn, got {additive}");
        assert!(replace > 0.3 && replace < 0.45, "replace takes over regardless of weight, got {replace}");
        assert!(mixed > 0.1 && mixed < 0.3, "mixed blends halfway, got {mixed}");
    }

    #[test]
    fn morph_tracks_sample_between_keys() {
        let mut clip = Clip {
            id: AssetId::new(),
            name: "talk".to_owned(),
            duration: 2.0,
            tracks: Vec::new(),
            morphs: vec![MorphTrack {
                morph: "smile".to_owned(),
                weight: Track {
                    times: vec![0.0, 1.0, 2.0],
                    values: vec![0.0, 1.0, 0.0],
                    stepped: false,
                },
            }],
            events: Vec::new(),
        };
        let at = |t| clip.sample_morphs(t).iter().find(|(n, _)| *n == "smile").map(|(_, w)| *w);
        assert_eq!(at(0.5), Some(0.5));
        assert_eq!(at(1.5), Some(0.5));
        assert_eq!(at(3.0), Some(0.0), "past the end holds the last key");
        clip.morphs.push(MorphTrack {
            morph: "blink".to_owned(),
            weight: Track { times: vec![0.5], values: vec![1.0], stepped: true },
        });
        // A single-key track holds its one value everywhere, like Track::sample.
        assert_eq!(clip.sample_morphs(0.2).iter().find(|(n, _)| *n == "blink").map(|(_, w)| *w), Some(1.0));
        assert_eq!(clip.sample_morphs(0.6).iter().find(|(n, _)| *n == "blink").map(|(_, w)| *w), Some(1.0));
    }

    #[test]
    fn keys_are_hit_exactly_and_joined_smoothly() {
        let clip = clip(
            r#"(duration: 2, looping: true, turn: {"elbow": [(0, (0, 0, 0)), (1, (0, 60, 0))]},
                events: [(0.5, "up"), (1.5, "down")])"#,
        )
        .unwrap();
        let arm = arm();
        let yaw = |t: f32| clip.sample(&arm, t, true).0[1].rotator().yaw;
        assert!(yaw(0.0).abs() < 0.01 && (yaw(1.0) - 60.0).abs() < 0.01);
        assert!((yaw(0.5) - 30.0).abs() < 0.5 && (yaw(1.5) - 30.0).abs() < 0.5, "{} {}", yaw(0.5), yaw(1.5));
        assert!((yaw(1.999) - yaw(2.001)).abs() < 0.1, "the loop closes");
        let highest = (0..200).map(|i| yaw(i as f32 * 0.01)).fold(0.0, f32::max);
        assert!(highest < 60.1, "never past a key: {highest}");
        assert_eq!(clip.events_between(0.4, 1.6, true), ["up", "down"]);
        assert_eq!(clip.events_between(1.9, 2.6, true), ["up"]);
        assert_eq!(clip.events_between(3.9, 4.1, true), Vec::<&str>::new());
    }

    #[test]
    fn one_side_is_enough_for_a_gait() {
        let legs = Skeleton::new(vec![
            ("left_leg".to_owned(), None, Transform::IDENTITY),
            ("right_leg".to_owned(), None, Transform::IDENTITY),
        ]);
        let text = r#"(duration: 1, looping: true, other_side: 0.5,
            turn: {"left_leg": [(0, (30, 5, 0)), (0.4, (-30, 0, 0)), (1, (30, 5, 0))]})"#;
        let text: ClipText = crate::library::from_ron(text).unwrap();
        let clip = text.build("walk", &legs).unwrap();
        for t in [0.0, 0.1, 0.3, 0.75] {
            let left = clip.sample(&legs, t, true).0[0].rotator();
            let right = clip.sample(&legs, t + 0.5, true).0[1].rotator();
            assert!((left.pitch - right.pitch).abs() < 0.6 && (left.yaw + right.yaw).abs() < 0.2, "{left:?} {right:?}");
        }
    }

    #[test]
    fn joints_without_keys_stay_at_rest() {
        let clip = clip(r#"(duration: 1, shift: {"shoulder": [(0, (0, 0, 5))]})"#).unwrap();
        let pose = clip.sample(&arm(), 0.7, false);
        assert_eq!(pose.0[0].translation, vec3(0.0, 0.0, 5.0));
        assert_eq!(pose.0[1], arm().joints[1].rest);
    }

    #[test]
    fn mistakes_name_the_joint() {
        let error = clip(r#"(duration: 1, turn: {"knee": [(0, (0, 0, 0))]})"#).err().unwrap();
        assert_eq!(error, "wave: there is no joint knee; there are shoulder, elbow");
        let error = clip(r#"(duration: 1, turn: {"elbow": [(1, (0, 0, 0)), (0, (0, 0, 0))]})"#).err().unwrap();
        assert_eq!(error, "wave, elbow: times must go up");
    }
}
