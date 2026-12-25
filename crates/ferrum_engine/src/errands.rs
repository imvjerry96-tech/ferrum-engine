//! Characters that walk somewhere on their own: they look for a way, follow it,
//! step aside for others, and look again when something gets in the way. The
//! role of Unreal's path following.

use std::collections::BTreeMap;

use ferrum_core::{Rotator, Vec2, Vec3};
use ferrum_navigation::{Bystander, Neighbour, Path, Paths, Place, Walker, avoid};
use ferrum_physics::Passer;

use crate::{
    ActorId, World,
    components::{Capsule, CharacterMovement},
};

/// How much searching is done in a frame, counted in places that are looked at.
/// It is not measured in time, so that a game goes the same way everywhere.
const MOST_WORK: u64 = 20_000;
/// Seconds between two searches for the same character.
const PAUSE: f64 = 0.25;
/// For so many seconds somebody pushes on before doing something about it.
const PATIENCE: f32 = 0.6;
/// After so many attempts it gives up, or much later if those who are in its
/// way are on their way as well.
const MOST_TRIES: u32 = 5;
const MOST_TRIES_IN_A_QUEUE: u32 = 20;
/// How close one has to come to a place, and how close to somebody.
const AT_PLACE: f32 = 12.0;
const AT_ACTOR: f32 = 150.0;
/// Whoever is stuck behind others so close to the goal is there as well.
const CROWD: f32 = 600.0;
/// Whoever stands around is walked around up to so far away.
const FAR: f32 = 2000.0;
/// Only so many of the others are avoided, the nearest ones.
const MOST_NEIGHBOURS: usize = 10;
/// Whoever is slower than this stands around, in cm/s.
const STANDING: f32 = 30.0;
/// How fast a character can get slower, in cm/s².
const BRAKES: f32 = 1500.0;
/// Seconds without any ground below until that is hopeless.
const LONG_FALL: f32 = 4.0;
/// The ground around characters is known so far from the beginning.
const KNOWN: f32 = 2000.0;

/// Where a character is going.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    Place(Vec3),
    Actor(ActorId),
}

impl From<Vec3> for Goal {
    fn from(place: Vec3) -> Self {
        Self::Place(place)
    }
}

impl From<ActorId> for Goal {
    fn from(actor: ActorId) -> Self {
        Self::Actor(actor)
    }
}

#[derive(Default)]
pub(crate) struct Errands {
    paths: Paths,
    is_prepared: bool,
    /// Those of actors that are asleep wait until they wake up.
    all: BTreeMap<ActorId, Errand>,
    /// Who got there, and who did not.
    news: Vec<(ActorId, bool)>,
    /// To which place somebody has come last.
    came_to: BTreeMap<ActorId, Vec3>,
    /// How much was searched before this frame.
    work: u64,
    /// For how many frames somebody has waited for a search at most: in the
    /// last frame, and so far in this one.
    longest: (u32, u32),
}

#[derive(Clone, Debug)]
struct Errand {
    goal: Goal,
    /// How much of the way may be left at the end.
    reach: f32,
    /// Goes on when the other one does.
    follows: bool,
    /// Close enough for the moment.
    rests: bool,
    path: Path,
    /// The corner that is walked to.
    next: usize,
    /// When the way was looked for, and where the goal was then.
    looked: Option<(f64, Vec3)>,
    /// What the scene was like then.
    moment: u64,
    /// For how many frames it has waited for a search.
    waits: u32,
    /// What it did in the last frame.
    step: Vec3,
    /// How much of the way is left.
    left: f32,
    /// For how many seconds something has held it up.
    held_up: f32,
    /// The least that was left of the way, and for how many seconds it has not
    /// become less.
    closest: (f32, f32),
    tries: u32,
    /// The least that was left of the way when it got stuck.
    stuck: f32,
    /// Goes aside for some seconds, to get around whatever is not on the map.
    detour: Option<(Vec3, f32)>,
}

/// What a character has to do in a frame.
#[derive(Default)]
pub(crate) struct Step {
    /// Which way to go, and how fast: the length is 1 for as fast as it can.
    pub way: Vec3,
    /// To whom it should turn, because it has got there.
    pub face: Option<ActorId>,
}

/// What the movement of a character knows about it.
pub(crate) struct Gait {
    pub walker: Walker,
    pub max_speed: f32,
    pub velocity: Vec3,
    pub dt: f32,
}

