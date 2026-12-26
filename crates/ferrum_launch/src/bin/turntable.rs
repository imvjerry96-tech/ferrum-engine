//! A contact sheet of a model, or a filmstrip of one of its clips.
//!
//! `turntable` renders a model headlessly from several angles and stitches the
//! pictures into one PNG, so proportions, gaps and stretched textures can be
//! seen in a single image without a window. With `--clip` it renders a
//! filmstrip of that clip across its duration instead.
//!
//! Usage: turntable FILE [--clip NAME] [--frames N] [--size W,H] [--out PATH]
//!        [--content DIR] [--settle N] [--json]

use std::path::{Path, PathBuf};

use ferrum_asset::library::Assets;
use ferrum_core::{Rotator, Transform, Vec3};
use ferrum_render::{Capture, DebugView, Gpu, MeshInstance, RenderScene, Renderer, Sky, Sun, View};
use image::RgbaImage;

/// Horizontal field of view, in degrees.
const FOV: f32 = 50.0;
/// Frames rendered per picture, so temporal anti-aliasing settles.
const DEFAULT_SETTLE: u32 = 10;
/// Frames in a filmstrip when `--frames` is not given.
const DEFAULT_FRAMES: u32 = 8;
/// How much room to leave around the model in its bind pose.
const MARGIN: f32 = 1.15;
/// Extra room for a posed filmstrip, where joints swing past the bind bounds.
const POSE_MARGIN: f32 = 1.45;
/// Tiles per row in a filmstrip before it wraps to a second row.
const MAX_COLUMNS: u32 = 4;

/// One picture of the sheet: where the camera stands and what it shows.
struct Shot {
    name: String,
    /// From the model's centre toward the camera.
    direction: Vec3,
    view: DebugView,
}

#[derive(Debug, serde::Serialize)]
struct Sheet {
    file: String,
    mode: String,
    clip: Option<String>,
    times: Vec<f32>,
    tile: [u32; 2],
    columns: u32,
    rows: u32,
    sheet: [u32; 2],
    shots: Vec<String>,
    out: String,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut file: Option<PathBuf> = None;
    let mut content: Option<PathBuf> = None;
    let mut clip: Option<String> = None;
    let mut frames = DEFAULT_FRAMES;
    let mut settle = DEFAULT_SETTLE;
    let mut tile = [320u32, 240u32];
    let mut out: Option<PathBuf> = None;
    let mut as_json = false;
    let mut anim_sheet = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => as_json = true,
            "--clip" => {
                i += 1;
                clip = Some(args.get(i).ok_or("--clip needs a name")?.clone());
            }
            "--frames" => {
                i += 1;
                frames = args
                    .get(i)
                    .ok_or("--frames needs a number")?
                    .parse()
                    .map_err(|_| "--frames needs a number")?;
            }
            "--settle" => {
                i += 1;
                settle = args
                    .get(i)
                    .ok_or("--settle needs a number")?
                    .parse()
                    .map_err(|_| "--settle needs a number")?;
            }
            "--size" => {
                i += 1;
                tile = parse_size(args.get(i).ok_or("--size needs W,H")?)?;
            }
            "--out" => {
                i += 1;
                out = Some(PathBuf::from(args.get(i).ok_or("--out needs a path")?));
            }
            "--content" => {
                i += 1;
                content = Some(PathBuf::from(args.get(i).ok_or("--content needs a folder")?));
            }
            "--anim-sheet" => anim_sheet = true,
            "--help" | "-h" => {
                println!("turntable FILE [--clip NAME] [--frames N] [--size W,H] [--out PATH]");
                println!("              [--anim-sheet]");
                println!("              [--content DIR] [--settle N] [--json]");
                println!("\nA contact sheet of a model from six angles, or a filmstrip of a clip.");
                println!("Six angles: front, back, left, right, three-quarter, and a normal view.");
                println!("Exit 0 on a written sheet, 2 on a load or render error.");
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
    let file = file.ok_or("usage: turntable FILE [--clip NAME] [--frames N] [--size W,H]")?;

    match turntable(&file, &Options {
        content: content.as_deref(),
        clip: clip.as_deref(),
        frames,
        settle,
        tile,
        out: out.as_deref(),
        anim_sheet,
    }) {
        Ok(sheet) => {
            if as_json {
                println!("{}", serde_json::to_string_pretty(&sheet)?);
            } else {
                println!("{}", describe(&sheet));
            }
            Ok(())
        }
        Err(e) => {
            eprintln!("turntable: {e}");
            std::process::exit(2);
        }
    }
}

struct Options<'a> {
    content: Option<&'a Path>,
    clip: Option<&'a str>,
    frames: u32,
    settle: u32,
    tile: [u32; 2],
    out: Option<&'a Path>,
    /// Two camera rows per frame plus a top-view arc of the root's path.
    anim_sheet: bool,
}

