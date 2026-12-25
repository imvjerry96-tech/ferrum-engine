//! Math, names and units: the role Unreal's `Core` module plays.
//!
//! Conventions match Unreal so existing know-how carries over: left-handed,
//! Z up, X forward, Y right, 1 unit = 1 cm, angles in degrees.

mod bytes;
pub mod log;
pub mod math;
pub mod name;

pub use bytes::{Guide, Link, Reader, Writer};
pub use glam::{IVec2, Mat3, Mat4, Quat, Vec2, Vec3, Vec4, ivec2, vec2, vec3, vec4};
pub use math::{LinearColor, Rotator, Transform};
pub use name::{Name, most_like};