impl World {
    /// Sends a character to a place or to somebody else. It walks there by
    /// itself, and is told by [`arrived`] or [`gave_up`] when that is over.
    /// `reach` is how many centimetres of the way may be left.
    ///
    /// [`arrived`]: crate::Actor::arrived
    /// [`gave_up`]: crate::Actor::gave_up
    pub fn walk_to(&mut self, actor: ActorId, goal: impl Into<Goal>, reach: Option<f32>) {
        self.send_off(actor, goal.into(), reach, false);
    }

    /// Lets a character stay close to somebody else until it is told to stop.
    pub fn follow(&mut self, actor: ActorId, other: ActorId, distance: f32) {
        self.send_off(actor, other.into(), Some(distance), true);
    }

    pub fn stop_walking(&mut self, actor: ActorId) {
        self.errands.all.remove(&actor);
        self.errands.came_to.remove(&actor);
    }

    /// Whether a character is on its way somewhere.
    pub fn is_walking(&self, actor: ActorId) -> bool {
        self.errands.all.get(&actor).is_some_and(|errand| !errand.rests)
    }

    /// Everybody who is on their way: where they go, how much of the way may be
    /// left, and whether they follow.
    pub(crate) fn errands(&self) -> impl Iterator<Item = (ActorId, Goal, f32, bool)> {
        self.errands.all.iter().map(|(actor, errand)| (*actor, errand.goal, errand.reach, errand.follows))
    }

    /// To which place somebody has come last.
    pub(crate) fn came_to(&self) -> impl Iterator<Item = (ActorId, Vec3)> {
        self.errands.came_to.iter().map(|(actor, place)| (*actor, *place))
    }

    /// Only these are on their way from now on.
    pub(crate) fn restore_errands(
        &mut self,
        errands: Vec<(ActorId, Goal, f32, bool)>,
        came_to: BTreeMap<ActorId, Vec3>,
    ) {
        self.errands.all.clear();
        self.errands.news.clear();
        for (actor, goal, reach, follows) in errands {
            if self.actors.get(actor).is_some() {
                self.send_off(actor, goal, Some(reach), follows);
            }
        }
        self.errands.came_to = came_to;
    }

    fn send_off(&mut self, actor: ActorId, goal: Goal, reach: Option<f32>, follows: bool) {
        // Only the host decides where somebody goes.
        if self.is_barred(actor) {
            return;
        }
        let usual = if matches!(goal, Goal::Actor(_)) { AT_ACTOR } else { AT_PLACE };
        let reach = reach.unwrap_or(usual).max(AT_PLACE);
        if let Some(errand) = self.errands.all.get_mut(&actor)
            && (errand.goal, errand.follows) == (goal, follows)
        {
            // Some say the same thing in every frame.
            errand.reach = reach;
            return;
        }
        let errand = Errand {
            goal,
            reach,
            follows,
            rests: false,
            path: Path::default(),
            next: 0,
            looked: None,
            moment: 0,
            waits: 0,
            step: Vec3::ZERO,
            left: f32::INFINITY,
            held_up: 0.0,
            closest: (f32::INFINITY, 0.0),
            tries: 0,
            stuck: f32::INFINITY,
            detour: None,
        };
        self.errands.came_to.remove(&actor);
        self.errands.all.insert(actor, errand);
    }

    /// The size of a character, and what it can climb.
    fn walker(&self, actor: ActorId) -> Walker {
        let capsule = self.find_component::<Capsule>(actor).and_then(|id| self.component(id));
        let movement = self.find_component::<CharacterMovement>(actor).and_then(|id| self.component(id));
        match (capsule, movement) {
            (Some(capsule), Some(movement)) => movement.walker(capsule.radius, capsule.half_height),
            _ => Walker::default(),
        }
    }

    /// The way that a character would take to some place. `None` if it stands
    /// nowhere, for example because it falls.
    pub fn find_path(&mut self, actor: ActorId, to: Vec3) -> Option<Path> {
        let (walker, from) = (self.walker(actor), self.actor_transform(actor).translation);
        self.errands.paths.find(&mut self.physics, &walker, from, to)
    }

