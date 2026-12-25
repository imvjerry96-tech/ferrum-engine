use ferrum_asset::Assets;
use ferrum_core::{Transform, Vec3};
use ferrum_object::{Handle, Object};
use ferrum_physics::{BodyId, BodyKind, PhysicsScene, Shape};

use crate::{ActorId, Ctx, Solids, TickGroup};

/// Untyped reference to a component. `Handle<T>` is the typed version.
pub type ComponentId = Handle<ComponentRecord>;

/// A part of an actor: something visible, solid, or a behaviour.
pub trait Component: Object {
    /// `None` means the component never ticks.
    fn tick_group(&self) -> Option<TickGroup> {
        None
    }

    fn tick(&mut self, ctx: &mut Ctx, this: ComponentId, dt: f32) {
        let _ = (ctx, this, dt);
    }

    /// The physics body to create for this component, given its world scale.
    fn collision(&self, scale: Vec3, solids: &Solids) -> Option<Collision> {
        let _ = (scale, solids);
        None
    }

    /// The box around what can be seen or touched of it, in its own space.
    fn bounds(&self, assets: &Assets) -> Option<(Vec3, Vec3)> {
        let _ = assets;
        None
    }

    /// How far it does something to others without touching them, like light, in cm.
    fn range(&self) -> f32 {
        0.0
    }

    /// Whether time only changes what it looks like. Such parts also move in
    /// levels that are not played, but only looked at.
    fn is_show(&self) -> bool {
        false
    }

    /// See [`Actor::teleported`](crate::Actor::teleported).
    fn teleported(&mut self) {}

    /// While it is held, things that are done once, such as playing a clip, are
    /// not done: either they have been done before, or they are long over. This
    /// happens to guests in a game that is played together.
    fn hold(&mut self, is_held: bool) {
        let _ = is_held;
    }

    /// Last call before the component is removed, so it can clean up what it
    /// added to the physics world.
    fn end_play(&mut self, _physics: &mut PhysicsScene) {}
}

#[derive(Clone, Debug)]
pub struct Collision {
    pub shape: Shape,
    pub kind: BodyKind,
    pub friction: f32,
    pub restitution: f32,
}

impl Collision {
    pub fn new(shape: Shape, kind: BodyKind) -> Self {
        Self { shape, kind, friction: 0.7, restitution: 0.1 }
    }
}

/// What the world stores per component.
pub struct ComponentRecord {
    pub(crate) name: String,
    pub(crate) owner: ActorId,
    pub(crate) parent: ComponentId,
    pub(crate) children: Vec<ComponentId>,
    /// Relative to the parent; relative to the world for a root component.
    pub(crate) relative: Transform,
    /// Taken out while the component's own code runs.
    pub(crate) object: Option<Box<dyn Component>>,
    pub(crate) body: Option<(BodyId, BodyKind)>,
    /// The last frame in which somebody may have changed it, and in which it
    /// was moved. 0 if it is as it was built.
    pub(crate) touched: u64,
    pub(crate) moved: u64,
}
