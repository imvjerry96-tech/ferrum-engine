//! Puts a game into a single file: the program, and behind it all content along
//! with what was made from it. That is what players get.

use std::{
    env,
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
    process,
    sync::Arc,
};

use ferrum_asset::{
    derived::{self, Collector, Folder, Store},
    pack::{Pack, PackedContent, PackedStore, Packer},
};
use ferrum_engine::Assets;

use crate::{Game, Options, check, session::open_content, settings};

/// Finds the content of a game: in the folder that the command line names, at
/// the end of this program, or else where the game is made.
pub(crate) fn content(game: &Game, options: &Options) -> Result<Assets, String> {
    if let Some(folder) = &options.content {
        if !folder.is_dir() {
            return Err(format!("there is no folder {}", folder.display()));
        }
        return Ok(open_content(folder));
    }
    if let Some(pack) = own_pack()? {
        return Ok(open_pack(pack, game));
    }
    let folder = Path::new(game.content);
    if !folder.is_dir() {
        return Err(format!(
            "{} has nothing to play: its content is neither in {} nor packed into this program (see --pack)",
            game.title, game.content
        ));
    }
    Ok(open_content(folder))
}

/// Whether this program brings its content along.
pub(crate) fn is_packed() -> bool {
    own_pack().is_ok_and(|pack| pack.is_some())
}

fn own_pack() -> Result<Option<Pack>, String> {
    env::current_exe().map_or(Ok(None), |program| Pack::open(&program))
}

fn open_pack(pack: Pack, game: &Game) -> Assets {
    if !pack.fits() {
        ferrum_core::warn!("the content was packed for another version of this program, so it takes longer to load");
    }
    let pack = Arc::new(pack);
    let rest = settings::usual_cache(game.title).map(Folder::new);
    derived::keep_in(PackedStore { pack: pack.clone(), rest });
    Assets::from_source(PackedContent(pack))
}

/// Writes the whole game to `file`, if nothing is wrong with it.
pub(crate) fn pack(game: &Game, options: &Options, file: &Path) -> Result<(), String> {
    let tell = |path: &Path| {
        let path = path.display().to_string();
        move |error| format!("{path}: {error}")
    };
    if file.is_dir() {
        return Err(format!("{} is a folder; --pack needs the name of the file to write", file.display()));
    }
    let folder = options.content.as_deref().unwrap_or(game.content.as_ref());
    if !folder.is_dir() {
        return Err(format!("there is no folder {} to pack", folder.display()));
    }
    // Whatever is looked at while everything is checked will also be needed by
    // the players.
    let made = Arc::new(Collector::new(Folder::new(folder.with_file_name(".derived"))));
    derived::keep_in(made.clone());
    let assets = Arc::new(Assets::from_folder(folder));
    let problems = check::check(game, &assets);
    if !problems.is_empty() {
        return Err(format!("{}\nnothing was packed", check::list(&problems)));
    }

    let source = match &options.program {
        Some(program) => program.clone(),
        None => env::current_exe().map_err(|error| format!("this program cannot be found: {error}"))?,
    };
    let mut program = fs::read(&source).map_err(tell(&source))?;
    if let Some(old) = Pack::open(&source)? {
        program.truncate(old.start as usize);
    }
    for name in ["HOME", "USERPROFILE"] {
        settings::folder(name).iter().for_each(|home| hide(&mut program, home.as_os_str().as_encoded_bytes()));
    }

    // Nobody should ever find half a game.
    let unfinished = file.with_added_extension(format!("{}.part", process::id()));
    let parent = file.parent().filter(|folder| !folder.as_os_str().is_empty());
    parent.map_or(Ok(()), fs::create_dir_all).map_err(tell(file))?;
    let write = || -> std::io::Result<u64> {
        let mut out = BufWriter::new(File::create(&unfinished)?);
        out.write_all(&program)?;
        let mut packer = Packer::new(out)?;
        for path in assets.files() {
            packer.content(&path, &assets.read(&path).map_err(std::io::Error::other)?)?;
        }
        for name in made.names().iter().filter(|_| !options.small) {
            packer.derived(name, &made.read(name).unwrap_or_default())?;
        }
        let size = packer.finish()?;
        fs::set_permissions(&unfinished, fs::metadata(&source)?.permissions())?;
        fs::rename(&unfinished, file)?;
        Ok(size)
    };
    let size = write().map_err(|error| {
        let _ = fs::remove_file(&unfinished);
        tell(file)(error)
    })?;
    let mega = |bytes: u64| bytes as f64 / 1e6;
    ferrum_core::note!(
        "{} is ready: {:.1} MB, of which {:.1} MB are content",
        file.display(),
        mega(size + program.len() as u64),
        mega(size)
    );
    Ok(())
}

/// Programs are full of names of files they were made from. Players need not
/// know the name of whoever made it.
fn hide(program: &mut [u8], name: &[u8]) {
    let mut at = 0;
    while name.len() > 3 && at + name.len() <= program.len() {
        if program[at..].starts_with(name) {
            program[at..at + name.len()].iter_mut().filter(|byte| !b"/\\".contains(byte)).for_each(|byte| *byte = b'_');
            at += name.len();
        } else {
            at += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_folders_are_hidden() {
        let mut program = b"\x7fELF /home/somebody/x.rs and /home/some".to_vec();
        hide(&mut program, b"/home/somebody");
        assert_eq!(program, b"\x7fELF /____/________/x.rs and /home/some");
    }
}
