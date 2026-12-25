//! The shortest way over the map: A*, with all detours pulled straight.
//! Hart, Nilsson and Raphael, "A Formal Basis for the Heuristic Determination
//! of Minimum Cost Paths" (1968).

use std::{cmp::Reverse, collections::BinaryHeap};

use ferrum_core::{IVec2, Vec2, Vec3};
use ferrum_physics::PhysicsScene;

use crate::{
    Bystander, Path, Place,
    map::{Link, Map, Mark, Node},
};

/// A search gives up after so many spots.
pub const MOST_SPOTS: usize = 30_000;
/// Going along a wall is so much longer than it is.
const WALL: f32 = 1.5;
/// So is pushing things away, instead of going around them.
const PUSHING: f32 = 12.0;

/// And so is pushing through between others.
const CROWDED: f32 = 10.0;

/// Those who stand around during a search.
#[derive(Default)]
pub struct Crowd {
    all: Vec<Bystander>,
    low: Vec2,
    high: Vec2,
}

impl Crowd {
    /// The radius of each is so large that the feet of the walker have to stay
    /// outside.
    fn new(all: Vec<Bystander>) -> Self {
        let side = |other: &Bystander| Vec2::splat(other.radius);
        let low = all.iter().map(|other| other.point.truncate() - side(other)).reduce(Vec2::min);
        let high = all.iter().map(|other| other.point.truncate() + side(other)).reduce(Vec2::max);
        Self { all, low: low.unwrap_or_default(), high: high.unwrap_or_default() }
    }

    fn is_at(&self, feet: Vec3) -> bool {
        let place = feet.truncate();
        if self.all.is_empty() || place.cmplt(self.low).any() || place.cmpgt(self.high).any() {
            return false;
        }
        self.all.iter().any(|other| is_at(other, feet))
    }
}

/// Whether somebody stands there, on the same floor.
fn is_at(other: &Bystander, feet: Vec3) -> bool {
    let to = other.point - feet;
    to.truncate().length_squared() < other.radius * other.radius && to.z > -100.0 && to.z < 250.0
}

/// Orders spots by what a way over them costs. Costs are never negative, so
/// their bits are in the same order.
type Queue = BinaryHeap<Reverse<(u32, Node)>>;

impl Map {
    pub fn find(&mut self, scene: &PhysicsScene, from: Vec3, to: Vec3, others: &[Bystander]) -> Option<Path> {
        let start = self.node_near(scene, from)?;
        let goal = self.node_near(scene, to);
        let target = goal.map_or(to, |goal| self.point(goal));
        // Half a field more, because lines go past the middle of a field.
        let side = self.walker.radius + self.size * 0.5;
        let others = others.iter().map(|other| Bystander { radius: other.radius + side, ..*other });
        self.crowd = Crowd::new(others.filter(|other| !is_at(other, target)).collect());
        let (end, is_whole) = self.explore(scene, start, goal, target);

        // Back to where it began.
        let mut nodes = vec![(end, false)];
        let mut node = end;
        while node != start {
            let mark = self.mark(node);
            nodes.last_mut().expect("it has the end").1 = mark.is_drop;
            node = mark.from;
            nodes.push((node, false));
        }
        nodes.reverse();
        // Whoever is among them already has to get out in any case.
        let is_among_others = |(node, _): &(Node, bool)| self.crowd.is_at(self.point(*node));
        let is_crowded = nodes.iter().skip_while(|spot| is_among_others(spot)).any(is_among_others);
        let mut points = self.straighten(scene, &nodes);
        if points.len() == 1 {
            points.push(points[0]);
        }
        points[0] = from.truncate().extend(points[0].z);
        let last = points.len() - 1;
        let is_there = is_whole && !self.spot(end).is_tight;
        if is_there && points[last].truncate().distance(to.truncate()) < self.size {
            points[last] = to.truncate().extend(points[last].z);
        }
        Some(Path { points, is_whole, is_crowded })
    }

    /// Looks for the goal, and returns it or the nearest spot to it.
    fn explore(&mut self, scene: &PhysicsScene, start: Node, goal: Option<Node>, target: Vec3) -> (Node, bool) {
        let left = |map: &Self, node: Node| map.point(node).distance(target);
        let mut nearest = (left(self, start), start);
        let mut queue = Queue::new();
        queue.push(Reverse((nearest.0.to_bits(), start)));
        self.set_mark(start, Mark { search: self.search, cost: 0.0, from: start, is_drop: false });
        let mut links = Vec::new();
        for _ in 0..MOST_SPOTS {
            let Some(Reverse((total, node))) = queue.pop() else { break };
            self.work += 1;
            if goal == Some(node) {
                return (node, true);
            }
            let cost = self.mark(node).cost;
            let distance = left(self, node);
            if f32::from_bits(total) > cost + distance + 0.01 {
                // A better way to it was found in the meantime.
                continue;
            }
            if distance < nearest.0 {
                nearest = (distance, node);
            }
            let effort = self.effort(node);
            self.links(scene, node, &mut links);
            for &Link { to, way, is_drop } in &links {
                let cost = cost + way * effort;
                let mark = self.mark(to);
                if mark.search != self.search || cost < mark.cost {
                    self.set_mark(to, Mark { search: self.search, cost, from: node, is_drop });
                    queue.push(Reverse(((cost + left(self, to)).to_bits(), to)));
                }
            }
        }
        (nearest.1, false)
    }

