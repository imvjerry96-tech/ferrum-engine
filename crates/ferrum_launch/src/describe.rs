//! Tells what a game is made of, for people and tools that write levels and
//! scripts.

use std::{collections::BTreeMap, fmt::Write, sync::Arc};

use ferrum_engine::{Assets, Class, ClassRegistry, Object, Transform, World};

use crate::Game;

/// Describes a class, a part or a script, or lists all `classes` or all
/// `functions` that scripts can call.
pub fn describe(game: Game, assets: &Arc<Assets>, name: &str) -> Result<String, String> {
    let mut classes = ClassRegistry::default();
    let scripts = ferrum_script::register(&mut classes);
    (game.register)(&mut classes);
    match name {
        "classes" => return Ok(list(&classes, assets)),
        "functions" => return Ok(scripts.signatures().join("\n") + "\n"),
        _ => {}
    }
    if let Ok(part) = classes.create_component(name) {
        return Ok(format!("{}, a part\n{}", part.class().name, about(&*part)));
    }
    let actor = classes.create(assets, name).map_err(|error| format!("{error}\n{}", list(&classes, assets)))?;
    let mut out = format!("{}, an actor\n{}", actor.class().name, about(&*actor));
    let mut world = World::with_assets(classes, assets.clone());
    let id = world.spawn_class(name, "", Transform::IDENTITY, &[]).map_err(|error| error.to_string())?;
    out.push_str("Parts:\n");
    for part in world.components_of(id) {
        let class = world.component_class(*part).map_or("", |class| class.name);
        let _ = writeln!(out, "  {}: {class}", world.component_name(*part));
    }
    Ok(out)
}

fn list(classes: &ClassRegistry, assets: &Arc<Assets>) -> String {
    let mut out = "Actors:\n".to_owned();
    let mut add = |class: &Class| {
        let _ = writeln!(out, "  {:<28}{}", class.name, first_sentence(class.doc));
    };
    classes.classes().for_each(&mut add);
    let scripts = assets.files().into_iter().filter(|file| file.ends_with(".rhai"));
    // Those with mistakes and those that only have functions for others are not classes.
    scripts.filter_map(|file| classes.create(assets, &file).ok()).for_each(|actor| add(actor.class()));
    out.push_str("Parts:\n");
    let mut add = |class: &Class| {
        let name = class.name.strip_suffix("Component").unwrap_or(class.name);
        let _ = writeln!(out, "  {name:<28}{}", first_sentence(class.doc));
    };
    classes.component_classes().for_each(&mut add);
    out
}

fn first_sentence(doc: &str) -> String {
    let line = doc.lines().next().unwrap_or_default();
    plain(line.split_once(". ").map_or(line, |(sentence, _)| sentence).trim_end_matches('.'))
}

/// Without links to other parts of the code.
fn plain(doc: &str) -> String {
    doc.replace("[`", "`").replace("`]", "`")
}

/// What it is for, and its properties with their first values.
fn about(object: &(impl Object + ?Sized)) -> String {
    let class = object.class();
    let mut out = String::new();
    for line in class.doc.lines() {
        let _ = writeln!(out, "{}", plain(line));
    }
    let mut groups: BTreeMap<&str, Vec<_>> = BTreeMap::new();
    for property in class.properties {
        groups.entry(property.category).or_default().push(property);
    }
    for (category, properties) in groups {
        let _ = writeln!(out, "{category}:");
        for property in properties {
            let value = (property.get)(object.as_any(), property.name);
            let range = match (property.min, property.max) {
                (Some(min), Some(max)) => format!(", {min} to {max}"),
                (Some(min), None) => format!(", at least {min}"),
                (None, Some(max)) => format!(", at most {max}"),
                (None, None) => String::new(),
            };
            let kind = match (property.asset, property.choices) {
                ("", []) => property.kind.to_owned(),
                ("", choices) => choices.join(", "),
                (asset, _) => asset.to_owned(),
            };
            let _ = writeln!(out, "  {}: {value} ({kind}{range})", property.name);
            for line in property.doc.lines() {
                let _ = writeln!(out, "      {}", plain(line));
            }
        }
    }
    out
}
