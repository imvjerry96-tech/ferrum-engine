//! What lasts from one game to the next.
//!
//! One part is what the player has reached: values whose names start with
//! `saved.`, such as the best time or which levels are open. The game sets them,
//! and scripts do so with `remember("name", value)`.
//!
//! The other is what the player has chosen: everything whose name starts with
//! `settings.`. Widgets change these values, and the engine knows some of them:
//!
//! - `settings.volume` and `settings.volume.effects`, `.ambience`, `.music`,
//!   `.voice` and `.interface`, from 0 to 1; `settings.headphones`,
//! - `settings.language`, such as `en`,
//! - `settings.mouse`, 1 for the usual speed,
//! - `settings.fullscreen` and `settings.rays`, for windows,
//! - `settings.resolution`, which share of the pixels is really drawn in each
//!   direction, from 0.5 to 1, or `auto`.
//!
//! The file `settings.ron` of the content says how they are at first.

use std::{collections::BTreeMap, env, fs, path::PathBuf};

use ferrum_asset::from_ron;
use ferrum_audio::Volumes;
use ferrum_engine::{Assets, Data, Datum, Ui};

use crate::saves::write_safely;

pub(crate) const START: &str = "settings.";
const PROGRESS: &str = "saved.";

/// Remembers values from one game to the next.
#[derive(Default)]
pub struct Settings {
    /// What the names of all of them start with.
    start: &'static str,
    /// None to forget them.
    file: Option<PathBuf>,
    /// What the file says.
    stored: Data,
    /// How things were when this last looked.
    known: Data,
}

impl Settings {
    /// Takes over what the game suggests, and then what the player chose in
    /// earlier games, if there is a file for that.
    pub fn load(ui: &mut Ui, assets: &Assets, file: Option<PathBuf>) -> Self {
        let suggested = if assets.list("").iter().any(|name| name == "settings.ron") {
            assets.read_text("settings.ron").and_then(|text| read(&text, START))
        } else {
            Ok(Data::new())
        };
        let suggested = suggested.unwrap_or_else(|error| {
            ferrum_core::warn!("settings.ron: {error}");
            Data::new()
        });
        for (name, value) in &suggested {
            ui.set(name, value.clone());
        }
        let mut settings = Self::from_file(START, file);
        settings.take_over(ui);
        settings
    }

    /// What the player has reached.
    pub(crate) fn progress(file: Option<PathBuf>) -> Self {
        Self::from_file(PROGRESS, file)
    }

    fn from_file(start: &'static str, file: Option<PathBuf>) -> Self {
        let stored = file.as_deref().and_then(|file| fs::read_to_string(file).ok());
        // A damaged file must not keep anybody from playing.
        let stored = stored.and_then(|text| read(&text, start).ok()).unwrap_or_default();
        Self { start, file, stored, known: Data::new() }
    }

    /// Sets the values as they are in the file.
    pub(crate) fn take_over(&mut self, ui: &mut Ui) {
        for (name, value) in &self.stored {
            ui.set(name, value.clone());
        }
        self.look(ui);
    }

    /// From now on, only what changes after this counts as chosen.
    pub fn look(&mut self, ui: &Ui) {
        self.known = ui.values(self.start).map(|(name, value)| (name.to_owned(), value.clone())).collect();
    }

    /// Writes down what has changed.
    pub fn keep(&mut self, ui: &Ui) {
        let is_new = |(name, value): &(&str, &Datum)| self.known.get(*name) != Some(value);
        let changed: Vec<_> = ui.values(self.start).filter(is_new).collect();
        let gone: Vec<_> = self.known.keys().filter(|name| ui.get(name).is_none()).collect();
        if changed.is_empty() && gone.is_empty() {
            return;
        }
        for (name, value) in changed {
            self.stored.insert(name.to_owned(), value.clone());
        }
        for name in gone {
            self.stored.remove(name);
        }
        self.look(ui);
        let Some(file) = &self.file else { return };
        let mut text = String::from("{\n");
        for (name, value) in &self.stored {
            let value = match value {
                Datum::Bool(value) => format!("{value}"),
                Datum::Number(value) => format!("{value:?}"),
                Datum::Text(value) => format!("{value:?}"),
            };
            text += &format!("    {name:?}: {value},\n");
        }
        text += "}\n";
        if let Err(error) = write_safely(file, text.as_bytes()) {
            ferrum_core::warn!("cannot write {}: {error}", file.display());
        }
    }
}

fn read(text: &str, start: &str) -> Result<Data, String> {
    let data: BTreeMap<String, Datum> = from_ron(text)?;
    match data.keys().find(|name| !name.starts_with(start)) {
        Some(name) => Err(format!("`{name}` is in the wrong place, the names here start with `{start}`")),
        None => Ok(data),
    }
}