    /// Everywhere a character can go within so many centimetres.
    pub fn places_around(&mut self, actor: ActorId, reach: f32) -> Vec<Place> {
        let (walker, from) = (self.walker(actor), self.actor_transform(actor).translation);
        self.errands.paths.around(&mut self.physics, &walker, from, reach)
    }

    /// Up to `most` places where a character can go at all, the nearest ones
    /// first. Takes too long for a game that is running.
    pub fn places_everywhere(&mut self, actor: ActorId, most: usize) -> Vec<Place> {
        let (walker, from) = (self.walker(actor), self.actor_transform(actor).translation);
        self.errands.paths.everywhere(&mut self.physics, &walker, from, most)
    }

    /// Some place where a character can go within so many centimetres.
    pub fn random_place(&mut self, actor: ActorId, reach: f32) -> Option<Vec3> {
        let places = self.places_around(actor, reach);
        // The nearest ones are hardly worth the way.
        let first = places.partition_point(|place| place.distance < reach * 0.2);
        let places = if first < places.len() { &places[first..] } else { &places[..] };
        let index = (self.random() * places.len() as f32) as usize;
        places.get(index).map(|place| place.point)
    }

    /// Where to run from something at some place, within so many centimetres. It
    /// may have a home, and a distance that it never goes away from there.
    pub fn place_away_from(
        &mut self,
        actor: ActorId,
        danger: Vec3,
        reach: f32,
        home: Option<(Vec3, f32)>,
    ) -> Option<Vec3> {
        let mut places = self.places_around(actor, reach);
        places.retain(|place| home.is_none_or(|(home, most)| place.point.distance(home) <= most));
        let worth = |place: &Place| {
            let distance = place.point.distance(danger);
            // It should not be there first.
            let is_late = distance < place.distance * 0.9;
            distance - place.distance * 0.2 - if is_late { reach * 4.0 } else { 0.0 }
        };
        places.iter().max_by(|a, b| worth(a).total_cmp(&worth(b))).map(|place| place.point)
    }

    /// Whether nothing stands between the eyes of an actor and another one.
    /// The other one has to be within an angle in front of it, in degrees from
    /// side to side.
    pub fn sees(&self, actor: ActorId, other: ActorId, angle: f32) -> bool {
        if !self.is_alive(actor) || !self.is_alive(other) {
            return false;
        }
        let half_height = |id| {
            let capsule = self.find_component::<Capsule>(id).and_then(|id| self.component(id));
            capsule.map_or(0.0, |capsule| capsule.half_height)
        };
        let from = self.actor_transform(actor);
        let eyes = from.translation + Vec3::Z * half_height(actor) * 0.75;
        let middle = self.actor_transform(other).translation;
        let ahead = (from.rotation * Vec3::X).truncate().normalize_or_zero();
        let aside = ahead.angle_to((middle - eyes).truncate().normalize_or(ahead)).abs().to_degrees();
        if aside > angle * 0.5 {
            return false;
        }
        let head = middle + Vec3::Z * half_height(other) * 0.75;
        [middle, head].into_iter().any(|point| {
            let hit = self.physics.line_trace(eyes, point, Some(actor.to_bits()));
            hit.is_none_or(|hit| hit.owner == other.to_bits())
        })
    }

    /// At the end of the first frame, when everything is there: finds out where
    /// characters can walk around the places where they begin. Later on this
    /// would hold up the game for a moment.
    pub(crate) fn prepare_errands(&mut self) {
        // Only the host decides where somebody goes.
        if std::mem::replace(&mut self.errands.is_prepared, true) || self.is_guest() {
            return;
        }
        self.physics.take_stock();
        let players = self.pawns();
        let mut kinds: Vec<(Walker, Vec<Vec3>)> = Vec::new();
        for actor in self.actor_ids() {
            let is_character = self.find_component::<Capsule>(actor).is_some()
                && self.find_component::<CharacterMovement>(actor).is_some();
            if !is_character || self.is_asleep(actor) || players.contains(&actor) {
                continue;
            }
            let (walker, place) = (self.walker(actor), self.actor_transform(actor).translation);
            match kinds.iter_mut().find(|(other, _)| *other == walker) {
                Some((_, places)) => places.push(place),
                None => kinds.push((walker, vec![place])),
            }
        }
        for (walker, places) in kinds {
            self.errands.paths.prepare(&mut self.physics, &walker, &places, KNOWN);
        }
    }

