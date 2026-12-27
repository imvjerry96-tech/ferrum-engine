//! Ferrum 196X: six Hunters against three Anomalies, one open city block.

mod hunter;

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
fn register(classes: &mut ClassRegistry) {
    classes.register::<hunter::Hunter>();
}

/// Which keys do what.
fn bind_input(input: &mut PlayerInput) {
    for (key, direction) in [
        ("W", Vec2::Y),
        ("S", Vec2::NEG_Y),
        ("D", Vec2::X),
        ("A", Vec2::NEG_X),
        ("Up", Vec2::Y),
        ("Down", Vec2::NEG_Y),
        ("Right", Vec2::X),
        ("Left", Vec2::NEG_X),
    ] {
        input.bind("Move", key, direction);
    }
    input.bind("Look", "MouseX", Vec2::X).bind("Look", "MouseY", Vec2::Y);
    input.bind("Jump", "SpaceBar", Vec2::X).bind("Sprint", "LeftShift", Vec2::X);
    input.bind("Move", "GamepadLeftX", Vec2::X).bind("Move", "GamepadLeftY", Vec2::Y);
    input.bind("Look", "GamepadRightX", Vec2::X).bind("Look", "GamepadRightY", Vec2::Y);
    input.bind("Jump", "GamepadA", Vec2::X).bind("Sprint", "GamepadLT", Vec2::X);
}

/// One line about how the game is going, shown in the title bar.
fn status(_world: &World) -> String {
    String::new()
}