//! A drag-and-drop view of a cinematic: a timeline you can scrub, play, and edit.
//!
//! This is the picture Unreal's Sequencer gives you. Keys, events and sounds sit on
//! rows; dragging a value moves it in time, and the playhead scrubs and plays the
//! timeline. Nothing here touches the level — it edits the cinematic file, so it is
//! safe to open anywhere.

use crate::texts::tr;
use egui::{RichText, Slider, Ui};
use ferrum_engine::cinematic::{Cinematic, Event, Key, SoundTrack};

/// What the sequencer is pointed at, and the state of the timeline.
#[derive(Default)]
pub struct Sequencer {
    path: String,
    cinematic: Option<Cinematic>,
    time: f32,
    playing: bool,
    preview: bool,
    note: String,
}

impl Sequencer {
    /// A sequencer with nothing loaded; the path points at the bundled demo.
    pub fn new() -> Self {
        Self { path: "games/rivet/content/cinematics/demo.json".into(), ..Default::default() }
    }

    fn load(&mut self) {
        match std::fs::read_to_string(&self.path).map_err(|e| e.to_string()).and_then(|t| Cinematic::parse(&t)) {
            Ok(cinematic) => {
                self.cinematic = Some(cinematic);
                self.time = 0.0;
                self.playing = false;
                self.note = format!("Loaded {}", self.path);
            }
            Err(error) => self.note = format!("Could not load {}: {error}", self.path),
        }
    }

    fn save(&mut self) {
        let Some(cinematic) = &self.cinematic else { self.note = "Nothing to save".into(); return };
        match serde_json::to_string_pretty(cinematic) {
            Ok(text) => match std::fs::write(&self.path, text) {
                Ok(()) => self.note = format!("Saved {}", self.path),
                Err(error) => self.note = format!("Could not save: {error}"),
            },
            Err(error) => self.note = format!("Could not write: {error}"),
        }
    }

