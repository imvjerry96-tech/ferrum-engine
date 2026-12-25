//! Many copies of one mesh that stay where they are: grass, trees, stones.

use std::{fmt, sync::Arc};

use ferrum_core::{IVec2, Transform, Vec3};

use crate::{AssetId, Material, Mesh};

/// One of the copies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub place: Transform,
    /// Multiplied with the colours of the mesh.
    pub tint: Vec3,
}

type Grow = dyn Fn(IVec2) -> Vec<Placed> + Send + Sync;

/// Where the copies are is worked out square by square, when something comes
/// near. The same square always gets the same copies.
pub struct Field {
    pub id: AssetId,
    pub mesh: Arc<Mesh>,
    /// Takes the place of the mesh's own materials.
    pub material: Option<Arc<Material>>,
    /// Side of a square, in cm.
    pub square: f32,
    /// The first square, and the one after the last.
    pub squares: [IVec2; 2],
    /// In cm. Copies shrink into the ground before they are this far away, each
    /// at another distance. Infinite for things that are always there.
    pub reach: f32,
    pub cast_shadow: bool,
    /// Whether light bounces off them and mirrors show them.
    pub reflected: bool,
    copies: Box<Grow>,
}

impl fmt::Debug for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Field({}, {} to {})", self.mesh.name, self.squares[0], self.squares[1])
    }
}

impl Field {
    /// A field that is always there and casts shadows.
    pub fn new(
        mesh: Arc<Mesh>,
        square: f32,
        squares: [IVec2; 2],
        copies: impl Fn(IVec2) -> Vec<Placed> + Send + Sync + 'static,
    ) -> Self {
        Self {
            id: AssetId::new(),
            mesh,
            material: None,
            square,
            squares,
            reach: f32::INFINITY,
            cast_shadow: true,
            reflected: true,
            copies: Box::new(copies),
        }
    }

    pub fn copies(&self, square: IVec2) -> Vec<Placed> {
        (self.copies)(square)
    }

    pub fn all_squares(&self) -> impl Iterator<Item = IVec2> + use<> {
        let [from, to] = self.squares;
        (from.y..to.y).flat_map(move |y| (from.x..to.x).map(move |x| IVec2::new(x, y)))
    }
}