/// Where the content folder is: given, or the parent of a `models/` folder,
/// else the file's own folder.
fn guess_root(file: &Path) -> PathBuf {
    match file.parent().and_then(|p| p.file_name()) {
        Some(name) if name == "models" => file
            .parent()
            .and_then(Path::parent)
            .unwrap_or(file.parent().unwrap_or(Path::new(".")))
            .to_owned(),
        _ => file.parent().unwrap_or(Path::new(".")).to_owned(),
    }
}

fn parse_size(text: &str) -> Result<[u32; 2], String> {
    let mut parts = text.split(['x', 'X', ',']);
    let w: u32 = parts
        .next()
        .ok_or("a size like 320,240")?
        .trim()
        .parse()
        .map_err(|_| format!("bad width in {text}"))?;
    let h: u32 = parts
        .next()
        .ok_or("a size like 320,240")?
        .trim()
        .parse()
        .map_err(|_| format!("bad height in {text}"))?;
    if w == 0 || h == 0 {
        return Err("a size of at least 1 by 1".to_string());
    }
    Ok([w, h])
}

/// How far back the camera stands to fit a sphere of this radius in the view.
fn fit_distance(radius: f32, margin: f32) -> f32 {
    radius / (FOV * 0.5).to_radians().tan() * margin
}

/// The six orbit angles, row-major: front, back, left, right, three-quarter,
/// and a normal-shaded three-quarter to check the shading.
fn orbit_shots() -> Vec<Shot> {
    let quarter = Vec3::new(1.0, -1.0, 0.55).normalize();
    vec![
        Shot { name: "front".into(), direction: Vec3::new(0.0, -1.0, 0.12).normalize(), view: DebugView::Lit },
        Shot { name: "back".into(), direction: Vec3::new(0.0, 1.0, 0.12).normalize(), view: DebugView::Lit },
        Shot { name: "left".into(), direction: Vec3::new(-1.0, 0.0, 0.12).normalize(), view: DebugView::Lit },
        Shot { name: "right".into(), direction: Vec3::new(1.0, 0.0, 0.12).normalize(), view: DebugView::Lit },
        Shot { name: "three_quarter".into(), direction: quarter, view: DebugView::Lit },
        Shot { name: "normal".into(), direction: quarter, view: DebugView::Normal },
    ]
}

