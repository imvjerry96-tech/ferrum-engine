//! Looks at everything a game is made of without anybody playing it.

use std::{collections::HashSet, sync::Arc, time::Instant};

use ferrum_asset::Kind;
use ferrum_core::log;
use ferrum_engine::{Assets, ClassRegistry, LevelAsset, World};

use crate::Game;

/// How long every level is played by nobody.
const SECONDS: f32 = 1.0;

/// Whether a file can be used as what it seems to be.
pub fn check_file(assets: &Arc<Assets>, classes: &ClassRegistry, file: &str) -> Result<(), String> {
    match Kind::of(assets, file) {
        Kind::Level => LevelAsset::parse(&assets.read_text(file)?).map(drop).map_err(|error| error.to_string()),
        Kind::Script => classes.create(assets, file).map(drop).map_err(|error| error.to_string()),
        Kind::Model => assets.check("mesh", file),
        Kind::Effect => ferrum_render::check_effect(&*assets.effect(file)?),
        Kind::Sound | Kind::Music => assets.check("sound", file),
        Kind::Material => ferrum_render::check_material(&*assets.material(file)?),
        Kind::Terrain => assets.check("terrain", file),
        Kind::Motion => assets.check("motion", file),
        Kind::Pose => {
            let text = assets.read_text(file)?;
            ferrum_asset::pose::read(&text).map(drop)
        }
        Kind::Widget => assets.check("widget", file),
        Kind::Font => assets.check("font", file),
        Kind::Painting => assets.painting(file).map(drop),
        Kind::Picture | Kind::Text => assets.find(file),
        Kind::Shape | Kind::Class => Ok(()),
    }
}

/// Finds mistakes in all files, then lets every level run for a moment. Returns
/// what is wrong, one thing each.
pub fn check(game: &Game, assets: &Arc<Assets>) -> Vec<String> {
    let started = Instant::now();
    let classes = game.classes();
    let files = assets.files();
    let mut problems = Vec::new();
    for file in &files {
        if let Err(problem) = check_file(assets, &classes, file) {
            let known = problem.starts_with(file.as_str());
            problems.push(if known { problem } else { format!("{file}: {problem}") });
        }
    }
    let read = |file: &String| -> Option<(String, LevelAsset)> {
        let text = (Kind::of(assets, file) == Kind::Level).then(|| assets.read_text(file).ok()).flatten()?;
        Some((file.clone(), LevelAsset::parse(&text).ok()?))
    };
    let mut levels: Vec<_> = files.iter().filter_map(read).collect();
    // Levels inside others may need what is around them, such as the ground.
    let inside: HashSet<String> =
        levels.iter().flat_map(|(_, level)| level.actors.iter().map(|actor| actor.class.clone())).collect();
    levels.retain(|(file, _)| !inside.contains(file));
    for (file, level) in &levels {
        let before = log::last();
        if let Err(problem) = run(game, assets, level) {
            problems.push(format!("{file}: {problem}"));
        }
        let warnings = log::since(before).into_iter().filter(|message| message.kind == log::Kind::Warning);
        problems.extend(warnings.map(|message| format!("{file}: {}", message.text)));
    }
    // The same mistake is often found in several ways.
    let mut known = HashSet::new();
    problems.retain(|problem| known.insert(problem.clone()));
    ferrum_core::note!(
        "looked at {} files and played {} levels in {:.1} s",
        files.len(),
        levels.len(),
        started.elapsed().as_secs_f32()
    );
    problems
}

/// All problems below each other.
pub(crate) fn list(problems: &[String]) -> String {
    let count = match problems.len() {
        1 => "1 thing is wrong:".to_owned(),
        n => format!("{n} things are wrong:"),
    };
    [&[count][..], problems].concat().join("\n")
}

fn run(game: &Game, assets: &Arc<Assets>, level: &LevelAsset) -> Result<(), String> {
    let mut world =
        World::from_whole_level(level, game.classes(), assets.clone()).map_err(|error| error.to_string())?;
    (game.bind_input)(&mut world.input);
    world.wait_for_files(true);
    world.begin_play();
    for _ in 0..(SECONDS * 60.0) as u32 {
        world.ui.prepare(assets);
        world.tick(1.0 / 60.0);
        world.update_interface(1.0 / 60.0, [1280, 720]);
    }
    Ok(())
}
