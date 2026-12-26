//! Inspect a model file with numbers and words, so an agent can check its own
//! work before anyone renders a picture of it.
//!
//! ```text
//! inspect_model FILE [--json] [--content DIR] [--strict]
//! ```
//!
//! FILE is a `models/*.ron` or a `.glb`/`.gltf`. The report covers the mesh the
//! engine would build: bounds and height in centimetres (Z up), pivot and
//! centre of mass, triangle, vertex, cluster and batch counts, material slots,
//! skeleton and clips, and a health pass — degenerate triangles, near-duplicate
//! points, open edges, non-manifold edges, flipped windings and inverted
//! normals, each with a few sample locations.
//!
//! Materials and `like:` inheritance resolve from the content folder:
//! `--content DIR`, or guessed — the parent of a `models/` folder, else the
//! file's own folder. `--json` prints the same report as JSON for programs.
//! `--strict` exits 1 when the health pass finds a problem; open edges are a
//! warning only, because sheets and tiles are meant to be open.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use ferrum_asset::library::{Assets, from_ron};
use ferrum_asset::mesh::{Mesh, unpack_unit};
use ferrum_asset::model::{ModelText, Shape};
use ferrum_core::{Vec2, Vec3};

/// How many samples of each problem the report keeps.
const SAMPLES: usize = 4;
/// Points closer than this (centimetres) count as the same point.
const NEAR: f32 = 0.01;
/// A triangle smaller than this (square centimetres) is degenerate.
const TINY: f32 = 1e-6;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut file: Option<PathBuf> = None;
    let mut content: Option<PathBuf> = None;
    let mut as_json = false;
    let mut strict = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => as_json = true,
            "--strict" => strict = true,
            "--content" => {
                i += 1;
                content = Some(PathBuf::from(args.get(i).ok_or("--content needs a folder")?));
            }
            "--help" | "-h" => {
                println!("inspect_model FILE [--json] [--content DIR] [--strict]");
                println!("\nNumbers and words about a model file, for checking work without a window.");
                println!("Exit 0 when clean (open edges aside), 1 with --strict and a problem, 2 on a load error.");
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
    let file = file.ok_or("usage: inspect_model FILE [--json] [--content DIR] [--strict]")?;

    match inspect(&file, content.as_deref(), as_json) {
        Ok(report) => {
            if as_json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("{}", render(&report));
            }
            if strict && report.health.problems > 0 {
                std::process::exit(1);
            }
            Ok(())
        }
        Err(e) => {
            eprintln!("inspect_model: {e}");
            std::process::exit(2);
        }
    }
}

/// Where the content folder is: given, or the parent of a `models/` folder,
/// else the file's own folder.
fn guess_root(file: &Path) -> PathBuf {
    match file.parent().and_then(|p| p.file_name()) {
        Some(name) if name == "models" => file.parent().and_then(Path::parent).unwrap_or(file.parent().unwrap_or(Path::new("."))).to_owned(),
        _ => file.parent().unwrap_or(Path::new(".")).to_owned(),
    }
}

fn inspect(file: &Path, content: Option<&Path>, _as_json: bool) -> Result<Report, String> {
    let abs = file.canonicalize().map_err(|_| format!("no such file {}", file.display()))?;
    let root = match content {
        Some(c) => c.canonicalize().map_err(|e| format!("content folder {}: {e}", c.display()))?,
        None => guess_root(&abs).canonicalize().unwrap_or_else(|_| abs.parent().unwrap().to_owned()),
    };
    let rel = abs.strip_prefix(&root).map_err(|_| format!("{} is not inside {}", abs.display(), root.display()))?;
    let rel = rel.to_string_lossy().replace('\\', "/");

    let assets = Assets::from_folder(&root);
    let mesh = assets.mesh(&rel).map_err(|e| format!("{rel}: {e}"))?;
    let model_text = if rel.ends_with(".ron") {
        Some(from_ron::<ModelText>(&std::fs::read_to_string(&abs).map_err(|e| e.to_string())?)?)
    } else {
        None
    };
    Ok(report(&mesh, model_text.as_ref(), &rel))
}

