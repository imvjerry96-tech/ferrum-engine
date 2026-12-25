//! Edit a cinematic in the terminal, without a window.
//!
//! It prints what the file says, then waits for commands: `event` adds a motion
//! with an optional sound, `sound` adds a sound, `del` removes one by number,
//! and `list` prints the timeline again. Every change is written to the same
//! file straight away, so nothing is lost if the window is closed.

use std::io::{self, BufRead};

use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: cinematic_edit FILE")?;
    let text = std::fs::read_to_string(&path)?;
    let mut root: Value = serde_json::from_str(&text)?;
    if !root.is_object() {
        return Err("the cinematic is a JSON array, not an object".into());
    }
    println!("{}", summary(&root));
    if std::env::args().skip(2).any(|arg| arg == "--print") {
        // Print only: no commands, so a script can check a file and stop.
        return Ok(());
    }

    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let line = line?;
        let mut parts = line.split_whitespace();
        match parts.next().unwrap_or("") {
            "list" | "ls" => println!("{}", summary(&root)),
            "event" => {
                let at: f64 = parts.next().ok_or("event needs a time")?.parse()?;
                let at = (at * 100.0).round() / 100.0;
                let target = parts.next().ok_or("event needs an actor")?.to_owned();
                let clip = parts.next().ok_or("event needs a motion")?.to_owned();
                let mut entry = json!({ "at": at, "target": target, "clip": clip });
                if let Some(sound) = parts.next() {
                    entry["sound"] = json!(sound);
                }
                push(&mut root, "events", entry)?;
                save(&path, &root)?;
                println!("event added at {:.2}s", at);
            }
            "sound" => {
                let at: f64 = parts.next().ok_or("sound needs a time")?.parse()?;
                let at = (at * 100.0).round() / 100.0;
                let name = parts.next().ok_or("sound needs a file")?.to_owned();
                let rest: Vec<String> = parts.map(str::to_owned).collect();
                let mut entry = json!({ "at": at, "sound": name });
                match rest.as_slice() {
                    [] => {}
                    [only] if only.starts_with('[') => entry["location"] = json!(parse_vec3(only)?),
                    [who, place] if place.starts_with('[') => {
                        entry["actor"] = json!(who);
                        entry["location"] = json!(parse_vec3(place)?);
                    }
                    _ => {
                        return Err("sound takes a file, or an actor and a place like \"0,0,100\"".into())
                    }
                }
                push(&mut root, "sounds", entry)?;
                save(&path, &root)?;
                println!("sound added at {:.2}s", at);
            }
            "del" => {
                let what = parts.next().ok_or("del needs e or s")?;
                let index = parts.next().ok_or("del needs a number")?.parse::<usize>()?;
                let key = match what {
                    "e" | "event" => "events",
                    "s" | "sound" => "sounds",
                    _ => return Err("del needs e for an event or s for a sound".into()),
                };
                let list = array(&mut root, key)?;
                let Some(_) = list.get(index - 1) else {
                    return Err(format!("no {key} number {index}").into());
                };
                list.remove(index - 1);
                save(&path, &root)?;
                println!("removed {key} number {index}");
            }
            "keys" => {
                let list = track_keys(&mut root, &mut parts)?;
                for (index, key) in list.iter().enumerate() {
                    let location = key
                        .get("location")
                        .and_then(Value::as_array)
                        .map(|place| format!("({}, {}, {})", place[0], place[1], place[2]))
                        .unwrap_or_else(|| "?".to_owned());
                    println!(
                        "  {}  {:.2}s  {}",
                        index + 1,
                        key.get("at").and_then(Value::as_f64).unwrap_or(0.0),
                        location
                    );
                }
            }
            "setkey" => {
                let list = track_keys(&mut root, &mut parts)?;
                let index = parts.next().ok_or("setkey needs a key number")?.parse::<usize>()?;
                let (at, location) = place(&mut parts)?;
                let key = list
                    .get_mut(index - 1)
                    .ok_or("no such key")?;
                key["at"] = json!(at);
                key["location"] = json!(location);
                save(&path, &root)?;
                println!("key {} set to {:.2}s at ({}, {}, {})", index, at, location[0], location[1], location[2]);
            }
            "addkey" => {
                let list = track_keys(&mut root, &mut parts)?;
                let index = parts.next().ok_or("addkey needs a position")?.parse::<usize>()?;
                let (at, location) = place(&mut parts)?;
                let key = json!({ "at": at, "location": location });
                list.insert(index - 1, key);
                list.sort_by(|a, b| at_of(a).total_cmp(&at_of(b)));
                save(&path, &root)?;
                println!("key added at {:.2}s", at);
            }
            "delkey" => {
                let list = track_keys(&mut root, &mut parts)?;
                let index = parts.next().ok_or("delkey needs a key number")?.parse::<usize>()?;
                let Some(_) = list.get(index - 1) else {
                    return Err("no such key".into());
                };
                list.remove(index - 1);
                save(&path, &root)?;
                println!("key {} removed", index);
            }
            "addtrack" => {
                let Some(what) = parts.next() else {
                    println!("addtrack needs actors or cameras");
                    continue;
                };
                let Some(target) = parts.next() else {
                    println!("addtrack needs a name");
                    continue;
                };
                let key = match what {
                    "actors" => "actors",
                    "cameras" | "cuts" => "cameras",
                    other => {
                        println!("unknown track kind {other}");
                        continue;
                    }
                };
                let Ok(list) = array(&mut root, key) else {
                    println!("cannot open {key}");
                    continue;
                };
                let Ok((at, location)) = place(&mut parts) else {
                    println!("addtrack needs a time and a place like [0,0,100]");
                    continue;
                };
                let entry = if key == "cameras" {
                    json!({
                        "target": target,
                        "at": at,
                        "keys": [json!({ "at": at, "location": location })]
                    })
                } else {
                    json!({
                        "target": target,
                        "keys": [json!({ "at": at, "location": location })]
                    })
                };
                list.push(entry);
                if let Err(error) = save(&path, &root) {
                    println!("could not save: {error}");
                    continue;
                }
                println!("{key} track {target} added with one key at {at:.2}s");
            }
            "deltrack" => {
                let Some(what) = parts.next() else {
                    println!("deltrack needs actors or cameras");
                    continue;
                };
                let Some(text) = parts.next() else {
                    println!("deltrack needs a number");
                    continue;
                };
                let Ok(index) = text.parse::<usize>() else {
                    println!("the number is not a number");
                    continue;
                };
                let key = match what {
                    "actors" => "actors",
                    "cameras" | "cuts" => "cameras",
                    other => {
                        println!("unknown track kind {other}");
                        continue;
                    }
                };
                let Ok(list) = array(&mut root, key) else {
                    println!("cannot open {key}");
                    continue;
                };
                if list.get(index - 1).is_none() {
                    println!("no such track");
                    continue;
                }
                list.remove(index - 1);
                if let Err(error) = save(&path, &root) {
                    println!("could not save: {error}");
                    continue;
                }
                println!("{key} track {index} removed");
            }
            "setevent" => {
                let Some(text) = parts.next() else {
                    println!("setevent needs a number");
                    continue;
                };
                let Ok(index) = text.parse::<usize>() else {
                    println!("not a number");
                    continue;
                };
                let Some(target) = parts.next() else {
                    println!("setevent needs an actor");
                    continue;
                };
                let Some(clip) = parts.next() else {
                    println!("setevent needs a motion");
                    continue;
                };
                let Some(events) = root.get_mut("events").and_then(Value::as_array_mut) else {
                    println!("no events in this file");
                    continue;
                };
                let Some(event) = events.get_mut(index - 1) else {
                    println!("no such event");
                    continue;
                };
                event["target"] = json!(target);
                event["clip"] = json!(clip);
                if let Some(sound) = parts.next() {
                    event["sound"] = json!(sound);
                } else {
                    event.as_object_mut().map(|entry| entry.remove("sound"));
                }
                match save(&path, &root) {
                    Ok(()) => println!("event {index} now on {target} with {clip}"),
                    Err(error) => println!("could not save: {error}"),
                }
            }
            "settrack" => {
                let Some(what) = parts.next() else {
                    println!("settrack needs actors or cameras");
                    continue;
                };
                let Some(text) = parts.next() else {
                    println!("settrack needs a number");
                    continue;
                };
                let Ok(index) = text.parse::<usize>() else {
                    println!("not a number");
                    continue;
                };
                let Some(name) = parts.next() else {
                    println!("settrack needs a name");
                    continue;
                };
                let list = match what {
                    "actors" => root.get_mut("actors").and_then(Value::as_array_mut),
                    "cameras" | "cuts" => root.get_mut("cameras").and_then(Value::as_array_mut),
                    other => {
                        println!("unknown track kind {other}");
                        continue;
                    }
                };
                let Some(list) = list else {
                    println!("no such list");
                    continue;
                };
                let Some(track) = list.get_mut(index - 1) else {
                    println!("no such track");
                    continue;
                };
                let Some(target) = track.get_mut("target") else {
                    println!("that track has no target");
                    continue;
                };
                *target = json!(name);
                match save(&path, &root) {
                    Ok(()) => println!("{what} track {index} is now {name}"),
                    Err(error) => println!("could not save: {error}"),
                }
            }
            "setsound" => {
                let Some(text) = parts.next() else {
                    println!("setsound needs a number");
                    continue;
                };
                let Ok(index) = text.parse::<usize>() else {
                    println!("not a number");
                    continue;
                };
                let Some(actor) = parts.next() else {
                    println!("setsound needs an actor");
                    continue;
                };
                let Some(sounds) = root.get_mut("sounds").and_then(Value::as_array_mut) else {
                    println!("no sounds in this file");
                    continue;
                };
                let Some(sound) = sounds.get_mut(index - 1) else {
                    println!("no such sound");
                    continue;
                };
                sound["actor"] = json!(actor);
                match save(&path, &root) {
                    Ok(()) => println!("sound {index} now on {actor}"),
                    Err(error) => println!("could not save: {error}"),
                }
            }
            "help" | "?" => println!(
                "commands:\n  list                     show the timeline and tracks\n  keys SPEC                 show the keys of camera, cameras N or actors N\n  setkey SPEC N TIME X,Y,Z  move a key\n  addkey SPEC N TIME X,Y,Z  put a key in a position\n  delkey SPEC N             remove a key\n  addtrack actors NAME TIME X,Y,Z\n  addtrack cameras NAME TIME X,Y,Z\n  deltrack actors N | deltrack cameras N\n  settrack actors N NAME | settrack cameras N NAME\n  setevent N ACTOR MOTION   change what an event does\n  setsound N ACTOR          change what a sound plays on\n  event AT ACTOR MOTION [SOUND]\n  sound AT FILE [ACTOR|[X,Y,Z]]\n  del e N | del s N         remove by number\n  quit                     stop"
            ),
            "quit" | "exit" | "q" => break,
            other => println!("unknown command {other}; try help"),
        }
    }
    Ok(())
}

