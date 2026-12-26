//! `scaffold` stands a new game up in one command: a crate inside `games/`,
//! a `Game` boilerplate that compiles against the engine, and a level with
//! light and sky. Everything else is yours.
//!
//! ```text
//! cargo run -p ferrum_launch --bin scaffold -- mygame
//! cargo run -p manifest -p mygame -- --check
//! ```

use std::path::{Path, PathBuf};

/// What the scaffold writes, one file at a time.
pub struct Plan {
    pub files: Vec<(PathBuf, String)>,
}

/// The name a game gets: letters, digits, dash and underscore.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// Every file of a new game, relative to `dest/<name>`.
pub fn plan(name: &str) -> Result<Plan, String> {
    if !valid_name(name) {
        return Err(format!(
            "'{name}' is not a game name: lowercase letters, digits, dash and underscore, up to 40"
        ));
    }
    let title = name
        .replace('-', " ")
        .replace('_', " ");
    let title = title
        .chars()
        .next()
        .map(|c| c.to_ascii_uppercase())
        .into_iter()
        .chain(title.chars().skip(1))
        .collect::<String>();
    let root = PathBuf::new();
    let mut files = Vec::new();
    files.push((
        root.join("Cargo.toml"),
        format!(
            r#"[package]
name = "{name}"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
publish.workspace = true

[features]
default = ["editor"]
# `--edit` opens levels in the editor. Finished games can do without it.
editor = ["dep:ferrum_editor"]

[dependencies]
ferrum_asset.workspace = true
ferrum_core.workspace = true
ferrum_object.workspace = true
ferrum_editor = {{ workspace = true, optional = true }}
ferrum_engine.workspace = true
ferrum_launch.workspace = true
"#
        ),
    ));
    files.push((
        root.join("src/main.rs"),
        format!(
            r#"//! {title}: a game standing up on the Ferrum engine.

use std::process::ExitCode;

use ferrum_engine::{{ClassRegistry, PlayerInput, Vec2, World}};
use ferrum_launch::Game;

const GAME: Game = Game {{
    title: "{title}",
    content: concat!(env!("CARGO_MANIFEST_DIR"), "/content"),
    level: "levels/main.ron",
    register,
    bind_input,
    status,
}};

fn main() -> ExitCode {{
    #[cfg(feature = "editor")]
    return ferrum_editor::run(GAME);
    #[cfg(not(feature = "editor"))]
    ferrum_launch::run(GAME)
}}

/// Classes of this game, so levels can use them. The engine's own classes
/// are registered for you.
fn register(_classes: &mut ClassRegistry) {{}}

/// Which keys do what.
fn bind_input(input: &mut PlayerInput) {{
    for (key, direction) in [
        ("W", Vec2::Y),
        ("S", Vec2::NEG_Y),
        ("D", Vec2::X),
        ("A", Vec2::NEG_X),
        ("Up", Vec2::Y),
        ("Down", Vec2::NEG_X),
        ("Right", Vec2::X),
        ("Left", Vec2::NEG_X),
    ] {{
        input.bind("Move", key, direction);
    }}
    input.bind("Look", "MouseX", Vec2::X).bind("Look", "MouseY", Vec2::Y);
}}

/// One line about how the game is going, shown in the title bar.
fn status(_world: &World) -> String {{
    String::new()
}}
"#
        ),
    ));
    files.push((
        root.join("content/levels/main.ron"),
        format!(
            r#"// {title}: start here. Add actors in the editor or by hand.
(
    name: "{title}",
    actors: [
        (class: "PlayerStart", location: (0, 0, 100), rotation: (0, 0, 0)),
        (class: "DirectionalLight", name: "Sun", rotation: (-38, 35, 0), properties: {{"Light.intensity": 10.0, "Light.color": (1.0, 0.94, 0.86), "Light.shadow_distance": 60000.0}}),
        (class: "SkyAtmosphere", name: "Sky", properties: {{"Sky.luminance": 1.4, "Sky.fog_density": 0.012, "Sky.ground_albedo": (0.25, 0.28, 0.16)}}),
    ],
)
"#
        ),
    ));
    Ok(Plan { files })
}

/// Write a new game under `dest`. Refuses to touch a folder that exists.
pub fn scaffold(name: &str, dest: &Path) -> Result<PathBuf, String> {
    let plan = plan(name)?;
    let root = dest.join(name);
    if root.exists() {
        return Err(format!("{} is already there, pick another name", root.display()));
    }
    for (rel, text) in &plan.files {
        let path = root.join(rel);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(root)
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut name = None;
    let mut dest = PathBuf::from("games");
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dest" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("--dest needs a path");
                    return std::process::ExitCode::FAILURE;
                }
                dest = PathBuf::from(&args[i]);
            }
            other => {
                if other.starts_with('-') {
                    eprintln!("unknown flag {other}");
                    return std::process::ExitCode::FAILURE;
                }
                name = Some(other.to_string());
            }
        }
        i += 1;
    }
    let Some(name) = name else {
        eprintln!("usage: scaffold NAME [--dest DIR]");
        return std::process::ExitCode::FAILURE;
    };
    match scaffold(&name, &dest) {
        Ok(root) => {
            println!("{} stood up under {}", name, root.display());
            println!("cargo run -p {name} -- --check");
            std::process::ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{err}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_is_a_game_that_compiles_against_the_workspace() {
        let plan = plan("my_game").expect("the plan");
        let names: Vec<&str> = plan.files.iter().map(|(p, _)| p.to_str().unwrap()).collect();
        assert!(names.contains(&"Cargo.toml"), "{names:?}");
        assert!(names.contains(&"src/main.rs"), "{names:?}");
        assert!(names.contains(&"content/levels/main.ron"), "{names:?}");
        let cargo = plan.files.iter().find(|(p, _)| p.to_str().unwrap() == "Cargo.toml").unwrap().1.clone();
        assert!(cargo.contains("version.workspace = true"), "inherits the workspace version");
        assert!(cargo.contains("ferrum_launch.workspace = true"), "{cargo}");
        let main = plan.files.iter().find(|(p, _)| p.to_str().unwrap() == "src/main.rs").unwrap().1.clone();
        assert!(main.contains("const GAME: Game"), "{main}");
        assert!(main.contains("fn main() -> ExitCode"), "{main}");
        let level = plan.files.iter().find(|(p, _)| p.to_str().unwrap() == "content/levels/main.ron").unwrap().1.clone();
        assert!(level.contains("PlayerStart"), "{level}");
    }

    #[test]
    fn a_bad_name_is_refused_and_a_full_folder_is_left_alone() {
        assert!(plan("My Game").is_err(), "space in the name");
        assert!(plan("").is_err(), "empty name");
        assert!(plan("../../escape").is_err(), "slashes");
        let dir = std::env::temp_dir().join("ferrum_scaffold_test");
        let _ = std::fs::remove_dir_all(&dir);
        let first = scaffold("twice", &dir).expect("first");
        let second = scaffold("twice", &dir);
        assert!(second.is_err(), "the second one must refuse: {second:?}");
        assert!(first.join("src/main.rs").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
