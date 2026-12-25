use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use ferrum_asset::Sound;
use ferrum_core::{Name, Reader, Vec3, Writer};
use ferrum_object::Pack;
use ferrum_physics::Hit;

use crate::{ActorId, ComponentId, World, components::StaticMesh, components::Terrain, players::Cue};

/// Something that was started and can still be changed or stopped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SoundId(u64);

impl SoundId {
    pub fn number(self) -> u64 {
        self.0
    }

    pub fn from_number(number: u64) -> Self {
        Self(number)
    }
}

/// Sounds keep their numbers in saved games.
impl Pack for SoundId {
    fn pack(&self, out: &mut Writer) {
        out.count(self.0);
    }

    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        self.0 = input.count()?;
        Some(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SoundPlace {
    /// Not in one place, like the click of a button.
    Everywhere,
    At(Vec3),
    /// Goes where the component goes, and stops when that is gone.
    On(ComponentId),
}

/// A sound that is heard once, unless its file says that it goes on.
#[derive(Clone, Debug)]
pub struct PlayingSound {
    pub id: SoundId,
    /// Its file.
    pub name: Name,
    pub sound: Arc<Sound>,
    pub place: SoundPlace,
    /// In decibels, on top of what the file says.
    pub volume: f32,
    /// 2 for twice as fast and high.
    pub pitch: f32,
    /// Decides between variants.
    pub seed: u32,
    /// Seconds until it is over. None if it never is.
    left: Option<f32>,
}

impl PlayingSound {
    /// Whether it goes on until somebody stops it.
    pub fn is_endless(&self) -> bool {
        self.left.is_none()
    }
}

/// The music of the game. Changing the song fades from one to the other.
#[derive(Clone, Debug, PartialEq)]
pub struct Music {
    pub song: Name,
    /// From 0 to 1. Decides which instruments play along.
    pub intensity: f32,
    pub volume: f32,
    /// Seconds for fading in and out.
    pub fade: f32,
}

impl Default for Music {
    fn default() -> Self {
        Self { song: Name::default(), intensity: 0.0, volume: 0.0, fade: 3.0 }
    }
}

#[derive(Default)]
pub(crate) struct Sounds {
    playing: Vec<PlayingSound>,
    next: u64,
    /// How often each has been played.
    turns: HashMap<Name, u32>,
    /// Problems are told only once.
    reported: HashSet<String>,
}

/// Loudspeakers are a little behind the game.
const GRACE: f32 = 0.3;

impl World {
    /// Plays a sound at a place.
    pub fn play_sound(&mut self, sound: &str, location: Vec3) -> SoundId {
        self.start_sound(sound, SoundPlace::At(location), "")
    }

    /// Plays a sound that moves along with a component.
    pub fn play_sound_on(&mut self, sound: &str, component: ComponentId) -> SoundId {
        self.start_sound(sound, SoundPlace::On(component), "")
    }

    /// Plays a sound that is as loud everywhere.
    pub fn play_sound_everywhere(&mut self, sound: &str) -> SoundId {
        self.start_sound(sound, SoundPlace::Everywhere, "")
    }

    /// Plays a sound as it is on a surface, see [`World::surface_at`].
    pub fn play_sound_against(&mut self, sound: &str, location: Vec3, surface: &str) -> SoundId {
        self.start_sound(sound, SoundPlace::At(location), surface)
    }

    fn start_sound(&mut self, name: &str, place: SoundPlace, surface: &str) -> SoundId {
        if name.is_empty() || self.is_probe || self.is_replaying() {
            return SoundId::default();
        }
        let sound = match self.assets().sound(name) {
            Ok(sound) => sound.on(surface),
            Err(error) => {
                if self.sounds.reported.insert(error.clone()) {
                    ferrum_core::warn!("{error}");
                }
                return SoundId::default();
            }
        };
        self.sounds.next += 1;
        let id = SoundId(self.sounds.next);
        if sound.length().is_some() {
            self.tell(|| Cue::Sound { id, name: name.to_owned(), place, surface: surface.to_owned() });
        } else if self.is_host() && self.sounds.reported.insert(format!("{name} is endless")) {
            ferrum_core::warn!("{name} never ends, so guests do not hear it; a `Speaker` part would reach them");
        }
        let sounds = &mut self.sounds;
        let same = |playing: &PlayingSound| Arc::ptr_eq(&playing.sound, &sound);
        if sounds.playing.iter().filter(|playing| same(playing)).count() >= sound.limit {
            let oldest = sounds.playing.iter().position(same).expect("there is at least one");
            sounds.playing.remove(oldest);
        }
        let turn = sounds.turns.entry(name.into()).or_default();
        *turn += 1;
        sounds.playing.push(PlayingSound {
            id,
            name: name.into(),
            place,
            volume: 0.0,
            pitch: 1.0,
            seed: *turn,
            left: sound.length().map(|length| length + GRACE),
            sound,
        });
        id
    }

    /// To change how a sound is heard while it plays. None once it is over.
    pub fn sound_mut(&mut self, id: SoundId) -> Option<&mut PlayingSound> {
        self.sounds.playing.iter_mut().find(|playing| playing.id == id)
    }

    /// Harmless if it is already over.
    pub fn stop_sound(&mut self, id: SoundId) {
        self.sounds.playing.retain(|playing| playing.id != id);
    }

    /// Everything that was started and is not over, the oldest first.
    pub fn sounds(&self) -> &[PlayingSound] {
        &self.sounds.playing
    }

    /// The number of the last sound that was started.
    pub(crate) fn last_sound(&self) -> u64 {
        self.sounds.next
    }

    /// Stops everything. The next sound gets the number after `last`.
    pub(crate) fn forget_sounds(&mut self, last: u64) {
        self.sounds.playing.clear();
        self.sounds.next = last;
    }

    /// Goes on with a sound that never ends, with its volume, pitch and variant.
    pub(crate) fn resume_sound(&mut self, id: SoundId, name: &str, place: SoundPlace, how: (f32, f32, u32)) {
        match self.assets().sound(name) {
            Ok(sound) => {
                let (volume, pitch, seed) = how;
                let name = name.into();
                self.sounds.playing.push(PlayingSound { id, name, sound, place, volume, pitch, seed, left: None });
            }
            Err(error) => ferrum_core::warn!("{error}"),
        }
    }

    pub(crate) fn update_sounds(&mut self, dt: f32) {
        let mut playing = std::mem::take(&mut self.sounds.playing);
        playing.retain_mut(|sound| {
            let is_attached = !matches!(sound.place, SoundPlace::On(component) if !self.components.contains(component));
            // Slower sounds take longer. That faster ones are over sooner does
            // not matter, they are silent by then.
            sound.left = sound.left.map(|left| left - dt * sound.pitch.min(1.0));
            is_attached && sound.left.is_none_or(|left| left > 0.0)
        });
        self.sounds.playing = playing;
    }

    /// Where a sound is heard from right now. None if from everywhere.
    pub fn sound_location(&self, place: SoundPlace) -> Option<Vec3> {
        match place {
            SoundPlace::Everywhere => None,
            SoundPlace::At(location) => Some(location),
            SoundPlace::On(component) => Some(self.component_transform(component).translation),
        }
    }

    /// What was hit is made of, by the `surface` of its material: such as
    /// `stone` or `grass`. Empty if nothing is known about it.
    pub fn surface_at(&self, hit: &Hit) -> Name {
        let assets = self.assets();
        let owner = ActorId::from_bits(hit.owner);
        let Some(record) = self.actors.get(owner) else { return Name::default() };
        let part = record
            .components
            .iter()
            .find(|id| self.components.get(**id).and_then(|part| part.body).is_some_and(|(body, _)| body == hit.body));
        let Some(&part) = part else { return Name::default() };
        let place = self.component_transform(part);
        if let Some(land) = self.component::<Terrain>(part.cast()) {
            let local = place.inverse_transform_point(hit.point);
            let surface = assets.terrain(land.terrain.as_str()).ok().and_then(|land| land.surface_at(local.x, local.y));
            return surface.map(|name| Name::new(&name)).unwrap_or_default();
        }
        let Some(mesh) = self.component::<StaticMesh>(part.cast()) else { return Name::default() };
        if !mesh.material.as_str().is_empty() {
            let material = assets.material(mesh.material.as_str());
            return material.map(|material| Name::new(&material.surface)).unwrap_or_default();
        }
        let Ok(model) = assets.mesh(mesh.mesh.as_str()) else { return Name::default() };
        Name::new(model.surface_at(place.inverse_transform_point(hit.point)))
    }
}
