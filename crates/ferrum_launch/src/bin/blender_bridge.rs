//! Drives Blender headlessly so a .blend becomes a .glb the engine can read.
//!
//! `blender_bridge` runs Blender in background mode with `tools/blender_bridge.py`:
//! the script exports the scene of a .blend file — or, with no file, a fixture
//! scene it builds itself — as a .glb with the animations baked. The bridge then
//! reads the result back through the engine's own glTF importer, so a clean
//! report means the engine can use the file: parts, skeleton and clips, without
//! opening Blender again.
//!
//! Usage: blender_bridge [--blender PATH] [--script PATH] [--out FILE.glb] [FILE.blend]

use std::path::{Path, PathBuf};
use std::process::Command;

use ferrum_asset::gltf_import;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut blender = "blender".to_string();
    let mut script: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut blend: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--blender" => {
                i += 1;
                blender = args.get(i).ok_or("--blender needs a path")?.clone();
            }
            "--script" => {
                i += 1;
                script = Some(PathBuf::from(args.get(i).ok_or("--script needs a path")?));
            }
            "--out" => {
                i += 1;
                out = Some(PathBuf::from(args.get(i).ok_or("--out needs a path")?));
            }
            "--help" | "-h" => {
                usage();
                return Ok(());
            }
            other => {
                if other.ends_with(".blend") && blend.is_none() {
                    blend = Some(other.to_string());
                } else {
                    return Err(format!("unexpected argument {other}").into());
                }
            }
        }
        i += 1;
    }

    let script = script.unwrap_or_else(find_script);
    if !script.exists() {
        return Err(format!(
            "the bridge script is not at {}; pass --script PATH",
            script.display()
        )
        .into());
    }
    let out = out.unwrap_or_else(|| match blend.as_deref() {
        Some(file) => Path::new(file).with_extension("glb"),
        None => PathBuf::from("bridge.glb"),
    });

    let report = run(&blender, &script, &out, blend.as_deref())?;
    println!("blender wrote {}", out.display());
    println!(
        "the engine reads it: {} part(s), {} vertices, {} joint(s), clips: {}",
        report.parts,
        report.vertices,
        report.joints,
        if report.clips.is_empty() {
            "none".to_string()
        } else {
            report.clips.join(", ")
        }
    );
    Ok(())
}

fn usage() {
    println!("blender_bridge [--blender PATH] [--script PATH] [--out FILE.glb] [FILE.blend]");
    println!("\nExports a .blend (or a built fixture scene) to .glb through Blender,");
    println!("then reads the file back through the engine's glTF importer:");
    println!("  (no file)        build a fixture scene and export it");
    println!("  FILE.blend       export the scene of that file");
    println!("  --out FILE.glb   where the export lands (default: next to the .blend)");
}

/// What the engine's importer makes of the exported file.
#[derive(Debug)]
struct Report {
    parts: usize,
    vertices: usize,
    joints: usize,
    clips: Vec<String>,
}

