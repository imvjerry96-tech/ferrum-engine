use std::{
    error::Error,
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Instant, SystemTime},
};

use ferrum_asset::derived;
use ferrum_audio::SoundScene;
use ferrum_engine::{Assets, Datum, Event, LevelAsset, Name, Request, World};
use ferrum_net::PORT;
use ferrum_render::{Capture, RenderScene, View};

use crate::{
    Game, Options,
    extract::{Looks, extract},
    hearing::Hearing,
    online::Online,
    pack,
    saves::{QUICK, Saves, usual_folder},
    script::Input,
    settings::{self, Settings},
};

/// A level being played, and the file it came from.
pub struct Session {
    pub world: World,
    pub(crate) game: Game,
    pub(crate) level: LevelFile,
    pub(crate) changed: Option<SystemTime>,
    looks: Looks,
    pub hearing: Hearing,
    pub settings: Settings,
    /// Values that last, whatever game is played or loaded.
    pub(crate) progress: Settings,
    pub(crate) saves: Saves,
    /// When a notice goes away, and when widgets were told what is saved.
    pub(crate) notice_ends: f64,
    pub(crate) told_of_saves: f64,
    /// Set when the view has jumped to another place or level, so that nothing
    /// of the old image is mixed into the new one. For whoever draws.
    pub has_jumped: bool,
    /// Milliseconds that the last frame took.
    pub times: SessionTimes,
    is_modal: bool,
    /// See [`World::wait_for_files`].
    pub(crate) waits: bool,
    pub(crate) online: Online,
    /// Seconds that have passed, also while the game stood still.
    pub(crate) clock: f64,
    /// Where others can join if the player opens the game for them.
    port: u16,
    /// Bytes that were sent and received when somebody last looked.
    pub(crate) traffic: (u64, u64),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SessionTimes {
    pub game: f32,
    pub interface: f32,
}

pub(crate) enum LevelFile {
    /// A path inside the content folder.
    Content(String),
    Elsewhere(PathBuf),
    /// Not written to a file yet.
    Text {
        name: String,
        text: String,
    },
}

impl Session {
    /// Loads a level of the game: its first one, or the one given. That may
    /// also be any file on disk.
    pub fn start(game: Game, level: Option<&Path>) -> Result<Self, Box<dyn Error>> {
        Self::from_folder(game, game.content.as_ref(), level)
    }

    /// The same, as the command line asks.
    pub(crate) fn start_with(game: Game, options: &Options) -> Result<Self, Box<dyn Error>> {
        Self::start_in(game, Arc::new(pack::content(&game, options)?), options)
    }

    pub(crate) fn start_in(game: Game, assets: Arc<Assets>, options: &Options) -> Result<Self, Box<dyn Error>> {
        let mut session = Self::prepare(game, assets.clone(), LevelFile::of(&game, options.level.as_deref()))?;
        let ui = &mut session.world.ui;
        // Tests and tools should not depend on whose computer it is.
        if !options.headless {
            session.settings = Settings::load(ui, &assets, settings::usual_file(game.title));
            if ui.get("settings.language").is_none()
                && let Some(language) = settings::usual_language(&assets)
            {
                ui.set("settings.language", language.as_str());
            }
        }
        if let Some(language) = &options.language {
            if !assets.languages().contains(language) {
                let known = assets.languages().join(", ");
                return Err(format!("there are no texts in the language `{language}`, only in: {known}").into());
            }
            ui.set("settings.language", language.as_str());
        }
        if let Some(name) = &options.name {
            ui.set("settings.name", name.as_str());
        }
        session.settings.look(&session.world.ui);
        let usual = || usual_folder(game.title).filter(|_| !options.headless);
        if let Some(folder) = options.saves.clone().or_else(usual) {
            // Beside the saved games, what does not belong to any of them.
            session.progress = Settings::progress(Some(folder.with_file_name("progress.ron")));
            session.progress.take_over(&mut session.world.ui);
            session.keep_games_in(Some(folder));
        }
        // Otherwise a measurement would show pauses that no player sees.
        session.waits = options.headless && !options.bench;
        session.world.wait_for_files(session.waits);
        session.world.begin_play();
        if let Some(path) = &options.load {
            let file = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
            session.go_on_with(&file).map_err(|error| format!("{}: {error}", path.display()))?;
        }
        session.port = options.port;
        if options.host || options.serve {
            session.host_at(options.port, options.serve)?;
            if let Some(via) = &options.via {
                let address = via.parse().map_err(|error| format!("--via {via}: {error}"))?;
                session.announce_via(address);
            }
        } else if let Some(address) = &options.join {
            session.join_at(address)?;
        }
        Ok(session)
    }

