//! Runs a game: the role Unreal's `Launch` module plays.
//!
//! The same game runs in a window for people and without one for tests and
//! tools. The second way takes scripted input, always steps by the same amount
//! of time and writes what happened to images and text.

mod check;
mod clips;
mod controls;
mod describe;
mod extract;
mod gamepads;
mod headless;
mod hearing;
mod map;
mod movie;
mod online;
mod options;
mod pace;
mod pack;
mod saves;
mod screen;
mod script;
mod session;
mod settings;
mod still;
mod window;

use std::{
    error::Error,
    io::{self, Write},
    process::ExitCode,
};

use ferrum_engine::{ClassRegistry, PlayerInput, World};

pub use check::{check, check_file};
pub use clips::{clip_to_ron, clips_to_ron, splice_clips};
pub use controls::{Controls, capture_mouse};
pub use describe::describe;
pub use extract::{Looks, extract};
pub use hearing::Hearing;
pub use map::{Area, map};
pub use options::Options;
pub use saves::{Label, Saves, usual_folder};
pub use screen::Screen;
pub use script::{Input, Script, ScriptError};
pub use session::{Session, SessionTimes, open_content, save_png};
pub use settings::{Settings, usual_file};

/// What makes one game different from another.
#[derive(Clone, Copy)]
pub struct Game {
    pub title: &'static str,
    /// The folder with everything the game is made of: levels, models,
    /// materials, sounds. Changed files are taken in while the game runs.
    pub content: &'static str,
    /// The level to start with, as a path inside `content`.
    pub level: &'static str,
    /// Makes the game's actor classes known, so that levels can use them.
    pub register: fn(&mut ClassRegistry),
    /// Says which keys do what.
    pub bind_input: fn(&mut PlayerInput),
    /// One line about how the game is going, shown in the title bar.
    pub status: fn(&World) -> String,
}

impl Game {
    /// Everything that levels of this game can be made of: scripts, the
    /// classes of the engine, and its own.
    pub fn classes(&self) -> ClassRegistry {
        let mut classes = ClassRegistry::default();
        ferrum_script::register(&mut classes);
        (self.register)(&mut classes);
        classes
    }
}

/// Something that runs instead of the game.
pub type Program = fn(Game, Options) -> Result<(), Box<dyn Error>>;

/// Runs a game as the command line asks. Call this from `main`.
pub fn run(game: Game) -> ExitCode {
    run_with_editor(game, |_, _| Err("this program was built without the editor".into()))
}

/// The same, for programs that bring the editor along.
pub fn run_with_editor(game: Game, editor: Program) -> ExitCode {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    if options.help {
        return finish(writeln!(io::stdout(), "{}\n\n{}", game.title, options::HELP).map_err(Box::from));
    }
    if let Some(port) = options.relay {
        return finish(ferrum_net::relay(port).map_err(Box::from));
    }
    if options.check {
        return finish(pack::content(&game, &options).map_err(Box::from).and_then(|assets| {
            match &check(&game, &assets.into())[..] {
                [] => writeln!(io::stdout(), "nothing is wrong").map_err(Box::from),
                problems => Err(check::list(problems).into()),
            }
        }));
    }
    if let Some(file) = &options.pack {
        return finish(pack::pack(&game, &options, file).map_err(Box::from));
    }
    if options.edit {
        if options.content.is_none() && pack::is_packed() {
            return finish(Err("a packed game cannot be changed; --content names the folder it is made in".into()));
        }
        return finish(editor(game, options));
    }
    if let Some(sound) = &options.hear {
        return finish(headless::hear(game, sound, &options));
    }
    if let Some(name) = &options.describe {
        let text = pack::content(&game, &options)
            .and_then(|assets| describe::describe(game, &assets.into(), name))
            .map(|text| if options.describe_md { describe::markdown(&text) } else { text });
        return finish(text.map_err(Box::from).and_then(|text| write!(io::stdout(), "{text}").map_err(Box::from)));
    }
    finish(if options.headless { headless::run(game, &options) } else { window::run(game, options) })
}

fn finish(result: Result<(), Box<dyn Error>>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        // Whoever reads the output, such as `head`, has seen enough.
        Err(error) if error.downcast_ref().is_some_and(|e: &io::Error| e.kind() == io::ErrorKind::BrokenPipe) => {
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

// Compiles the examples in the README along with the tests.
#[cfg(doctest)]
#[doc = include_str!("../../../README.md")]
struct Readme;
