//! pose_desk — compose a pose from layers, locks and squash, then bake it
//! into a static .glb: the posed clip becomes a single-key track per joint,
//! so the exported file carries the pose as its own one-frame animation and
//! any glTF viewer shows the figure standing in it.

use std::{path::{Path, PathBuf}, sync::Arc};

use ferrum_core::Vec3;
use ferrum_asset::{
    AssetId, Clip, JointTrack, Model, anchor_at, gltf_export, library::Assets, plant_runs,
    pin_chain, squash,
    animation::Track,
    skeleton::{Pose, Skeleton},
};

/// What one run of the desk was asked for and what came back.
#[derive(Debug, serde::Serialize)]
struct Report {
    model: String,
    clip: String,
    time: f32,
    layers: Vec<(String, f32)>,
    locks: Vec<LockReport>,
    squash: f32,
    joints_moved: usize,
    triangles: usize,
    out: String,
    pose_saved: Option<String>,
}

#[derive(Debug, serde::Serialize)]
struct LockReport {
    joint: String,
    anchor: [f32; 3],
    slide_before_cm: f32,
    slide_after_cm: f32,
}

#[derive(Clone)]
struct Options {
    clip: String,
    time: f32,
    layers: Vec<(String, f32)>,
    locks: Vec<String>,
    squash: f32,
    plant_z: f32,
    morphs: Vec<(String, f32)>,
    out: Option<PathBuf>,
    json: bool,
    save: Option<String>,
    load: Option<String>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut file: Option<PathBuf> = None;
    let mut opt = Options {
        clip: String::new(),
        time: 0.0,
        layers: Vec::new(),
        locks: Vec::new(),
        squash: 0.0,
        morphs: Vec::new(),
        plant_z: 1.0,
        out: None,
        json: false,
        save: None,
        load: None,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--clip" => {
                i += 1;
                opt.clip = args.get(i).ok_or("--clip needs a name")?.clone();
            }
            "--time" => {
                i += 1;
                opt.time = args.get(i).ok_or("--time needs seconds")?.parse()?;
            }
            "--layer" => {
                i += 1;
                let raw = args.get(i).ok_or("--layer needs NAME=WEIGHT")?;
                let (name, weight) = raw.split_once('=').ok_or("--layer needs NAME=WEIGHT")?;
                opt.layers.push((name.to_string(), weight.parse()?));
            }
            "--lock" => {
                i += 1;
                opt.locks.push(args.get(i).ok_or("--lock needs a joint")?.clone());
            }
            "--squash" => {
                i += 1;
                opt.squash = args.get(i).ok_or("--squash needs 0..1")?.parse()?;
            }
            "--plant-z" => {
                i += 1;
                opt.plant_z = args.get(i).ok_or("--plant-z needs centimetres")?.parse()?;
            }
            "--morph" => {
                i += 1;
                let raw = args.get(i).ok_or("--morph needs NAME=WEIGHT")?.clone();
                let (name, weight) = raw.split_once('=').ok_or("--morph needs NAME=WEIGHT")?;
                opt.morphs.push((name.to_owned(), weight.parse()?));
            }
            "--out" => {
                i += 1;
                opt.out = Some(PathBuf::from(args.get(i).ok_or("--out needs a path")?));
            }
            "--save" => {
                i += 1;
                opt.save = Some(args.get(i).ok_or("--save needs a NAME")?.clone());
            }
            "--load" => {
                i += 1;
                opt.load = Some(args.get(i).ok_or("--load needs a NAME")?.clone());
            }
            "--json" => opt.json = true,
            "--help" | "-h" => {
                println!("pose_desk MODEL [--clip NAME] [--time S] [--layer NAME=WEIGHT]...");
                println!("                [--lock JOINT]... [--squash 0..1] [--out FILE] [--json]");
                println!("                [--save NAME] [--load NAME]  (the pose library, content/poses/)");
                println!("\nComposes a pose and bakes it into a static .glb: one frame, posed.\n      --morph NAME=WEIGHT bends a shape key into the bake.");
                return Ok(());
            }
            other if other.starts_with('-') => return Err(format!("unknown option {other}").into()),
            _ => {
                if file.is_none() {
                    file = Some(PathBuf::from(&args[i]));
                } else {
                    return Err("one file at a time".into());
                }
            }
        }
        i += 1;
    }
    let file = file.ok_or("usage: pose_desk MODEL [--clip NAME] [--time S] ...")?;
    let model = load(&file)?;
    let abs = file.canonicalize()?;
    let root = guess_root(&abs);
    let base = match &opt.load {
        Some(name) => {
            let path = root.join("poses").join(format!("{name}.ron"));
            let text = std::fs::read_to_string(&path).map_err(|_| format!("no pose {name} at {}", path.display()))?;
            let stored = ferrum_asset::pose::read(&text)?;
            let skeleton = model.mesh.skeleton.as_ref().ok_or("the model has no skeleton")?;
            let mut pose = skeleton.rest_pose();
            ferrum_asset::pose::apply(&stored, &mut pose, skeleton)?;
            Some(pose)
        }
        None => None,
    };
    let clip_name = if opt.clip.is_empty() {
        model.clips.first().map(|c| c.name.clone()).ok_or("the model has no clips")?
    } else {
        opt.clip.clone()
    };
    let (pose, locks) = compose(&model, &clip_name, &opt, base)?;
    let pose_saved = match &opt.save {
        Some(name) => {
            let dir = root.join("poses");
            std::fs::create_dir_all(&dir)?;
            let path = dir.join(format!("{name}.ron"));
            let skeleton = model.mesh.skeleton.as_ref().ok_or("the model has no skeleton")?;
            std::fs::write(&path, ferrum_asset::pose::write(&pose, skeleton)?)?;
            Some(path.display().to_string())
        }
        None => None,
    };
    let moved = {
        let skeleton = model.mesh.skeleton.as_ref().expect("loaded models carry a skeleton");
        let rest = skeleton.rest_pose();
        (0..pose.0.len()).filter(|j| pose.0[*j] != rest.0[*j]).count()
    };
    let out = opt.out.clone().unwrap_or_else(|| {
        let mut p = file.clone();
        p.set_extension("posed.glb");
        p
    });
    let mesh = if opt.morphs.is_empty() {
        model.mesh.clone()
    } else {
        let mut weights = vec![0.0; model.mesh.morphs.len()];
        let mut any = false;
        for (name, weight) in &opt.morphs {
            if let Some(index) = model.mesh.morphs.iter().position(|m| &m.name == name) {
                weights[index] = *weight;
                any = true;
            }
        }
        if any {
            Arc::new(model.mesh.morphed(&weights))
        } else {
            model.mesh.clone()
        }
    };
    let glb = gltf_export::export(&mesh, &[Arc::new(baked_clip(&model, &pose))]);
    std::fs::write(&out, &glb)?;
    let report = Report {
        model: model.mesh.name.clone(),
        clip: clip_name,
        time: opt.time,
        layers: opt.layers.clone(),
        locks,
        squash: opt.squash,
        joints_moved: moved,
        triangles: model.mesh.triangle_count(),
        out: out.display().to_string(),
        pose_saved,
    };
    if opt.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("{} @ {}s -> {}", report.model, report.time, report.out);
        println!(
            "  layers  {}",
            if report.layers.is_empty() {
                "none".to_string()
            } else {
                report.layers.iter().map(|(n, w)| format!("{n}={w}")).collect::<Vec<_>>().join(" ")
            }
        );
        println!(
            "  locks   {}",
            if report.locks.is_empty() {
                "none".to_string()
            } else {
                report
                    .locks
                    .iter()
                    .map(|l| format!("{} {:.1}->{:.1} cm", l.joint, l.slide_before_cm, l.slide_after_cm))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        );
        println!(
            "  squash  {:.2} · {} joints moved · {} triangles",
            report.squash, report.joints_moved, report.triangles
        );
        if let Some(path) = &report.pose_saved {
            println!("  pose    saved to {path}");
        }
    }
    Ok(())
}