fn turntable(file: &Path, opts: &Options) -> Result<Sheet, String> {
    let abs = file.canonicalize().map_err(|_| format!("no such file {}", file.display()))?;
    let root = match opts.content {
        Some(c) => c.canonicalize().map_err(|e| format!("content folder {}: {e}", c.display()))?,
        None => guess_root(&abs).canonicalize().unwrap_or_else(|_| abs.parent().unwrap().to_owned()),
    };
    let rel = abs
        .strip_prefix(&root)
        .map_err(|_| format!("{} is not inside {}", abs.display(), root.display()))?;
    let rel = rel.to_string_lossy().replace('\\', "/");

    let assets = Assets::from_folder(&root);
    let model = assets.model(&rel).map_err(|e| format!("{rel}: {e}"))?;
    let mesh = model.mesh.clone();
    let bounds = mesh.bounds;

    // The pictures and where each camera stands.
    let (shots, times, margin): (Vec<Shot>, Vec<f32>, f32) = match opts.clip {
        None => (orbit_shots(), Vec::new(), MARGIN),
        Some(name) => {
            let clip = model
                .clip(name)
                .ok_or_else(|| {
                    let have: Vec<String> = model.clips.iter().map(|c| c.name.clone()).collect();
                    format!("model {rel} has no clip {name}; it has {}", have.join(", "))
                })?
                .clone();
            let skeleton = mesh
                .skeleton
                .as_ref()
                .ok_or_else(|| format!("model {rel} has no skeleton to pose"))?
                .clone();
            let times: Vec<f32> = (0..opts.frames)
                .map(|i| clip.duration * (i as f32) / (opts.frames.max(1) as f32))
                .collect();
            let shots: Vec<Shot> = if opts.anim_sheet {
                let mut two = Vec::with_capacity(times.len() * 2);
                for direction in [
                    Vec3::new(1.0, -1.0, 0.55).normalize(),
                    Vec3::new(-1.0, -1.0, 0.55).normalize(),
                ] {
                    for t in &times {
                        two.push(Shot {
                            name: format!("t={:.2}s", t),
                            direction,
                            view: DebugView::Lit,
                        });
                    }
                }
                two
            } else {
                times
                    .iter()
                    .map(|t| Shot {
                        name: format!("t={:.2}s", t),
                        direction: Vec3::new(1.0, -1.0, 0.55).normalize(),
                        view: DebugView::Lit,
                    })
                    .collect()
            };
            let _ = skeleton;
            (shots, times, POSE_MARGIN)
        }
    };

    let gpu = Gpu::headless().map_err(|e| format!("no headless gpu: {e}"))?;
    let mut renderer = Renderer::new(gpu);

    let sun_direction = Rotator::new(-40.0, 60.0, 0.0).forward();
    let mut scene = RenderScene {
        view: View::default(),
        meshes: vec![MeshInstance::new(1, mesh.clone(), Transform::default())],
        sun: Some(Sun {
            direction: sun_direction,
            color: Vec3::splat(10.0),
            angle: 0.54,
            shadow_distance: 20_000.0,
            haze: 1.0,
        }),
        sky: Some(Sky {
            luminance: 1.0,
            fog_density: 0.02,
            fog_falloff: 0.2,
            fog_reach: Some(8000.0),
            fog_spread: 0.4,
            stars: 1.0,
            ground_albedo: Vec3::splat(0.3),
        }),
        ..Default::default()
    };

    let distance = fit_distance(bounds.radius, margin);
    let columns = if opts.anim_sheet {
        times.len().min(8).max(1) as u32
    } else if opts.clip.is_some() {
        opts.frames.min(MAX_COLUMNS).max(1)
    } else {
        3
    };
    let rows = shots.len().div_ceil(columns as usize) as u32;
    let [tw, th] = opts.tile;
    let arc = opts.anim_sheet as u32;
    let mut sheet = RgbaImage::new(columns * tw, (rows + arc) * th);

    for (index, shot) in shots.iter().enumerate() {
        // Pose the skeleton for a filmstrip frame; the bind pose for an orbit.
        if let (Some(name), Some(skeleton)) = (opts.clip, mesh.skeleton.as_ref()) {
            let clip = model.clip(name).ok_or("the clip went missing")?.clone();
            let time = times[index % times.len().max(1)];
            let pose = clip.sample(skeleton, time, true);
            scene.meshes[0].pose = skeleton.skinning(&pose);
        }

        let eye = bounds.center + shot.direction * distance;
        scene.view = View {
            location: eye,
            rotation: Rotator::from_direction(bounds.center - eye),
            field_of_view: FOV,
        };
        renderer.debug_view = shot.view;
        renderer.cut();
        for _ in 0..opts.settle.max(1) {
            renderer.render(&scene, opts.tile);
        }
        let capture = renderer.capture();
        blit(&mut sheet, &capture, (index as u32 % columns) * tw, (index as u32 / columns) * th);
        if opts.anim_sheet {
            let k = index as u32 % columns;
            let x0 = k * tw;
            let y0 = (index as u32 / columns) * th;
            draw_text(
                &mut sheet,
                x0 + 6,
                y0 + th.saturating_sub(20),
                &format!("f{k} {:.2}s", times[index % times.len().max(1)]),
                [240, 240, 240, 255],
            );
        }
    }

    if opts.anim_sheet {
        if let (Some(name), Some(skeleton)) = (opts.clip, mesh.skeleton.as_ref()) {
            let clip = model.clip(name).ok_or("the clip went missing")?.clone();
            let root = skeleton
                .joints
                .iter()
                .position(|j| {
                    let n = j.name.to_ascii_lowercase();
                    n.contains("hips") || n.contains("root")
                })
                .unwrap_or(0);
            let roots: Vec<Vec3> = times
                .iter()
                .map(|t| {
                    let pose = clip.sample(skeleton, *t, true);
                    skeleton.global(&pose)[root].w_axis.truncate()
                })
                .collect();
            let spread_x = roots.iter().map(|r| r.x).fold(f32::MIN, f32::max)
                - roots.iter().map(|r| r.x).fold(f32::MAX, f32::min);
            let spread_y = roots.iter().map(|r| r.y).fold(f32::MIN, f32::max)
                - roots.iter().map(|r| r.y).fold(f32::MAX, f32::min);
            let spread_z = roots.iter().map(|r| r.z).fold(f32::MIN, f32::max)
                - roots.iter().map(|r| r.z).fold(f32::MAX, f32::min);
            // An in-place walk leaves the root over one spot and at one
            // height: fall back to whichever joint actually bobs, so the
            // panel never shows a dot with nothing around it.
            let (pts, title) = if spread_x < 0.5 || spread_y < 0.5 && spread_z < 0.5 {
                if spread_x >= 0.5 || spread_y >= 0.5 {
                    (
                        roots
                            .iter()
                            .enumerate()
                            .map(|(i, r)| (i as f32, r.z))
                            .collect::<Vec<(f32, f32)>>(),
                        "root height (side)",
                    )
                } else {
                    let mut best = (root, spread_z);
                    for ji in 0..skeleton.joints.len() {
                        let zs: Vec<f32> = times
                            .iter()
                            .map(|t| {
                                let pose = clip.sample(skeleton, *t, true);
                                skeleton.global(&pose)[ji].w_axis.z
                            })
                            .collect();
                        let spread = zs.iter().copied().fold(f32::MIN, f32::max)
                            - zs.iter().copied().fold(f32::MAX, f32::min);
                        if spread > best.1 {
                            best = (ji, spread);
                        }
                    }
                    let zs: Vec<f32> = times
                        .iter()
                        .map(|t| {
                            let pose = clip.sample(skeleton, *t, true);
                            skeleton.global(&pose)[best.0].w_axis.z
                        })
                        .collect();
                    (
                        zs.iter()
                            .enumerate()
                            .map(|(i, z)| (i as f32, *z))
                            .collect::<Vec<(f32, f32)>>(),
                        &format!("height j{} (side)", best.0)[..],
                    )
                }
            } else {
                (
                    roots.iter().map(|r| (r.x, r.y)).collect::<Vec<(f32, f32)>>(),
                    "root path (top)",
                )
            };
            plot_arc(&mut sheet, 0, rows * th, columns * tw, th, &pts, title);
        }
    }

    let stem = abs
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "model".into());
    let suffix = match opts.clip {
        Some(name) => format!("_{name}"),
        None => "_turntable".to_string(),
    };
    let out = opts
        .out
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from(format!("{stem}{suffix}.png")));
    sheet.save(&out).map_err(|e| format!("writing {}: {e}", out.display()))?;

    Ok(Sheet {
        file: rel,
        mode: if opts.anim_sheet {
            "anim-sheet".into()
        } else if opts.clip.is_some() {
            "filmstrip".into()
        } else {
            "turntable".into()
        },
        clip: opts.clip.map(|s| s.to_string()),
        times,
        tile: opts.tile,
        columns,
        rows: rows + arc,
        sheet: [columns * tw, (rows + arc) * th],
        shots: shots.iter().map(|s| s.name.clone()).collect(),
        out: out.to_string_lossy().to_string(),
    })
}

