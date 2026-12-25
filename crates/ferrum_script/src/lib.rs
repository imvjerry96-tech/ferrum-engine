//! Classes that are written as text files: the role of Unreal's Blueprints.
//!
//! A level can name a script wherever it names a class. The script is read
//! when it is needed, and again whenever it is saved, while the game goes on.
//!
//! ```text
//! // Turns in the air until somebody takes it.
//!
//! // Degrees per second.
//! let speed = 90.0;
//! let taken = sound("sounds/coin.ron");
//!
//! fn construct() {
//!     this.add("BoxTrigger", "Trigger");
//!     this.add("StaticMesh", "Mesh", #{ mesh: "models/coin.ron", collision: false });
//! }
//!
//! fn tick(dt) {
//!     this.rotation.yaw += this.speed * dt;
//! }
//!
//! fn begin_overlap(other) {
//!     if other.is_player {
//!         play_sound(this.taken, this.location);
//!         this.destroy();
//!     }
//! }
//! ```
//!
//! The language is [Rhai](https://rhai.rs/book). `docs/scripts.md` lists what
//! the engine adds to it.

mod actor;
mod context;
mod library;
mod script;
mod signatures;

use std::rc::Rc;

use ferrum_engine::ClassRegistry;

pub use actor::{ScriptActor, Scripts};
pub use library::{Part, Someone};
pub use rhai;

/// Makes files ending in `.rhai` usable as classes.
pub fn register(classes: &mut ClassRegistry) -> Rc<Scripts> {
    register_with(classes, |_| {})
}

/// The same, with functions that only this game has.
pub fn register_with(classes: &mut ClassRegistry, extend: fn(&mut rhai::Engine)) -> Rc<Scripts> {
    let scripts = Rc::new(Scripts::new(extend));
    classes.register_loader("rhai", scripts.clone());
    scripts
}