/// The list of that name, made empty when the file does not have one yet.
fn array<'a>(root: &'a mut Value, key: &str) -> Result<&'a mut Vec<Value>, Box<dyn std::error::Error>> {
    let object = root.as_object_mut().ok_or("not an object")?;
    let slot = object
        .entry(key.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));
    Ok(slot.as_array_mut().ok_or(format!("{key} is not a list"))?)
}

/// Put one entry in its list and keep the list in time order.
fn push(root: &mut Value, key: &str, entry: Value) -> Result<(), Box<dyn std::error::Error>> {
    let list = array(root, key)?;
    list.push(entry);
    list.sort_by(|a, b| at_of(a).total_cmp(&at_of(b)));
    Ok(())
}

fn at_of(entry: &Value) -> f32 {
    entry.get("at").and_then(Value::as_f64).unwrap_or(0.0) as f32
}

/// The keys of the track the rest of the line names.
fn track_keys<'a>(
    root: &'a mut Value,
    parts: &mut std::str::SplitWhitespace,
) -> Result<&'a mut Vec<Value>, String> {
    let what = parts
        .next()
        .ok_or("a track is needed, like camera, actors 1 or cameras 2".to_string())?;
    match what {
        "camera" => root
            .get_mut("camera")
            .and_then(Value::as_object_mut)
            .and_then(|object| object.get_mut("keys"))
            .and_then(Value::as_array_mut)
            .ok_or("the cinematic has no camera track".to_string()),
        "cameras" | "actors" => {
            let index = parts
                .next()
                .ok_or("that track needs a number".to_string())?
                .parse::<usize>()
                .map_err(|_| "the track number is not a number".to_string())?;
            let list = if what == "cameras" {
                root.get_mut("cameras").and_then(Value::as_array_mut)
            } else {
                root.get_mut("actors").and_then(Value::as_array_mut)
            }
            .ok_or("the cinematic has no such list".to_string())?;
            let track = list
                .get_mut(index.saturating_sub(1))
                .ok_or("no such track".to_string())?;
            track
                .get_mut("keys")
                .and_then(Value::as_array_mut)
                .ok_or("that track has no keys".to_string())
        }
        other => Err(format!("unknown track {other}")),
    }
}

