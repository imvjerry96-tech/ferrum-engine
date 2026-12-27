//! Which movement plays when: states, the conditions that lead from one to
//! the next, and layers on top for parts of the body.
//!
//! ```ron
//! (
//!     model: "models/robot.ron",
//!     // Set by the game while it runs.
//!     numbers: {"speed": 0, "falling": 0, "carrying": 0},
//!     start: "Ground",
//!     states: {
//!         "Ground": Blend(by: ["speed"], moves: [
//!             (clip: "Idle", at: [0]), (clip: "Walk", at: [180]), (clip: "Run", at: [600]),
//!         ]),
//!         "Fall": Loop("Fall"),
//!         "Land": Once("Land"),
//!     },
//!     changes: [
//!         (to: "Fall", when: "falling", over: 0.15),
//!         (from: ["Fall"], to: "Land", when: "not falling", over: 0.05),
//!         // `done` runs from 0 to 1 over the clip, `time` counts seconds.
//!         (from: ["Land"], to: "Ground", when: "done > 0.7 or speed > 50", over: 0.2),
//!     ],
//!     layers: [(joints: ["left_arm", "right_arm"], play: Loop("Carry"), amount: "carrying", over: 0.2)],
//!     legs: [("left_thigh", "left_shin", "left_foot"), ("right_thigh", "right_shin", "right_foot")],
//! )
//! ```

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use ferrum_core::{Quat, Vec3};
use serde::Deserialize;