/// Copy one captured picture into its tile of the sheet.
fn blit(sheet: &mut RgbaImage, capture: &Capture, x0: u32, y0: u32) {
    let width = capture.width.min(sheet.width().saturating_sub(x0));
    let height = capture.height.min(sheet.height().saturating_sub(y0));
    for row in 0..height {
        for col in 0..width {
            let s = ((row * capture.width + col) * 4) as usize;
            let pixel = image::Rgba([capture.rgba[s], capture.rgba[s + 1], capture.rgba[s + 2], capture.rgba[s + 3]]);
            sheet.put_pixel(x0 + col, y0 + row, pixel);
        }
    }
}

fn describe(sheet: &Sheet) -> String {
    let mut out = format!(
        "{}\n  mode     {}{}\n  tiles    {} × {} ({} columns)\n  sheet    {} × {} px\n  out      {}\n",
        sheet.file,
        sheet.mode,
        match &sheet.clip {
            Some(name) => format!(" · clip {name}"),
            None => String::new(),
        },
        sheet.tile[0],
        sheet.tile[1],
        sheet.columns,
        sheet.sheet[0],
        sheet.sheet[1],
        sheet.out,
    );
    if sheet.mode == "filmstrip" || sheet.mode == "anim-sheet" {
        let times: Vec<String> = sheet.times.iter().map(|t| format!("{t:.2}s")).collect();
        out.push_str(&format!("  frames   {}\n", times.join(" · ")));
    } else {
        out.push_str(&format!("  angles   {} (row-major)\n", sheet.shots.join(" · ")));
    }
    out
}