    pub fn around(&mut self, scene: &PhysicsScene, from: Vec3, reach: f32, most: usize) -> Vec<Place> {
        let Some(start) = self.node_near(scene, from) else { return Vec::new() };
        let mut places = Vec::new();
        let mut queue = Queue::new();
        queue.push(Reverse((0, start)));
        self.set_mark(start, Mark { search: self.search, cost: 0.0, from: start, is_drop: false });
        let mut links = Vec::new();
        while let Some(Reverse((distance, node))) = queue.pop() {
            self.work += 1;
            let distance = f32::from_bits(distance);
            if distance > self.mark(node).cost {
                continue;
            }
            if !self.spot(node).is_loose {
                places.push(Place { point: self.point(node), distance });
            }
            if places.len() >= most {
                break;
            }
            self.links(scene, node, &mut links);
            for &Link { to, way, is_drop } in &links {
                let cost = distance + way;
                let mark = self.mark(to);
                if cost <= reach && (mark.search != self.search || cost < mark.cost) {
                    self.set_mark(to, Mark { search: self.search, cost, from: node, is_drop });
                    queue.push(Reverse((cost.to_bits(), to)));
                }
            }
        }
        places
    }

    pub fn is_straight(&mut self, scene: &PhysicsScene, from: Vec3, to: Vec3) -> bool {
        let (Some(start), Some(end)) = (self.node_near(scene, from), self.node_near(scene, to)) else { return false };
        // The nearest spot may be on this side of an edge.
        let is_there = self.point(end).truncate().distance(to.truncate()) < self.size;
        is_there && self.goes_straight(scene, start, end)
    }

    pub fn nearest(&mut self, scene: &PhysicsScene, to: Vec3) -> Option<Vec3> {
        self.node_near(scene, to).map(|node| self.point(node))
    }

    /// How much longer than it is a step from here seems.
    fn effort(&self, node: Node) -> f32 {
        let spot = self.spot(node);
        match () {
            () if spot.is_loose => PUSHING,
            () if self.crowd.is_at(self.point(node)) => CROWDED,
            () if spot.is_tight => WALL,
            () => 1.0,
        }
    }

    fn mark(&self, node: Node) -> Mark {
        self.slots[node.slot as usize].marks[node.spot as usize]
    }

    fn set_mark(&mut self, node: Node, mark: Mark) {
        self.slots[node.slot as usize].marks[node.spot as usize] = mark;
    }

    /// Only the corners of a way. Every spot comes with whether one drops down
    /// to it.
    fn straighten(&mut self, scene: &PhysicsScene, nodes: &[(Node, bool)]) -> Vec<Vec3> {
        let mut points = vec![self.point(nodes[0].0)];
        let mut at = 0;
        while at + 1 < nodes.len() {
            if nodes[at + 1].1 {
                at += 1;
                points.push(self.point(nodes[at].0));
                continue;
            }
            let end =
                nodes[at + 1..].iter().position(|(_, is_drop)| *is_drop).map_or(nodes.len(), |drop| at + 1 + drop);
            // Reaches twice as far each time, and then halves what is unclear.
            let mut good = at + 1;
            let mut bad = end;
            let mut step = 2;
            while at + step < end {
                if !self.goes_straight(scene, nodes[at].0, nodes[at + step].0) {
                    bad = at + step;
                    break;
                }
                good = at + step;
                step *= 2;
            }
            while good + 1 < bad {
                let middle = (good + bad) / 2;
                if self.goes_straight(scene, nodes[at].0, nodes[middle].0) {
                    good = middle;
                } else {
                    bad = middle;
                }
            }
            at = good;
            points.push(self.point(nodes[at].0));
        }
        points
    }

    /// Whether a straight line leads from one spot to another without touching
    /// anything.
    fn goes_straight(&mut self, scene: &PhysicsScene, from: Node, to: Node) -> bool {
        let start = self.point(from).truncate();
        let way = self.point(to).truncate() - start;
        let goal = self.field_of(to);
        let mut field = self.field_of(from);
        let mut node = from;
        let step = way.signum().as_ivec2();
        // How far along the line the next field begins, in both directions.
        let each = self.size / way.abs().max(Vec2::splat(1.0e-6));
        let edge = (field + step.max(IVec2::ZERO)).as_vec2() * self.size;
        let mut next = Vec2::new(
            if way.x == 0.0 { f32::INFINITY } else { (edge.x - start.x) / way.x },
            if way.y == 0.0 { f32::INFINITY } else { (edge.y - start.y) / way.y },
        );
        let direction = way.normalize_or_zero();
        while field != goal {
            if next.min_element() > 1.0 + 1.0e-3 {
                return false;
            }
            if next.x < next.y {
                field.x += step.x;
                next.x += each.x;
            } else {
                field.y += step.y;
                next.y += each.y;
            }
            let Some(there) = self.beside(scene, node, field, self.size) else { return false };
            node = there;
            let spot = self.spot(node);
            if spot.is_loose || self.crowd.is_at(self.point(node)) {
                return false;
            }
            // Beside a wall it has to be the very spot.
            if spot.is_tight && field != goal {
                let aside = (self.point(node).truncate() - start).perp_dot(direction).abs();
                if aside > self.size * self.spot(node).leeway() {
                    return false;
                }
            }
        }
        node == to
    }
}
