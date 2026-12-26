//! `auto_rig`: one command from a generated `.glb` (TRELLIS, Hunyuan3D, TripoSR
//! or anything else) to a Ferrum-ready one.
//!
//! The import already arrives Z-up and in centimetres; this adds the rest of
//! the pipeline in one pass: recenter on the ground, scale to a height, thin
//! the mesh down to a triangle budget, and write the result back out as a
//! `.glb` the engine reads directly. A skeleton and clips the file already
//! carries pass through untouched; `--rig` builds a stand-in skeleton for a
//! mesh that has none.

use std::collections::BTreeMap;
use std::sync::Arc;

use ferrum_asset::{gltf_export, gltf_import, Geometry, Joint, Mesh, Skeleton};
use ferrum_core::{Mat4, Transform, Vec2, Vec3};

/// What the run measured and changed, one line per thing worth knowing.
#[derive(Debug, Default)]
struct Report {
    parts: usize,
    triangles_in: usize,
    triangles_out: usize,
    vertices: usize,
    joints: usize,
    clips: usize,
    height: f32,
    out: String,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(report) => {
            println!("parts      {}", report.parts);
            println!("triangles  {} -> {}", report.triangles_in, report.triangles_out);
            println!("vertices   {}", report.vertices);
            println!("joints     {}", report.joints);
            println!("clips      {}", report.clips);
            println!("height     {:.1} cm", report.height);
            println!("out        {}", report.out);
        }
        Err(problem) => {
            eprintln!("auto_rig: {problem}");
            std::process::exit(2);
        }
    }
}

fn number(args: &[String], flag: &str) -> Option<f32> {
    let at = args.iter().position(|a| a == flag)?;
    args.get(at + 1)?.parse().ok()
}

fn word(args: &[String], flag: &str) -> Option<String> {
    let at = args.iter().position(|a| a == flag)?;
    args.get(at + 1).cloned()
}

fn run(args: &[String]) -> Result<Report, String> {
    let input = args
        .iter()
        .position(|a| !a.starts_with("--"))
        .and_then(|at| args.get(at).cloned())
        .ok_or("auto_rig needs a .glb or .gltf file")?;
    let bytes = std::fs::read(&input).map_err(|e| format!("{input}: {e}"))?;
    let out = word(args, "--out").unwrap_or_else(|| {
        let stem = input.rsplit_once('.').map_or(input.as_str(), |(head, _)| head);
        format!("{stem}.rigged.glb")
    });
    let height = number(args, "--height").unwrap_or(0.0);
    let budget = number(args, "--decimate").map(|n| n as usize).unwrap_or(0);
    let recenter = !args.iter().any(|a| a == "--no-recenter");

    let stem = input.rsplit_once('/').map_or(input.as_str(), |(_, tail)| tail);
    let found = gltf_import::parts(stem, &bytes, None, |uri| {
        Err(format!("{uri} is not embedded; give a .glb"))
    })?;
    let mut parts = found.parts;
    let mut report = Report {
        parts: parts.len(),
        triangles_in: parts.iter().map(|p| p.indices.len() / 3).sum(),
        clips: found.clips.len(),
        ..Default::default()
    };

    normalize(&mut parts, height, recenter);
    // Decimate eats corner vertices, so the height lands a little short; the
    // second normalize puts the target back on the mesh that actually ships.
    if budget > 0 {
        let each = budget.max(1) / parts.len().max(1);
        for part in &mut parts {
            decimate(part, each);
        }
        normalize(&mut parts, height, recenter);
    }
    report.triangles_out = parts.iter().map(|p| p.indices.len() / 3).sum();
    report.vertices = parts.iter().map(|p| p.points.len()).sum();

    let skeleton = match (&found.skeleton, word(args, "--rig")) {
        (Some(_), _) => found.skeleton.clone(),
        (None, Some(rig)) if rig != "none" => Some(Arc::new(rig_chain(&parts, &rig)?)),
        _ => None,
    };
    if let Some(skeleton) = &skeleton {
        report.joints = skeleton.joints.len();
        if found.skeleton.is_none() {
            skin_to(&mut parts, &skeleton);
        }
    }

    let mesh = Mesh::build(stem, parts, found.materials, skeleton);
    report.height = mesh.bounds.max.z - mesh.bounds.min.z;
    let file = gltf_export::export(&mesh, &found.clips);
    if let Some(folder) = out.rsplit_once('/') {
        let _ = std::fs::create_dir_all(folder.0);
    }
    std::fs::write(&out, &file).map_err(|e| format!("{out}: {e}"))?;
    report.out = out;
    Ok(report)
}