/// A 5×7 bitmap font, enough for frame labels and the arc panel title.
const FONT: [(&str, [&str; 7]); 31] = [
    ("0", [".###.", "#...#", "#..##", "#.#.#", "##..#", "#...#", ".###."]),
    ("1", ["..#..", ".##..", "..#..", "..#..", "..#..", "..#..", ".###."]),
    ("2", [".###.", "#...#", "....#", "...#.", "..#..", ".#...", "#####"]),
    ("3", [".###.", "#...#", "....#", ".###.", "....#", "#...#", ".###."]),
    ("4", ["...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#."]),
    ("5", ["#####", "#....", "####.", "....#", "....#", "#...#", ".###."]),
    ("6", [".###.", "#....", "#....", "####.", "#...#", "#...#", ".###."]),
    ("7", ["#####", "....#", "...#.", "..#..", ".#...", ".#...", ".#..."]),
    ("8", [".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###."]),
    ("9", [".###.", "#...#", "#...#", ".####", "....#", "....#", ".###."]),
    (".", [".....", ".....", ".....", ".....", ".....", ".##..", ".##.."]),
    ("=", [".....", ".....", "#####", ".....", "#####", ".....", "....."]),
    ("f", ["..##.", ".##..", ".#...", "###..", ".#...", ".#...", ".#..."]),
    ("s", [".####", "#....", "#....", ".###.", "....#", "....#", "####."]),
    ("r", ["#.##.", "##..#", "#....", "#....", "#....", "#....", "#...."]),
    ("t", [".#...", ".#...", "###..", ".#...", ".#...", ".#..#", ".##.."]),
    ("o", [".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."]),
    ("p", ["####.", "#...#", "#...#", "####.", "#....", "#....", "#...."]),
    ("a", [".###.", "....#", ".####", "#...#", "#...#", "#...#", ".####"]),
    ("h", ["#....", "#....", "#.##.", "##..#", "#...#", "#...#", "#...#"]),
    ("(", ["..##.", ".#...", ".#...", ".#...", ".#...", ".#...", "..##."]),
    (")", [".##..", "...#.", "...#.", "...#.", "...#.", "...#.", ".##.."]),
    ("x", ["#...#", "#...#", ".#.#.", "..#..", ".#.#.", "#...#", "#...#"]),
    ("y", ["#...#", "#...#", ".#.#.", "..#..", "..#..", "..#..", "..#.."]),
    ("/", ["....#", "....#", "...#.", "..#..", ".#...", "#....", "#...."]),
    ("j", ["..#..", ".....", "..#..", "..#..", "..#..", ".#...", ".##.."]),
    ("e", [".###.", "#...#", "#...#", "#####", "#....", "#...#", ".###."]),
    ("i", ["..#..", ".....", "..#..", "..#..", "..#..", "..#..", "..#.."]),
    ("g", [".####", "#...#", "#...#", ".####", "....#", "#...#", ".###."]),
    ("d", ["....#", "....#", ".####", "#...#", "#...#", "#...#", ".####"]),
    (" ", [".....", ".....", ".....", ".....", ".....", ".....", "....."]),
];