/// The time and the place at the end of a line.
fn place(
    parts: &mut std::str::SplitWhitespace,
) -> Result<(f64, [f32; 3]), String> {
    let at: f64 = parts
        .next()
        .ok_or("a time is needed")?
        .parse()
        .map_err(|_| "the time is not a number")?;
    let where_text = parts.next().ok_or("a place is needed, like [0,0,100]")?;
    Ok((at, parse_vec3(where_text)?))
}

fn parse_vec3(text: &str) -> Result<[f32; 3], String> {
    let numbers: Vec<f32> = text
        .trim_matches(['[', ']'])
        .split(',')
        .map(|part| part.trim().parse::<f32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format!("bad place {text}"))?;
    let [x, y, z] = <[f32; 3]>::try_from(numbers)
        .map_err(|_| "a place needs three numbers".to_string())?;
    Ok([x, y, z])
}

fn save(path: &str, root: &Value) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::write(path, format!("{}\n", serde_json::to_string_pretty(root)?))?;
    Ok(())
}

fn summary(root: &Value) -> String {
    let duration = root.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
    let repeat = root.get("repeat").and_then(Value::as_bool).unwrap_or(false);
    let mut lines = vec![format!(
        "cinematic for {duration:.2}s{}",
        if repeat { ", repeating" } else { "" }
    )];
    if let Some(events) = root.get("events").and_then(Value::as_array) {
        for (index, event) in events.iter().enumerate() {
            let mut line = format!(
                "  event {}  {:.2}s  {}  {}",
                index + 1,
                event.get("at").and_then(Value::as_f64).unwrap_or(0.0),
                event.get("target").and_then(Value::as_str).unwrap_or("?"),
                event.get("clip").and_then(Value::as_str).unwrap_or("?")
            );
            if let Some(sound) = event.get("sound").and_then(Value::as_str) {
                line.push_str(&format!("  + {sound}"));
            }
            lines.push(line);
        }
    }
    if let Some(sounds) = root.get("sounds").and_then(Value::as_array) {
        for (index, sound) in sounds.iter().enumerate() {
            let mut line = format!(
                "  sound {}  {:.2}s  {}",
                index + 1,
                sound.get("at").and_then(Value::as_f64).unwrap_or(0.0),
                sound.get("sound").and_then(Value::as_str).unwrap_or("?")
            );
            match (
                sound.get("actor").and_then(Value::as_str),
                sound.get("location").and_then(Value::as_array),
            ) {
                (Some(actor), _) => line.push_str(&format!("  on {actor}")),
                (_, Some(location)) if location.len() == 3 => line.push_str(&format!(
                    "  at ({}, {}, {})",
                    location[0].as_f64().unwrap_or(0.0),
                    location[1].as_f64().unwrap_or(0.0),
                    location[2].as_f64().unwrap_or(0.0)
                )),
                _ => {}
            }
            lines.push(line);
        }
    }
    lines.extend(tracks(root));
    lines.join("\n")
}

/// What the tracks hold, so the file can be read before editing it.
fn tracks(root: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(camera) = root.get("camera").and_then(Value::as_object) {
        let keys = camera.get("keys").and_then(Value::as_array);
        lines.push(format!(
            "  camera  {} key(s) on {}",
            keys.map(Vec::len).unwrap_or(0),
            camera.get("target").and_then(Value::as_str).unwrap_or("?")
        ));
    }
    if let Some(clips) = root.get("cameras").and_then(Value::as_array) {
        for (index, clip) in clips.iter().enumerate() {
            lines.push(format!(
                "  cut {} from {:.2}s, {} key(s)",
                index + 1,
                clip.get("at").and_then(Value::as_f64).unwrap_or(0.0),
                clip.get("keys").and_then(Value::as_array).map(Vec::len).unwrap_or(0)
            ));
        }
    }
    if let Some(actors) = root.get("actors").and_then(Value::as_array) {
        for (index, track) in actors.iter().enumerate() {
            lines.push(format!(
                "  actor {} {}: {} key(s)",
                index + 1,
                track.get("target").and_then(Value::as_str).unwrap_or("?"),
                track.get("keys").and_then(Value::as_array).map(Vec::len).unwrap_or(0)
            ));
        }
    }
    lines
}