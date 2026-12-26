use std::sync::Arc;

use ferrum_core::{Name, Transform, Vec3};
use ferrum_object::{Class, Handle, Object, Value};

use crate::{
    Component, ComponentId, TimerId, World,
    streaming::{Needs, Sleep},
    timer::Task,
};

/// Weak reference to an actor. Stops resolving once the actor is destroyed.
pub type ActorId = Handle<ActorRecord>;

/// When something ticks, relative to the physics step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TickGroup {
    /// Input and movement. The default.
    PrePhysics,
    /// Reads simulated positions: cameras, attachments, effects.
    PostPhysics,
}

/// Anything that can be placed in a world.
///
/// Rust has no class inheritance, so where Unreal would derive from `APawn` or
/// `ACharacter`, an actor here adds the matching components in [`construct`].
///
/// [`construct`]: Actor::construct
pub trait Actor: Object {
    /// Adds components. Actor properties from the level file are already set;
    /// component properties are applied right after this returns.
    fn construct(&mut self, ctx: &mut Ctx) {
        let _ = ctx;
    }

    /// The actor is complete and the game is running.
    fn begin_play(&mut self, ctx: &mut Ctx) {
        let _ = ctx;
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        let _ = (ctx, dt);
    }

    /// Asked once. Levels have many things that only stand there; the engine
    /// passes them by quickly if they answer false.
    fn ticks(&self) -> bool {
        true
    }

    fn tick_group(&self) -> TickGroup {
        TickGroup::PrePhysics
    }

    /// Called every frame while the player possesses this actor, before any tick.
    fn player_input(&mut self, ctx: &mut Ctx, dt: f32) {
        let _ = (ctx, dt);
    }

    fn begin_overlap(&mut self, ctx: &mut Ctx, other: ActorId) {
        let _ = (ctx, other);
    }

    fn end_overlap(&mut self, ctx: &mut Ctx, other: ActorId) {
        let _ = (ctx, other);
    }

    /// A moment named in a clip went by, such as a foot touching the ground.
    fn animation_event(&mut self, ctx: &mut Ctx, event: &str) {
        let _ = (ctx, event);
    }

    /// The actor was moved without travelling there, for example by a respawn.
    fn teleported(&mut self, ctx: &mut Ctx) {
        let _ = ctx;
    }

    /// It has walked to where it was sent, see [`World::walk_to`].
    fn arrived(&mut self, ctx: &mut Ctx) {
        let _ = ctx;
    }

    /// There is no way to where it was sent. It has gone as near as it could.
    fn gave_up(&mut self, ctx: &mut Ctx) {
        let _ = ctx;
    }

    /// A joint had to pull too hard, and now it holds nobody any more. Both that
    /// it has held hear about it, and so does `joint`, the one that it belongs
    /// to. See [`PhysicsConstraint`](crate::actors::PhysicsConstraint).
    fn joint_broke(&mut self, ctx: &mut Ctx, joint: ActorId) {
        let _ = (ctx, joint);
    }

    /// Somebody else asks for something, see [`World::send`].
    fn message(&mut self, ctx: &mut Ctx, name: &str, value: Option<&Value>) {
        let _ = (ctx, name, value);
    }

    /// Whether it matters wherever the player is, like the sun. Others may be
    /// taken apart while the player is far away, see [`Streaming`].
    ///
    /// [`Streaming`]: crate::Streaming
    fn is_everywhere(&self) -> bool {
        false
    }

    /// Whether guests run its `begin_play`, its `tick` and its timers by
    /// themselves in a game that is played together, instead of only seeing
    /// what comes of it at the host. This is for things that everybody can work
    /// out alone, like a wheel that turns with the time. Whatever else happens
    /// to it, happens at the host, which passes on what is a `#[property]` or a
    /// `#[state]` of the actor itself.
    fn runs_at_guests(&self) -> bool {
        false
    }

    /// Last call before the actor and its components are removed.
    fn end_play(&mut self, ctx: &mut Ctx) {
        let _ = ctx;
    }

    /// Content that it uses besides what its properties name, as pairs of a
    /// kind (such as `sound`) and a name. It is loaded and checked beforehand.
    fn content(&self) -> Vec<(&'static str, String)> {
        Vec::new()
    }

    /// Files of the content were saved. An actor that is made from them
    /// answers true to be built anew.
    fn files_changed(&mut self, ctx: &mut Ctx) -> bool {
        let _ = ctx;
        false
    }

    /// What went wrong while the actor was built, asked once.
    fn problem(&mut self) -> Option<String> {
        None
    }
}

