//! Joints between actors, see [`PhysicsConstraintComponent`].

use ferrum_core::{Name, Quat, Transform, Vec3, most_like};
use ferrum_physics::{BodyId, BodyKind};

use crate::{
    ActorId, ComponentId, World,
    components::{Grip, PhysicsConstraintComponent, Tie},
};

impl World {
    /// Makes sure that everybody is tied who should be, before physics moves them.
    pub(crate) fn update_joints(&mut self) {
        if self.is_guest() {
            return;
        }
        // Whoever is woken up to be tied may have joints as well.
        let mut done = 0;
        loop {
            let all: Vec<_> = self.component_kinds.all::<PhysicsConstraintComponent>().collect();
            if all.len() == done {
                return;
            }
            done = all.len();
            for id in all {
                self.with_joint(id, |world, joint| world.update_joint(id, joint));
            }
        }
    }

    /// Lends a joint together with the rest of the world.
    fn with_joint(&mut self, id: ComponentId, work: impl FnOnce(&mut Self, &mut PhysicsConstraintComponent)) {
        let Some(mut object) = self.components.get_mut(id).and_then(|part| part.object.take()) else { return };
        if let Some(joint) = object.as_any_mut().downcast_mut() {
            work(self, joint);
        }
        if let Some(part) = self.components.get_mut(id) {
            part.object = Some(object);
        }
    }

    fn update_joint(&mut self, id: ComponentId, joint: &mut PhysicsConstraintComponent) {
        let Some(owner) = self.component_owner(id).filter(|_| joint.enabled) else {
            return self.untie(id, joint);
        };
        let names = [joint.actor1, joint.actor2];
        if let Some(tie) = &joint.tie {
            let is_gone = [Some(tie.held), tie.holder].into_iter().flatten().any(|actor| !self.is_alive(actor));
            if tie.names != names || is_gone {
                joint.enabled &= !is_gone;
                self.untie(id, joint);
                return if joint.enabled { self.update_joint(id, joint) } else { self.touch(id) };
            }
        } else {
            match self.find_both(owner, names) {
                Ok((held, holder)) => joint.tie = Some(Tie { names, held, holder, joint: None }),
                Err(problem) => return self.complain(owner, joint, problem),
            }
        }
        let tie = joint.tie.as_ref().expect("it was just made");
        let (held, holder) = (tie.held, tie.holder);
        for other in [Some(held), holder].into_iter().flatten() {
            self.stay_together(other, owner);
        }
        let grips = [Some(held), holder].map(|actor| actor.and_then(|actor| self.grip(actor)));
        let bodies = grips.map(|grip| grip.map(|(_, body, _)| body));
        if !grips.iter().flatten().any(|(.., is_free)| *is_free) {
            let who = |actor: ActorId| format!("`{}`", self.actor_name(actor));
            let problem = match holder {
                Some(holder) => format!("physics moves neither {} nor {}", who(held), who(holder)),
                None => format!("physics does not move {}", who(held)),
            };
            return self.complain(owner, joint, format!("{problem}, which `simulate_physics` would change"));
        }
        let (Some(first), true) = (grips[0], holder.is_none() || grips[1].is_some()) else {
            let name = self.actor_name(if grips[0].is_none() { held } else { holder.unwrap_or(held) });
            return self.complain(owner, joint, format!("there is nothing solid about `{name}` that could be held"));
        };
        let grip = joint.grip.unwrap_or_else(|| self.new_grip(id, joint, first.0, grips[1].map(|(part, ..)| part)));
        if joint.grip.replace(grip).is_none() {
            self.touch(id);
        }
        let desc = joint.desc(&grip, self.joint_scale(id));
        let tie = joint.tie.as_mut().expect("it was just made");
        if let Some((known, between, before)) = &tie.joint {
            if *between == bodies && *before == desc && self.physics.has_joint(*known) {
                return;
            }
            self.physics.remove_joint(*known);
        }
        let new = self.physics.add_joint(bodies[1], first.1, &desc);
        tie.joint = Some((new, bodies, desc));
    }

