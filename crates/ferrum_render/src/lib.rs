//! Rendering: the role Unreal's `RHI` and `Renderer` modules play.
//!
//! The renderer knows nothing about worlds or actors. It draws a
//! [`RenderScene`], a plain description of one frame, which makes it usable
//! from a game, an editor or a test alike.

mod content;
mod culling;
mod fields;
mod fog;
mod frame;
mod gpu;
mod heap;
mod interface;
mod outline;
mod particles;
mod passes;
mod rays;
mod renderer;
mod scene;
mod shaders;
mod skinning;
mod still;
mod translucent;

pub use ferrum_asset::{Material, Mesh};
pub use ferrum_ui::DrawList;
pub use gpu::{Gpu, GpuError};
pub use renderer::{Capture, Renderer};
pub use scene::{
    Cone, DebugView, EffectInstance, FieldInstance, Grid, Lamp, MeshInstance, Post, RenderScene, Sky, Sun, View,
};
pub use shaders::{check_effect, check_material};
pub use still::StillGroup;
pub use wgpu;