/// Stands the mesh on the ground at the origin and scales it to `height`.
fn normalize(parts: &mut [Geometry], height: f32, recenter: bool) {
    let mut min = Vec3::splat(f32::MAX);
    let mut max = Vec3::splat(f32::MIN);
    for part in parts.iter() {
        for point in &part.points {
            min = min.min(point.position);
            max = max.max(point.position);
        }
    }
    if (max - min).length_squared() < 1e-12 {
        return;
    }
    let centre = (min + max) * 0.5;
    let span = max.z - min.z;
    let scale = if height > 0.0 && span > 1e-6 { height / span } else { 1.0 };
    let shift = if recenter { Vec3::new(-centre.x, -centre.y, -min.z) } else { Vec3::ZERO };
    for part in parts.iter_mut() {
        for point in &mut part.points {
            point.position = (point.position + shift) * scale;
        }
    }
}

/// Merges corners that land in the same cube of side `edge` until the mesh is
/// near the triangle budget: coarse on purpose, because a generated mesh is
/// dense where it does not need to be and the engine thins again at build.
fn decimate(part: &mut Geometry, target: usize) {
    let triangles = part.indices.len() / 3;
    if triangles <= target {
        return;
    }
    let mut min = Vec3::splat(f32::MAX);
    let mut max = Vec3::splat(f32::MIN);
    for point in &part.points {
        min = min.min(point.position);
        max = max.max(point.position);
    }
    let diag = (max - min).length();
    let across = ((triangles as f32) / (target as f32)).sqrt().max(1.0);
    let edge = (diag / (2.0 * across)).max(1e-3);
    let cell = |p: Vec3| {
        [
            (p.x / edge).floor() as i32,
            (p.y / edge).floor() as i32,
            (p.z / edge).floor() as i32,
        ]
    };
    let mut sums: BTreeMap<[i32; 3], (Vec3, usize)> = BTreeMap::new();
    for point in &part.points {
        let entry = sums.entry(cell(point.position)).or_default();
        entry.0 += point.position;
        entry.1 += 1;
    }
    let mut centroids: Vec<Vec3> = sums.values().map(|(sum, n)| sum / *n as f32).collect();
    let mut index_of: BTreeMap<[i32; 3], usize> = BTreeMap::new();
    for (i, key) in sums.keys().enumerate() {
        index_of.insert(*key, i);
    }
    // Average the rest of each corner into its centroid.
    let mut normals = vec![Vec3::ZERO; centroids.len()];
    let mut uvs = vec![Vec2::ZERO; centroids.len()];
    let mut weights: Vec<BTreeMap<u16, f32>> = vec![BTreeMap::new(); centroids.len()];
    for (point, i) in part.points.iter().zip(0..part.points.len()) {
        let slot = index_of[&cell(point.position)];
        normals[slot] += point.normal;
        uvs[slot] += point.uv;
        let skinned = part.skin.get(i).map_or(false, |s| s.weights.iter().sum::<f32>() > 0.0);
        if skinned {
            let skin = &part.skin[i];
            for slot_joint in 0..4 {
                let w = skin.weights[slot_joint];
                if w > 0.0 {
                    *weights[slot].entry(skin.joints[slot_joint]).or_default() += w;
                }
            }
        }
    }
    let mut points = Vec::with_capacity(centroids.len());
    let mut skin = Vec::with_capacity(centroids.len());
    let mut skinned_any = false;
    for i in 0..centroids.len() {
        let normal = if normals[i].length_squared() > 1e-12 {
            normals[i].normalize()
        } else {
            Vec3::Z
        };
        points.push(ferrum_asset::Point {
            position: centroids[i],
            normal,
            uv: uvs[i],
            ..Default::default()
        });
        let mut picked: Vec<(u16, f32)> = std::mem::take(&mut weights[i]).into_iter().collect();
        picked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        picked.truncate(4);
        let total: f32 = picked.iter().map(|(_, w)| *w).sum();
        let mut joints = [0u16; 4];
        let mut ones = [0.0f32; 4];
        if total > 0.0 {
            skinned_any = true;
            for (k, (joint, w)) in picked.iter().enumerate() {
                joints[k] = *joint;
                ones[k] = w / total;
            }
        }
        skin.push(ferrum_asset::Skin { joints, weights: ones });
    }
    let mut remap = vec![0u32; part.points.len()];
    for (i, point) in part.points.iter().enumerate() {
        remap[i] = index_of[&cell(point.position)] as u32;
    }
    let mut indices = Vec::with_capacity(part.indices.len());
    for tri in part.indices.chunks_exact(3) {
        let a = remap[tri[0] as usize];
        let b = remap[tri[1] as usize];
        let c = remap[tri[2] as usize];
        if a == b || b == c || a == c {
            continue;
        }
        indices.extend([a, b, c]);
    }
    part.points = points;
    part.indices = indices;
    part.skin = if skinned_any { skin } else { Vec::new() };
}

