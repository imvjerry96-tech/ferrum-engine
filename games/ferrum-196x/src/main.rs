//! Ferrum 196X: six Hunters against three Anomalies, one open city block.

mod anomaly;
mod art;
mod car;
mod traffic;
mod citizen;
mod hunter;
mod pod;
mod nest;
mod path;
mod referee;
mod skill;
mod arrow;
mod spit;
mod spotter;
mod support;

use std::process::ExitCode;

use ferrum_engine::{ClassRegistry, PlayerInput, Value, Vec2, World};
use ferrum_launch::Game;

const GAME: Game = Game {
    title: "FERRUM: 196X",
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
    classes.register::<pod::Pod>();
    classes.register::<anomaly::Anomaly>();
    classes.register::<spit::Spit>();
    classes.register::<arrow::Arrow>();
    classes.register::<citizen::Citizen>();
    classes.register::<car::Car>();
    classes.register::<traffic::Traffic>();
    classes.register::<nest::Nest>();
    classes.register::<referee::Match>();
    classes.register::<spotter::Camera>();
    classes.register::<spotter::Trap>();
    classes.register::<support::Drone>();
    classes.register::<support::Robot>();
    classes.register::<support::Mecha>();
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
    input.bind("Attack", "LeftMouseButton", Vec2::X);
    input.bind("Drive", "E", Vec2::X);
    input.bind("Move", "GamepadLeftX", Vec2::X).bind("Move", "GamepadLeftY", Vec2::Y);
    input.bind("Look", "GamepadRightX", Vec2::X).bind("Look", "GamepadRightY", Vec2::Y);
    input.bind("Jump", "GamepadA", Vec2::X).bind("Sprint", "GamepadLT", Vec2::X).bind("Sprint", "GamepadLS", Vec2::X);
    // Lobby: class picks and the start gate (keys 1-7 and Space).
    input.bind("Class1", "1", Vec2::X).bind("Class2", "2", Vec2::X).bind("Class3", "3", Vec2::X);
    input.bind("Class4", "4", Vec2::X).bind("Class5", "5", Vec2::X).bind("Class6", "6", Vec2::X).bind("Class7", "7", Vec2::X);
    input.bind("Sacrifice", "8", Vec2::X);
    input.bind("Skill", "f", Vec2::X);
    input.bind("Start", "SpaceBar", Vec2::X);
}

/// One line about how the game is going, shown in the title bar.
fn status(world: &World) -> String {
    let mut line = String::new();
    for id in world.actors_of_class("Hunter") {
        if let Some(Value::Float(hp)) = world.property(id, "hp")
            && let Some(Value::Float(xp)) = world.property(id, "xp")
        {
            let name = world
                .property(id, "cls")
                .and_then(|v| match v {
                    Value::Float(c) => Some(c),
                    _ => None,
                })
                .map(|c| hunter::class_name(c as f32))
                .unwrap_or("Rifle");
            line += &format!("  Hunter[{name}] hp {hp:.0}  xp {xp:.0}");
        }
    }
    for id in world.actors_of_class("Anomaly") {
        if let Some(Value::Float(hp)) = world.property(id, "hp")
            && let Some(Value::Float(xp)) = world.property(id, "xp")
            && let Some(Value::Float(tier)) = world.property(id, "tier")
        {
            let name = world
                .property(id, "cls")
                .and_then(|v| match v {
                    Value::Float(c) => Some(c),
                    _ => None,
                })
                .map(|c| anomaly::class_name(c as f32))
                .unwrap_or("Stalker");
            line += &format!("  Anomaly t{tier:.0} {name} hp {hp:.0}  xp {xp:.0}");
        }
    }
    line
}