    fn from_folder(game: Game, content: &Path, level: Option<&Path>) -> Result<Self, Box<dyn Error>> {
        Self::with_assets(game, Arc::new(open_content(content)), level)
    }

    pub fn with_assets(game: Game, assets: Arc<Assets>, level: Option<&Path>) -> Result<Self, Box<dyn Error>> {
        Self::open(game, assets, LevelFile::of(&game, level))
    }

    /// Plays a level that is not in any file yet.
    pub fn from_text(game: Game, assets: Arc<Assets>, name: &str, text: &str) -> Result<Self, Box<dyn Error>> {
        Self::open(game, assets, LevelFile::Text { name: name.to_owned(), text: text.to_owned() })
    }

    fn open(game: Game, assets: Arc<Assets>, level: LevelFile) -> Result<Self, Box<dyn Error>> {
        let mut session = Self::prepare(game, assets, level)?;
        session.world.begin_play();
        Ok(session)
    }

    /// Everything but the beginning of the game.
    fn prepare(game: Game, assets: Arc<Assets>, level: LevelFile) -> Result<Self, Box<dyn Error>> {
        let changed = level.version(&assets);
        let mut world = load(game, &level, &assets)?;
        let languages = assets.languages();
        if let Some(first) = languages.iter().find(|name| *name == "en").or(languages.first()) {
            world.ui.language.clone_from(first);
        }
        let settings = Settings::load(&mut world.ui, &assets, None);
        Ok(Self {
            world,
            game,
            level,
            changed,
            looks: Looks::default(),
            hearing: Hearing::default(),
            settings,
            progress: Settings::progress(None),
            saves: Saves::default(),
            notice_ends: f64::INFINITY,
            told_of_saves: 0.0,
            has_jumped: true,
            times: SessionTimes::default(),
            is_modal: false,
            waits: false,
            online: Online::Alone,
            clock: 0.0,
            port: PORT,
            traffic: (0, 0),
        })
    }

    /// Passes on what the player does: to the menu, if there is one, or else to
    /// the game.
    pub fn handle(&mut self, input: Input) {
        let world = &mut self.world;
        let is_modal = world.ui.is_modal();
        let mouse: Name = "LeftMouseButton".into();
        match input {
            Input::Press(key) if world.game_mode.quick_save && key == "F6".into() => {
                world.ui.request(Request::Save(QUICK.to_owned()));
            }
            Input::Press(key) if world.game_mode.quick_save && key == "F7".into() => {
                world.ui.request(Request::Load(QUICK.to_owned()));
            }
            Input::Press(key) if is_modal => {
                world.ui.event(if key == mouse { Event::Down } else { Event::Key(key) });
            }
            Input::Press(key) if opens_menu(key) && !world.game_mode.menu.is_empty() => {
                world.ui.show_here(&world.game_mode.menu);
            }
            Input::Press(key) => world.input.key_down(key),
            // For the game, a held key was pressed only once.
            Input::Repeat(key) => {
                world.ui.event(Event::Key(key));
            }
            Input::Release(key) => {
                if key == mouse {
                    world.ui.event(Event::Up);
                }
                world.input.key_up(key);
            }
            Input::Axis(axis, amount) if is_modal => {
                if axis == "MouseWheelAxis".into() {
                    world.ui.event(Event::Wheel(amount));
                }
            }
            Input::Axis(axis, amount) => {
                let is_mouse = axis == "MouseX".into() || axis == "MouseY".into();
                let speed = world.ui.get("settings.mouse").filter(|_| is_mouse).map_or(1.0, Datum::number);
                world.input.analog(axis, amount * speed);
            }
            Input::Pointer(place) => {
                world.ui.event(Event::Pointer(place));
            }
            Input::Click(name) => {
                if !world.ui.click(&name) {
                    let boxes = world.ui.boxes();
                    let known: Vec<_> = boxes.iter().filter(|x| !x.role.is_empty()).map(|x| x.name.as_str()).collect();
                    ferrum_core::warn!("there is no `{name}` to click on, only: {}", known.join(", "));
                }
            }
            Input::Text(text) => {
                world.ui.event(Event::Text(text));
            }
            Input::Marked(text) => {
                world.ui.event(Event::Marked(text));
            }
        }
    }

