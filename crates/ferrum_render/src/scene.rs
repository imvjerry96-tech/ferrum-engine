use std::sync::Arc;

use ferrum_asset::{Effect, Field, Material, Mesh, shape};
use ferrum_core::{Mat4, Rotator, Transform, Vec3};
use ferrum_ui::DrawList;

use crate::StillGroup;

/// Everything there is to draw in one frame. Lengths are in centimetres.
#[derive(Clone, Debug, Default)]
pub struct RenderScene {
    pub view: View,
    /// Seconds, for materials that move on their own.
    pub time: f32,
    pub meshes: Vec<MeshInstance>,
    /// Meshes that stay as they are for a while. Any number of them is fine.
    pub still: Vec<Arc<StillGroup>>,
    pub fields: Vec<FieldInstance>,
    pub effects: Vec<EffectInstance>,
    pub sun: Option<Sun>,
    pub lights: Vec<Lamp>,
    pub sky: Option<Sky>,
    pub post: Post,
    /// What lies over the image, laid out for its size.
    pub interface: DrawList,
}

impl RenderScene {
    /// Those in groups come first, in the order of the groups.
    pub fn all_meshes(&self) -> impl Iterator<Item = &MeshInstance> {
        self.still.iter().flat_map(|group| group.meshes()).chain(&self.meshes)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct View {
    pub location: Vec3,
    pub rotation: Rotator,
    /// Horizontal, in degrees.
    pub field_of_view: f32,
}

impl Default for View {
    fn default() -> Self {
        Self { location: Vec3::ZERO, rotation: Rotator::ZERO, field_of_view: 90.0 }
    }
}

#[derive(Clone, Debug)]
pub struct MeshInstance {
    /// Identifies the same object from frame to frame, to know how it moved.
    pub id: u64,
    pub mesh: Arc<Mesh>,
    /// Takes the place of all materials of the mesh.
    pub material: Option<Arc<Material>>,
    pub transform: Transform,
    /// Linear colour, multiplied with that of the material.
    pub color: Vec3,
    /// Only counts for the plain material, just like `roughness`.
    pub metallic: f32,
    pub roughness: f32,
    /// Light given off, as a multiple of `color`.
    pub emissive: f32,
    pub grid: Grid,
    /// Patterns that are laid over the world stick to objects that move.
    pub moves: bool,
    pub cast_shadow: bool,
    /// Draws a line around it, as editors do with what is selected.
    pub outlined: bool,
    /// One matrix for every joint of the mesh's skeleton. Empty leaves the
    /// mesh as it was modelled.
    pub pose: Vec<Mat4>,
}

impl MeshInstance {
    pub fn new(id: u64, mesh: Arc<Mesh>, transform: Transform) -> Self {
        Self {
            id,
            mesh,
            material: None,
            transform,
            color: Vec3::ONE,
            metallic: 0.0,
            roughness: 0.6,
            emissive: 0.0,
            grid: Grid::None,
            moves: false,
            cast_shadow: true,
            outlined: false,
            pose: Vec::new(),
        }
    }

    /// One of the built-in shapes in a single colour.
    pub fn shape(id: u64, name: &str, transform: Transform, color: Vec3) -> Self {
        let mesh = shape(name).unwrap_or_else(|| panic!("no shape is called {name}"));
        Self { color, ..Self::new(id, mesh, transform) }
    }
}

/// Grass, trees or other things that are there many times and never move. See
/// through materials do not work here.
#[derive(Clone, Debug)]
pub struct FieldInstance {
    /// Identifies the same field from frame to frame.
    pub id: u64,
    pub field: Arc<Field>,
    /// Applies to all copies.
    pub transform: Transform,
    /// Has the last word, but only for fields that cast shadows at all.
    pub cast_shadow: bool,
}

/// Fire, smoke or the like at some place in the world.
#[derive(Clone, Debug)]
pub struct EffectInstance {
    /// Identifies the same effect from frame to frame.
    pub id: u64,
    pub effect: Arc<Effect>,
    pub transform: Transform,
    /// Multiplied with all its colours.
    pub tint: Vec3,
    /// Seconds since it was made. What moves is up to this alone: with the same
    /// time as before, all particles stand still.
    pub time: f64,
    /// Seconds spent giving off particles since it last started. Stands still
    /// while it is switched off.
    pub emitted: f64,
    /// Goes up whenever it starts over.
    pub start: u32,
}

/// Measuring grid with a line every metre and a stronger one every five.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Grid {
    #[default]
    None,
    /// Continues seamlessly from one object to the next.
    World,
    /// Moves along with the object.
    Object,
}

#[derive(Clone, Copy, Debug)]
pub struct Sun {
    /// The way the light travels.
    pub direction: Vec3,
    /// Colour times intensity, above the atmosphere.
    pub color: Vec3,
    /// Apparent size in degrees.
    pub angle: f32,
    /// How far from the camera shadows can be seen. The further, the coarser.
    pub shadow_distance: f32,
    /// How brightly it makes fog glow. 1 is what real fog does.
    pub haze: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Lamp {
    pub location: Vec3,
    /// Colour times intensity, at a distance of one metre.
    pub color: Vec3,
    /// Distance at which the light has faded to nothing.
    pub radius: f32,
    /// Radius of the lamp itself. Shadows get softer the larger it is.
    pub size: f32,
    /// Lamps without one shine in all directions.
    pub cone: Option<Cone>,
    /// How brightly it makes fog glow. 1 is what real fog does.
    pub haze: f32,
}

/// Where a spotlight shines to.
#[derive(Clone, Copy, Debug)]
pub struct Cone {
    pub direction: Vec3,
    /// Angles to the middle, in degrees: up to the first one the light is at
    /// its brightest, and beyond the second one there is none.
    pub inner: f32,
    pub outer: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Sky {
    /// Brightness compared to a real sky under the same sun.
    pub luminance: f32,
    pub fog_density: f32,
    pub fog_falloff: f32,
    /// Up to this distance beams of light can be seen in the fog. Without it,
    /// fog is evenly bright.
    pub fog_reach: Option<f32>,
    /// Whether fog sends light on in all directions (0) or mostly ahead (near 1).
    pub fog_spread: f32,
    /// How bright the stars are. They only show where the sky is dark.
    pub stars: f32,
    pub ground_albedo: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub struct Post {
    /// In stops: +1 doubles the brightness.
    pub exposure: f32,
    pub bloom: f32,
    pub ambient_occlusion: f32,
    /// Bounce light with ray tracing. Without the hardware for it, the sky
    /// lights everything evenly, dimmed by ambient occlusion.
    pub ray_tracing: bool,
    /// How far the image is graded towards the Omega crimson sky.
    pub crimson: f32,
}

impl Default for Post {
    fn default() -> Self {
        Self { exposure: 0.0, bloom: 0.04, ambient_occlusion: 1.0, ray_tracing: true, crimson: 0.0 }
    }
}

/// What to put on screen. Looking at one ingredient at a time is the fastest
/// way to find out why an image is wrong.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DebugView {
    #[default]
    Lit,
    BaseColor,
    Normal,
    /// Red is roughness, green is metallic, blue is occlusion.
    Material,
    /// Bounced light, or ambient occlusion without ray tracing.
    Indirect,
    Reflection,
    Motion,
    Depth,
    /// Every cluster of triangles in a colour of its own.
    Clusters,
    Triangles,
}

impl DebugView {
    pub const ALL: [Self; 10] = [
        Self::Lit,
        Self::BaseColor,
        Self::Normal,
        Self::Material,
        Self::Indirect,
        Self::Reflection,
        Self::Motion,
        Self::Depth,
        Self::Clusters,
        Self::Triangles,
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|view| format!("{view:?}").eq_ignore_ascii_case(name))
    }

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }
}
