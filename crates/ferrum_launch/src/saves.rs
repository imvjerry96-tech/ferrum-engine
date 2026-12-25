//! Saved games: where they are kept, and how a session goes on with one.
//!
//! A saved game has a short name, such as `quick`. F6 saves under that one, and
//! F7 goes on from there. Widgets can say `Save("name")` and `Load("name")`,
//! scripts `save_game("name")` and `load_game("name")`, and these values tell
//! them what there is:
//!
//! - `engine.saves.name` is 1 if there is a saved game called `name`,
//! - `engine.saves.name.level` is what its level is called,
//! - `engine.saves.name.minutes` says how long it had been played,
//! - `engine.saves.name.ago` says how many minutes ago it was saved.
//!
//! The file begins with some lines that everybody can read. What
//! [`World::save_game`] has written comes after an empty line, compressed.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use ferrum_asset::{from_ron, to_ron};
use ferrum_engine::{Datum, Ui, World};
use miniz_oxide::{deflate::compress_to_vec_zlib, inflate::decompress_to_vec_zlib_with_limit};
use serde::{Deserialize, Serialize};

use crate::{
    Session,
    online::Online,
    session::LevelFile,
    settings::{file_name, folder},
};

/// The name that the F6 and F7 keys use.
pub(crate) const QUICK: &str = "quick";

const FIRST_LINE: &str = "Ferrum saved game\n";
const ENDING: &str = "save";
const VALUES: &str = "engine.saves.";
/// A saved game that says it is larger than this is damaged.
const LARGEST: usize = 1 << 30;
/// The lines about a saved game are not longer than this, in bytes.
const LONGEST_LABEL: u64 = 1 << 24;

/// What a saved game is about.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Label {
    /// The title of the game.
    pub game: String,
    /// The file of the level.
    pub level: String,
    /// What the level is called.
    pub name: String,
    /// How long the level had been played.
    pub seconds: f64,
    /// When it was saved, in seconds since 1970.
    pub moment: u64,
    /// The level itself, if it does not come with the game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// All saved games of a player.
#[derive(Default)]
pub struct Saves {
    /// `None` to forget them when the program ends.
    folder: Option<PathBuf>,
    /// Those that are not on disk.
    kept: BTreeMap<String, Vec<u8>>,
}

impl Saves {
    pub fn in_folder(folder: PathBuf) -> Self {
        Self { folder: Some(folder), kept: BTreeMap::new() }
    }

    fn path(&self, name: &str) -> Result<Option<PathBuf>, String> {
        // It becomes the name of a file.
        let is_fine = |letter: char| letter.is_alphanumeric() || matches!(letter, '-' | '_');
        if name.is_empty() || name.len() > 100 || !name.chars().all(is_fine) {
            return Err(format!("`{name}` cannot be the name of a saved game, only letters, digits, - and _ can"));
        }
        Ok(self.folder.as_ref().map(|folder| folder.join(name).with_extension(ENDING)))
    }

    pub fn write(&mut self, name: &str, file: Vec<u8>) -> Result<(), String> {
        let Some(path) = self.path(name)? else {
            self.kept.insert(name.to_owned(), file);
            return Ok(());
        };
        write_safely(&path, &file).map_err(|error| format!("{}: {error}", path.display()))
    }

    /// `None` if there is no such saved game.
    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(path) = self.path(name)? else { return Ok(self.kept.get(name).cloned()) };
        match fs::read(&path) {
            Ok(file) => Ok(Some(file)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }

    /// Harmless if there is no such saved game.
    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        let Some(path) = self.path(name)? else {
            self.kept.remove(name);
            return Ok(());
        };
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(format!("{}: {error}", path.display())),
            _ => Ok(()),
        }
    }

    /// Everything there is, by name. Files that are something else are left out.
    pub fn list(&self) -> Vec<(String, Label)> {
        let Some(folder) = &self.folder else {
            let label = |(name, file): (&String, &Vec<u8>)| Some((name.clone(), split(file).ok()?.0));
            return self.kept.iter().filter_map(label).collect();
        };
        let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
        let mut all: Vec<_> = files
            .filter(|path| path.extension().is_some_and(|ending| ending == ENDING))
            .filter_map(|path| Some((path.file_stem()?.to_str()?.to_owned(), label_of(&path)?)))
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }
}

/// Reads only the beginning of a file.
fn label_of(path: &Path) -> Option<Label> {
    let mut file = fs::File::open(path).ok()?.take(LONGEST_LABEL);
    let mut start = Vec::new();
    while !has_end(&start) {
        let before = start.len();
        file.by_ref().take(4096).read_to_end(&mut start).ok()?;
        if start.len() == before {
            return None;
        }
    }
    Some(split(&start).ok()?.0)
}