    /// Moves everything on by some seconds, for an image of this size. Menus
    /// can make the game stand still, but never the interface. False once the
    /// player wants to leave.
    pub fn tick(&mut self, dt: f32, size: [u32; 2]) -> bool {
        let milliseconds = |started: Instant| started.elapsed().as_secs_f32() * 1e3;
        let started = Instant::now();
        let assets = self.world.assets().clone();
        self.world.ui.prepare(&assets);
        self.go_on(dt);
        self.times.game = milliseconds(started);
        let started = Instant::now();
        self.world.update_interface(dt, size);
        self.times.interface = milliseconds(started);

        let is_modal = self.world.ui.is_modal();
        if is_modal && !std::mem::replace(&mut self.is_modal, is_modal) {
            // The game does not see any more when keys are let go.
            self.world.input.release_all();
        }
        self.is_modal = is_modal;
        if let Some(Datum::Text(language)) = self.world.ui.get("settings.language")
            && *language != self.world.ui.language
        {
            self.world.ui.language = language.clone();
        }
        self.hearing.volumes = settings::volumes(&self.world.ui);
        for request in self.world.ui.take_requests() {
            match request {
                Request::Quit => return false,
                Request::Restart => self.restart(),
                Request::Open(level) => {
                    let before = std::mem::replace(&mut self.level, LevelFile::Content(level));
                    if !self.start_over(false) {
                        self.level = before;
                    }
                }
                Request::Host => {
                    if let Err(error) = self.host_at(self.port, false) {
                        ferrum_core::warn!("{error}");
                        self.say("the game cannot be opened for others, maybe it already is");
                    }
                }
                Request::Join(address) => {
                    if let Err(error) = self.join_at(&address) {
                        ferrum_core::warn!("{error}");
                        self.say("this is not an address");
                    }
                }
                Request::Leave => self.leave(),
                Request::Save(name) => {
                    let result = self.save_as(&name);
                    self.answer(result, "the game is saved");
                }
                Request::Load(name) => {
                    let result = self.load(&name);
                    self.answer(result, "the saved game goes on");
                }
                Request::Forget(name) => {
                    if let Err(error) = self.forget_saved_game(&name) {
                        ferrum_core::warn!("{error}");
                    }
                }
            }
        }
        true
    }

    /// Plays the level from its beginning.
    pub fn restart(&mut self) {
        self.start_over(false);
    }

    pub fn status(&self) -> String {
        (self.game.status)(&self.world)
    }

    /// Describes the current moment to the renderer, seen from the player's
    /// camera or from a fixed place.
    pub fn scene(&mut self, camera: Option<View>) -> RenderScene {
        let mut scene = extract(&self.world, &mut self.looks);
        self.world.look_at_place(camera.map(|view| view.location));
        match camera {
            Some(view) => scene.view = view,
            // Labels would be in the wrong place for any other view.
            None => scene.interface = self.world.ui.paint(),
        }
        scene
    }

    /// Describes the current moment to the mixer, as the player hears it.
    pub fn sound_scene(&mut self) -> SoundScene {
        SoundScene { paused: self.is_paused(), ..self.hearing.hear(&self.world) }
    }

    /// Takes in every file that changed on disk. Models, materials and
    /// pictures are swapped while the game goes on; a new version of the level
    /// starts it over, which is when this returns true.
    pub fn reload_if_changed(&mut self) -> bool {
        let assets = self.world.assets();
        let changed = assets.refresh();
        let version = self.level.version(assets);
        let is_new = version.is_some() && version != self.changed;
        let is_new_inside = changed.iter().any(|file| self.world.contains_level(file));
        if !changed.is_empty() {
            ferrum_core::note!("changed: {}", changed.join(", "));
            self.world.files_changed();
        }
        (is_new || is_new_inside) && self.reload()
    }

    /// Starts over with the current contents of the level file, with the player
    /// where they are now. Keeps the running level if the new one has mistakes.
    pub fn reload(&mut self) -> bool {
        let done = self.start_over(true);
        if done {
            ferrum_core::note!("reloaded {}", self.level.name());
        }
        done
    }