/// Load through the library so materials and nested models resolve the same
/// way the engine resolves them; .ron and .glb alike.
fn load(file: &PathBuf) -> Result<std::sync::Arc<Model>, String> {
    let abs = file.canonicalize().map_err(|_| format!("no such file {}", file.display()))?;
    let root = guess_root(&abs);
    let rel = abs
        .strip_prefix(&root)
        .map_err(|_| format!("{} is not inside {}", abs.display(), root.display()))?
        .to_string_lossy()
        .replace('\\', "/");
    let assets = Assets::from_folder(&root);
    assets.model(&rel).map_err(|e| format!("{rel}: {e}"))
}

/// The content folder: the parent of `models/` when the file sits inside it.
fn guess_root(file: &std::path::Path) -> PathBuf {
    match file.parent().and_then(|p| p.file_name()) {
        Some(name) if name == "models" => {
            file.parent().and_then(Path::parent).unwrap_or(file.parent().unwrap_or(Path::new("."))).to_owned()
        }
        _ => file.parent().unwrap_or(Path::new(".")).to_owned(),
    }
}

/// The pose itself: base clip, layers folded, locks pinned, squash on top.
/// The locks report how far each pinned joint was from its anchor before and
/// after the pin, in centimetres.
fn compose(model: &Model, clip_name: &str, opt: &Options, base: Option<Pose>) -> Result<(Pose, Vec<LockReport>), String> {
    let skeleton = model.mesh.skeleton.as_ref().ok_or("the model has no skeleton")?;
    let refs: Vec<(&str, f32)> = opt.layers.iter().map(|(n, w)| (n.as_str(), *w)).collect();
    let mut pose = match base {
        Some(b) => b,
        None => model.posed(clip_name, opt.time, &refs)?,
    };
    let clip = model.clip(clip_name).ok_or_else(|| format!("the model has no clip {clip_name}"))?;
    let mut locks = Vec::new();
    let step = 1.0 / 30.0;
    let frames = ((clip.duration / step).ceil() as usize).max(1);
    let here = (opt.time * 30.0).round().clamp(0.0, frames as f32) as usize;
    for name in &opt.locks {
        let joint = skeleton.find(name).ok_or_else(|| format!("no joint {name}"))?;
        let raw: Vec<Vec3> = (0..=frames)
            .map(|s| {
                let posed = clip.sample(skeleton, ((s as f32) * step).min(clip.duration), true);
                skeleton.global(&posed)[joint].w_axis.truncate()
            })
            .collect();
        let runs = plant_runs(&raw, opt.plant_z, 3);
        if let Some((anchor, weight)) = anchor_at(&runs, here, frames + 1) {
            let chain = parent_chain(skeleton, joint);
            let before = raw[here].distance(anchor);
            pin_chain(skeleton, &mut pose, &chain, anchor, weight);
            let after = skeleton.global(&pose)[joint].w_axis.truncate().distance(anchor);
            locks.push(LockReport {
                joint: name.clone(),
                anchor: [anchor.x, anchor.y, anchor.z],
                slide_before_cm: before,
                slide_after_cm: after,
            });
        }
    }
    squash::apply(clip, skeleton, &mut pose, opt.time, opt.squash);
    Ok((pose, locks))
}