/// A stand-in skeleton for a mesh that arrived without one: a spine up the
/// middle with the limbs hanging off it, placed by the mesh's own bounds.
fn rig_chain(parts: &[Geometry], kind: &str) -> Result<Skeleton, String> {
    let mut min = Vec3::splat(f32::MAX);
    let mut max = Vec3::splat(f32::MIN);
    for part in parts {
        for point in &part.points {
            min = min.min(point.position);
            max = max.max(point.position);
        }
    }
    if (max - min).length_squared() < 1e-12 {
        return Err("nothing to rig: the mesh is empty".to_owned());
    }
    let height = max.z - min.z;
    let names: Vec<(&str, f32, f32)> = match kind {
        "quad" => vec![
            ("root", 0.5, 0.0),
            ("spine", 0.5, 0.45),
            ("head", 0.5, 0.75),
            ("front_leg", 0.5, 0.3),
            ("back_leg", 0.5, 0.3),
        ],
        _ => vec![
            ("root", 0.5, 0.0),
            ("hips", 0.5, 0.5),
            ("spine", 0.5, 0.65),
            ("head", 0.5, 0.9),
            ("arm_left", 0.35, 0.75),
            ("arm_right", 0.65, 0.75),
            ("leg_left", 0.42, 0.45),
            ("leg_right", 0.58, 0.45),
        ],
    };
    let parents = [0, 0, 1, 2, 2, 2, 1, 1];
    let mut joints = Vec::with_capacity(names.len());
    let mut rest = Vec::with_capacity(names.len());
    for (i, (name, across, up)) in names.iter().enumerate() {
        let place = Vec3::new(
            min.x + (max.x - min.x) * across,
            min.y + (max.y - min.y) * 0.5,
            min.z + height * up,
        );
        let parent = parents[i];
        let local = place - if i == 0 { Vec3::ZERO } else { rest_last(&joints, parent, place) };
        joints.push(Joint {
            name: (*name).to_owned(),
            parent: if i == 0 { None } else { Some(parent) },
            rest: Transform::at(local),
            inverse_bind: Mat4::IDENTITY,
        });
        rest.push(place);
    }
    Ok(Skeleton { joints })
}