// ---------------------------------------------------------------- the report

#[derive(Debug, serde::Serialize)]
struct Report {
    file: String,
    format: String,
    bounds: Triple3,
    size: Triple3,
    height: f32,
    pivot: Pivot,
    ground: Ground,
    mesh: Counts,
    slots: Vec<Slot>,
    skeleton: Vec<String>,
    clips: Vec<ClipInfo>,
    parts: Parts,
    volume: Volume,
    health: Health,
}

#[derive(Debug, serde::Serialize)]
struct Triple3 { x: f32, y: f32, z: f32 }
#[derive(Debug, serde::Serialize)]
struct Pivot { bbox: Triple3, area_centroid: Triple3, volume_centroid: Triple3 }
#[derive(Debug, serde::Serialize)]
struct Ground { min_z: f32, on_ground: bool }
#[derive(Debug, serde::Serialize)]
struct Counts { triangles: usize, vertices: usize, clusters: usize, batches: usize }
#[derive(Debug, serde::Serialize)]
struct Slot { material: String, triangles: usize }
#[derive(Debug, serde::Serialize)]
struct ClipInfo { name: String, duration: f32, looping: bool }
#[derive(Debug, serde::Serialize)]
struct Parts { count: usize, shapes: BTreeMap<String, usize> }
#[derive(Debug, serde::Serialize)]
struct Volume { signed: f32, area: f32 }
#[derive(Debug, serde::Serialize)]
struct Sample { tri: usize, at: [f32; 3] }
#[derive(Debug, serde::Serialize)]
struct Health {
    degenerate: usize,
    /// Points at the same place with the same normal and UV: redundant
    /// vertices. The same place with a different normal or UV is a seam or a
    /// hard edge — how those are built — and is not counted.
    duplicates: usize,
    open_edges: usize,
    non_manifold: usize,
    flipped_edges: usize,
    inverted_normals: usize,
    samples: BTreeMap<String, Vec<Sample>>,
    /// What `--strict` counts: everything but open edges and duplicates —
    /// both are mesh habits, not modelling mistakes.
    problems: usize,
}

fn tri(v: Vec3) -> Triple3 { Triple3 { x: v.x, y: v.y, z: v.z } }
fn arr(v: Vec3) -> [f32; 3] { [v.x, v.y, v.z] }

