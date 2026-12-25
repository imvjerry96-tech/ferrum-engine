//! Finds ways through levels: the role Unreal's `NavigationSystem` plays.
//!
//! Nothing has to be prepared. The ground is looked at when somebody wants to
//! walk over it, a few metres at a time, by asking the collision world where a
//! body of that size could stand. Where something changes, it is looked at
//! again. So a way that is found here is one that a character can take.

mod avoid;
mod map;
mod search;
mod tile;

use ferrum_core::Vec3;
use ferrum_physics::PhysicsScene;

pub use avoid::{Neighbour, avoid};
use map::Map;
use search::MOST_SPOTS;

/// Somebody who walks: an upright capsule, and what it can climb.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walker {
    pub radius: f32,
    /// From the middle to the feet.
    pub half_height: f32,
    pub step_height: f32,
    /// Steepest slope that can be walked on, in degrees.
    pub slope: f32,
    /// How deep it jumps down if that is shorter.
    pub drop: f32,
}

impl Default for Walker {
    fn default() -> Self {
        Self { radius: 42.0, half_height: 96.0, step_height: 45.0, slope: 44.765, drop: 200.0 }
    }
}

/// Somebody who stands around. It is better to walk around them than to wait
/// until they go away.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bystander {
    /// Somewhere between the feet and the head.
    pub point: Vec3,
    pub radius: f32,
}

/// A way from one place to another.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    /// Where the feet go, from corner to corner. The first one is where the
    /// walker is, and there are at least two.
    pub points: Vec<Vec3>,
    /// Whether it leads all the way. If not, it ends as near as possible.
    pub is_whole: bool,
    /// Somebody stands in the way, and there is no other one.
    pub is_crowded: bool,
}

impl Path {
    pub fn length(&self) -> f32 {
        self.points.windows(2).map(|pair| pair[0].distance(pair[1])).sum()
    }

    pub fn end(&self) -> Option<Vec3> {
        self.points.last().copied()
    }
}

/// A place that somebody can walk to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Where the feet are.
    pub point: Vec3,
    /// How far it is to walk there.
    pub distance: f32,
}

/// Everything that is known about where one can walk. Belongs to one scene.
#[derive(Default)]
pub struct Paths {
    /// One for each kind of walker.
    maps: Vec<(Walker, Map)>,
}

impl Paths {
    /// The shortest way between two places. They may be some way above the
    /// ground, like the middle of a body or something that floats. There is
    /// none if nobody could stand at the beginning.
    pub fn find(&mut self, scene: &mut PhysicsScene, walker: &Walker, from: Vec3, to: Vec3) -> Option<Path> {
        self.find_around(scene, walker, from, to, &[])
    }

    /// The same, but not through others if that can be helped. Whoever stands
    /// at the goal does not count.
    pub fn find_around(
        &mut self,
        scene: &mut PhysicsScene,
        walker: &Walker,
        from: Vec3,
        to: Vec3,
        others: &[Bystander],
    ) -> Option<Path> {
        self.map(scene, walker).find(scene, from, to, others)
    }

    /// All places that are at most so far away to walk, the nearest ones first.
    pub fn around(&mut self, scene: &mut PhysicsScene, walker: &Walker, from: Vec3, reach: f32) -> Vec<Place> {
        self.map(scene, walker).around(scene, from, reach, MOST_SPOTS)
    }

    /// Up to `most` places that somebody can walk to, no matter how far they
    /// are. Takes its time.
    pub fn everywhere(&mut self, scene: &mut PhysicsScene, walker: &Walker, from: Vec3, most: usize) -> Vec<Place> {
        self.map(scene, walker).around(scene, from, f32::INFINITY, most)
    }

    /// Looks at the ground around some places, so that nobody has to wait for
    /// that later.
    pub fn prepare(&mut self, scene: &mut PhysicsScene, walker: &Walker, places: &[Vec3], reach: f32) {
        self.map(scene, walker).prepare(scene, places, reach);
    }

    /// Whether somebody can walk straight ahead from one place to another.
    pub fn is_straight(&mut self, scene: &mut PhysicsScene, walker: &Walker, from: Vec3, to: Vec3) -> bool {
        self.map(scene, walker).is_straight(scene, from, to)
    }

    /// Where one could stand near some place.
    pub fn nearest(&mut self, scene: &mut PhysicsScene, walker: &Walker, to: Vec3) -> Option<Vec3> {
        self.map(scene, walker).nearest(scene, to)
    }

    /// How much there was to do so far, counted in places that were looked at.
    pub fn work(&self) -> u64 {
        self.maps.iter().map(|(_, map)| map.work).sum()
    }

    fn map(&mut self, scene: &mut PhysicsScene, walker: &Walker) -> &mut Map {
        let known = self.maps.iter().position(|(other, _)| other == walker);
        let index = known.unwrap_or_else(|| {
            self.maps.push((*walker, Map::new(walker)));
            self.maps.len() - 1
        });
        let map = &mut self.maps[index].1;
        map.begin(scene.moment());
        map
    }
}