    /// At the beginning of a frame.
    pub(crate) fn begin_errands(&mut self) {
        self.errands.work = self.errands.paths.work();
        self.errands.longest = (self.errands.longest.1, 0);
        if self.frame().is_multiple_of(256) {
            let actors = &self.actors;
            self.errands.all.retain(|actor, _| actors.get(*actor).is_some());
            self.errands.came_to.retain(|actor, _| actors.get(*actor).is_some());
        }
    }

    /// Who has got to the end of the way since this was asked last.
    pub(crate) fn take_errand_news(&mut self) -> Vec<(ActorId, bool)> {
        std::mem::take(&mut self.errands.news)
    }

    /// What a character has to do in this frame to get where it wants to be.
    pub(crate) fn next_step(&mut self, actor: ActorId, gait: &Gait) -> Step {
        let Some(mut errand) = self.errands.all.remove(&actor) else { return Step::default() };
        if self.is_replaying() {
            // This has happened already.
            let way = self.go_on_with(&mut errand.clone(), actor, gait);
            self.errands.all.insert(actor, errand);
            return Step { way: way.unwrap_or_default(), face: None };
        }
        let was_resting = errand.rests;
        let result = self.go_on_with(&mut errand, actor, gait);
        let is_there = errand.rests && !was_resting;
        let face = match errand.goal {
            Goal::Actor(other) if is_there => Some(other),
            _ => None,
        };
        let way = match result {
            Ok(way) => {
                errand.step = way;
                self.errands.all.insert(actor, errand);
                way
            }
            Err(has_arrived) => {
                if let (true, Goal::Place(place)) = (has_arrived, errand.goal) {
                    self.errands.came_to.insert(actor, place);
                }
                self.errands.news.push((actor, has_arrived));
                Vec3::ZERO
            }
        };
        Step { way, face }
    }

