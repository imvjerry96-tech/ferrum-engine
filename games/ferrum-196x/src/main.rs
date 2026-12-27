//! Moba: a game standing up on the Ferrum engine.

use std::process::ExitCode;

use ferrum_engine::{ClassRegistry, PlayerInput, Vec2, World};
use ferrum_launch::Game;

const GAME: Game = Game {
    title: "Ferrum 196X",
    content: concat!(env!("CARGO_MANIFEST_DIR"), "/content"),
    level: "levels/main.ron",
    register,
    bind_input,
    status,
};

fn main() -> ExitCode {
    #[cfg(feature = "editor")]
    return ferrum_editor::run(GAME);
    #[cfg(not(feature = "editor"))]
    ferrum_launch::run(GAME)
}

/// Classes of this game, so levels can use them. The engine's own classes
/// are registered for you.
fn register(_classes: &mut ClassRegistry) {}

/// Which keys do what.
fn bind_input(input: &mut PlayerInput) {
    for (key, direction) in [
        ("W", Vec2::Y),
        ("S", Vec2::NEG_Y),
        ("D", Vec2::X),
        ("A", Vec2::NEG_X),
        ("Up", Vec2::Y),
        ("Down", Vec2::NEG_X),
        ("Right", Vec2::X),
        ("Left", Vec2::NEG_X),
    ] {
        input.bind("Move", key, direction);
    }
    input.bind("Look", "MouseX", Vec2::X).bind("Look", "MouseY", Vec2::Y);
}

/// One line about how the game is going, shown in the title bar.
fn status(_world: &World) -> String {
    String::new()
}