/// Weights every point to the four nearest joints of the stand-in skeleton,
/// inverse-square so a point close to one bone mostly follows that bone.
fn skin_to(parts: &mut [Geometry], skeleton: &Skeleton) {
    let mut world = Vec::with_capacity(skeleton.joints.len());
    for (i, joint) in skeleton.joints.iter().enumerate() {
        let at = match joint.parent {
            Some(parent) => world[parent] + joint.rest.translation,
            None => joint.rest.translation,
        };
        world.push(at);
    }
    for part in parts.iter_mut() {
        part.skin.resize(
            part.points.len(),
            ferrum_asset::Skin { joints: [0; 4], weights: [0.0; 4] },
        );
        for (i, point) in part.points.iter().enumerate() {
            let mut near: Vec<(usize, f32)> = world
                .iter()
                .enumerate()
                .map(|(j, w)| (j, (w - point.position).length_squared()))
                .collect();
            near.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            near.truncate(4);
            let inv: Vec<f32> = near.iter().map(|(_, s)| 1.0 / (*s + 1e-4)).collect();
            let total: f32 = inv.iter().sum();
            let skin = &mut part.skin[i];
            for k in 0..4 {
                if k < near.len() && total > 0.0 {
                    skin.joints[k] = near[k].0 as u16;
                    skin.weights[k] = inv[k] / total;
                } else {
                    skin.joints[k] = 0;
                    skin.weights[k] = 0.0;
                }
            }
        }
    }
}