/// Stamp `text` into the sheet at 2× the font's own size.
fn draw_text(sheet: &mut RgbaImage, x0: u32, y0: u32, text: &str, color: [u8; 4]) {
    const SCALE: u32 = 2;
    for (i, ch) in text.chars().enumerate() {
        let Some((_, rows)) = FONT.iter().find(|(c, _)| c.starts_with(ch)) else {
            continue;
        };
        for (r, row) in rows.iter().enumerate() {
            for (c, bit) in row.chars().enumerate() {
                if bit != '#' {
                    continue;
                }
                for dy in 0..SCALE {
                    for dx in 0..SCALE {
                        let x = x0 + (i as u32) * 6 * SCALE + (c as u32) * SCALE + dx;
                        let y = y0 + (r as u32) * SCALE + dy;
                        if x < sheet.width() && y < sheet.height() {
                            sheet.put_pixel(x, y, image::Rgba(color));
                        }
                    }
                }
            }
        }
    }
}

/// One line between two points, Bresenham-style.
fn line(sheet: &mut RgbaImage, a: (u32, u32), b: (u32, u32), color: [u8; 4]) {
    let (dx, dy) = (
        (b.0 as i64 - a.0 as i64).abs(),
        (b.1 as i64 - a.1 as i64).abs(),
    );
    let sx = if b.0 >= a.0 { 1i64 } else { -1 };
    let sy = if b.1 >= a.1 { 1i64 } else { -1 };
    let (mut x, mut y) = (a.0 as i64, a.1 as i64);
    let mut err = dx - dy;
    for _ in 0..=(dx + dy).max(1) {
        if x >= 0 && y >= 0 && (x as u32) < sheet.width() && (y as u32) < sheet.height() {
            sheet.put_pixel(x as u32, y as u32, image::Rgba(color));
        }
        let e2 = err * 2;
        if e2 > -dy {
            err -= dy;
            x += sx;
        }
        if e2 < dx {
            err += dx;
            y += sy;
        }
    }
}

/// A 4×4 block of colour, clamped to the sheet.
fn dot(sheet: &mut RgbaImage, x: u32, y: u32, color: [u8; 4]) {
    for dy in 0..4u32 {
        for dx in 0..4u32 {
            if x + dx < sheet.width() && y + dy < sheet.height() {
                sheet.put_pixel(x + dx, y + dy, image::Rgba(color));
            }
        }
    }
}