/// Where programs keep the settings of their user.
pub fn usual_file(title: &str) -> Option<PathBuf> {
    let folder = if cfg!(windows) {
        folder("APPDATA")?
    } else if cfg!(target_os = "macos") {
        folder("HOME")?.join("Library/Application Support")
    } else {
        folder("XDG_CONFIG_HOME").or_else(|| Some(folder("HOME")?.join(".config")))?
    };
    Some(folder.join(file_name(title)).join("settings.ron"))
}

/// Where programs keep what they can make again.
pub fn usual_cache(title: &str) -> Option<PathBuf> {
    let folder = if cfg!(windows) {
        folder("LOCALAPPDATA")?
    } else if cfg!(target_os = "macos") {
        folder("HOME")?.join("Library/Caches")
    } else {
        folder("XDG_CACHE_HOME").or_else(|| Some(folder("HOME")?.join(".cache")))?
    };
    Some(folder.join(file_name(title)))
}

/// A folder that the system has a variable for.
pub(crate) fn folder(name: &str) -> Option<PathBuf> {
    env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute())
}

pub(crate) fn file_name(title: &str) -> String {
    title.to_lowercase().split_whitespace().collect::<Vec<_>>().join("-")
}

/// The language of the computer, if there are texts for it.
pub fn usual_language(assets: &Assets) -> Option<String> {
    let set =
        ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|name| env::var(name).ok().filter(|x| !x.is_empty()))?;
    // Such as `vi_VN.UTF-8`.
    let language = set.split(['_', '.', '-']).next()?.to_lowercase();
    assets.languages().into_iter().find(|known| *known == language)
}

pub fn volumes(ui: &Ui) -> Volumes {
    let volume = |name: &str| ui.get(name).map_or(1.0, Datum::number);
    Volumes {
        all: volume("settings.volume"),
        effects: volume("settings.volume.effects"),
        ambience: volume("settings.volume.ambience"),
        music: volume("settings.volume.music"),
        voice: volume("settings.volume.voice"),
        interface: volume("settings.volume.interface"),
        headphones: volume("settings.headphones") > 0.5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_last_from_one_game_to_the_next() {
        let folder = env::temp_dir().join(format!("ferrum-settings-{}", std::process::id()));
        let file = folder.join("game/settings.ron");
        let suggested = r#"{"settings.volume": 0.8, "settings.language": "en", "settings.rays": true}"#;
        let assets = Assets::from_texts(&[("settings.ron", suggested)]);
        let start = || {
            let mut ui = Ui::default();
            let settings = Settings::load(&mut ui, &assets, Some(file.clone()));
            (ui, settings)
        };
        let (mut ui, mut settings) = start();
        assert_eq!(ui.number("settings.volume"), 0.8);
        settings.keep(&ui);
        assert!(!file.exists(), "nothing was chosen yet");
        ui.set("settings.language", "vi");
        ui.set("score", 3.0);
        settings.keep(&ui);
        let (mut ui, mut settings) = start();
        assert_eq!(ui.get("settings.language"), Some(&Datum::from("vi")));
        assert_eq!(ui.get("score"), None);
        ui.set("settings.rays", false);
        settings.keep(&ui);
        // A new version of the game may suggest something else for the rest.
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("rays") && text.contains("vi") && !text.contains("volume"), "{text}");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_was_reached_lasts_until_it_is_forgotten() {
        let folder = env::temp_dir().join(format!("ferrum-progress-{}", std::process::id()));
        let file = folder.join("progress.ron");
        let start = || {
            let mut ui = Ui::default();
            let mut progress = Settings::progress(Some(file.clone()));
            progress.take_over(&mut ui);
            (ui, progress)
        };
        let (mut ui, mut progress) = start();
        ui.set("saved.best", 12.5);
        ui.set("saved.name", "Tí");
        ui.set("settings.volume", 0.5);
        progress.keep(&ui);
        let (mut ui, mut progress) = start();
        assert_eq!((ui.number("saved.best"), ui.get("settings.volume")), (12.5, None));
        ui.unset("saved.best");
        progress.keep(&ui);
        assert_eq!(fs::read_to_string(&file).unwrap(), "{\n    \"saved.name\": \"Tí\",\n}\n");
        assert_eq!(start().0.get("saved.best"), None);
        fs::remove_dir_all(folder).unwrap();
        assert!(read(r#"{"score": 1}"#, PROGRESS).unwrap_err().contains("start with `saved.`"));
    }

    #[test]
    fn volumes_are_full_unless_somebody_turns_them_down() {
        let mut ui = Ui::default();
        assert_eq!(volumes(&ui), Volumes::default());
        ui.set("settings.volume.music", 0.25);
        ui.set("settings.headphones", false);
        assert_eq!(volumes(&ui), Volumes { music: 0.25, headphones: false, ..Volumes::default() });
    }
}