fn rest_last(joints: &[Joint], parent: usize, place: Vec3) -> Vec3 {
    // Walk up the chain summing translations: the rest transform is local.
    let mut at = place;
    let mut step = parent;
    loop {
        at -= joints[step].rest.translation;
        step = match joints[step].parent {
            Some(p) => p,
            None => break,
        };
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrum_asset::model::Shape;

    fn ball(size: f32) -> Geometry {
        Shape::Ball { size: (size, size, size) }
            .geometry()
            .expect("a ball has geometry")
    }

    fn bounds(part: &Geometry) -> (Vec3, Vec3) {
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        for point in &part.points {
            min = min.min(point.position);
            max = max.max(point.position);
        }
        (min, max)
    }

    #[test]
    fn normalize_stands_the_mesh_on_the_ground() {
        let mut part = ball(4.0);
        for point in &mut part.points {
            point.position += Vec3::new(30.0, -12.0, 7.0);
        }
        normalize(std::slice::from_mut(&mut part), 10.0, true);
        let (min, max) = bounds(&part);
        assert!(max.z - min.z > 9.99 && max.z - min.z < 10.01, "height {}", max.z - min.z);
        assert!(min.z.abs() < 1e-3, "feet at {}", min.z);
        let centre = (min + max) * 0.5;
        assert!(centre.x.abs() < 1e-3 && centre.y.abs() < 1e-3, "centre {centre}");
    }

    #[test]
    fn decimate_thins_without_holes() {
        let mut part = ball(8.0);
        let before = part.indices.len() / 3;
        decimate(&mut part, before / 4);
        let after = part.indices.len() / 3;
        assert!(after < before, "{after} is not thinner than {before}");
        assert!(after > 0, "decimated away to nothing");
        // Every triangle still uses three distinct corners of the new mesh.
        assert_eq!(part.points.len() * 3 >= after, true);
        for tri in part.indices.chunks_exact(3) {
            assert!(tri[0] != tri[1] && tri[1] != tri[2] && tri[0] != tri[2]);
            assert!((tri[0] as usize) < part.points.len());
        }
    }

    #[test]
    fn a_rigged_round_trip_leaves_the_engine() {
        let mut parts = vec![ball(6.0), {
            let mut leg = ball(3.0);
            for point in &mut leg.points {
                point.position += Vec3::new(2.0, 0.0, 5.0);
            }
            leg
        }];
        normalize(&mut parts, 12.0, true);
        let skeleton = Arc::new(rig_chain(&parts, "human").unwrap());
        let mesh = Mesh::build("trip", parts, Vec::new(), Some(skeleton));
        let file = gltf_export::export(&mesh, &[]);
        let back = gltf_import::import("trip", &file, None, |_| Err(String::new())).unwrap();
        let (min, max) = (back.mesh.bounds.min, back.mesh.bounds.max);
        assert!(max.z - min.z > 11.9 && max.z - min.z < 12.1, "height {}", max.z - min.z);
        assert!(min.z.abs() < 0.1, "feet at {}", min.z);
        assert!(back.mesh.skeleton.is_some(), "the skeleton did not survive");
    }

    /// The committed fixture: a real CC0 scan (Khronos Antique Camera, textures
    /// stripped to keep the repo light) carrying the edge cases a generated
    /// mesh never has — two materials on one mesh, split vertices at the seams,
    /// a non-uniform node scale and a Y-up source.
    #[test]
    fn the_committed_fixture_glb_drives_the_whole_pipeline() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/antique_camera_multi.glb");
        let file = std::fs::read(&path).expect("the fixture is committed");
        let model = gltf_import::import("camera", &file, None, |_| Err(String::new()))
            .expect("the fixture imports");
        assert!(model.mesh.materials.len() >= 2, "both materials survive: {}", model.mesh.materials.len());
        let tris = model.mesh.indices.len() / 3;
        let uvs: Vec<f32> = model.mesh.vertices.iter().flat_map(|v| [v.uv.x, v.uv.y]).take(8).collect();
        assert!(model.mesh.vertices.iter().any(|v| v.uv.x != 0.0 || v.uv.y != 0.0),
            "the imported mesh keeps its UVs: {uvs:?}");
        // The seam lives in the source: more position vertices than triangles
        // means the seams are split there, before the engine welds anything.
        let doc = glb_json(&file);
        let accessors = doc["accessors"].as_array().unwrap();
        let src_verts: usize = doc["meshes"][0]["primitives"].as_array().unwrap().iter()
            .map(|p| {
                let i = p["attributes"]["POSITION"].as_u64().unwrap() as usize;
                accessors[i]["count"].as_u64().unwrap() as usize
            })
            .sum();
        let src_tris: usize = doc["meshes"][0]["primitives"].as_array().unwrap().iter()
            .map(|p| {
                let i = p["indices"].as_u64().unwrap() as usize;
                accessors[i]["count"].as_u64().unwrap() as usize
            })
            .sum::<usize>() / 3;
        assert!(src_verts > src_tris,
            "the source carries split seam vertices: {} vs {} tris", src_verts, src_tris);
        let height = model.mesh.bounds.max.z - model.mesh.bounds.min.z;
        // The whole document's Y span times the patched node scale: the import
        // must land on exactly that once Y-up became Z-up and metres became cm.
        let pos_idx: std::collections::HashSet<usize> = doc["meshes"].as_array().unwrap().iter()
            .flat_map(|m| m["primitives"].as_array().unwrap().iter())
            .map(|p| p["attributes"]["POSITION"].as_u64().unwrap() as usize)
            .collect();
        let spans: Vec<(f64, f64)> = accessors.iter().enumerate()
            .filter(|(i, _)| pos_idx.contains(i))
            .filter_map(|(_, a)| {
                let m = a.get("min")?.as_array()?;
                let mx = a.get("max")?.as_array()?;
                if m.len() < 3 { return None; }
                Some((m[1].as_f64()?, mx[1].as_f64()?))
            })
            .collect();
        let span = spans.iter().map(|(_, hi)| *hi).fold(f64::MIN, f64::max)
            - spans.iter().map(|(lo, _)| *lo).fold(f64::MAX, f64::min);
        let expected = (span * 1.1400622 * 100.0) as f32;
        assert!((height - expected).abs() < expected * 0.02,
            "the Y-up source became Z-up at {} cm, expected ~{}", height, expected);

        let dir = std::env::temp_dir().join("auto_rig_fixture");
        let _ = std::fs::create_dir_all(&dir);
        let out = dir.join("camera.rigged.glb");
        let _report = run(&[
            path.to_string_lossy().into_owned(),
            "--out".to_owned(),
            out.to_string_lossy().into_owned(),
            "--height".to_owned(),
            "100".to_owned(),
            "--decimate".to_owned(),
            "4000".to_owned(),
            "--rig".to_owned(),
            "human".to_owned(),
        ]).expect("the pipeline runs on a real scan");
        let back = std::fs::read(&out).expect("the rigged file exists");
        assert_eq!(&back[0..4], b"glTF", "the output is a glb");
        let model = gltf_import::import("camera", &back, None, |_| Err(String::new()))
            .expect("the rigged file imports");
        let height = model.mesh.bounds.max.z - model.mesh.bounds.min.z;
        assert!((height - 100.0).abs() < 0.5, "the height landed at {} cm", height);
        assert!(model.mesh.skeleton.is_some(), "the rig survived the round trip");
        assert!(model.mesh.indices.len() / 3 <= 4000, "decimate held: {}", model.mesh.indices.len() / 3);
    }


/// The JSON chunk of a glb, for tests that check what the file itself carries.
fn glb_json(file: &[u8]) -> serde_json::Value {
    let len = u32::from_le_bytes([file[12], file[13], file[14], file[15]]) as usize;
    serde_json::from_slice(&file[20..20 + len]).expect("the fixture json parses")
}

    #[test]
    fn the_command_takes_a_glb_to_a_rigged_glb() {
        let dir = std::env::temp_dir().join("auto_rig_e2e");
        let _ = std::fs::create_dir_all(&dir);
        let fixture = dir.join("plain.glb");
        let mesh = Mesh::build("plain", vec![ball(6.0)], Vec::new(), None);
        std::fs::write(&fixture, gltf_export::export(&mesh, &[])).unwrap();
        let out = dir.join("plain.rigged.glb");
        let report = run(&[
            fixture.to_string_lossy().into_owned(),
            "--out".to_owned(),
            out.to_string_lossy().into_owned(),
            "--height".to_owned(),
            "100".to_owned(),
            "--decimate".to_owned(),
            "4000".to_owned(),
            "--rig".to_owned(),
            "human".to_owned(),
        ])
        .expect("the command ran");
        assert!(out.exists() && std::fs::metadata(&out).unwrap().len() > 0);
        assert_eq!(report.joints, 8, "the stand-in skeleton did not land");
        assert!(report.triangles_out <= 4000 && report.triangles_out > 0);
        let back = gltf_import::import(
            "plain",
            &std::fs::read(&out).unwrap(),
            None,
            |_| Err(String::new()),
        )
        .expect("the output reads back");
        let span = back.mesh.bounds.max.z - back.mesh.bounds.min.z;
        assert!(span > 99.0 && span < 101.0, "height {span}");
        assert!(back.mesh.skeleton.is_some(), "no skeleton in the output");
        assert!(
            back.mesh.skin.iter().any(|s| s.weights.iter().sum::<f32>() > 0.9),
            "the auto-skin did not survive the export"
        );
    }

    #[test]
    fn skin_to_puts_full_weight_on_the_nearest_bones() {
        let mut parts = vec![ball(6.0)];
        let skeleton = rig_chain(&parts, "human").unwrap();
        skin_to(&mut parts, &skeleton);
        assert_eq!(parts[0].skin.len(), parts[0].points.len());
        for skin in &parts[0].skin {
            let sum: f32 = skin.weights.iter().sum();
            assert!(sum > 0.999 && sum < 1.001, "weights sum to {sum}");
            assert!(skin.weights[0] > 0.0, "a point with no weight");
            for joint in skin.joints {
                assert!((joint as usize) < skeleton.joints.len());
            }
        }
    }

    #[test]
    fn rig_chain_places_joints_inside_the_mesh() {
        let parts = vec![ball(6.0)];
        let skeleton = rig_chain(&parts, "human").unwrap();
        assert_eq!(skeleton.joints.len(), 8);
        for joint in &skeleton.joints {
            assert!(!joint.name.is_empty());
        }
        assert!(skeleton.joints[0].parent.is_none());
        assert_eq!(skeleton.joints[1].parent, Some(0));
    }
}
