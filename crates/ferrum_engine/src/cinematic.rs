//! A cutscene: tracks of keys played in time order, for camera, actors and sound.
//!
//! A cinematic is a text file. Every track names an actor and gives keys, each
//! with a time and a place. Between two keys the actor goes in a straight line
//! or smoothly, and after the last key it stays where it is. A sound track says
//! when a sound starts and where it comes from.

use serde::{Deserialize, Serialize};

use ferrum_core::{Quat, Transform, Vec3};

use crate::World;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Cinematic {
    pub duration: f32,
    #[serde(default)]
    pub camera: Option<CameraTrack>,
    /// Cameras to cut between; each one is active from `at` for `duration`.
    #[serde(default)]
    pub cameras: Vec<CameraClip>,
    /// Things to happen at a moment: play a motion on an actor.
    #[serde(default)]
    pub events: Vec<Event>,
    /// Start over at the end instead of stopping.
    #[serde(default)]
    pub repeat: bool,
    #[serde(default)]
    pub actors: Vec<ActorTrack>,
    #[serde(default)]
    pub sounds: Vec<SoundTrack>,
}

/// One camera in a cut: it carries from `at` for `duration`.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CameraClip {
    /// The actor that carries the camera.
    pub target: String,
    pub keys: Vec<Key>,
    /// When the cut to this camera happens.
    #[serde(default)]
    pub at: f32,
    /// How long it stays; None means until the next cut.
    #[serde(default)]
    pub duration: Option<f32>,
}