    /// Holds two parts the way they are now.
    fn new_grip(
        &self,
        id: ComponentId,
        joint: &PhysicsConstraintComponent,
        held: ComponentId,
        holder: Option<ComponentId>,
    ) -> Grip {
        let place = self.component_transform(id);
        let seen_from = |body: Transform| {
            let back = body.rotation.inverse();
            (back * (place.translation - body.translation), back * place.rotation)
        };
        let holder = seen_from(holder.map(|part| self.component_transform(part)).unwrap_or_default());
        let held = self.component_transform(held);
        if !joint.is_line() {
            return (holder, seen_from(held), 0.0);
        }
        let offset = joint.offset * self.joint_scale(id);
        let end = held.translation + held.rotation * offset;
        (holder, (offset, Quat::IDENTITY), end.distance(place.translation))
    }

    /// A house can be put into a level in half its size, together with its
    /// joints. As a part of somebody, a joint does not care how large that is.
    fn joint_scale(&self, id: ComponentId) -> f32 {
        let is_root = self.component_owner(id).is_some_and(|owner| self.root_component(owner) == id);
        if is_root { self.component_transform(id).scale.max_element() } else { 1.0 }
    }

    /// Lets go of whoever is tied. If it holds somebody again later on, it will
    /// be the way they are then.
    fn untie(&mut self, id: ComponentId, joint: &mut PhysicsConstraintComponent) {
        if let Some((known, ..)) = joint.tie.take().and_then(|tie| tie.joint) {
            self.physics.remove_joint(known);
        }
        if joint.grip.take().is_some() {
            self.touch(id);
        }
    }

    /// Joints that are gone with their owners let go as well.
    pub(crate) fn forget_joint(&mut self, joint: &PhysicsConstraintComponent) {
        if let Some((known, ..)) = joint.tie.as_ref().and_then(|tie| tie.joint.as_ref()) {
            self.physics.remove_joint(*known);
        }
    }

    /// Breaks the joints that had to pull too hard.
    pub(crate) fn break_joints(&mut self) {
        let is_too_much = |id: &ComponentId| {
            let joint = self.component::<PhysicsConstraintComponent>(id.cast())?;
            let (known, ..) = joint.tie.as_ref()?.joint.as_ref()?;
            let most = joint.break_force * 100.0;
            (most > 0.0 && self.physics.joint_force(*known) > most).then_some(())
        };
        let all = self.component_kinds.all::<PhysicsConstraintComponent>();
        let broken: Vec<_> = all.filter(|id| is_too_much(id).is_some()).collect();
        for id in broken {
            let mut tied = Vec::new();
            self.with_joint(id, |world, joint| {
                tied.extend(joint.tie.iter().flat_map(|tie| [Some(tie.held), tie.holder]).flatten());
                joint.enabled = false;
                world.untie(id, joint);
                world.touch(id);
            });
            let Some(owner) = self.component_owner(id) else { continue };
            tied.retain(|actor| *actor != owner);
            for actor in [owner].into_iter().chain(tied) {
                self.with_actor(actor, |actor, ctx| actor.joint_broke(ctx, owner));
            }
        }
    }

    fn find_both(&self, owner: ActorId, [held, holder]: [Name; 2]) -> Result<(ActorId, Option<ActorId>), String> {
        let find = |name: Name| {
            self.find_beside(owner, name.as_str()).ok_or_else(|| {
                let names = self.actor_ids();
                let names = names.iter().map(|id| self.actor_name(*id));
                let guess = most_like(name.as_str(), names).map(|other| format!(", did you mean `{other}`?"));
                format!("there is no actor `{name}`{}", guess.unwrap_or_default())
            })
        };
        let held = match held.as_str() {
            "" if self.grip(owner).is_some() => owner,
            "" => return Err("it does not know whom to hold, `actor1` is empty".to_owned()),
            _ => find(held)?,
        };
        let holder = if holder.as_str().is_empty() { None } else { Some(find(holder)?) };
        if holder == Some(held) {
            return Err(format!("it cannot tie `{}` to itself", self.actor_name(held)));
        }
        Ok((held, holder))
    }

