//! The gameplay framework: the role Unreal's `Engine` module plays.
//!
//! A [`World`] owns actors, actors own components, and a player possesses one
//! pawn. Everything a level needs can be described in a text file.

mod actor;
pub mod actors;
pub mod blueprint;
pub mod cinematic;
mod component;
pub mod components;
mod errands;
mod input;
mod interface;
mod joints;
mod kinds;
mod level;
pub mod net;
mod news;
mod player;
mod players;
mod registry;
mod saving;
mod solids;
mod sounds;
mod streaming;
mod timer;
mod world;

pub use actor::{Actor, ActorId, Ctx, TickGroup};
pub use cinematic::{Cinematic, Player};
pub use component::{Collision, Component, ComponentId};
pub use errands::Goal;
pub use input::{ActionState, PlayerInput};
pub use level::{ActorEntry, GameMode, Inset, LevelAsset, LevelError};
pub use news::{Bookmark, News};
pub use player::{CameraView, PlayerController};
pub use registry::{ClassLoader, ClassRegistry};
pub use solids::{Fit, Solids};
pub use sounds::{Music, PlayingSound, SoundId, SoundPlace};
pub use streaming::Streaming;
pub use timer::TimerId;
pub use world::{SpawnError, World};

pub use ferrum_asset::Assets;
pub use ferrum_core::{LinearColor, Name, Quat, Rotator, Transform, Vec2, Vec3};
pub use ferrum_navigation::{Path, Place, Walker};
pub use ferrum_object::{Class, Handle, Object, Property, StaticClass, Value};
pub use ferrum_physics::{BodyKind, Hit, JointKind, Shape, Solid};
pub use ferrum_ui::{BoxInfo, Data, Datum, Event, Part, Request, Ui};
