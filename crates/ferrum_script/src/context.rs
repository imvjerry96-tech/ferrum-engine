//! What a script works on while it runs.
//!
//! Functions that scripts call cannot be handed a world, because the script
//! engine only passes on values of its own. So the world is kept here for as
//! long as a script runs.

use std::{
    cell::{Cell, RefCell},
    ptr,
    rc::Rc,
};

use ferrum_engine::{ActorId, World};
use rhai::{Dynamic, EvalAltResult, Map};

use crate::{actor::Scripts, script::Script};

pub(crate) type Fallible<T> = Result<T, Box<EvalAltResult>>;

/// What one actor remembers. It is shared, because other scripts may ask for it
/// while the script of the actor is running.
pub(crate) type State = Rc<RefCell<Map>>;

#[derive(Clone)]
pub(crate) struct Frame {
    pub actor: ActorId,
    pub scripts: Rc<Scripts>,
    pub script: Rc<Script>,
    pub state: State,
}

/// Actors that ask each other for something, and never come to an end.
const MAX_DEPTH: usize = 32;

thread_local! {
    /// Null while nobody may use it: outside of scripts, and while a function
    /// that was called from a script already does.
    static WORLD: Cell<*mut World> = const { Cell::new(ptr::null_mut()) };
    /// The actors whose scripts are running, the last one on top.
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

/// Puts everything back as it was, also when something panics.
struct Restore {
    world: *mut World,
    has_frame: bool,
}

impl Drop for Restore {
    fn drop(&mut self) {
        WORLD.set(self.world);
        if self.has_frame {
            drop(FRAMES.with_borrow_mut(Vec::pop));
        }
    }
}

/// Runs a script on a world.
pub(crate) fn enter<T>(world: &mut World, frame: Frame, run: impl FnOnce() -> Fallible<T>) -> Fallible<T> {
    if FRAMES.with_borrow(Vec::len) >= MAX_DEPTH {
        return Err("the actors ask each other in circles".into());
    }
    FRAMES.with_borrow_mut(|frames| frames.push(frame));
    let _restore = Restore { world: WORLD.replace(world), has_frame: true };
    run()
}

/// Lets a function that was called from a script use the world.
pub(crate) fn with_world<T>(work: impl FnOnce(&mut World) -> T) -> Fallible<T> {
    let world = WORLD.replace(ptr::null_mut());
    if world.is_null() {
        return Err("this only works in functions, not at the top of the file".into());
    }
    let _restore = Restore { world, has_frame: false };
    // SAFETY: `enter` got this pointer from the only `&mut World` there is and
    // keeps that borrowed until the script is over. The pointer was taken out
    // above, so nobody else can make a second reference from it until this
    // function returns.
    Ok(work(unsafe { &mut *world }))
}

/// The script that is running, if any.
pub(crate) fn current() -> Option<Frame> {
    FRAMES.with_borrow(|frames| frames.last().cloned())
}

/// A constant of the script that is running.
pub(crate) fn constant(name: &str) -> Option<Dynamic> {
    FRAMES.with_borrow(|frames| frames.last()?.script.constants.get(name).cloned())
}

/// What is needed of an actor whose script is running somewhere up the stack.
pub(crate) fn running(actor: ActorId) -> Option<Frame> {
    FRAMES.with_borrow(|frames| frames.iter().rfind(|frame| frame.actor == actor).cloned())
}

/// The same, only what it remembers.
pub(crate) fn state_of_running(actor: ActorId) -> Option<State> {
    FRAMES.with_borrow(|frames| frames.iter().rfind(|frame| frame.actor == actor).map(|frame| frame.state.clone()))
}