/// The joint and every parent above it, outermost last.
fn parent_chain(skeleton: &Skeleton, joint: usize) -> Vec<usize> {
    let mut chain = vec![joint];
    let mut above = skeleton.joints[joint].parent;
    while let Some(parent) = above {
        chain.push(parent);
        above = skeleton.joints[parent].parent;
    }
    chain.reverse();
    chain
}

/// The pose as a clip of one picture: every joint gets a single key.
fn baked_clip(model: &Model, pose: &Pose) -> Clip {
    let skeleton = model.mesh.skeleton.as_ref().expect("loaded models carry a skeleton");
    let tracks = pose
        .0
        .iter()
        .enumerate()
        .map(|(joint, own)| JointTrack {
            joint: skeleton.joints[joint].name.clone(),
            translation: Track { times: vec![0.0], values: vec![own.translation], stepped: false },
            rotation: Track { times: vec![0.0], values: vec![own.rotation], stepped: false },
            scale: Track { times: vec![0.0], values: vec![own.scale], stepped: false },
        })
        .collect();
    Clip {
        id: AssetId::new(),
        name: "Baked".to_string(),
        duration: 1.0 / 30.0,
        tracks,
        morphs: Vec::new(),
        events: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn robot() -> std::sync::Arc<Model> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/rivet/content/models/robot.ron");
        load(&path).expect("the robot loads")
    }

    #[test]
    fn a_baked_pose_composes_layers_locks_and_squash() {
        let model = robot();
        let opt = Options {
            clip: "Walk".to_string(),
            time: 0.2,
            layers: Vec::new(),
            locks: vec!["left_foot".to_string()],
            squash: 0.5,
            morphs: Vec::new(),
            plant_z: 9.0,
            out: None,
            json: false,
            save: None,
            load: None,
        };
        let (pose, locks) = compose(&model, "Walk", &opt, None).expect("the pose composes");
        assert!(!locks.is_empty(), "a walking robot plants a foot");
        let lock = &locks[0];
        assert!(
            lock.slide_after_cm <= lock.slide_before_cm + 1e-3,
            "the pin must not slide further: {}",
            lock.slide_after_cm
        );
        assert!(pose.0.iter().any(|own| own.scale != ferrum_core::Transform::default().scale),
            "squash must touch some scale");
    }

    #[test]
    fn the_baked_clip_carries_one_key_per_joint() {
        let model = robot();
        let opt = Options {
            clip: "Walk".to_string(),
            time: 0.0,
            layers: Vec::new(),
            locks: Vec::new(),
            squash: 0.0,
            morphs: Vec::new(),
            plant_z: 1.0,
            out: None,
            json: false,
            save: None,
            load: None,
        };
        let (pose, _) = compose(&model, "Walk", &opt, None).expect("the pose composes");
        let clip = baked_clip(&model, &pose);
        assert_eq!(clip.tracks.len(), pose.0.len());
        assert!(clip.tracks.iter().all(|t| t.translation.times == vec![0.0]));
        assert!((clip.duration - 1.0 / 30.0).abs() < 1e-6);
    }

    #[test]
    fn a_lock_on_a_joint_that_is_not_there_is_an_error() {
        let model = robot();
        let opt = Options {
            clip: "Walk".to_string(),
            time: 0.3,
            layers: Vec::new(),
            locks: vec!["nowhere".to_string()],
            squash: 0.0,
            morphs: Vec::new(),
            plant_z: 1.0,
            out: None,
            json: false,
            save: None,
            load: None,
        };
        let err = compose(&model, "Walk", &opt, None).expect_err("a missing joint must fail");
        assert!(err.contains("nowhere"), "{err}");
    }

    #[test]
    fn a_saved_pose_loads_back_to_the_same_numbers() {
        let model = robot();
        let root = guess_root(&Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../games/rivet/content/models/robot.ron")
            .canonicalize()
            .expect("the robot is on disk"));
        let opt = Options {
            clip: "Walk".to_string(),
            time: 0.2,
            layers: Vec::new(),
            locks: vec!["left_foot".to_string()],
            squash: 0.5,
            morphs: Vec::new(),
            plant_z: 9.0,
            out: None,
            json: false,
            save: Some("_pose_roundtrip".to_string()),
            load: None,
        };
        let (posed, _) = compose(&model, "Walk", &opt, None).expect("the pose composes");
        let text = ferrum_asset::pose::write(&posed, model.mesh.skeleton.as_ref().unwrap()).expect("writes");
        let path = root.join("poses").join("_pose_roundtrip.ron");
        std::fs::create_dir_all(root.join("poses")).expect("the poses dir");
        std::fs::write(&path, &text).expect("the file lands");
        let stored = ferrum_asset::pose::read(&text).expect("reads back");
        let mut base = model.mesh.skeleton.as_ref().unwrap().rest_pose();
        ferrum_asset::pose::apply(&stored, &mut base, model.mesh.skeleton.as_ref().unwrap()).expect("applies");
        // The stored pose already carries the squash and the plant, so the
        // reload composes it as-is: no locks, no squash on top.
        let opt2 = Options { load: Some("_pose_roundtrip".to_string()), locks: Vec::new(), squash: 0.0, ..opt.clone() };
        let (again, _) = compose(&model, "Walk", &opt2, Some(base)).expect("the saved pose composes");
        assert_eq!(again, posed, "the library carries the pose back");
        let _ = std::fs::remove_file(&path);
    }
}
