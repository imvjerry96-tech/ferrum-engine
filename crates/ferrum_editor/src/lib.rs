//! The editor for levels: the role Unreal's `UnrealEd` module plays.

mod browser;
mod camera;
mod console;
mod content;
mod details;
mod dialogs;
mod document;
mod editor;
mod gizmo;
mod headless;
mod icons;
mod keyframes;
mod mesh_sculpt;
mod outliner;
mod overlay;
mod painter;
mod pick;
mod preferences;
mod reader;
mod rules;
mod blueprint_page;
mod sequencer;
mod stage;
#[cfg(test)]
mod tests;
mod texts;
mod theme;
mod thumbnails;
mod viewport;
mod widgets;
mod window;
mod work;

use std::process::ExitCode;

use ferrum_launch::Game;

pub use document::{Document, Entry, EntryId};
pub use headless::{Robot, Thing};
pub use stage::Stage;

/// Runs a game, or its editor if the command line asks for that. Call this
/// from `main` instead of [`ferrum_launch::run`].
pub fn run(game: Game) -> ExitCode {
    ferrum_launch::run_with_editor(game, |game, options| {
        if options.headless { headless::run(game, &options) } else { window::run(game, options) }
    })
}
