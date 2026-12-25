//! One game on several computers: what Unreal calls replication.
//!
//! The host runs the game. [`Hosting`] looks at its world 30 times a second and
//! tells every guest what has changed since the last thing that is known to
//! have arrived there. A guest has the same level, so it only hears about what
//! is different from the files. [`Visit`] puts that into the guest's world.
//!
//! What gets lost on the way is not sent again. Newer values are sent instead,
//! as in "The TRIBES Engine Networking Model" by Mark Frohnmayer and Tim Gift.
//!
//! A guest sees everybody else as they were a moment ago, because it needs to
//! know where they went next to show them moving evenly. Its own pawn does at
//! once what the player wants. The host does the same a little later, and when
//! something else has come of it there, the guest goes back to that moment and
//! does everything since then over. "Latency Compensating Methods in
//! Client/Server In-game Protocol Design and Optimization" by Yahn Bernier
//! explains why.
//!
//! What is sent of an actor are the fields that are marked with `#[property]`
//! or `#[state]`, of itself and of its parts, and where the parts are.

mod guest;
mod host;
mod message;
mod pack;

pub use guest::{Visit, VisitStage};
pub use host::Hosting;
pub(crate) use pack::Spot;

use crate::{ClassRegistry, World, world::fnv};

/// Which level is played, so that guests can find it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Venue {
    /// The path of its file inside the content.
    pub name: String,
    /// All of it, if there is no such file.
    pub text: Option<String>,
    /// What [`World::fingerprint`] says where the game runs. If it says
    /// something else at the guest, somebody has other files.
    pub fingerprint: u64,
}

/// Seconds between two looks of the host at what has changed.
const INTERVAL: f32 = 1.0 / 30.0;

/// Has to be raised whenever computers would no longer understand each other.
const VERSION: u64 = 1;

/// A number that is the same for programs that can play together: those that
/// have the same classes with the same fields.
pub fn protocol(title: &str, classes: &ClassRegistry) -> u64 {
    let mut all = format!("{VERSION} {title}");
    for class in classes.classes().chain(classes.component_classes()) {
        all.push_str(class.name);
        class.fields.iter().for_each(|field| all.push_str(field.name));
    }
    fnv(all.as_bytes())
}

impl World {
    /// A number that is the same for computers that have the same version of
    /// this level, whose text is given, and of all scripts.
    pub fn fingerprint(&self, level: &str) -> u64 {
        let assets = self.assets();
        let mut files: Vec<_> = self.level_files.iter().cloned().collect();
        files.extend(assets.files().into_iter().filter(|file| file.ends_with(".rhai")));
        files.sort();
        files.dedup();
        let texts = files.iter().map(|file| fnv(assets.text(file).unwrap_or_default().as_bytes()));
        let all: Vec<u8> = [fnv(level.as_bytes())].into_iter().chain(texts).flat_map(u64::to_le_bytes).collect();
        fnv(&all)
    }
}
