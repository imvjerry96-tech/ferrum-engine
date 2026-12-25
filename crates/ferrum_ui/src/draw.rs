//! The list of rectangles that a user interface comes down to.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use bytemuck::{Pod, Zeroable};

/// Width and height of a layer of the atlas.
pub const LAYER: u32 = 2048;

pub const BOX: u32 = 0;
pub const SHADOW: u32 = 1;
pub const PICTURE: u32 = 2;

/// A rectangle with everything that can be done to it. Lengths are in pixels.
/// Colours are what the screen shows, already multiplied with their opacity.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Quad {
    /// Its middle, from the upper left corner of the screen.
    pub center: [f32; 2],
    /// Half of its width and height.
    pub extent: [f32; 2],
    /// Cosine and sine of the angle it is turned by, clockwise.
    pub turn: [f32; 2],
    /// Where the colour changes: 0 in the middle, `color` at -1, `color_end` at 1.
    pub slope: [f32; 2],
    /// Of the corners, clockwise from the upper left.
    pub radius: [f32; 4],
    pub color: [f32; 4],
    pub color_end: [f32; 4],
    pub border_color: [f32; 4],
    /// Left, top, right and bottom of a picture in the atlas.
    pub source: [f32; 4],
    /// Left, top, right and bottom of what may be seen.
    pub clip: [f32; 4],
    /// For shadows: the middle of what throws it, as seen from the shadow, and
    /// half its size.
    pub hole: [f32; 4],
    pub clip_radius: f32,
    pub border: f32,
    /// How soft the edge of a shadow is.
    pub blur: f32,
    /// How much of the game behind it is shown out of focus.
    pub backdrop: f32,
    /// [`BOX`], [`SHADOW`] or [`PICTURE`].
    pub kind: u32,
    pub layer: u32,
    pub unused: [u32; 2],
}

/// A letter, an icon or a picture, four bytes per pixel, with colours that are
/// multiplied with their opacity.
#[derive(Debug)]
pub struct Entry {
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// All small pictures together. It only ever grows. When it is full, another
/// takes its place.
#[derive(Debug)]
pub struct Atlas {
    /// Tells it apart from the one before.
    pub id: u64,
    entries: Mutex<Vec<Arc<Entry>>>,
}

impl Default for Atlas {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self { id: NEXT.fetch_add(1, Ordering::Relaxed), entries: Mutex::default() }
    }
}

impl Atlas {
    pub(crate) fn add(&self, entry: Entry) {
        self.entries.lock().unwrap().push(Arc::new(entry));
    }

    /// Everything that was added after the first `count`.
    pub fn after(&self, count: usize) -> Vec<Arc<Entry>> {
        self.entries.lock().unwrap().get(count..).unwrap_or_default().to_vec()
    }
}

/// What to draw over the game, from back to front.
#[derive(Clone, Debug, Default)]
pub struct DrawList {
    pub quads: Vec<Quad>,
    pub atlas: Arc<Atlas>,
}