/// Something that happens once, at a moment: play a motion on an actor.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Event {
    pub at: f32,
    /// The actor that carries the mesh.
    pub target: String,
    /// The motion to play, as in the level, for example "models/robot.ron#Cheer".
    pub clip: String,
    /// One joint to play, or None for the body.
    #[serde(default)]
    pub joint: Option<String>,
    /// Time the motion takes to blend in.
    #[serde(default)]
    pub over: Option<f32>,
    /// A sound to play at the same moment, at the actor.
    #[serde(default)]
    pub sound: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CameraTrack {
    /// The actor that carries the camera.
    pub target: String,
    pub keys: Vec<Key>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ActorTrack {
    pub target: String,
    pub keys: Vec<Key>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Key {
    pub at: f32,
    pub location: [f32; 3],
    /// x, y, z, w of the rotation. Identity when it is left out.
    #[serde(default)]
    pub rotation: [f32; 4],
    #[serde(default = "ones")]
    pub scale: [f32; 3],
    #[serde(default)]
    pub ease: Ease,
}

fn ones() -> [f32; 3] {
    [1.0; 3]
}

/// How an actor gets from one key to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Ease {
    /// Same speed all the way.
    #[default]
    Linear,
    /// Slow at both ends, fast in the middle.
    Smooth,
}

impl Key {
    fn transform(&self) -> Transform {
        Transform {
            translation: Vec3::new(self.location[0], self.location[1], self.location[2]),
            rotation: Quat::from_xyzw(
                self.rotation[0],
                self.rotation[1],
                self.rotation[2],
                self.rotation[3],
            ),
            scale: Vec3::new(self.scale[0], self.scale[1], self.scale[2]),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SoundTrack {
    pub at: f32,
    pub sound: String,
    /// Comes from an actor, so it moves with it.
    #[serde(default)]
    pub actor: Option<String>,
    /// Or from a fixed place, in the world.
    #[serde(default)]
    pub location: Option<[f32; 3]>,
}

#[derive(Clone, Debug)]
pub struct Sound {
    pub sound: String,
    pub actor: Option<String>,
    pub location: Option<Vec3>,
}

/// What the cinematic says at one moment, before anybody is touched.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub camera: Option<Transform>,
    pub actors: Vec<(String, Transform)>,
    pub sounds: Vec<Sound>,
}

impl Cinematic {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut cinematic: Self = serde_json::from_str(text)
            .map_err(|error| format!("the cinematic is not valid: {error}"))?;
        for keys in cinematic
            .camera
            .as_mut()
            .map(|track| &mut track.keys)
            .into_iter()
            .chain(cinematic.actors.iter_mut().map(|track| &mut track.keys))
        {
            keys.sort_by(|a, b| a.at.total_cmp(&b.at));
        }
        Ok(cinematic)
    }

    /// What is true at time `t`, with the last key before it and the first
    /// key after it.
    pub fn sample(&self, t: f32) -> Frame {
        let t = t.clamp(0.0, self.duration);
        let active: Option<&[Key]> = self
            .cameras
            .iter()
            .find(|clip| {
                let end = clip.at + clip.duration.unwrap_or(f32::INFINITY);
                t >= clip.at && t <= end
            })
            .map(|clip| clip.keys.as_slice())
            .or_else(|| self.camera.as_ref().map(|track| track.keys.as_slice()));
        let camera = active.and_then(|keys| transform_of(keys, t));
        let actors = self
            .actors
            .iter()
            .filter_map(|track| transform_of(&track.keys, t).map(|place| (track.target.clone(), place)))
            .collect();
        let sounds = self
            .sounds
            .iter()
            .filter(|sound| sound.at <= t)
            .map(|sound| Sound {
                sound: sound.sound.clone(),
                actor: sound.actor.clone(),
                location: sound.location.map(|location| Vec3::new(location[0], location[1], location[2])),
            })
            .collect();
        Frame {
            camera,
            actors,
            sounds,
        }
    }
}

fn transform_of(keys: &[Key], t: f32) -> Option<Transform> {
    let first = keys.first()?;
    if keys.len() == 1 || t <= first.at {
        return Some(first.transform());
    }
    let last = keys.last()?;
    if t >= last.at {
        return Some(last.transform());
    }
    for pair in keys.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if t >= a.at && t <= b.at {
            let span = b.at - a.at;
            let u = if span > 0.0 { (t - a.at) / span } else { 1.0 };
            let u = if b.ease != Ease::Linear {
                match b.ease {
                    Ease::Smooth => u * u * (3.0 - 2.0 * u),
                    Ease::Linear => u,
                }
            } else {
                match a.ease {
                    Ease::Smooth => u * u * (3.0 - 2.0 * u),
                    Ease::Linear => u,
                }
            };
            return Some(blend(&a.transform(), &b.transform(), u));
        }
    }
    Some(last.transform())
}

fn blend(from: &Transform, to: &Transform, u: f32) -> Transform {
    let lerp = |a: f32, b: f32| a + (b - a) * u;
    Transform {
        translation: Vec3::new(
            lerp(from.translation.x, to.translation.x),
            lerp(from.translation.y, to.translation.y),
            lerp(from.translation.z, to.translation.z),
        ),
        rotation: from.rotation.slerp(to.rotation, u),
        scale: Vec3::new(
            lerp(from.scale.x, to.scale.x),
            lerp(from.scale.y, to.scale.y),
            lerp(from.scale.z, to.scale.z),
        ),
    }
}

/// A cinematic and how far it has got. Sounds and events play once.
pub struct Player {
    cinematic: Cinematic,
    played: Vec<bool>,
    played_events: Vec<bool>,
    t: f32,
    done: bool,
}

impl Player {
    pub fn new(cinematic: Cinematic) -> Self {
        let played = vec![false; cinematic.sounds.len()];
        let played_events = vec![false; cinematic.events.len()];
        Self {
            cinematic,
            played,
            played_events,
            t: 0.0,
            done: false,
        }
    }

    pub fn time(&self) -> f32 {
        self.t
    }

    /// Start at a moment: sounds and events before it are already done.
    pub fn seek(&mut self, at: f32) {
        self.t = at.clamp(0.0, self.cinematic.duration);
        self.played = self
            .cinematic
            .sounds
            .iter()
            .map(|sound| sound.at <= self.t)
            .collect();
        self.played_events = self
            .cinematic
            .events
            .iter()
            .map(|event| event.at <= self.t)
            .collect();
        if self.t >= self.cinematic.duration && !self.cinematic.repeat {
            self.done = true;
        }
    }

    /// Where the camera is now, if the cinematic has a camera track.
    pub fn camera(&self) -> Option<Transform> {
        self.cinematic.sample(self.t).camera
    }

    pub fn is_done(&self) -> bool {
        self.done
    }

    /// The actor that carries the camera now.
    fn camera_target(&self) -> Option<&str> {
        let t = self.t;
        if let Some(clip) = self
            .cinematic
            .cameras
            .iter()
            .find(|clip| t >= clip.at && t <= clip.at + clip.duration.unwrap_or(f32::INFINITY))
        {
            return Some(clip.target.as_str());
        }
        self.cinematic.camera.as_ref().map(|track| track.target.as_str())
    }

    /// Advances by `dt` and puts the world where the cinematic says. True when
    /// the cinematic has finished.
    pub fn update(&mut self, world: &mut World, dt: f32) -> Result<bool, String> {
        if self.done {
            return Ok(true);
        }
        self.t = (self.t + dt).min(self.cinematic.duration);
        let frame = self.cinematic.sample(self.t);

        if let Some(camera) = frame.camera {
            if let Some(target) = self.camera_target() {
                if let Some(id) = world.find_actor(target) {
                    world.set_actor_transform(id, camera);
                }
            }
        }
        for (name, place) in &frame.actors {
            if let Some(id) = world.find_actor(name) {
                world.set_actor_transform(id, *place);
            }
        }
        for (index, event) in self.cinematic.events.iter().enumerate() {
            if self.played_events[index] || self.t < event.at {
                continue;
            }
            self.played_events[index] = true;
            let Some(actor) = world.find_actor(&event.target) else {
                return Err(format!(
                    "the cinematic wants to play {} on {} but there is no such actor",
                    event.clip, event.target
                ));
            };
            let Some(mesh) = world.find_component::<crate::components::SkeletalMesh>(actor) else {
                return Err(format!(
                    "{} has no mesh to play {} on",
                    event.target, event.clip
                ));
            };
            let Some(mesh) = world.component_mut::<crate::components::SkeletalMesh>(mesh) else {
                return Err(format!("the mesh of {} is not available", event.target));
            };
            mesh.play(&event.clip, event.joint.as_deref(), event.over.unwrap_or(0.0));
            if let Some(sound) = &event.sound {
                world.play_sound(sound, world.actor_transform(actor).translation);
            }
        }
        for (index, sound) in self.cinematic.sounds.iter().enumerate() {
            if self.played[index] || self.t < sound.at {
                continue;
            }
            self.played[index] = true;
            let location = match (&sound.actor, &sound.location) {
                (Some(name), _) => world
                    .find_actor(name)
                    .map(|id| world.actor_transform(id).translation)
                    .unwrap_or_else(|| Vec3::ZERO),
                (None, Some(location)) => Vec3::new(location[0], location[1], location[2]),
                (None, None) => Vec3::ZERO,
            };
            world.play_sound(&sound.sound, location);
        }
        if self.t >= self.cinematic.duration {
            if self.cinematic.repeat && self.cinematic.duration > 0.0 {
                self.t = 0.0;
                self.played.fill(false);
                self.played_events.fill(false);
            } else {
                self.done = true;
            }
        }
        Ok(self.done)
    }
}