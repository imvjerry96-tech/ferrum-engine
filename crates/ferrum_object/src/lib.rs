//! Object handles and reflection: the role Unreal's `CoreUObject` plays.
//!
//! Unreal finds dead objects with a garbage collector. Here every object lives
//! in an [`Arena`] and is referred to by a [`Handle`] that carries a generation
//! number, so a handle to a destroyed object simply stops resolving.

// Lets `#[derive(Object)]` name this crate from inside its own tests.
extern crate self as ferrum_object;

mod arena;
mod pack;
mod reflect;
mod value;

pub use arena::{Arena, Handle};
pub use ferrum_macros::Object;
pub use pack::{Linked, Pack};
pub use reflect::{Class, Field, Object, Property, PropertyError, StaticClass};
pub use value::{PropertyType, Value};
