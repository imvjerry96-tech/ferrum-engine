//! What players get is a single file.

use std::{env, fs, path::Path, process::Command};

/// Plays for a moment in an empty folder and tells how it ended.
fn play(program: &Path, folder: &Path) -> String {
    let mut game = Command::new(program);
    game.args(["--headless", "--mute", "--exit-after", "0.5", "--input", "0 +W", "--dump-state"]);
    // Nothing of this computer may help, least of all its folders.
    game.env_clear().env("HOME", folder).current_dir(folder);
    let output = game.output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_packed_game_needs_nothing_else() {
    let program = Path::new(env!("CARGO_BIN_EXE_rivet"));
    let folder = env::temp_dir().join(format!("rivet-packed-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let packed = folder.join("games/rivet");
    let output = Command::new(program).arg("--pack").arg(&packed).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

    let state = play(&packed, &folder);
    assert!(state.contains("Robot"), "{state}");
    assert_eq!(state, play(program, &folder), "it is the same game");
    let left: Vec<_> = fs::read_dir(folder.join("games")).unwrap().flatten().map(|entry| entry.file_name()).collect();
    assert_eq!(left, ["rivet"], "no unfinished files stay behind");
    assert!(!folder.join(".cache").exists(), "everything that takes long to make is in there");
    fs::remove_dir_all(folder).unwrap();
}