/// The bottom panel: the root joint's path seen from above, one dot per frame.
fn plot_arc(sheet: &mut RgbaImage, x0: u32, y0: u32, w: u32, h: u32, pts: &[(f32, f32)], title: &str) {
    let bg = [18u8, 20, 26, 255];
    let edge = [70u8, 74, 86, 255];
    for y in y0..(y0 + h).min(sheet.height()) {
        for x in x0..(x0 + w).min(sheet.width()) {
            sheet.put_pixel(x, y, image::Rgba(bg));
        }
    }
    for x in x0..(x0 + w).min(sheet.width()) {
        for y in [y0, (y0 + h - 1).min(sheet.height() - 1)] {
            if y < sheet.height() {
                sheet.put_pixel(x, y, image::Rgba(edge));
            }
        }
    }
    for y in y0..(y0 + h).min(sheet.height()) {
        for x in [x0, (x0 + w - 1).min(sheet.width() - 1)] {
            if x < sheet.width() {
                sheet.put_pixel(x, y, image::Rgba(edge));
            }
        }
    }
    if pts.is_empty() {
        draw_text(sheet, x0 + 8, y0 + 6, title, [240, 240, 240, 255]);
        return;
    }
    let pad = 16.0f32;
    let (mut minx, mut maxx, mut miny, mut maxy) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for (x, y) in pts {
        minx = minx.min(*x);
        maxx = maxx.max(*x);
        miny = miny.min(*y);
        maxy = maxy.max(*y);
    }
    let sx = if maxx - minx > 1e-4 {
        (w as f32 - 2.0 * pad) / (maxx - minx)
    } else {
        0.0
    };
    let sy = if maxy - miny > 1e-4 {
        (h as f32 - 2.0 * pad) / (maxy - miny)
    } else {
        0.0
    };
    let map = |p: (f32, f32)| {
        (
            (x0 as f32 + pad + (p.0 - minx) * sx) as u32,
            (y0 as f32 + h as f32 - pad - (p.1 - miny) * sy) as u32,
        )
    };
    for pair in pts.windows(2) {
        line(sheet, map(pair[0]), map(pair[1]), [90, 200, 255, 255]);
    }
    for pt in pts {
        let (x, y) = map(*pt);
        dot(sheet, x.saturating_sub(2), y.saturating_sub(2), [255, 220, 90, 255]);
    }
    draw_text(sheet, x0 + 8, y0 + 6, title, [240, 240, 240, 255]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_read_from_either_spelling() {
        assert_eq!(parse_size("320,240").unwrap(), [320, 240]);
        assert_eq!(parse_size("640x360").unwrap(), [640, 360]);
        assert!(parse_size("0,240").is_err());
        assert!(parse_size("wide").is_err());
    }

    #[test]
    fn the_camera_stands_far_enough_to_fit_the_model() {
        // A 100 cm sphere must fit with room to spare at the default fov.
        let near = fit_distance(50.0, MARGIN);
        assert!(near > 100.0, "too close: {near}");
        // Doubling the radius doubles the distance.
        let one = fit_distance(50.0, MARGIN);
        let two = fit_distance(100.0, MARGIN);
        assert!((two - 2.0 * one).abs() < 0.01, "{one} vs {two}");
    }

    #[test]
    fn the_six_angles_cover_the_model() {
        let shots = orbit_shots();
        assert_eq!(shots.len(), 6);
        let names: Vec<&str> = shots.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["front", "back", "left", "right", "three_quarter", "normal"]);
        // Every direction is a unit vector pointing away from the centre.
        for shot in &shots {
            assert!((shot.direction.length() - 1.0).abs() < 1e-4, "{}", shot.name);
        }
        // The normal view shares the three-quarter angle but a different shading.
        assert_eq!(shots[4].direction, shots[5].direction);
        assert_ne!(shots[4].view, shots[5].view);
    }

    #[test]
    fn a_filmstrip_wraps_into_rows() {
        assert_eq!(8u32.min(MAX_COLUMNS), 4);
        assert_eq!(8usize.div_ceil(4), 2);
        assert_eq!(3usize.div_ceil(4), 1);
    }

    #[test]
    fn the_font_covers_the_labels() {
        for (_, rows) in FONT {
            assert_eq!(rows.len(), 7);
            for row in rows {
                assert_eq!(row.chars().count(), 5);
            }
        }
        let f = FONT.iter().find(|(c, _)| *c == "f").unwrap();
        assert!(f.1.iter().any(|r| r.contains('#')));
    }

    #[test]
    fn the_arc_panel_stays_inside_its_box() {
        let mut sheet = RgbaImage::new(100, 40);
        plot_arc(&mut sheet, 0, 0, 100, 40, &[(0.0, 0.0), (3.0, 1.0), (7.0, 4.0)], "root path (top)");
        assert_eq!(sheet.get_pixel(0, 0), &image::Rgba([70, 74, 86, 255]));
        let lit = sheet
            .pixels()
            .filter(|p| p.0 == [255, 220, 90, 255])
            .count();
        assert!(lit >= 3 * 16, "only {lit} dot pixels for 3 samples");
    }

    #[test]
    fn an_anim_sheet_renders_two_rows_plus_the_arc() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/rivet/content");
        if !root.is_dir() {
            return;
        }
        let out = std::env::temp_dir().join("anim_sheet_test.png");
        let sheet = turntable(
            &root.join("models/robot.ron"),
            &Options {
                content: Some(&root),
                clip: Some("Walk"),
                frames: 4,
                settle: 2,
                tile: [160, 120],
                out: Some(&out),
                anim_sheet: true,
            },
        )
        .unwrap();
        assert_eq!(sheet.mode, "anim-sheet");
        assert_eq!(sheet.columns, 4);
        assert_eq!(sheet.rows, 3, "two camera rows plus the arc panel");
        assert!(out.exists());
    }

    #[test]
    fn the_robot_poses_and_skinned() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/rivet/content");
        if !root.is_dir() {
            return;
        }
        let assets = Assets::from_folder(&root);
        let model = assets.model("models/robot.ron").unwrap();
        let clip = model.clip("Walk").expect("the robot walks");
        let skeleton = model.mesh.skeleton.as_ref().expect("the robot has a skeleton");
        let pose = clip.sample(skeleton, 0.3, true);
        let skinning = skeleton.skinning(&pose);
        assert_eq!(skinning.len(), skeleton.joints.len());
        // Every clip of the robot can be sampled without panic.
        for clip in &model.clips {
            let _ = clip.sample(skeleton, clip.duration * 0.5, true);
        }
    }
}