fn has_end(file: &[u8]) -> bool {
    file.windows(2).any(|two| two == b"\n\n")
}

/// Writes a file so that the old one is still there if something goes wrong in
/// the middle of it.
pub(crate) fn write_safely(path: &Path, file: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let new = path.with_extension("new");
    fs::write(&new, file)?;
    fs::rename(&new, path)
}

/// The two parts of a saved game.
fn split(file: &[u8]) -> Result<(Label, &[u8]), String> {
    let nonsense = || "this is not a saved game".to_owned();
    let rest = file.strip_prefix(FIRST_LINE.as_bytes()).ok_or_else(nonsense)?;
    let end = rest.windows(2).position(|two| two == b"\n\n").ok_or_else(nonsense)?;
    let label = std::str::from_utf8(&rest[..end]).map_err(|_| nonsense())?;
    Ok((from_ron(label).map_err(|_| nonsense())?, &rest[end + 2..]))
}

/// Where programs keep the saved games of their user.
pub fn usual_folder(title: &str) -> Option<PathBuf> {
    let folder = if cfg!(windows) {
        folder("APPDATA")?
    } else if cfg!(target_os = "macos") {
        folder("HOME")?.join("Library/Application Support")
    } else {
        folder("XDG_DATA_HOME").or_else(|| Some(folder("HOME")?.join(".local/share")))?
    };
    Some(folder.join(file_name(title)).join("saves"))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// Lets widgets and scripts know what there is.
fn tell(ui: &mut Ui, saves: &Saves) {
    let known: Vec<_> = ui.values(VALUES).map(|(name, _)| name.to_owned()).collect();
    known.iter().for_each(|name| ui.unset(name));
    for (name, label) in saves.list() {
        let name = format!("{VALUES}{name}");
        ui.set(&name, 1.0);
        ui.set(&format!("{name}.level"), label.name.as_str());
        ui.set(&format!("{name}.minutes"), (label.seconds / 60.0).floor() as f32);
        ui.set(&format!("{name}.ago"), (now().saturating_sub(label.moment) / 60) as f32);
    }
}

impl Session {
    /// The game as it is now, as a file.
    pub fn saved_game(&self) -> Result<Vec<u8>, String> {
        if matches!(self.online, Online::Guest(_)) {
            return Err("only the host can save the game".to_owned());
        }
        let world = &self.world;
        let label = Label {
            game: self.game.title.to_owned(),
            level: self.level.name(),
            name: world.level_name().to_owned(),
            seconds: world.time(),
            moment: now(),
            text: match &self.level {
                LevelFile::Content(_) => None,
                level => Some(level.read(world.assets())?),
            },
        };
        let state = compress_to_vec_zlib(&world.save_game(), 4);
        Ok([format!("{FIRST_LINE}{}\n\n", to_ron(&label)?).as_bytes(), &state].concat())
    }

    /// Goes on with a saved game, whatever level is played now. If that does
    /// not work, nothing changes.
    pub fn go_on_with(&mut self, file: &[u8]) -> Result<(), String> {
        self.check_may_load()?;
        let (label, state) = split(file)?;
        if label.game != self.game.title {
            return Err("this saved game belongs to another game".to_owned());
        }
        let state = decompress_to_vec_zlib_with_limit(state, LARGEST).map_err(|_| "the saved game is damaged")?;
        World::check_saved_game(&state)?;
        let level = match label.text {
            None => LevelFile::Content(label.level),
            Some(text) => LevelFile::Text { name: label.level, text },
        };
        let before = std::mem::replace(&mut self.level, level);
        if !self.begin_level() {
            self.level = before;
            return Err("the level of this saved game is not there any more".to_owned());
        }
        self.world.load_game(&state)
    }

    /// Saves the game under a name.
    pub fn save_as(&mut self, name: &str) -> Result<(), String> {
        let file = self.saved_game()?;
        self.saves.write(name, file)?;
        self.tell_of_saves();
        Ok(())
    }

    fn check_may_load(&self) -> Result<(), String> {
        let is_guest = matches!(self.online, Online::Guest(_));
        if is_guest { Err("only the host can load a game".to_owned()) } else { Ok(()) }
    }

    /// Goes on with the saved game that has this name.
    pub fn load(&mut self, name: &str) -> Result<(), String> {
        self.check_may_load()?;
        let file = self.saves.read(name)?.ok_or("there is no saved game yet")?;
        self.go_on_with(&file)?;
        self.tell_of_saves();
        Ok(())
    }

    pub fn forget_saved_game(&mut self, name: &str) -> Result<(), String> {
        self.saves.remove(name)?;
        self.tell_of_saves();
        Ok(())
    }

    /// Everything that was saved, with what it is about.
    pub fn saved_games(&self) -> Vec<(String, Label)> {
        self.saves.list()
    }

    pub(crate) fn keep_games_in(&mut self, folder: Option<PathBuf>) {
        self.saves = Saves { folder, kept: BTreeMap::new() };
        self.tell_of_saves();
    }

    pub(crate) fn tell_of_saves(&mut self) {
        self.told_of_saves = self.clock;
        tell(&mut self.world.ui, &self.saves);
    }

    /// Saves or loads because somebody wants to, and tells them what came of it.
    pub(crate) fn answer(&mut self, result: Result<(), String>, success: &str) {
        match result {
            Ok(()) => self.notice(success),
            Err(error) => {
                ferrum_core::warn!("{error}");
                self.notice(&error);
            }
        }
    }

    /// Says something for a moment.
    pub(crate) fn notice(&mut self, sentence: &str) {
        let text = self.world.assets().sentence(&self.world.ui.language, sentence);
        let ui = &mut self.world.ui;
        ui.set("engine.notice", Datum::Text(text));
        ui.show_here(NOTICE);
        self.notice_ends = self.clock + NOTICE_TIME;
    }

    /// To be called in every frame.
    pub(crate) fn end_notice(&mut self) {
        if self.clock >= self.notice_ends {
            self.notice_ends = f64::INFINITY;
            self.world.ui.hide_here(NOTICE);
        }
        // Otherwise it says for hours that something was saved a minute ago.
        if self.clock - self.told_of_saves > 60.0 {
            self.tell_of_saves();
        }
    }
}

const NOTICE: &str = "engine/notice.ron";
/// How long a notice is shown, in seconds.
const NOTICE_TIME: f64 = 2.5;

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ferrum_engine::{Actor, Assets, ClassRegistry, Ctx, Object};

    use super::*;
    use crate::{Game, Input, Options};

    const DT: f32 = 1.0 / 60.0;
    const SIZE: [u32; 2] = [640, 360];

    /// Counts how often somebody has played, and for how long.
    #[derive(Default, Object)]
    struct Counter {
        #[saved]
        frames: u32,
        best: f32,
    }

    impl Actor for Counter {
        fn begin_play(&mut self, ctx: &mut Ctx) {
            self.best = ctx.world.ui.number("saved.best");
        }

        fn tick(&mut self, ctx: &mut Ctx, _: f32) {
            self.frames += 1;
            if self.frames as f32 > ctx.world.ui.number("saved.best") {
                ctx.world.ui.set("saved.best", self.frames as f32);
            }
        }
    }

    const GAME: Game = Game {
        title: "Test",
        content: "",
        level: "one.ron",
        register: |classes: &mut ClassRegistry| classes.register::<Counter>(),
        bind_input: |_| {},
        status: |_| String::new(),
    };

    #[test]
    fn what_players_have_reached_lasts_longer_than_a_game() {
        let folder = std::env::temp_dir().join(format!("ferrum-lasting-{}", std::process::id()));
        let level = r#"(name: "One", actors: [(class: "Counter", name: "Counter")])"#;
        let assets = Arc::new(Assets::from_texts(&[("one.ron", level)]));
        let start = |load: Option<PathBuf>| {
            let options = Options { headless: true, saves: Some(folder.join("saves")), load, ..Options::default() };
            Session::start_in(GAME, assets.clone(), &options)
        };
        let run = |session: &mut Session, frames: usize| {
            (0..frames).for_each(|_| assert!(session.tick(DT, SIZE)));
        };
        let counter = |session: &Session| {
            let world = &session.world;
            let counter = world.actor::<Counter>(world.find_actor("Counter").unwrap()).unwrap();
            (counter.frames, counter.best)
        };

        let mut session = start(None).unwrap();
        assert_eq!(counter(&session), (0, 0.0));
        run(&mut session, 30);
        let file = folder.join("half.save");
        write_safely(&file, &session.saved_game().unwrap()).unwrap();
        session.handle(Input::Press("F6".into()));
        run(&mut session, 30);
        session.restart();
        assert_eq!(counter(&session), (0, 60.0));
        session.keep();

        let mut session = start(None).unwrap();
        assert_eq!(counter(&session), (0, 60.0), "known before anybody begins to play");
        assert_eq!(session.world.ui.number("engine.saves.quick"), 1.0);
        run(&mut session, 70);
        session.handle(Input::Press("F7".into()));
        run(&mut session, 1);
        assert_eq!(counter(&session), (31, 71.0), "a saved game does not take away what was reached since then");
        session.keep();

        let mut session = start(Some(file)).unwrap();
        assert_eq!(counter(&session), (30, 71.0));
        run(&mut session, 5);
        assert_eq!(counter(&session).0, 35);
        let error = start(Some(folder.join("nothing.save"))).err().unwrap().to_string();
        assert!(error.contains("nothing.save"), "{error}");
        fs::remove_dir_all(folder).unwrap();
    }
}