use crate::{
    AssetId, Clip, Model, Pose, Skeleton,
    formula::{Array, Question, Value, Values},
};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum PlayText {
    Loop(String),
    /// Holds its last moment.
    Once(String),
    /// Mixes clips by how close their places are to some numbers. All clips run
    /// in step, so that feet touch the ground together.
    Blend {
        by: Vec<String>,
        moves: Vec<MoveText>,
        /// How fast it runs compared to the clips.
        #[serde(default)]
        rate: Option<String>,
    },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveText {
    pub clip: String,
    pub at: Vec<f32>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeText {
    /// Any other state when empty.
    #[serde(default)]
    pub from: Vec<String>,
    pub to: String,
    pub when: String,
    /// Seconds until nothing is left of the old movement.
    #[serde(default = "short")]
    pub over: f32,
}

fn short() -> f32 {
    0.2
}

fn always() -> String {
    "1".to_owned()
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerText {
    /// These and everything that hangs on them.
    pub joints: Vec<String>,
    pub play: PlayText,
    #[serde(default = "always")]
    pub amount: String,
    #[serde(default = "short")]
    pub over: f32,
    /// Adds the movement to what is there instead of replacing it.
    #[serde(default)]
    pub add: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionText {
    pub model: String,
    #[serde(default)]
    pub numbers: BTreeMap<String, f32>,
    pub start: String,
    pub states: BTreeMap<String, PlayText>,
    #[serde(default)]
    pub changes: Vec<ChangeText>,
    #[serde(default)]
    pub layers: Vec<LayerText>,
    /// Thigh, shin and foot of every leg, for standing on uneven ground.
    #[serde(default)]
    pub legs: Vec<(String, String, String)>,
}

struct Play {
    by: Vec<String>,
    moves: Vec<(Arc<Clip>, Vec<f32>)>,
    looping: bool,
    rate: Option<Question>,
}

struct Change {
    from: Vec<usize>,
    to: usize,
    when: Question,
    over: f32,
}

struct Layer {
    joints: Vec<String>,
    play: Play,
    amount: Question,
    over: f32,
    add: bool,
}

/// A finished motion file. Shared by everybody who moves this way.
pub struct Motion {
    pub id: AssetId,
    pub name: String,
    model: Arc<Model>,
    numbers: BTreeMap<String, f32>,
    start: usize,
    states: Vec<(String, Play)>,
    changes: Vec<Change>,
    layers: Vec<Layer>,
    legs: Vec<[String; 3]>,
}

impl MotionText {
    /// `clip` finds clips written as `file#Name`.
    pub fn build(
        &self,
        name: &str,
        model: impl Fn(&str) -> Result<Arc<Model>, String>,
        clip: impl Fn(&str) -> Result<Arc<Clip>, String>,
    ) -> Result<Motion, String> {
        let model = model(&self.model)?;
        let Some(skeleton) = &model.mesh.skeleton else { return Err(format!("{} has no joints to move", self.model)) };
        let joint = |wanted: &str| match skeleton.find(wanted) {
            Some(_) => Ok(wanted.to_owned()),
            None => {
                let known: Vec<&str> = skeleton.joints.iter().map(|j| j.name.as_str()).collect();
                Err(format!("there is no joint {wanted}; there are {}", known.join(", ")))
            }
        };
        let find = |wanted: &str| match model.clip(wanted) {
            Some(clip) => Ok(clip.clone()),
            None if wanted.contains('#') => clip(wanted),
            None => {
                let known: Vec<&str> = model.clips.iter().map(|c| c.name.as_str()).collect();
                Err(format!("{} has no clip {wanted}; there are {}", self.model, known.join(", ")))
            }
        };
        let mut known = values_of(&self.numbers);
        for name in ["time", "done"] {
            known.insert(name.to_owned(), Value::Number(Array::Same(0.0)));
        }
        let question = |text: &str| {
            let question = Question::parse(text)?;
            question.ask(&known).map(|_| question).map_err(|e| format!("\"{text}\": {e}"))
        };
        let play = |text: &PlayText| -> Result<Play, String> {
            let single = |name: &str, looping| {
                Ok(Play { by: Vec::new(), moves: vec![(find(name)?, Vec::new())], looping, rate: None })
            };
            match text {
                PlayText::Loop(name) => single(name, true),
                PlayText::Once(name) => single(name, false),
                PlayText::Blend { by, moves, rate } => {
                    if let Some(unknown) = by.iter().find(|name| !self.numbers.contains_key(*name)) {
                        return Err(format!("{unknown} is not listed in numbers"));
                    }
                    if moves.is_empty() || moves.iter().any(|m| m.at.len() != by.len()) {
                        return Err(format!("every move needs {} numbers in `at`", by.len()));
                    }
                    let found = moves.iter().map(|m| Ok((find(&m.clip)?, m.at.clone()))).collect::<Result<_, String>>();
                    let rate = rate.as_deref().map(question).transpose()?;
                    Ok(Play { by: by.clone(), moves: found?, looping: true, rate })
                }
            }
        };
        let names: Vec<&str> = self.states.keys().map(String::as_str).collect();
        let state = |wanted: &str| {
            let place = names.iter().position(|name| *name == wanted);
            place.ok_or_else(|| format!("there is no state {wanted}; there are {}", names.join(", ")))
        };
        let states = self.states.iter().map(|(name, text)| {
            let play = play(text).map_err(|e| format!("state {name}: {e}"))?;
            Ok((name.clone(), play))
        });
        let changes = self.changes.iter().map(|change| {
            Ok(Change {
                from: change.from.iter().map(|name| state(name)).collect::<Result<_, String>>()?,
                to: state(&change.to)?,
                when: question(&change.when)?,
                over: change.over,
            })
        });
        let layers = self.layers.iter().map(|layer| {
            Ok(Layer {
                joints: layer.joints.iter().map(|name| joint(name)).collect::<Result<_, String>>()?,
                play: play(&layer.play)?,
                amount: question(&layer.amount)?,
                over: layer.over,
                add: layer.add,
            })
        });
        let legs = self.legs.iter().map(|(hip, knee, foot)| Ok([joint(hip)?, joint(knee)?, joint(foot)?]));
        Ok(Motion {
            id: AssetId::new(),
            name: name.to_owned(),
            numbers: self.numbers.clone(),
            start: state(&self.start)?,
            states: states.collect::<Result<_, String>>()?,
            changes: changes.collect::<Result<_, String>>()?,
            layers: layers.collect::<Result<_, String>>()?,
            legs: legs.collect::<Result<_, String>>()?,
            model: model.clone(),
        })
    }
}

fn values_of(numbers: &BTreeMap<String, f32>) -> Values {
    numbers.iter().map(|(name, x)| (name.clone(), Value::Number(Array::Same(*x)))).collect()
}

impl Motion {
    /// Plays one clip over and over.
    pub fn of_clip(model: Arc<Model>, clip: Arc<Clip>) -> Self {
        let play = Play { by: Vec::new(), moves: vec![(clip.clone(), Vec::new())], looping: true, rate: None };
        Self {
            id: AssetId::new(),
            name: clip.name.clone(),
            model,
            numbers: BTreeMap::new(),
            start: 0,
            states: vec![(clip.name.clone(), play)],
            changes: Vec::new(),
            layers: Vec::new(),
            legs: Vec::new(),
        }
    }

    /// Finds one of the clips that came with the model.
    pub fn clip(&self, name: &str) -> Option<&Arc<Clip>> {
        self.model.clip(name)
    }
}

impl Play {
    /// How much every move counts. In between two places the closer one counts
    /// more (gradient bands, after Rune Skovbo Johansen).
    fn weights(&self, values: &Values) -> Vec<f32> {
        if self.moves.len() < 2 {
            return vec![1.0; self.moves.len()];
        }
        let here: Vec<f32> = self.by.iter().map(|name| number(values, name)).collect();
        let along = |from: &[f32], to: &[f32]| {
            let (mut dot, mut length) = (0.0, 0.0);
            for i in 0..here.len() {
                dot += (here[i] - from[i]) * (to[i] - from[i]);
                length += (to[i] - from[i]).powi(2);
            }
            if length > 0.0 { (1.0 - dot / length).clamp(0.0, 1.0) } else { 1.0 }
        };
        let mut weights: Vec<f32> = self
            .moves
            .iter()
            .map(|(_, own)| self.moves.iter().map(|(_, other)| along(own, other)).fold(1.0, f32::min))
            .collect();
        let total: f32 = weights.iter().sum();
        weights.iter_mut().for_each(|w| *w = if total > 0.0 { *w / total } else { 0.0 });
        weights
    }
}

fn number(values: &Values, name: &str) -> f32 {
    values.get(name).map_or(0.0, |value| value.channel(0).at(0))
}

/// Where a play is: rounds of its clip, so 2.5 is halfway through the third.
#[derive(Clone, Copy, Default)]
struct Head {
    rounds: f32,
}

/// Lets the old movement run out while the new one takes over. The gap between
/// both closes smoothly, starting with the speed that everything had
/// (inertialization, after David Bollo, "Inertialization", GDC 2018).
struct Handover {
    time: f32,
    over: f32,
    joints: Vec<Gap>,
}

struct Gap {
    way: Vec3,
    shift: Quintic,
    axis: Vec3,
    turn: Quintic,
    scale: Vec3,
}

/// Falls from a value to 0, starting at a given speed and ending at rest.
#[derive(Clone, Copy)]
struct Quintic {
    factors: [f32; 6],
    end: f32,
}

impl Quintic {
    fn new(value: f32, speed: f32, end: f32) -> Self {
        let speed = speed.min(0.0);
        // Never swings past zero.
        let end = if speed < 0.0 { end.min(-5.0 * value / speed) } else { end };
        if value <= 1e-6 || end <= 1e-4 {
            return Self { factors: [0.0; 6], end: 0.0 };
        }
        let (t, t2, t3) = (end, end * end, end * end * end);
        let pull = ((-8.0 * speed * t - 20.0 * value) / t2).max(0.0);
        Self {
            factors: [
                value,
                speed,
                pull / 2.0,
                -(3.0 * pull * t2 + 12.0 * speed * t + 20.0 * value) / (2.0 * t3),
                (3.0 * pull * t2 + 16.0 * speed * t + 30.0 * value) / (2.0 * t3 * t),
                -(pull * t2 + 6.0 * speed * t + 12.0 * value) / (2.0 * t3 * t2),
            ],
            end,
        }
    }

    fn at(&self, t: f32) -> f32 {
        if t >= self.end { 0.0 } else { self.factors.iter().rev().fold(0.0, |sum, f| sum * t + f) }
    }
}

impl Handover {
    /// `last` and `before` are the two poses shown most recently.
    fn new(last: &Pose, before: &Pose, dt: f32, target: &Pose, over: f32) -> Self {
        let joints = target.0.iter().zip(last.0.iter().zip(&before.0)).map(|(target, (last, before))| {
            let (gap, old_gap) = (last.translation - target.translation, before.translation - target.translation);
            let distance = gap.length();
            let way = if distance > 1e-5 { gap / distance } else { Vec3::ZERO };
            let turn = shortest(last.rotation * target.rotation.inverse());
            let old_turn = shortest(before.rotation * target.rotation.inverse());
            let (axis, angle) = turn.to_axis_angle();
            let old_angle = 2.0 * old_turn.xyz().dot(axis).atan2(old_turn.w);
            Gap {
                way,
                shift: Quintic::new(distance, (distance - old_gap.dot(way)) / dt.max(1e-4), over),
                axis,
                turn: Quintic::new(angle, (angle - old_angle) / dt.max(1e-4), over),
                scale: last.scale - target.scale,
            }
        });
        Self { time: 0.0, over, joints: joints.collect() }
    }

    fn apply(&self, pose: &mut Pose) {
        let left = (1.0 - self.time / self.over).clamp(0.0, 1.0);
        for (own, gap) in pose.0.iter_mut().zip(&self.joints) {
            own.translation += gap.way * gap.shift.at(self.time);
            own.rotation = (Quat::from_axis_angle(gap.axis, gap.turn.at(self.time)) * own.rotation).normalize();
            own.scale += gap.scale * left * left * (3.0 - 2.0 * left);
        }
    }
}

fn shortest(turn: Quat) -> Quat {
    if turn.w < 0.0 { -turn } else { turn }
}

/// A clip started by the game: a wave, a hit, a cheer.
struct Shot {
    clip: Arc<Clip>,
    mask: Vec<f32>,
    time: f32,
    over: f32,
}

/// Moves one body along a [`Motion`].
pub struct Animator {
    motion: Arc<Motion>,
    skeleton: Arc<Skeleton>,
    /// Joints moved by the tracks of a clip.
    bound: HashMap<AssetId, Vec<Option<usize>>>,
    values: Values,
    state: usize,
    head: Head,
    since: f32,
    layers: Vec<(Head, f32, Vec<f32>)>,
    shots: Vec<Shot>,
    handover: Option<Handover>,
    turns: BTreeMap<usize, Quat>,
    legs: Vec<[usize; 3]>,
    rest: Pose,
    /// What the clips say, now and one frame ago.
    base: Pose,
    base_before: Pose,
    last_dt: f32,
    pose: Pose,
    events: Vec<String>,
    /// Morph weights the current clips asked for this frame.
    morphs: Vec<(String, f32)>,
}

impl Animator {
    pub fn new(motion: Arc<Motion>, skeleton: Arc<Skeleton>) -> Self {
        let rest = skeleton.rest_pose();
        let find = |name: &String| skeleton.find(name);
        let mask = |joints: &[String]| mask(&skeleton, joints.iter().filter_map(find));
        let mut animator = Self {
            layers: motion.layers.iter().map(|layer| (Head::default(), 0.0, mask(&layer.joints))).collect(),
            legs: motion.legs.iter().filter_map(|leg| Some([find(&leg[0])?, find(&leg[1])?, find(&leg[2])?])).collect(),
            bound: HashMap::new(),
            values: values_of(&motion.numbers),
            state: motion.start,
            head: Head::default(),
            since: 0.0,
            shots: Vec::new(),
            handover: None,
            turns: BTreeMap::new(),
            base: rest.clone(),
            base_before: rest.clone(),
            last_dt: 0.0,
            pose: rest.clone(),
            rest,
            events: Vec::new(),
            morphs: Vec::new(),
            motion,
            skeleton,
        };
        animator.update(0.0);
        animator
    }

    pub fn motion(&self) -> &Arc<Motion> {
        &self.motion
    }

    pub fn skeleton(&self) -> &Arc<Skeleton> {
        &self.skeleton
    }

    /// Changes one of the numbers listed in the motion file.
    pub fn set(&mut self, name: &str, value: f32) -> Result<(), String> {
        match self.values.get_mut(name) {
            Some(own) => {
                *own = Value::Number(Array::Same(value));
                Ok(())
            }
            None => {
                let known: Vec<&str> = self.motion.numbers.keys().map(String::as_str).collect();
                Err(format!("{} has no number {name}; there are {}", self.motion.name, known.join(", ")))
            }
        }
    }

    /// Starts a clip on top of everything else, on a joint and all below it or
    /// on the whole body. It fades in and out over some seconds.
    pub fn play(&mut self, clip: Arc<Clip>, joint: Option<&str>, over: f32) -> Result<(), String> {
        let mask = match joint {
            None => vec![1.0; self.rest.0.len()],
            Some(name) => {
                let joint = self.skeleton.find(name).ok_or_else(|| format!("there is no joint {name}"))?;
                mask(&self.skeleton, [joint].into_iter())
            }
        };
        self.shots.push(Shot { clip, mask, time: 0.0, over });
        Ok(())
    }

    /// Turns a joint further than the clips do, as seen from the model, until
    /// told otherwise.
    pub fn turn(&mut self, joint: &str, turn: Quat) -> Result<(), String> {
        let index = self.skeleton.find(joint).ok_or_else(|| format!("there is no joint {joint}"))?;
        self.turns.insert(index, turn);
        Ok(())
    }

    pub fn state(&self) -> &str {
        &self.motion.states[self.state].0
    }

    /// The morph weights the clips asked for, newest first. Empty when no
    /// clip moves any target.
    pub fn morph_weights(&self) -> &[(String, f32)] {
        &self.morphs
    }

    pub fn pose(&self) -> &Pose {
        &self.pose
    }

    /// The pose as it is shown. Changes last until the next update.
    pub fn pose_mut(&mut self) -> &mut Pose {
        &mut self.pose
    }

    pub fn legs(&self) -> &[[usize; 3]] {
        &self.legs
    }

    /// Names of the moments that went by during the last update.
    pub fn take_events(&mut self) -> Vec<String> {
        std::mem::take(&mut self.events)
    }

    pub fn update(&mut self, dt: f32) {
        let motion = self.motion.clone();
        self.since += dt;
        // Weights describe the clips of THIS frame; a clip that stops moving
        // a target hands it back to whatever set it last.
        self.morphs.clear();
        let mut over = None;
        // Several changes may follow each other at once, but not in circles.
        for _ in 0..4 {
            let done = if motion.states[self.state].1.looping { self.head.rounds } else { self.head.rounds.min(1.0) };
            self.values.insert("time".to_owned(), Value::Number(Array::Same(self.since)));
            self.values.insert("done".to_owned(), Value::Number(Array::Same(done)));
            let fits = |change: &&Change| {
                let here =
                    if change.from.is_empty() { change.to != self.state } else { change.from.contains(&self.state) };
                here && change.when.ask(&self.values).is_ok_and(|answer| answer > 0.5)
            };
            let Some(change) = motion.changes.iter().find(fits) else { break };
            self.state = change.to;
            self.head = Head::default();
            self.since = 0.0;
            over = Some(change.over);
        }

        let play = &motion.states[self.state].1;
        let mut base = self.rest.clone();
        self.advance(play, &mut base, dt, None);
        if let Some(over) = over.filter(|over| *over > 0.0 && self.last_dt > 0.0) {
            self.handover = Some(Handover::new(&self.base, &self.base_before, self.last_dt, &base, over));
        }
        if let Some(handover) = &mut self.handover {
            handover.time += if over.is_some() { 0.0 } else { dt };
            if handover.time < handover.over {
                handover.apply(&mut base);
            } else {
                self.handover = None;
            }
        }
        if dt > 0.0 {
            self.base_before = std::mem::replace(&mut self.base, base.clone());
            self.last_dt = dt;
        }

        for (index, layer) in motion.layers.iter().enumerate() {
            let target = layer.amount.ask(&self.values).unwrap_or(0.0).clamp(0.0, 1.0);
            let amount = &mut self.layers[index].1;
            let step = if layer.over > 0.0 { dt / layer.over } else { 1.0 };
            *amount += (target - *amount).clamp(-step, step);
            let amount = *amount;
            if amount <= 0.0 {
                self.layers[index].0 = Head::default();
                continue;
            }
            let mut own = self.rest.clone();
            self.advance(&layer.play, &mut own, dt, Some(index));
            let mask = &self.layers[index].2;
            if layer.add {
                for (i, own) in own.0.iter_mut().enumerate().filter(|(i, _)| mask[*i] <= 0.0) {
                    *own = self.rest.0[i];
                }
                base.add(&own, &self.rest, amount);
            } else {
                base.blend_masked(&own, |i| mask[i] * amount);
            }
        }

        let mut shots = std::mem::take(&mut self.shots);
        shots.retain_mut(|shot| {
            let before = shot.time;
            shot.time += dt;
            self.events.extend(shot.clip.events_between(before, shot.time, false).into_iter().map(str::to_owned));
            let edge = shot.over.max(1e-3);
            let amount = (shot.time / edge).min((shot.clip.duration - shot.time) / edge).clamp(0.0, 1.0);
            let amount = amount * amount * (3.0 - 2.0 * amount);
            let mut own = self.rest.clone();
            let bound = self.bound.entry(shot.clip.id).or_insert_with(|| shot.clip.bind(&self.skeleton));
            shot.clip.apply(&mut own, bound, shot.time);
            base.blend_masked(&own, |i| shot.mask[i] * amount);
            shot.time < shot.clip.duration
        });
        self.shots = shots;

        for (joint, turn) in &self.turns {
            self.skeleton.turn(&mut base, *joint, *turn);
        }
        self.pose = base;
    }

    /// Moves the head of a play (of the state, or of a layer) and applies its clips.
    fn advance(&mut self, play: &Play, pose: &mut Pose, dt: f32, layer: Option<usize>) {
        let weights = play.weights(&self.values);
        let duration: f32 = play.moves.iter().zip(&weights).map(|((clip, _), w)| clip.duration * w).sum();
        let rate = play.rate.as_ref().and_then(|rate| rate.ask(&self.values).ok()).unwrap_or(1.0);
        let head = layer.map_or(&mut self.head, |layer| &mut self.layers[layer].0);
        let before = head.rounds;
        head.rounds += dt * rate / duration.max(1e-3);
        let now = head.rounds;
        let place = |rounds: f32| if play.looping { rounds.rem_euclid(1.0) } else { rounds.min(1.0) };

        let mut total = 0.0;
        for ((clip, _), weight) in play.moves.iter().zip(&weights).filter(|(_, w)| **w > 0.0) {
            total += weight;
            let mut own = self.rest.clone();
            let bound = self.bound.entry(clip.id).or_insert_with(|| clip.bind(&self.skeleton));
            clip.apply(&mut own, bound, place(now) * clip.duration);
            for (name, weight) in clip.sample_morphs(place(now) * clip.duration) {
                if let Some(slot) = self.morphs.iter_mut().find(|(held, _)| held == name) {
                    slot.1 = weight;
                } else {
                    self.morphs.push((name.to_owned(), weight));
                }
            }
            pose.blend(&own, weight / total);
        }
        let strongest = play.moves.iter().zip(&weights).max_by(|a, b| a.1.total_cmp(b.1));
        if let Some(((clip, _), _)) = strongest {
            let events = clip.events_between(before * clip.duration, now * clip.duration, play.looping);
            self.events.extend(events.into_iter().map(str::to_owned));
        }
    }
}

fn mask(skeleton: &Skeleton, roots: impl Iterator<Item = usize>) -> Vec<f32> {
    let mut mask = vec![0.0; skeleton.joints.len()];
    for root in roots {
        for (own, inside) in mask.iter_mut().zip(skeleton.branch(root)) {
            *own = f32::max(*own, f32::from(inside));
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use crate::Assets;

    use super::*;

    const ARM: &str = r#"(
        joints: [(name: "shoulder"), (name: "elbow", parent: "shoulder", at: (30, 0, 0)), (name: "head", at: (0, 0, 40))],
        parts: [(shape: Box(size: (60, 5, 5)), at: (30, 0, 0), joint: "shoulder")],
        clips: {
            "Rest": (duration: 1, turn: {"shoulder": [(0, (0, 0, 0))]}),
            "Up": (duration: 2, turn: {"shoulder": [(0, (80, 0, 0))]}, events: [(0.5, "tick")]),
            "Side": (duration: 1, turn: {"shoulder": [(0, (0, 60, 0))]}),
            "Swing": (duration: 0.5, turn: {"shoulder": [(0, (0, 0, 0)), (0.5, (50, 0, 0))]}),
            "Nod": (duration: 0.6, turn: {"head": [(0, (-30, 0, 0))]}),
        },
    )"#;

    const MOTION: &str = r#"(
        model: "arm.ron",
        numbers: {"speed": 0, "nodding": 0},
        start: "Move",
        states: {
            "Move": Blend(by: ["speed"], moves: [(clip: "Rest", at: [0]), (clip: "Up", at: [100]), (clip: "Side", at: [300])]),
            "Swing": Once("Swing"),
        },
        changes: [
            (from: ["Move"], to: "Swing", when: "speed > 900", over: 0.3),
            (from: ["Swing"], to: "Move", when: "done > 0.99", over: 0.3),
        ],
        layers: [(joints: ["head"], play: Loop("Nod"), amount: "nodding", over: 0.1)],
    )"#;

    fn animator(motion: &str) -> Result<Animator, String> {
        let assets = Assets::from_texts(&[("arm.ron", ARM), ("motion.ron", motion)]);
        let skeleton = assets.mesh("arm.ron")?.skeleton.clone().unwrap();
        Ok(Animator::new(assets.motion("motion.ron")?, skeleton))
    }

    fn pitch(animator: &Animator, joint: usize) -> f32 {
        animator.pose().0[joint].rotator().pitch
    }

    #[test]
    fn clips_mix_by_a_number() {
        let mut arm = animator(MOTION).unwrap();
        for (speed, expected) in [(0.0, 0.0), (50.0, 40.0), (100.0, 80.0), (-20.0, 0.0)] {
            arm.set("speed", speed).unwrap();
            arm.update(0.01);
            assert!((pitch(&arm, 0) - expected).abs() < 0.1, "{speed}: {}", pitch(&arm, 0));
        }
        arm.set("speed", 500.0).unwrap();
        arm.update(0.01);
        assert!((arm.pose().0[0].rotator().yaw - 60.0).abs() < 0.1, "the last one counts beyond the end");
        assert!(arm.set("sped", 1.0).unwrap_err().ends_with("has no number sped; there are nodding, speed"));
    }

    #[test]
    fn states_change_without_a_jump() {
        let mut arm = animator(MOTION).unwrap();
        let mut last = 0.0;
        let mut steepest: f32 = 0.0;
        let mut states = Vec::new();
        for frame in 0..180_i32 {
            // Raise the arm, then swing, then carry on.
            arm.set("speed", if frame == 60 { 1000.0 } else { 100.0 }).unwrap();
            arm.update(1.0 / 60.0);
            if frame > 1 {
                steepest = steepest.max((pitch(&arm, 0) - last).abs());
            }
            last = pitch(&arm, 0);
            if states.last().is_none_or(|(_, state)| state != arm.state()) {
                states.push((frame, arm.state().to_owned()));
            }
        }
        let names: Vec<&str> = states.iter().map(|(_, state)| state.as_str()).collect();
        assert_eq!(names, ["Move", "Swing", "Move"]);
        assert!((states[2].0 - states[1].0 - 30).abs() <= 1, "the swing takes half a second: {states:?}");
        assert!(steepest < 9.0, "80 degrees in 0.3 seconds, not in one frame: {steepest}");
        assert!((last - 80.0).abs() < 0.1);
    }

    #[test]
    fn layers_and_shots_move_only_their_joints() {
        let mut arm = animator(MOTION).unwrap();
        arm.set("speed", 100.0).unwrap();
        arm.set("nodding", 1.0).unwrap();
        (0..20).for_each(|_| arm.update(0.01));
        assert!((pitch(&arm, 0) - 80.0).abs() < 0.1 && (pitch(&arm, 2) + 30.0).abs() < 0.1);

        let swing = arm.motion().clip("Side").unwrap().clone();
        arm.play(swing, Some("shoulder"), 0.1).unwrap();
        (0..50).for_each(|_| arm.update(0.01));
        assert!((arm.pose().0[0].rotator().yaw - 60.0).abs() < 0.1 && (pitch(&arm, 2) + 30.0).abs() < 0.1);
        (0..60).for_each(|_| arm.update(0.01));
        assert!((pitch(&arm, 0) - 80.0).abs() < 0.1, "a shot ends by itself");
    }

    #[test]
    fn moments_are_reported_once_per_round() {
        let mut arm = animator(MOTION).unwrap();
        arm.set("speed", 100.0).unwrap();
        (0..500).for_each(|_| arm.update(0.01));
        assert_eq!(arm.take_events(), ["tick", "tick", "tick"], "at 0.5, 2.5 and 4.5 seconds");
        assert!(arm.take_events().is_empty());
    }

    #[test]
    fn mistakes_say_what_would_have_worked() {
        let error = |from: &str, to: &str| animator(&MOTION.replace(from, to)).err().unwrap();
        assert_eq!(
            error("Once(\"Swing\")", "Once(\"Swim\")"),
            "motion.ron: state Swing: arm.ron has no clip Swim; there are Nod, Rest, Side, Swing, Up"
        );
        assert_eq!(
            error("to: \"Swing\"", "to: \"Swnig\""),
            "motion.ron: there is no state Swnig; there are Move, Swing"
        );
        assert!(error("speed > 900", "spd > 900").contains("\"spd > 900\": there is no spd; there are done, nodding"));
        assert!(error("[\"head\"]", "[\"haed\"]").contains("there is no joint haed; there are shoulder, elbow, head"));
    }
}