    /// Draws the whole sequencer. `dt` advances the playhead while playing.
    pub fn show(&mut self, ui: &mut Ui, dt: f32) {
        self.toolbar(ui);
        if self.playing {
            if let Some(cinematic) = &self.cinematic {
                self.time += dt;
                if self.time > cinematic.duration {
                    if cinematic.repeat {
                        self.time -= cinematic.duration;
                    } else {
                        self.time = cinematic.duration;
                        self.playing = false;
                    }
                }
            }
        }
        let time = self.time;
        match &mut self.cinematic {
            None => {
                ui.add_space(8.0);
                ui.label(RichText::new("Load a cinematic to edit its timeline.").weak());
            }
            Some(cinematic) => {
                let duration = cinematic.duration;
                ui.add_space(4.0);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    Self::tracks(ui, cinematic, duration, time);
                });
            }
        }
        if !self.note.is_empty() {
            ui.separator();
            ui.label(RichText::new(&self.note).weak());
        }
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label("Cinematic");
            ui.add_space(4.0);
            ui.text_edit_singleline(&mut self.path);
            if ui.button("Load").clicked() {
                self.load();
            }
            if ui.button("Save").clicked() {
                self.save();
            }
            if let Some(cinematic) = &self.cinematic {
                ui.add_space(8.0);
                let label = if self.playing { "Pause" } else { "Play" };
                if ui.button(label).clicked() {
                    self.playing = !self.playing;
                }
                let mut time = self.time.clamp(0.0, cinematic.duration);
                if ui.add(Slider::new(&mut time, 0.0..=cinematic.duration).show_value(false)).changed() {
                    self.time = time;
                }
                ui.label(format!("{:.2}s / {:.2}s", self.time, cinematic.duration));
                if let Some(camera) = cinematic.sample(self.time).camera {
                    let at = camera.translation;
                    ui.label(format!("cam {:.0} {:.0} {:.0}", at.x, at.y, at.z));
                }
                ui.toggle_value(&mut self.preview, tr("Preview"));
            }
        });
    }

    /// Where the camera is at the playhead, for the viewport to preview.
    pub fn preview_camera(&self) -> Option<(ferrum_core::Vec3, ferrum_core::Rotator)> {
        self.cinematic.as_ref().and_then(|c| c.sample(self.time).camera).map(|t| (t.translation, t.rotator()))
    }

    /// Whether the viewport should follow the cinematic camera.
    pub fn previewing(&self) -> bool {
        self.preview
    }

    /// One row per track, each key / event / sound draggable in time.
    fn tracks(ui: &mut Ui, cinematic: &mut Cinematic, duration: f32, time: f32) {
        // The single camera track, if the file uses one.
        if let Some(track) = &mut cinematic.camera {
            let name = format!("Camera · {}", track.target);
            ui.label(RichText::new(name).strong());
            Self::keys(ui, &mut track.keys, duration, time);
        }
        // Each camera cut is its own clip.
        for index in 0..cinematic.cameras.len() {
            let name = format!("Cut {} · {}", index, cinematic.cameras[index].target);
            let mut at = cinematic.cameras[index].at;
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).strong());
                ui.add(egui::DragValue::new(&mut at).prefix("at ").suffix("s"));
            });
            cinematic.cameras[index].at = at;
            Self::keys(ui, &mut cinematic.cameras[index].keys, duration, time);
        }
        // Actors move along their own rows.
        for index in 0..cinematic.actors.len() {
            let name = format!("Actor · {}", cinematic.actors[index].target);
            ui.label(RichText::new(name).strong());
            Self::keys(ui, &mut cinematic.actors[index].keys, duration, time);
        }
        // Events fire at a moment.
        ui.add_space(6.0);
        ui.label(RichText::new("Events").strong());
        let mut remove: Option<usize> = None;
        let mut add = false;
        for index in 0..cinematic.events.len() {
            let mut at = cinematic.events[index].at;
            let clip = cinematic.events[index].clip.clone();
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut at).prefix("at ").suffix("s"));
                ui.label(&clip);
                if ui.button("del").clicked() {
                    remove = Some(index);
                }
            });
            cinematic.events[index].at = at;
            if remove == Some(index) {
                cinematic.events.remove(index);
                break;
            }
        }
        if ui.button("+ event").clicked() {
            add = true;
        }
        if add {
            cinematic.events.push(Event {
                at: time,
                target: String::new(),
                clip: "models/robot.ron#Walk".into(),
                joint: None,
                over: None,
                sound: None,
            });
        }
        // Sounds land at a moment too.
        ui.add_space(6.0);
        ui.label(RichText::new("Sounds").strong());
        let mut remove_sound: Option<usize> = None;
        let mut add_sound = false;
        for index in 0..cinematic.sounds.len() {
            let mut at = cinematic.sounds[index].at;
            let sound = cinematic.sounds[index].sound.clone();
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut at).prefix("at ").suffix("s"));
                ui.label(&sound);
                if ui.button("del").clicked() {
                    remove_sound = Some(index);
                }
            });
            cinematic.sounds[index].at = at;
            if remove_sound == Some(index) {
                cinematic.sounds.remove(index);
                break;
            }
        }
        if ui.button("+ sound").clicked() {
            add_sound = true;
        }
        if add_sound {
            cinematic.sounds.push(SoundTrack { at: time, sound: "sounds/fire.txt".into(), actor: None, location: None });
        }
    }

    /// One row of keys, each draggable in time.
    fn keys(ui: &mut Ui, keys: &mut Vec<Key>, duration: f32, time: f32) {
        let mut remove: Option<usize> = None;
        for (index, key) in keys.iter_mut().enumerate() {
            let mut at = key.at;
            let location = key.location;
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.add(egui::DragValue::new(&mut at).suffix("s"));
                ui.label(format!("({}, {}, {})", location[0], location[1], location[2]));
                if ui.button("del").clicked() {
                    remove = Some(index);
                }
            });
            key.at = at.clamp(0.0, duration);
        }
        if let Some(index) = remove {
            keys.remove(index);
        }
        if ui.button("+ key").clicked() {
            keys.push(Key {
                at: time,
                location: [0.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 1.0],
                ease: Default::default(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_a_cinematic() {
        let dir = std::env::temp_dir().join("ferrum_sequencer_test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("scene.json");
        std::fs::write(
            &path,
            r#"{"duration":4,"cameras":[{"target":"Cam","at":0,"keys":[{"at":0,"location":[0,0,800]}]}],"actors":[],"events":[],"sounds":[]}"#,
        )
        .unwrap();
        let mut seq = Sequencer::new();
        seq.path = path.to_string_lossy().into_owned();
        seq.load();
        assert!(seq.cinematic.is_some(), "the cinematic loaded");
        if let Some(cinematic) = seq.cinematic.as_mut() {
            cinematic.cameras[0].keys[0].at = 1.5;
        }
        seq.save();
        let reloaded = Cinematic::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(reloaded.cameras[0].keys[0].at, 1.5, "the edited key survived a save/load");
    }
}