/// What the world stores per actor.
pub struct ActorRecord {
    pub(crate) name: String,
    pub(crate) class: &'static Class,
    /// Taken out while the actor's own code runs, which is what lets that code
    /// borrow the whole world mutably.
    pub(crate) behavior: Option<Box<dyn Actor>>,
    pub(crate) root: ComponentId,
    pub(crate) components: Vec<ComponentId>,
    pub(crate) playing: bool,
    pub(crate) doomed: bool,
    /// Spawned by the game rather than placed in the level, so never saved.
    pub(crate) transient: bool,
    /// The effect that spawned it, if it is an effect.
    pub(crate) effect: Option<Name>,
    /// Its height in the level file is measured from the ground below.
    pub(crate) on_ground: bool,
    /// Properties of components that were given when it was spawned.
    pub(crate) given: Vec<(String, Value)>,
    /// All of its first components are there, with their bodies.
    pub(crate) is_built: bool,
    /// How close the player has to be, if that is not as usual.
    pub(crate) reach: Option<f32>,
    /// Set while the player is too far away.
    pub(crate) sleep: Option<Sleep>,
    /// What has to be there before it can wake up.
    pub(crate) needs: Arc<Needs>,
    /// The number of the level inside the level that it belongs to.
    pub(crate) inset: Option<u32>,
    /// Counts all actors there have ever been, so the older one has less.
    pub(crate) nth: u64,
    pub(crate) share: Share,
}

/// What matters about an actor when several play together.
#[derive(Default)]
pub(crate) struct Share {
    /// Its number, the same on every computer. 0 for none.
    pub number: u32,
    /// Comes with the level, so that every computer has it from the start.
    pub is_placed: bool,
    /// Lives at the host. Here it is only shown, and its code does not run.
    pub is_foreign: bool,
    /// An effect that every computer has for itself.
    pub is_local: bool,
    /// Something that the code of a guest has made. The host does the same, and
    /// what comes of that will be seen, so this one is gone after the frame.
    pub is_fleeting: bool,
    /// Stands for what the actor itself was like when it was built.
    pub born: u64,
    /// How many of its parts were there from the start.
    pub parts: usize,
    /// How often it has been moved without travelling.
    pub jumps: u8,
    /// How far everything but its root is shown from where it is. Lets a small
    /// correction by the host look like a movement.
    pub drift: Vec3,
}

/// The world as seen by one actor while its code runs.
pub struct Ctx<'w> {
    pub world: &'w mut World,
    pub actor: ActorId,
}

impl Ctx<'_> {
    /// Adds a component. The first one becomes the root; later ones attach to it.
    pub fn add<T: Component>(&mut self, name: &str, component: T) -> Handle<T> {
        self.attach(name, component, ComponentId::default(), Transform::IDENTITY)
    }

    /// Adds a component attached to `parent`, or to the root for a null parent.
    pub fn attach<T: Component>(
        &mut self,
        name: &str,
        component: T,
        parent: ComponentId,
        relative: Transform,
    ) -> Handle<T> {
        self.world.add_component(self.actor, name, Box::new(component), parent, relative).cast()
    }

    pub fn get<T: Component>(&self, component: Handle<T>) -> Option<&T> {
        self.world.component(component)
    }

    pub fn get_mut<T: Component>(&mut self, component: Handle<T>) -> Option<&mut T> {
        self.world.component_mut(component)
    }

    pub fn transform(&self) -> Transform {
        self.world.actor_transform(self.actor)
    }

    pub fn location(&self) -> Vec3 {
        self.transform().translation
    }

    pub fn set_transform(&mut self, transform: Transform) {
        self.world.set_actor_transform(self.actor, transform);
    }

    pub fn destroy(&mut self) {
        self.world.destroy(self.actor);
    }

    /// Sends this actor a message after `delay` seconds, and then every `delay`
    /// seconds if `looping`. Unlike [`Ctx::set_timer`], a saved game remembers
    /// this wherever it was set.
    pub fn send_later(&mut self, delay: f32, looping: bool, message: &str) -> TimerId {
        self.add_timer(delay, looping, Task::Message(message.to_owned()))
    }

    fn add_timer(&mut self, delay: f32, looping: bool, task: Task) -> TimerId {
        if self.world.is_replaying() {
            return TimerId::default();
        }
        self.world.timers.add(self.actor, delay, looping, task)
    }

    /// Runs `callback` after `delay` seconds, and then every `delay` seconds if
    /// `looping`. Cancelled automatically when this actor is destroyed. Code
    /// cannot be saved, so a saved game only knows it again if `begin_play`
    /// sets it.
    pub fn set_timer(
        &mut self,
        delay: f32,
        looping: bool,
        callback: impl FnMut(&mut World, ActorId) + 'static,
    ) -> TimerId {
        self.add_timer(delay, looping, Task::Call(Box::new(callback)))
    }

    pub fn clear_timer(&mut self, timer: TimerId) {
        if !self.world.is_replaying() {
            self.world.timers.remove(timer);
        }
    }
}
