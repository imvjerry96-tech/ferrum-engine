//! How somebody likes to work, remembered from one time to the next.

use std::{collections::BTreeMap, fs, path::PathBuf};

use ferrum_asset::from_ron;
use ferrum_core::{Rotator, Vec3};
use ferrum_render::View;
use serde::{Deserialize, Serialize};

use crate::{camera::Eye, texts::Language, viewport::Snap};

/// Where somebody was in a level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    location: (f32, f32, f32),
    pitch: f32,
    yaw: f32,
    speed: f32,
    distance: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub language: Language,
    /// For moving, turning and scaling.
    pub snaps: [Snap; 3],
    pub shows_icons: bool,
    pub ray_tracing: bool,
    /// Sizes of the panels on the left, on the right and below.
    pub sizes: [f32; 3],
    /// Which of them are open.
    pub open: [bool; 3],
    /// The level that was open last, for every game.
    pub levels: BTreeMap<String, String>,
    pub places: BTreeMap<String, Place>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: Language::usual(),
            snaps: [(true, 10.0), (true, 10.0), (false, 0.25)].map(|(is_on, step)| Snap { is_on, step }),
            shows_icons: true,
            ray_tracing: true,
            sizes: [270.0, 350.0, 270.0],
            open: [true; 3],
            levels: BTreeMap::new(),
            places: BTreeMap::new(),
        }
    }
}

impl From<&Eye> for Place {
    fn from(eye: &Eye) -> Self {
        let Rotator { pitch, yaw, .. } = eye.view.rotation;
        Self { location: eye.view.location.into(), pitch, yaw, speed: eye.speed, distance: eye.distance }
    }
}

impl Place {
    pub fn eye(&self) -> Eye {
        let view = Eye::first_view(None);
        let rotation = Rotator::new(self.pitch, self.yaw, 0.0);
        let mut eye = Eye::new(View { location: Vec3::from(self.location), rotation, ..view });
        (eye.speed, eye.distance) = (self.speed, self.distance);
        eye
    }
}

/// The file with the preferences, and what is in it.
pub struct Keeper {
    /// None to forget everything.
    file: Option<PathBuf>,
    stored: Preferences,
}

impl Keeper {
    pub fn load(file: Option<PathBuf>) -> (Self, Preferences) {
        let text = file.as_deref().and_then(|file| fs::read_to_string(file).ok());
        // A damaged file must not keep anybody from working.
        let stored: Preferences = text.and_then(|text| from_ron(&text).ok()).unwrap_or_default();
        (Self { file, stored: stored.clone() }, stored)
    }

    pub fn keep(&mut self, now: &Preferences) {
        if *now == self.stored {
            return;
        }
        self.stored = now.clone();
        let Some(file) = &self.file else { return };
        let write = || -> Result<(), String> {
            let text = ferrum_asset::to_ron(now)?;
            fs::create_dir_all(file.parent().ok_or("no folder")?).map_err(|error| error.to_string())?;
            fs::write(file, text).map_err(|error| error.to_string())
        };
        if let Err(error) = write() {
            ferrum_core::warn!("{}: {error}", file.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_survive() {
        let folder = std::env::temp_dir().join(format!("ferrum-editor-{}", std::process::id()));
        let file = folder.join("settings.ron");
        let (mut keeper, mut preferences) = Keeper::load(Some(file.clone()));
        assert_eq!(preferences, Preferences::default());
        preferences.snaps[1] = Snap { is_on: false, step: 45.0 };
        let mut eye = Eye::new(Eye::first_view(None));
        eye.speed = 1234.0;
        preferences.places.insert("Rivet/levels/a.ron".to_owned(), Place::from(&eye));
        keeper.keep(&preferences);
        let (_, again) = Keeper::load(Some(file.clone()));
        assert_eq!(again, preferences);
        let there = again.places["Rivet/levels/a.ron"].eye();
        assert_eq!((there.view.location, there.speed), (eye.view.location, 1234.0));
        fs::write(&file, "(language: Klingon").unwrap();
        assert_eq!(Keeper::load(Some(file)).1, Preferences::default());
        fs::remove_dir_all(folder).unwrap();
    }
}
