//! Content: meshes, textures, materials, animations and sounds, read from
//! standard files or from small text files that people and programs can write.
//!
//! Nothing here needs a graphics card, so content can be checked anywhere.

pub mod animation;
mod blocks;
mod boolean;
mod clusters;
pub mod derived;
pub mod effect;
pub mod erosion;
pub mod field;
pub mod formula;
pub mod gltf_export;
pub mod gltf_import;
mod inline;
pub mod kind;
pub mod library;
pub mod lock;
pub mod material;
pub mod mesh;
pub mod model;
pub mod motion;
pub mod pack;
pub mod plants;
mod relief;
pub mod reverb;
pub mod ron_text;
pub mod shapes;
pub mod pose;
pub mod sculpt;
pub use squash::apply_delta;
pub mod squash;
pub mod skeleton;
pub mod song;
pub mod sound;
pub mod terrain;
pub mod texture;
mod thinning;
pub mod widget;

use std::sync::atomic::{AtomicU64, Ordering};

pub use animation::{Clip, JointTrack, MorphTrack, Track};
pub use boolean::{CarveOp, carve, gate};
pub use effect::{Effect, Emitter};
pub use field::{Field, Placed};
pub use formula::Formulas;
pub use kind::Kind;
pub use library::{Assets, Font, Source, from_ron, share_out, to_ron};
pub use material::{Blend, Layers, Mapping, Material};
pub use mesh::{Batch, Bounds, BuildOptions, Cluster, Geometry, Mesh, Point, Section, Skin, Vertex};
pub use model::Model;
pub use lock::{Pin, anchor_at, fabrik, parent_chain, pin_chain, plant_runs};
pub use motion::{Animator, Motion};
pub use reverb::Room;
pub use shapes::{SHAPES, shape};
pub use skeleton::{Joint, Pose, Skeleton};
pub use sound::{Bus, Sound, Wave};
pub use terrain::Terrain;
pub use texture::{Encoding, Texture, TextureSet};
pub use widget::Widget;

/// Tells loaded pieces of content apart. A file that is loaded again after a
/// change gets a new one, which is how the renderer notices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AssetId(u64);

impl AssetId {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}