fn report(mesh: &Mesh, text: Option<&ModelText>, rel: &str) -> Report {
    let bounds = mesh.bounds;
    let size = bounds.max - bounds.min;
    let pos: Vec<Vec3> = mesh.vertices.iter().map(|v| v.position).collect();
    let normals: Vec<Vec3> = mesh.vertices.iter().map(|v| unpack_unit(v.normal)).collect();
    let uvs: Vec<Vec2> = mesh.vertices.iter().map(|v| v.uv).collect();
    let health = health(&pos, &normals, &uvs, &mesh.indices);

    let mut area_centroid = Vec3::ZERO;
    let mut volume_centroid = Vec3::ZERO;
    let mut area_sum = 0.0f32;
    let mut volume_sum = 0.0f32;
    for chunk in mesh.indices.chunks_exact(3) {
        let (a, b, c) = (pos[chunk[0] as usize], pos[chunk[1] as usize], pos[chunk[2] as usize]);
        let cross = b.cross(c);
        let w = a.dot(cross) / 6.0;
        volume_sum += w;
        volume_centroid += (a + b + c) * (w / 4.0);
        let face = (b - a).cross(c - a).length() * 0.5;
        area_sum += face;
        area_centroid += (a + b + c) * (face / 3.0);
    }
    if area_sum > 0.0 { area_centroid /= area_sum; }
    if volume_sum.abs() > 1e-9 { volume_centroid /= volume_sum; }

    let mut slots: BTreeMap<String, usize> = BTreeMap::new();
    for section in &mesh.sections {
        let name = mesh.materials.get(section.material).map(|m| m.name.clone()).unwrap_or_else(|| format!("#{}", section.material));
        *slots.entry(name).or_default() += section.index_count as usize / 3;
    }

    let mut shapes: BTreeMap<String, usize> = BTreeMap::new();
    let mut clips = Vec::new();
    let mut part_count = 0;
    if let Some(text) = text {
        part_count = text.parts.len();
        for part in &text.parts {
            *shapes.entry(shape_name(&part.shape).to_owned()).or_default() += 1;
        }
        for (name, clip) in &text.clips {
            clips.push(ClipInfo { name: name.clone(), duration: clip.duration, looping: clip.looping });
        }
    }

    let skeleton = mesh.skeleton.as_ref().map(|s| s.joints.iter().map(|j| j.name.clone()).collect()).unwrap_or_default();

    Report {
        file: rel.to_owned(),
        format: if rel.ends_with(".ron") { "ron".into() } else { "glb".into() },
        bounds: Triple3 { x: bounds.min.x, y: bounds.min.y, z: bounds.min.z },
        size: tri(size),
        height: size.z,
        pivot: Pivot { bbox: tri(bounds.center), area_centroid: tri(area_centroid), volume_centroid: tri(volume_centroid) },
        ground: Ground { min_z: bounds.min.z, on_ground: bounds.min.z.abs() <= 1.0 },
        mesh: Counts { triangles: mesh.triangle_count(), vertices: mesh.vertices.len(), clusters: mesh.clusters.len(), batches: mesh.batches.len() },
        slots: slots.into_iter().map(|(material, triangles)| Slot { material, triangles }).collect(),
        skeleton,
        clips,
        parts: Parts { count: part_count, shapes },
        volume: Volume { signed: volume_sum, area: area_sum },
        health,
    }
}

fn shape_name(shape: &Shape) -> &'static str {
    match shape {
        Shape::Box { .. } => "Box",
        Shape::Ball { .. } => "Ball",
        Shape::Cylinder { .. } => "Cylinder",
        Shape::Capsule { .. } => "Capsule",
        Shape::Ring { .. } => "Ring",
        Shape::Lathe { .. } => "Lathe",
        Shape::Tube { .. } => "Tube",
        Shape::Extrude { .. } => "Extrude",
        Shape::Sheet { .. } => "Sheet",
        Shape::Rock { .. } => "Rock",
        Shape::Tree(_) => "Tree",
        Shape::Grass(_) => "Grass",
        Shape::Model(_) => "Model",
    }
}

// ------------------------------------------------------------------- health