fn run(blender: &str, script: &Path, out: &Path, blend: Option<&str>) -> Result<Report, String> {
    let executable = resolve(blender)?;
    let mut command = Command::new(&executable);
    // Blender adopts the standard library of a python binary it finds on PATH.
    // Any such binary whose library layout differs from Blender's embedded
    // interpreter — the Hermes tool pythons, Homebrew, conda — kills it on
    // `import pickle` or `import math`. Keep every python-bearing entry out of
    // the child's PATH; with none, Blender only loses multiprocessing. The
    // executable is resolved first, because the kept PATH may not hold it.
    command.env_remove("PYTHONHOME");
    command.env_remove("PYTHONPATH");
    if let Ok(path) = std::env::var("PATH") {
        let kept: Vec<&str> = path.split(':').filter(|entry| !holds_python(entry)).collect();
        command.env("PATH", kept.join(":"));
    }
    for arg in command_args(blend, script, out) {
        command.arg(arg);
    }
    let output = command.output().map_err(|e| format!("{}: {e}", executable.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let written = parse_bridge_line(&stdout, &stderr)?;
    if written != out {
        return Err(format!(
            "blender wrote {}, not the {} that was asked for",
            written.display(),
            out.display()
        ));
    }

    let bytes = std::fs::read(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let found = gltf_import::parts(&out.to_string_lossy(), &bytes, None, |uri| {
        Err(format!("the export references {uri}, which is not embedded"))
    })?;
    Ok(Report {
        parts: found.parts.len(),
        vertices: found.parts.iter().map(|part| part.points.len()).sum(),
        joints: found.skeleton.as_ref().map(|skeleton| skeleton.joints.len()).unwrap_or(0),
        clips: found.clips.iter().map(|clip| clip.name.clone()).collect(),
    })
}

/// The arguments Blender gets: background, the file (or none for the fixture),
/// the script, then everything after the `--` the script parses.
fn command_args(blend: Option<&str>, script: &Path, out: &Path) -> Vec<String> {
    let mut args = vec!["-b".to_string()];
    if let Some(file) = blend {
        args.push(file.to_string());
    }
    args.push("--python".to_string());
    args.push(script.to_string_lossy().into_owned());
    args.push("--".to_string());
    if blend.is_none() {
        args.push("--fixture".to_string());
    }
    args.push("--out".to_string());
    args.push(out.to_string_lossy().into_owned());
    args
}

/// The bridge speaks one line: BRIDGE_OK <path> or BRIDGE_FAIL <reason>. The
/// last such line wins — Blender prints plenty of its own noise around it.
fn parse_bridge_line(stdout: &str, stderr: &str) -> Result<PathBuf, String> {
    match stdout.lines().rev().find(|line| line.starts_with("BRIDGE_")) {
        Some(line) => match line.split_once(' ') {
            Some(("BRIDGE_OK", path)) => Ok(PathBuf::from(path)),
            Some(("BRIDGE_FAIL", reason)) => Err(format!("blender: {reason}\n{}", tail(stderr))),
            _ => Err(format!("blender said something unreadable: {line}")),
        },
        None => Err(format!(
            "blender said nothing about the export\n{}\n{}",
            tail(stdout),
            tail(stderr)
        )),
    }
}

/// Where the bridge script lives: next to the crate by default, so the bin
/// works from anywhere in the repo.
fn find_script() -> PathBuf {
    let from_crate = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/blender_bridge.py");
    if from_crate.exists() {
        return from_crate;
    }
    PathBuf::from("tools/blender_bridge.py")
}

/// Blender by name or by path: the path if it is one, else the first hit on
/// the parent's PATH — the child's filtered PATH may no longer hold it.
fn resolve(blender: &str) -> Result<PathBuf, String> {
    let direct = Path::new(blender);
    if direct.exists() {
        return Ok(direct.to_path_buf());
    }
    let path = std::env::var("PATH").map_err(|_| format!("{blender}: PATH is missing"))?;
    path.split(':')
        .map(|dir| Path::new(dir).join(blender))
        .find(|candidate| candidate.exists())
        .ok_or_else(|| format!("{blender}: not found on PATH"))
}

/// Does this PATH entry hold a python binary?
fn holds_python(dir: &str) -> bool {
    std::fs::read_dir(dir)
        .map(|mut entries| {
            entries
                .any(|entry| {
                    entry
                        .map(|e| e.file_name().to_string_lossy().starts_with("python"))
                        .unwrap_or(false)
                })
        })
        .unwrap_or(false)
}

fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(6);
    lines[start..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_is_found_next_to_the_crate() {
        assert!(find_script().exists(), "{}", find_script().display());
    }

    #[test]
    fn a_blend_file_goes_to_blender_and_a_fixture_does_not() {
        let script = Path::new("tools/blender_bridge.py");
        let out = Path::new("bridge.glb");
        let with_file = command_args(Some("scene.blend"), script, out);
        assert_eq!(with_file[1], "scene.blend");
        assert!(!with_file.contains(&"--fixture".to_string()));
        let without_file = command_args(None, script, out);
        assert!(without_file.contains(&"--fixture".to_string()));
        assert_eq!(without_file.last().unwrap(), "bridge.glb");
    }

    #[test]
    fn the_last_bridge_line_wins() {
        let ok = parse_bridge_line("Blender 5.3\nBRIDGE_FAIL stale\nBRIDGE_OK /tmp/x.glb\n", "");
        assert_eq!(ok.unwrap(), PathBuf::from("/tmp/x.glb"));
        let failed = parse_bridge_line("Blender 5.3\nBRIDGE_FAIL the mesh is empty\n", "blender noise");
        let err = failed.unwrap_err();
        assert!(err.contains("the mesh is empty"), "{err}");
        assert!(err.contains("blender noise"), "{err}");
        let silent = parse_bridge_line("Blender 5.3\n", "");
        assert!(silent.unwrap_err().contains("nothing about the export"));
    }

    #[test]
    #[ignore = "needs blender on PATH"]
    fn a_fixture_rides_through_blender_and_back_into_the_engine() {
        let out = std::env::temp_dir().join("ferrum_bridge_test.glb");
        let _ = std::fs::remove_file(&out);
        let report = run("blender", &find_script(), &out, None).expect("the bridge run");
        assert!(report.parts >= 1, "no parts: {report:?}");
        assert!(report.vertices >= 8, "the cube is gone: {report:?}");
        assert!(report.joints >= 2, "the skeleton is gone: {report:?}");
        assert!(!report.clips.is_empty(), "the animation is gone: {report:?}");
    }
}