    /// `Err` when it is over: whether it has arrived.
    fn go_on_with(&mut self, errand: &mut Errand, actor: ActorId, gait: &Gait) -> Result<Vec3, bool> {
        let Gait { ref walker, max_speed, velocity, dt } = *gait;
        let place = self.actor_transform(actor).translation;
        let feet = place - Vec3::Z * walker.half_height;
        let (goal, goal_speed) = match errand.goal {
            Goal::Place(place) => (place, 0.0),
            Goal::Actor(other) if self.is_alive(other) => {
                (self.actor_transform(other).translation, self.actor_velocity(other).truncate().length())
            }
            Goal::Actor(_) => return Err(false),
        };
        let mut near = self.others_near(actor, max_speed * 0.7 + walker.radius * 2.0);
        if let Goal::Actor(other) = errand.goal
            && let Some(index) = near.iter().position(|near| near.owner == other.to_bits())
        {
            // Closer than touching is not possible.
            errand.reach = errand.reach.max(walker.radius + near[index].radius + 10.0);
            if near[index].velocity.length() < STANDING {
                // There is no need to get past somebody who is the goal.
                near.remove(index);
            }
        }
        if errand.is_out_of_date(self, walker, feet, goal, &near) {
            self.look_for_way(errand, actor, walker, goal);
        }
        errand.pass_corners(feet, walker);
        let Some(corner) = errand.path.points.get(errand.next).copied() else {
            // There is no ground below, or no time to look for a way yet.
            errand.held_up += dt;
            return if errand.held_up > LONG_FALL && !errand.follows { Err(false) } else { Ok(Vec3::ZERO) };
        };

        let left = errand.still_to_go(feet);
        errand.left = left;
        let is_whole = errand.path.is_whole;
        let enough = match () {
            // As near as possible.
            () if !is_whole => AT_PLACE * 2.0,
            // Beside somebody who walks as well there is no need to stop.
            () if errand.follows && goal_speed > STANDING => errand.reach * 0.6,
            () if errand.rests => errand.reach * 1.25 + 30.0,
            () => errand.reach,
        };
        errand.rests = left <= enough && (corner.z - feet.z).abs() < walker.half_height.max(errand.reach);
        if errand.rests {
            errand.held_up = 0.0;
            if !errand.follows {
                return Err(is_whole || self.is_close(errand, feet, goal));
            }
            // Makes room for those who come along.
            near.retain(|other| other.velocity.length() > STANDING);
            return Ok(self.get_past(actor, gait, left, Vec3::ZERO, &near));
        }

        let ahead = (corner - feet).with_z(0.0).normalize_or_zero();
        // Where others have come together it is enough to stand beside them.
        if let Goal::Place(goal) = errand.goal
            && is_whole
            && left < CROWD
            && near.iter().any(|other| self.is_there_already(other, goal, place, ahead, walker))
        {
            return Err(true);
        }

        // Something that is not on the map may be in the way.
        let wanted = errand.step.length();
        let is_held_up = velocity.dot(errand.step) < wanted * wanted * max_speed * 0.2;
        errand.held_up = if is_held_up { errand.held_up + dt } else { (errand.held_up - dt * 2.0).max(0.0) };
        // Dancing around others leads nowhere either.
        let (closest, seconds) = &mut errand.closest;
        *seconds += dt;
        if left < *closest - 20.0 || left > *closest + 200.0 || errand.follows || goal_speed > STANDING {
            (*closest, *seconds) = (left, 0.0);
        }
        if left < errand.stuck - 100.0 {
            errand.tries = 0;
        }
        if errand.held_up > PATIENCE || errand.closest.1 > PATIENCE * 4.0 {
            errand.held_up = 0.0;
            errand.closest.1 = 0.0;
            errand.looked = None;
            errand.tries += 1;
            errand.stuck = errand.stuck.min(left);
            let is_near = |other: &&Passer| other.position.distance(place) < walker.radius + other.radius + 40.0;
            let others: Vec<_> = near.iter().filter(is_near).collect();
            if !errand.follows {
                if is_whole && left < CROWD && self.is_crowded(place, goal, walker, &others) {
                    return Err(true);
                }
                let is_in_a_queue = others.iter().any(|other| self.is_walking(ActorId::from_bits(other.owner)));
                if errand.tries > if is_in_a_queue { MOST_TRIES_IN_A_QUEUE } else { MOST_TRIES } {
                    return Err(false);
                }
            }
            if others.is_empty() {
                // Now to one side, next time to the other one.
                let side = if errand.tries.is_multiple_of(2) { -80.0 } else { 80.0 };
                let aside = [side, -side].map(|side| Rotator::from_yaw(side).to_quat() * ahead);
                let aside = aside.into_iter().find(|aside| self.can_step(walker, feet, *aside * 150.0));
                errand.detour = aside.map(|aside| (aside, 0.35));
            }
        }
        if let Some((aside, time)) = &mut errand.detour {
            *time -= dt;
            if *time > 0.0 {
                return Ok(*aside * 0.7);
            }
            errand.detour = None;
        }

        let mut pace = errand.pace(feet, max_speed);
        if errand.follows && is_whole {
            // As fast as the other one, and a little faster to catch up.
            pace = pace.min((goal_speed + (left - errand.reach * 0.9) * 2.5).max(0.0) / max_speed.max(1.0));
        }
        Ok(self.get_past(actor, gait, left, ahead * pace, &near))
    }

    /// Changes a step so that nobody else is run into.
    fn get_past(&mut self, actor: ActorId, gait: &Gait, left: f32, step: Vec3, near: &[Passer]) -> Vec3 {
        let Gait { ref walker, max_speed, velocity, .. } = *gait;
        let place = self.actor_transform(actor).translation;
        let neighbour = |other: &Passer| {
            let offset = other.position - place;
            let id = ActorId::from_bits(other.owner);
            // Whoever is closer to the goal goes first. Those who are not on
            // their way do not get out of it.
            let share = match self.errands.all.get(&id) {
                Some(errand) if !errand.rests => {
                    if (errand.left, id) < (left, actor) {
                        0.85
                    } else {
                        0.15
                    }
                }
                _ => 1.0,
            };
            let room = walker.radius + other.radius + 4.0;
            let velocity = other.velocity.truncate();
            let is_on_level = offset.z.abs() < walker.half_height * 2.0;
            is_on_level.then_some(Neighbour { offset: offset.truncate(), velocity, room, share })
        };
        let mut others: Vec<_> = near.iter().filter_map(neighbour).collect();
        others.sort_by(|a, b| a.offset.length_squared().total_cmp(&b.offset.length_squared()));
        others.truncate(MOST_NEIGHBOURS);
        let wanted = step.truncate() * max_speed;
        let best = avoid(velocity.truncate(), wanted, max_speed, &others);
        if best == wanted {
            return step;
        }
        // Walls stop it anyway, but there may be an edge.
        let aside = best.extend(0.0) / max_speed;
        let above = place + aside.normalize_or_zero() * walker.radius * 1.5;
        let below = above - Vec3::Z * (walker.half_height + walker.step_height + 10.0);
        if self.physics.line_trace(above, below, Some(actor.to_bits())).is_some() {
            return aside;
        }
        let ahead = step.normalize_or_zero();
        ahead * aside.dot(ahead).max(0.0)
    }