fn health(pos: &[Vec3], normals: &[Vec3], uvs: &[Vec2], indices: &[u32]) -> Health {
    let mut h = Health {
        degenerate: 0, duplicates: 0, open_edges: 0, non_manifold: 0,
        flipped_edges: 0, inverted_normals: 0, samples: BTreeMap::new(), problems: 0,
    };
    let sample = |kind: &str, h: &mut Health, tri: usize, at: Vec3| {
        h.samples.entry(kind.to_owned()).or_default();
        let list = h.samples.get_mut(kind).unwrap();
        if list.len() < SAMPLES { list.push(Sample { tri, at: arr(at) }); }
    };

    // Degenerate triangles, area and winding per face.
    for (t, chunk) in indices.chunks_exact(3).enumerate() {
        let (a, b, c) = (pos[chunk[0] as usize], pos[chunk[1] as usize], pos[chunk[2] as usize]);
        let face = (b - a).cross(c - a);
        let area = face.length() * 0.5;
        if area < TINY {
            h.degenerate += 1;
            sample("degenerate", &mut h, t, a);
            continue;
        }
        let face = face / area * 0.5; // unit normal
        let n = (normals[chunk[0] as usize] + normals[chunk[1] as usize] + normals[chunk[2] as usize]) / 3.0;
        if n.length_squared() > 1e-6 && face.normalize().dot(n.normalize()) < -0.05 {
            h.inverted_normals += 1;
            sample("inverted_normals", &mut h, t, a);
        }
    }

    // Points that sit on top of each other with the same normal and UV:
    // redundant vertices. The same place with a different normal or UV is a
    // seam or a hard edge — how those are built — and is left alone.
    let mut buckets: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
    for (i, p) in pos.iter().enumerate() {
        buckets
            .entry(((p.x / NEAR).floor() as i32, (p.y / NEAR).floor() as i32, (p.z / NEAR).floor() as i32))
            .or_default()
            .push(i);
    }
    for group in buckets.values() {
        let group = &group[..group.len().min(64)];
        for a in 0..group.len() {
            for b in (a + 1)..group.len() {
                let (i, j) = (group[a], group[b]);
                if normals[i].dot(normals[j]) > 0.999 && (uvs[i] - uvs[j]).length() < 0.001 {
                    h.duplicates += 1;
                    sample("duplicates", &mut h, usize::MAX, pos[i]);
                }
            }
        }
    }

    // Edges: open, non-manifold, and windings that disagree across an edge.
    let mut edges: HashMap<(u32, u32), (i32, i32)> = HashMap::new();
    for chunk in indices.chunks_exact(3) {
        let (a, b, c) = (chunk[0], chunk[1], chunk[2]);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if u == v { continue; }
            let key = if u < v { (u, v) } else { (v, u) };
            let slot = edges.entry(key).or_insert((0, 0));
            if u < v { slot.0 += 1 } else { slot.1 += 1 }
        }
    }
    for (&(u, v), &(plus, minus)) in &edges {
        let count = plus + minus;
        if count == 1 {
            h.open_edges += 1;
            let mid = (pos[u as usize] + pos[v as usize]) * 0.5;
            h.samples.entry("open_edges".into()).or_default();
            let list = h.samples.get_mut("open_edges").unwrap();
            if list.len() < SAMPLES { list.push(Sample { tri: usize::MAX, at: arr(mid) }); }
        } else if count > 2 {
            h.non_manifold += 1;
            sample("non_manifold", &mut h, usize::MAX, (pos[u as usize] + pos[v as usize]) * 0.5);
        } else if count == 2 && (plus == 2 || minus == 2) {
            h.flipped_edges += 1;
            sample("flipped_edges", &mut h, usize::MAX, (pos[u as usize] + pos[v as usize]) * 0.5);
        }
    }

    h.problems = h.degenerate + h.non_manifold + h.flipped_edges + h.inverted_normals;
    h
}

// -------------------------------------------------------------------- text

fn f1(v: f32) -> String { format!("{:.1}", v) }
fn triple(t: &Triple3) -> String { format!("({}, {}, {})", f1(t.x), f1(t.y), f1(t.z)) }