    fn complain(&self, owner: ActorId, joint: &mut PhysicsConstraintComponent, problem: String) {
        if joint.complaint != problem {
            ferrum_core::warn!("the joint of `{}` holds nothing: {problem}", self.actor_name(owner));
            joint.complaint = problem;
        }
    }

    /// The part of an actor that others can hold on to, and whether physics
    /// moves it. Whatever is moved comes first.
    fn grip(&self, actor: ActorId) -> Option<(ComponentId, BodyId, bool)> {
        let parts = self.components_of(actor).iter().filter_map(|id| Some((*id, self.components.get(*id)?.body?)));
        let solid = parts.filter(|(_, (_, kind))| !matches!(kind, BodyKind::Trigger));
        let mut solid = solid.map(|(id, (body, kind))| (id, body, matches!(kind, BodyKind::Dynamic { .. })));
        let first = solid.next()?;
        if first.2 { Some(first) } else { Some(solid.find(|(.., is_free)| *is_free).unwrap_or(first)) }
    }

    /// Finds an actor by its name, first in the inset that somebody belongs to,
    /// then in those around it.
    pub fn find_beside(&self, actor: ActorId, name: &str) -> Option<ActorId> {
        let mut around = self.actor_name(actor);
        while let Some((place, _)) = around.rsplit_once('/') {
            if let Some(found) = self.find_actor(&format!("{place}/{name}")) {
                return Some(found);
            }
            around = place;
        }
        self.find_actor(name)
    }

    /// How far a joint is from where it began: the angle of a hinge or how much a
    /// ball leans in degrees, the way of a slider or the length of a rope or a
    /// spring in cm. `None` if it holds nobody.
    pub fn joint_position(&self, id: ComponentId) -> Option<f32> {
        let joint = self.component::<PhysicsConstraintComponent>(id.cast())?;
        let place = |actor: Option<ActorId>| {
            let part = actor.and_then(|actor| self.grip(actor)).map(|(part, ..)| self.component_transform(part));
            part.map_or((Vec3::ZERO, Quat::IDENTITY), |place| (place.translation, place.rotation))
        };
        let (tie, grip) = (joint.tie.as_ref()?, joint.grip.as_ref()?);
        let position = joint.desc(grip, self.joint_scale(id)).position(place(tie.holder), place(Some(tie.held)));
        Some(if joint.turns() { position.to_degrees() } else { position })
    }

    /// Where a rope or a spring begins and ends, and how long it is.
    pub fn joint_line(&self, id: ComponentId) -> Option<([Vec3; 2], f32)> {
        let joint = self.component::<PhysicsConstraintComponent>(id.cast())?;
        let owner = self.component_owner(id).filter(|_| joint.enabled && joint.is_line())?;
        let (held, holder) = match &joint.tie {
            Some(tie) => (tie.held, tie.holder),
            None => self.find_both(owner, [joint.actor1, joint.actor2]).ok()?,
        };
        let place = |actor: ActorId| match self.grip(actor) {
            Some((part, ..)) => self.component_transform(part),
            None => self.actor_transform(actor),
        };
        let (held, scale) = (place(held), self.joint_scale(id));
        let end = held.translation + held.rotation * joint.offset * scale;
        let start = match (&joint.grip, holder) {
            (Some(((point, _), ..)), Some(holder)) => {
                let holder = place(holder);
                holder.translation + holder.rotation * *point
            }
            (Some(((point, _), ..)), None) => *point,
            (None, _) => self.component_transform(id).translation,
        };
        let first = joint.grip.map_or(start.distance(end), |(.., length)| length);
        Some(([start, end], joint.reach(first, scale)))
    }
}
