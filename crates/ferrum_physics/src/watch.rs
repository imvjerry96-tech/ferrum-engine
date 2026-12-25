//! Remembers where the world changed, for those who keep what they found out
//! about it. Costs nothing until somebody asks for the first time.

use std::collections::HashMap;

use ferrum_core::{IVec2, Vec2, Vec3, ivec2};
use rapier3d::prelude::*;

use crate::{PhysicsScene, walks_around};

/// Changes are kept for squares of this size, in cm.
const SQUARE: f32 = 200.0;
/// What covers more squares than this counts as being everywhere.
const MOST_SQUARES: i64 = 16_384;
/// Nobody has to know about things that moved by less than this.
const TOLERANCE: f32 = 10.0;
/// For so many steps a thing has to keep still until it stands.
const CALM: u32 = 10;
/// The first steps make even a pile of crates about so fast, in cm/s, before
/// it rests. Where nothing else is known, whatever is slower than this stands.
const SLOW: f32 = 50.0;
/// The same for turning, in radians per second.
const SLOW_TURN: f32 = 0.5;

/// The two corners of the box around something.
type Corners = (Vec3, Vec3);

#[derive(Default)]
pub(crate) struct Watch {
    is_on: bool,
    /// Counts the changes.
    now: u64,
    everywhere: u64,
    squares: HashMap<IVec2, u64>,
    movable: HashMap<RigidBodyHandle, Rest>,
}

/// How something that could move is doing.
struct Rest {
    /// The box in which it has been standing, if it has.
    stands: Option<Corners>,
    place: Pose,
    still: u32,
}

impl Watch {
    fn mark(&mut self, (low, high): Corners) {
        self.now += 1;
        let (from, to) = (square_of(low.truncate()), square_of(high.truncate()));
        let count = (to - from + IVec2::ONE).as_i64vec2();
        if count.x * count.y > MOST_SQUARES {
            self.everywhere = self.now;
            return;
        }
        for y in from.y..=to.y {
            self.squares.extend((from.x..=to.x).map(|x| (ivec2(x, y), self.now)));
        }
    }
}

fn square_of(place: Vec2) -> IVec2 {
    (place / SQUARE).floor().as_ivec2()
}

impl PhysicsScene {
    /// This moment, for asking [`has_changed`](Self::has_changed) later on.
    pub fn moment(&mut self) -> u64 {
        if !self.watch.is_on {
            self.watch.is_on = true;
            self.watch.now = 1;
            let bodies: Vec<_> = self.world.bodies.iter().map(|(handle, _)| handle).collect();
            bodies.into_iter().for_each(|handle| self.watch_body(handle));
            self.take_stock();
        }
        self.watch.now
    }

    /// Relies on everything to stay where it is that hardly moves right now. At
    /// the beginning of a level nobody has to wait until it has come to rest.
    pub fn take_stock(&mut self) {
        let unclear = self.watch.movable.iter().filter(|(_, rest)| rest.stands.is_none());
        let slow: Vec<_> = unclear.map(|(handle, _)| *handle).filter(|handle| self.stands_by_itself(*handle)).collect();
        for handle in slow {
            let Some(corners) = self.corners_of(handle) else { continue };
            if let Some(rest) = self.watch.movable.get_mut(&handle) {
                rest.stands = Some(corners);
            }
            self.watch.mark(corners);
        }
    }

    /// Whether something that stands still has come, gone or found another
    /// place between two corners since then.
    pub fn has_changed(&self, low: Vec2, high: Vec2, since: u64) -> bool {
        let watch = &self.watch;
        if watch.now <= since || watch.everywhere > since {
            return watch.everywhere > since;
        }
        let (from, to) = (square_of(low), square_of(high));
        let mut squares = (from.y..=to.y).flat_map(|y| (from.x..=to.x).map(move |x| ivec2(x, y)));
        squares.any(|square| watch.squares.get(&square).is_some_and(|change| *change > since))
    }

    /// Whether it can be relied on to be there in a moment.
    pub(crate) fn stands(&self, handle: RigidBodyHandle) -> bool {
        match self.watch.movable.get(&handle) {
            Some(rest) => rest.stands.is_some(),
            None => self.stands_by_itself(handle),
        }
    }

    fn stands_by_itself(&self, handle: RigidBodyHandle) -> bool {
        let Some(body) = self.world.bodies.get(handle).filter(|body| !walks_around(body)) else { return false };
        body.is_fixed() || body.is_sleeping() || (body.linvel().length() < SLOW && body.angvel().length() < SLOW_TURN)
    }

    fn corners_of(&self, handle: RigidBodyHandle) -> Option<Corners> {
        let body = self.world.bodies.get(handle)?;
        let solid = body.colliders().iter().filter_map(|id| self.world.colliders.get(*id)).filter(|c| !c.is_sensor());
        let boxes = solid.map(|collider| collider.compute_aabb());
        boxes.map(|part| (part.mins, part.maxs)).reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
    }

    /// Something has just been added.
    pub(crate) fn watch_body(&mut self, handle: RigidBodyHandle) {
        let Some(body) = self.world.bodies.get(handle).filter(|body| self.watch.is_on && !walks_around(body)) else {
            return;
        };
        if !body.is_fixed() {
            let rest = Rest { stands: None, place: *body.position(), still: 0 };
            self.watch.movable.insert(handle, rest);
        } else if let Some(corners) = self.corners_of(handle) {
            self.watch.mark(corners);
        }
    }

    /// Something is about to be removed.
    pub(crate) fn unwatch_body(&mut self, handle: RigidBodyHandle) {
        if !self.watch.is_on {
            return;
        }
        let corners = match self.watch.movable.remove(&handle) {
            Some(rest) => rest.stands,
            None => self.world.bodies.get(handle).filter(|body| body.is_fixed()).and(self.corners_of(handle)),
        };
        if let Some(corners) = corners {
            self.watch.mark(corners);
        }
    }

    /// After a step: finds out who has started to move, and who has stopped.
    pub(crate) fn watch_movements(&mut self) {
        if !self.watch.is_on {
            return;
        }
        let mut movable = std::mem::take(&mut self.watch.movable);
        for (handle, rest) in &mut movable {
            let Some(body) = self.world.bodies.get(*handle) else { continue };
            let place = *body.position();
            let is_still = body.is_sleeping() || place == rest.place;
            if is_still && rest.stands.is_some() {
                continue;
            }
            rest.place = place;
            rest.still = if is_still { rest.still + 1 } else { 0 };
            let Some(now) = self.corners_of(*handle) else { continue };
            match rest.stands {
                Some(before) => {
                    let way = (now.0 - before.0).abs().max((now.1 - before.1).abs());
                    if way.max_element() > TOLERANCE {
                        rest.stands = None;
                        self.watch.mark(before);
                    }
                }
                None if body.is_sleeping() || (rest.still >= CALM && !body.is_dynamic()) => {
                    rest.stands = Some(now);
                    self.watch.mark(now);
                }
                None => {}
            }
        }
        self.watch.movable = movable;
    }
}