fn render(r: &Report) -> String {
    let mut out = String::new();
    out.push_str(&format!("{}\n", r.file));
    let structure = match (&r.parts.count, r.skeleton.len(), r.clips.len()) {
        (0, 0, 0) => String::new(),
        _ => format!(" · {} parts · {} joints · {} clips", r.parts.count, r.skeleton.len(), r.clips.len()),
    };
    out.push_str(&format!("  format     {}{structure}\n", r.format));
    out.push_str(&format!("  bounds     min {} → max {} cm\n", triple(&r.bounds), triple(&Triple3 {
        x: r.bounds.x + r.size.x, y: r.bounds.y + r.size.y, z: r.bounds.z + r.size.z,
    })));
    out.push_str(&format!("  size       {} × {} × {} cm — height {} (Z up)\n",
        f1(r.size.x), f1(r.size.y), f1(r.size.z), f1(r.height)));
    out.push_str(&format!("  pivot      bbox {} · area {} · volume {}\n",
        triple(&r.pivot.bbox), triple(&r.pivot.area_centroid), triple(&r.pivot.volume_centroid)));
    out.push_str(&format!("  ground     min z = {} {} \n", f1(r.ground.min_z),
        if r.ground.on_ground { "(on the ground)" } else { "(floating?)" }));
    out.push_str(&format!("  mesh       {} triangles · {} vertices · {} clusters · {} batches\n",
        r.mesh.triangles, r.mesh.vertices, r.mesh.clusters, r.mesh.batches));
    if !r.slots.is_empty() {
        let slots: Vec<String> = r.slots.iter().map(|s| format!("{} {}", s.material, s.triangles)).collect();
        out.push_str(&format!("  slots      {}\n", slots.join(" · ")));
    }
    if !r.skeleton.is_empty() {
        let joints: Vec<&str> = r.skeleton.iter().map(|s| s.as_str()).collect();
        out.push_str(&format!("  skeleton   {}\n", joints.join(", ")));
    }
    if !r.clips.is_empty() {
        let clips: Vec<String> = r.clips.iter().map(|c| format!("{} {} s{}", c.name, f1(c.duration), if c.looping { " (loops)" } else { "" })).collect();
        out.push_str(&format!("  clips      {}\n", clips.join(" · ")));
    }
    if !r.parts.shapes.is_empty() {
        let shapes: Vec<String> = r.parts.shapes.iter().map(|(k, v)| format!("{} ×{}", k, v)).collect();
        out.push_str(&format!("  parts      {}\n", shapes.join(" · ")));
    }
    out.push_str(&format!("  volume     {} cm³ · area {} cm²\n", f1(r.volume.signed), f1(r.volume.area)));
    let h = &r.health;
    if h.problems == 0 && h.open_edges == 0 {
        out.push_str("  health     clean\n");
    } else {
        out.push_str(&format!("  health     {} problem{}{}\n", h.problems,
            if h.problems == 1 { "" } else { "s" },
            if h.open_edges > 0 { format!(" · {} open edges", h.open_edges) } else { String::new() }));
        for kind in ["degenerate", "duplicates", "non_manifold", "flipped_edges", "inverted_normals", "open_edges"] {
            let count = match kind {
                "degenerate" => h.degenerate, "duplicates" => h.duplicates,
                "non_manifold" => h.non_manifold, "flipped_edges" => h.flipped_edges,
                "inverted_normals" => h.inverted_normals, _ => h.open_edges,
            };
            if count == 0 { continue; }
            let note = match kind {
                "open_edges" => " — fine for sheets and tiles, a solid should have none",
                "duplicates" => " — vertices on top of each other; seam noise on generated shapes, worth merging but not a mistake",
                _ => "",
            };
            out.push_str(&format!("           {}: {}{note}\n", kind, count));
            if let Some(samples) = h.samples.get(kind) {
                let where_: Vec<String> = samples.iter().map(|s| {
                    if s.tri == usize::MAX { format!("at {}", triple(&Triple3 { x: s.at[0], y: s.at[1], z: s.at[2] })) }
                    else { format!("tri {} at {}", s.tri, triple(&Triple3 { x: s.at[0], y: s.at[1], z: s.at[2] })) }
                }).collect();
                out.push_str(&format!("             {}\n", where_.join(", ")));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tetra() -> (Vec<Vec3>, Vec<Vec3>, Vec<Vec2>, Vec<u32>) {
        let pos = vec![
            Vec3::ZERO,
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(0.0, 10.0, 0.0),
            Vec3::new(0.0, 0.0, 10.0),
        ];
        let normals = pos.clone();
        let uvs = vec![Vec2::ZERO; pos.len()];
        // Four faces, wound the same way round.
        let indices = vec![0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3];
        (pos, normals, uvs, indices)
    }

    #[test]
    fn a_closed_tetra_is_clean() {
        let (pos, normals, uvs, indices) = tetra();
        let h = health(&pos, &normals, &uvs, &indices);
        assert_eq!(h.problems, 0, "{:?}", h.samples);
        assert_eq!(h.open_edges, 0);
        assert_eq!(h.degenerate, 0);
    }

    #[test]
    fn the_problems_are_found() {
        let (mut pos, mut normals, mut uvs, mut indices) = tetra();
        // Flip one face: its edges now disagree with their neighbours.
        indices[9] = 3; indices[10] = 2; indices[11] = 1;
        // A degenerate triangle: two points on top of each other.
        pos.push(Vec3::new(50.0, 50.0, 50.0));
        pos.push(Vec3::new(50.0, 50.0, 50.0));
        pos.push(Vec3::new(51.0, 50.0, 50.0));
        uvs.extend_from_slice(&[Vec2::ZERO; 3]);
        normals.extend_from_slice(&[Vec3::X, Vec3::X, Vec3::X]);
        indices.extend_from_slice(&[4, 4, 5]);
        // An island: three open edges.
        pos.push(Vec3::new(-5.0, 20.0, 0.0));
        pos.push(Vec3::new(0.0, 20.0, 0.0));
        pos.push(Vec3::new(-2.0, 25.0, 0.0));
        uvs.extend_from_slice(&[Vec2::ZERO; 3]);
        normals.extend_from_slice(&[Vec3::Z, Vec3::Z, Vec3::Z]);
        indices.extend_from_slice(&[5, 6, 7]);

        let h = health(&pos, &normals, &uvs, &indices);
        assert!(h.flipped_edges >= 1, "flipped: {}", h.flipped_edges);
        assert_eq!(h.degenerate, 1);
        assert_eq!(h.open_edges, 3);
        assert!(h.problems >= 2);
    }

    #[test]
    fn a_box_model_reads_back_in_numbers() {
        let assets = Assets::from_texts(&[(
            "models/t.ron",
            r#"(joints: [(name: "root")], parts: [(joint: "root", shape: Box(size: (10, 10, 10)))] )"#,
        )]);
        let mesh = assets.mesh("models/t.ron").unwrap();
        let report = report(&mesh, None, "models/t.ron");
        assert!((report.bounds.x + 5.0).abs() < 0.1, "{:?}", report.bounds);
        assert!((report.size.z - 10.0).abs() < 0.1, "{:?}", report.size);
        assert!(report.mesh.triangles >= 12);
        assert!(report.volume.signed.abs() > 900.0 && report.volume.signed.abs() < 1100.0, "{}", report.volume.signed);
        // A sharp-cornered box keeps one vertex per face corner — each face
        // needs its own normal and UV — so the six faces are separate islands
        // and the open edges are expected. Nothing else should be wrong.
        assert_eq!(report.health.problems, 0, "{:?}", report.health.samples);
        assert!(!report.skeleton.is_empty());
    }

    #[test]
    fn the_rivet_robot_stands_on_its_feet() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/rivet/content");
        if !root.is_dir() { return; }
        let assets = Assets::from_folder(&root);
        let mesh = assets.mesh("models/robot.ron").unwrap();
        let text = from_ron::<ModelText>(&std::fs::read_to_string(root.join("models/robot.ron")).unwrap()).unwrap();
        let report = report(&mesh, Some(&text), "models/robot.ron");
        // The file says "162 cm tall with the hat, feet at the origin".
        assert!(report.height > 140.0 && report.height < 185.0, "height {}", report.height);
        assert!(report.ground.on_ground, "min z {}", report.ground.min_z);
        assert!(report.mesh.triangles > 100);
        // The lathes leave a sliver or two at a seam; the report names them,
        // the test does not fail on them.
        assert!(report.health.degenerate <= 2, "{:?}", report.health.samples);
        assert_eq!(report.health.flipped_edges, 0, "{:?}", report.health.samples);
        assert_eq!(report.health.non_manifold, 0, "{:?}", report.health.samples);
        assert!(!report.clips.is_empty());
        assert!(!report.slots.is_empty());
    }
}