    /// Looks for the way, if there is time for that in this frame.
    fn look_for_way(&mut self, errand: &mut Errand, actor: ActorId, walker: &Walker, goal: Vec3) {
        // Whoever has waited longest comes first.
        let is_its_turn = errand.waits * 2 >= self.errands.longest.0;
        if !is_its_turn || self.errands.paths.work() - self.errands.work > MOST_WORK {
            errand.waits += 1;
            self.errands.longest.1 = self.errands.longest.1.max(errand.waits);
            return;
        }
        errand.waits = 0;
        errand.moment = self.physics.moment();
        errand.looked = Some((self.time(), goal));
        let place = self.actor_transform(actor).translation;
        let others = self.others_near(actor, FAR);
        let others = others.iter().filter(|other| self.stands_around(other));
        let others: Vec<_> = others.map(|other| Bystander { point: other.position, radius: other.radius }).collect();
        // Whoever is in the air keeps the old way until it has landed.
        if let Some(path) = self.errands.paths.find_around(&mut self.physics, walker, place, goal, &others) {
            (errand.path, errand.next) = (path, 1);
        }
    }

    /// Other characters, and how fast they go or would like to go.
    fn others_near(&self, actor: ActorId, reach: f32) -> Vec<Passer> {
        let mut near = self.physics.passers(self.actor_transform(actor).translation, reach, actor.to_bits());
        for other in &mut near {
            let id = ActorId::from_bits(other.owner);
            // Somebody at the controls may be blocked by this very character.
            if !self.is_walking(id)
                && let Some(movement) = self.find_component::<CharacterMovement>(id).and_then(|id| self.component(id))
                && movement.wanted_velocity().length_squared() > other.velocity.length_squared()
            {
                other.velocity = movement.wanted_velocity();
            }
        }
        near
    }

    /// Whether somebody will not go away soon. Those who wait in a queue do not
    /// count.
    fn stands_around(&self, other: &Passer) -> bool {
        other.velocity.length() < STANDING && !self.is_walking(ActorId::from_bits(other.owner))
    }

    /// Whether somebody stands right in front who wanted to go to the same place.
    fn is_there_already(&self, other: &Passer, goal: Vec3, place: Vec3, ahead: Vec3, walker: &Walker) -> bool {
        let to = other.position - place;
        let is_touching = to.length() < walker.radius + other.radius + 20.0;
        let came_to = self.errands.came_to.get(&ActorId::from_bits(other.owner));
        is_touching
            && to.dot(ahead) > 0.0
            && self.stands_around(other)
            && came_to.is_some_and(|place| place.distance(goal) < AT_ACTOR)
    }

    /// Whether others stand in the way who have got to the goal first, or who
    /// have stopped behind those.
    fn is_crowded(&self, place: Vec3, goal: Vec3, walker: &Walker, others: &[&Passer]) -> bool {
        let from_goal = |point: Vec3| (point - goal).truncate().length();
        let left = from_goal(place);
        let is_in_front = |other: &&Passer| self.stands_around(other) && from_goal(other.position) < left;
        !others.is_empty() && left < walker.radius * 1.5 || others.iter().any(is_in_front)
    }

    fn can_step(&mut self, walker: &Walker, feet: Vec3, step: Vec3) -> bool {
        self.errands.paths.is_straight(&mut self.physics, walker, feet, feet + step)
    }

    /// Whether something that nobody can stand in is close enough, like a house.
    fn is_close(&self, errand: &Errand, feet: Vec3, goal: Vec3) -> bool {
        let Goal::Actor(other) = errand.goal else {
            return (goal - feet).truncate().length() <= errand.reach && (goal - feet).z.abs() < 300.0;
        };
        let place = self.actor_transform(other);
        let (low, high) = self.actor_bounds(other).unwrap_or_default();
        let nearest = place.transform_point(place.inverse_transform_point(feet).clamp(low, high));
        (nearest - feet).truncate().length() <= errand.reach
    }
}