    /// Writes down what has changed of the settings and of what lasts.
    pub(crate) fn keep(&mut self) {
        self.settings.keep(&self.world.ui);
        self.progress.keep(&self.world.ui);
    }

    pub(crate) fn start_over(&mut self, keep_place: bool) -> bool {
        let old = &self.world;
        let place = old.player.pawn.map(|pawn| (old.actor_transform(pawn), old.player.control_rotation));
        if !self.begin_level() {
            return false;
        }
        let world = &mut self.world;
        if let (Some((place, view)), Some(pawn)) = (place.filter(|_| keep_place), world.player.pawn) {
            world.teleport(pawn, place);
            world.player.control_rotation = view;
        }
        // The player may be far from where the level begins.
        world.catch_up();
        true
    }

    /// Reads the file of the level and begins it. If that has mistakes, the
    /// world stays as it is.
    pub(crate) fn begin_level(&mut self) -> bool {
        if matches!(self.online, Online::Guest(_)) {
            ferrum_core::note!("only the host can begin a level");
            return false;
        }
        let assets = self.world.assets().clone();
        self.changed = self.level.version(&assets);
        match load(self.game, &self.level, &assets) {
            Ok(mut world) => {
                world.ui = std::mem::take(&mut self.world.ui);
                world.ui.start_over();
                world.wait_for_files(self.waits);
                self.begin(world);
                self.has_jumped = true;
                true
            }
            Err(error) => {
                ferrum_core::warn!("{error}");
                false
            }
        }
    }
}

fn opens_menu(key: Name) -> bool {
    key == "Escape".into() || key == "GamepadStart".into()
}

/// Content from a folder. What takes long to make is kept beside it.
pub fn open_content(folder: &Path) -> Assets {
    derived::keep_in(derived::Folder::new(folder.with_file_name(".derived")));
    Assets::from_folder(folder)
}

impl LevelFile {
    /// The first level of the game, or the one that somebody has asked for.
    fn of(game: &Game, level: Option<&Path>) -> Self {
        match level {
            None => Self::Content(game.level.to_owned()),
            Some(path) if path.is_file() => Self::Elsewhere(path.to_owned()),
            Some(path) => Self::Content(path.to_string_lossy().into_owned()),
        }
    }

    pub(crate) fn name(&self) -> String {
        match self {
            Self::Content(name) | Self::Text { name, .. } => name.clone(),
            Self::Elsewhere(path) => path.display().to_string(),
        }
    }

    pub(crate) fn read(&self, assets: &Assets) -> Result<String, String> {
        match self {
            Self::Content(path) => assets.read_text(path),
            Self::Elsewhere(path) => fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display())),
            Self::Text { text, .. } => Ok(text.clone()),
        }
    }

    pub(crate) fn version(&self, assets: &Assets) -> Option<SystemTime> {
        match self {
            Self::Content(path) => assets.version(path),
            Self::Elsewhere(path) => fs::metadata(path).and_then(|data| data.modified()).ok(),
            Self::Text { .. } => None,
        }
    }
}

/// A level that has not begun yet.
pub(crate) fn load(game: Game, level: &LevelFile, assets: &Arc<Assets>) -> Result<World, Box<dyn Error>> {
    let text = level.read(assets)?;
    let build = || World::from_level(&LevelAsset::parse(&text)?, game.classes(), assets.clone());
    let mut world = build().map_err(|error| format!("{}:\n{error}", level.name()))?;
    (game.bind_input)(&mut world.input);
    Ok(world)
}

pub fn save_png(image: &Capture, path: &Path) -> Result<(), Box<dyn Error>> {
    if let Some(folder) = path.parent().filter(|folder| !folder.as_os_str().is_empty()) {
        fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    let file = BufWriter::new(File::create(path).map_err(|e| format!("{}: {e}", path.display()))?);
    // Opaque images are smaller and look the same everywhere.
    let rgb: Vec<u8> = image.rgba.as_chunks::<4>().0.iter().flat_map(|[r, g, b, _]| [*r, *g, *b]).collect();
    let encoder = image::codecs::png::PngEncoder::new(file);
    image::ImageEncoder::write_image(encoder, &rgb, image.width, image.height, image::ExtendedColorType::Rgb8)?;
    writeln!(io::stdout(), "saved {}", path.display())?;
    Ok(())
}