impl Errand {
    /// Whether the way has to be looked for once more.
    fn is_out_of_date(&self, world: &World, walker: &Walker, feet: Vec3, goal: Vec3, near: &[Passer]) -> bool {
        let Some((looked, goal_then)) = self.looked else { return true };
        let since = world.time() - looked;
        if since < PAUSE {
            // The time may have been set back.
            return since < 0.0;
        }
        let moved = goal.distance(goal_then);
        if self.path.points.is_empty()
            || moved > 40.0_f32.max(goal.distance(feet) * 0.12)
            || !self.path.is_whole && since > 2.0
        {
            return true;
        }
        let is_in_the_way =
            |other: &Passer| world.stands_around(other) && self.is_in_the_way(other, walker, feet, goal);
        if (!self.path.is_crowded || since > 1.0) && near.iter().any(is_in_the_way) {
            return true;
        }
        let ahead = &self.path.points[self.next.min(self.path.points.len())..];
        let (low, high) = ahead.iter().fold((feet, feet), |(low, high), point| (low.min(*point), high.max(*point)));
        let margin = Vec2::splat(100.0);
        world.physics.has_changed(low.truncate() - margin, high.truncate() + margin, self.moment)
    }

    /// Whether the way leads through somebody else.
    fn is_in_the_way(&self, other: &Passer, walker: &Walker, feet: Vec3, goal: Vec3) -> bool {
        let room = walker.radius + other.radius;
        let middle = other.position.truncate();
        // Of those who stand at the goal nobody can get past.
        if middle.distance(goal.truncate()) < room + walker.radius {
            return false;
        }
        let ahead = self.path.points.get(self.next..).unwrap_or_default();
        let corners = std::iter::once(feet).chain(ahead.iter().copied()).take(4).collect::<Vec<_>>();
        corners.windows(2).any(|pair| {
            let (from, way) = (pair[0].truncate(), (pair[1] - pair[0]).truncate());
            let share = ((middle - from).dot(way) / way.length_squared().max(1.0)).clamp(0.0, 1.0);
            let height = pair[0].z + (pair[1].z - pair[0].z) * share + walker.half_height;
            (from + way * share).distance(middle) < room - 4.0 && (height - other.position.z).abs() < 150.0
        })
    }

    /// Takes the next corner once it is close enough to the last one.
    fn pass_corners(&mut self, feet: Vec3, walker: &Walker) {
        // The last one is where it wants to be.
        while self.next + 1 < self.path.points.len() {
            let (before, corner) = (self.path.points[self.next - 1], self.path.points[self.next]);
            let left = (corner - feet).truncate();
            let is_past = left.dot((corner - before).truncate()) <= 0.0;
            let is_close = left.length() < walker.radius * if is_past { 2.0 } else { 0.35 };
            if !is_close || (corner.z - feet.z).abs() > walker.half_height {
                break;
            }
            self.next += 1;
        }
    }

    /// How far it is to the end of the way.
    fn still_to_go(&self, feet: Vec3) -> f32 {
        let Some(ahead) = self.path.points.get(self.next..).filter(|ahead| !ahead.is_empty()) else { return 0.0 };
        let corners: f32 = ahead.windows(2).map(|pair| pair[0].distance(pair[1])).sum();
        (ahead[0] - feet).truncate().length() + corners
    }

    /// Slower before a sharp corner, and before the end.
    fn pace(&self, feet: Vec3, speed: f32) -> f32 {
        let ahead = &self.path.points[self.next..];
        let distance = (ahead[0] - feet).truncate().length();
        let there = match ahead {
            [corner, after, ..] => {
                let (now, then) = ((*corner - feet).truncate(), (*after - *corner).truncate());
                let bend = 1.0 - now.normalize_or_zero().dot(then.normalize_or_zero());
                speed * (1.0 - bend * 0.6).max(0.35)
            }
            // Where it may stop anywhere there is no need to be careful.
            _ if self.reach > AT_PLACE * 4.0 => speed,
            _ => 0.0,
        };
        let most = (there * there + 2.0 * BRAKES * distance).sqrt();
        (most / speed.max(1.0)).clamp(0.12, 1.0)
    }
}
