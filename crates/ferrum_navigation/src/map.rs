//! What is known about the ground so far, tile by tile.

use std::collections::HashMap;

use ferrum_core::{IVec2, Vec2, Vec3, ivec2};
use ferrum_physics::{Figure, Landing, PhysicsScene, threads};
use rayon::prelude::*;

use crate::{
    Walker,
    search::Crowd,
    tile::{AROUND, SIDE, Spot, Tile},
};

/// Everything is forgotten when there are more tiles than this. One takes about
/// 40 kB.
const MOST_TILES: usize = 4096;
/// So many tiles are looked at ahead of time. It takes a few milliseconds of
/// one thread for each.
const MOST_AHEAD: usize = 256;
/// Looking at a tile takes about as long as visiting so many spots.
const TILE_WORK: u64 = 2000;
/// A place that somebody wants to get to can float so high above the ground.
const HIGH: f32 = 500.0;
/// Around a place where nobody can stand, so many fields are looked at.
const NEAR: i32 = 4;

/// A spot in one of the tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Node {
    pub slot: u32,
    pub spot: u32,
}

/// What the current search has found out about a spot.
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    pub search: u32,
    pub cost: f32,
    pub from: Node,
    /// Down from a ledge.
    pub is_drop: bool,
}

pub struct Slot {
    pub place: IVec2,
    pub tile: Tile,
    pub marks: Vec<Mark>,
    /// The last search that made sure that it is up to date.
    checked: u32,
}

pub struct Map {
    pub walker: Walker,
    /// Of a field, in cm.
    pub size: f32,
    pub slots: Vec<Slot>,
    pub search: u32,
    pub crowd: Crowd,
    /// How many spots have been visited, see [`Paths::work`].
    ///
    /// [`Paths::work`]: crate::Paths::work
    pub work: u64,
    tiles: HashMap<IVec2, u32>,
    moment: u64,
}

/// A step from one spot to another.
#[derive(Clone, Copy, Debug)]
pub struct Link {
    pub to: Node,
    pub way: f32,
    pub is_drop: bool,
}

impl Map {
    pub fn new(walker: &Walker) -> Self {
        // Between two fields beside each other there is never room for a wall.
        let size = (walker.radius * 0.7).max(1.0);
        let (crowd, tiles) = (Crowd::default(), HashMap::new());
        Self { walker: *walker, size, slots: Vec::new(), search: 0, crowd, work: 0, tiles, moment: 0 }
    }

    /// Before every question.
    pub fn begin(&mut self, moment: u64) {
        self.moment = moment;
        self.search += 1;
        self.crowd = Crowd::default();
        if self.slots.len() > MOST_TILES {
            self.slots.clear();
            self.tiles.clear();
        }
    }

    pub fn spot(&self, node: Node) -> &Spot {
        &self.slots[node.slot as usize].tile.spots[node.spot as usize]
    }

    pub fn field_of(&self, node: Node) -> IVec2 {
        let field = i32::from(self.spot(node).field);
        self.slots[node.slot as usize].place * SIDE + ivec2(field % SIDE, field / SIDE)
    }

    /// Where the feet are.
    pub fn point(&self, node: Node) -> Vec3 {
        let spot = self.spot(node);
        let middle = (self.field_of(node).as_vec2() + 0.5) * self.size;
        (middle + spot.offset(self.size)).extend(spot.height)
    }

    /// The tile at some place as it is now.
    fn slot(&mut self, scene: &PhysicsScene, place: IVec2) -> u32 {
        if let Some(slot) = self.tiles.get(&place)
            && self.slots[*slot as usize].checked == self.search
        {
            return *slot;
        }
        if self.is_known(scene, place) {
            let slot = self.tiles[&place];
            self.slots[slot as usize].checked = self.search;
            return slot;
        }
        // Whoever gets here needs what is around as well.
        let around = (-1..=1).flat_map(|y| (-1..=1).map(move |x| place + ivec2(x, y)));
        let wanted = around.filter(|place| !self.is_known(scene, *place)).collect();
        self.look(scene, wanted);
        self.tiles[&place]
    }

    /// Finds out about the tiles around some places before anybody needs them.
    /// When there are too many, the nearest ones have to do.
    pub fn prepare(&mut self, scene: &PhysicsScene, places: &[Vec3], reach: f32) {
        let side = SIDE as f32 * self.size;
        let mut distances: HashMap<IVec2, f32> = HashMap::new();
        for place in places {
            let place = place.truncate();
            let [low, high] = [place - reach, place + reach].map(|corner| (corner / side).floor().as_ivec2());
            for tile in (low.y..=high.y).flat_map(|y| (low.x..=high.x).map(move |x| ivec2(x, y))) {
                let distance = place.distance((tile.as_vec2() + 0.5) * side);
                let nearest = distances.entry(tile).or_insert(distance);
                *nearest = nearest.min(distance);
            }
        }
        let mut wanted: Vec<_> = distances.into_iter().filter(|(tile, _)| !self.is_known(scene, *tile)).collect();
        wanted.sort_by(|(a, near), (b, far)| near.total_cmp(far).then(a.to_array().cmp(&b.to_array())));
        wanted.truncate(MOST_AHEAD);
        self.look(scene, wanted.into_iter().map(|(tile, _)| tile).collect());
    }

    fn look(&mut self, scene: &PhysicsScene, wanted: Vec<IVec2>) {
        let (walker, size, moment) = (self.walker, self.size, self.moment);
        let look = |place: &IVec2| Tile::look(scene, moment, &walker, size, *place);
        let tiles: Vec<_> = match threads() {
            Some(threads) => threads.install(|| wanted.par_iter().map(look).collect()),
            None => wanted.iter().map(look).collect(),
        };
        self.work += wanted.len() as u64 * TILE_WORK;
        for (place, tile) in wanted.into_iter().zip(tiles) {
            let unmarked = Mark { search: 0, cost: 0.0, from: Node { slot: 0, spot: 0 }, is_drop: false };
            let marks = vec![unmarked; tile.spots.len()];
            let slot = Slot { place, tile, marks, checked: self.search };
            match self.tiles.get(&place) {
                Some(known) => self.slots[*known as usize] = slot,
                None => {
                    self.tiles.insert(place, self.slots.len() as u32);
                    self.slots.push(slot);
                }
            }
        }
    }

    fn is_known(&self, scene: &PhysicsScene, place: IVec2) -> bool {
        let Some(slot) = self.tiles.get(&place).map(|slot| &self.slots[*slot as usize]) else { return false };
        let margin = Vec2::splat(self.walker.radius + self.size * 2.0);
        let low = (place * SIDE).as_vec2() * self.size;
        let high = low + SIDE as f32 * self.size;
        slot.checked == self.search || !scene.has_changed(low - margin, high + margin, slot.tile.moment)
    }

    /// Everything in a field, the highest spot first.
    pub fn nodes(&mut self, scene: &PhysicsScene, field: IVec2) -> impl Iterator<Item = Node> + use<> {
        let slot = self.slot(scene, field.div_euclid(IVec2::splat(SIDE)));
        self.nodes_in(slot, field)
    }

    fn nodes_in(&self, slot: u32, field: IVec2) -> impl Iterator<Item = Node> + use<> {
        let spots = self.slots[slot as usize].tile.spots_of(field.rem_euclid(IVec2::splat(SIDE)));
        spots.map(move |spot| Node { slot, spot: spot as u32 })
    }

    /// The spot in a field that somebody gets to who comes from beside it.
    pub fn beside(&mut self, scene: &PhysicsScene, from: Node, field: IVec2, way: f32) -> Option<Node> {
        let spot = *self.spot(from);
        let place = field.div_euclid(IVec2::splat(SIDE));
        // Mostly it is in the same tile.
        let slot = if self.slots[from.slot as usize].place == place { from.slot } else { self.slot(scene, place) };
        let climb = |map: &Self, node: &Node| (map.spot(*node).height - spot.height).abs();
        let level = self.nodes_in(slot, field).filter(|node| spot.leads_to(self.spot(*node), &self.walker, way));
        level.min_by(|a, b| climb(self, a).total_cmp(&climb(self, b)))
    }

    /// Where one can go from a spot.
    pub fn links(&mut self, scene: &PhysicsScene, from: Node, links: &mut Vec<Link>) {
        links.clear();
        let field = self.field_of(from);
        let here = self.point(from);
        let mut is_open = [false; 4];
        for (index, direction) in AROUND.into_iter().enumerate() {
            // There has to be room on one side of a slanting step.
            if index >= 4 && !is_open[index - 4] && !is_open[(index - 3) % 4] {
                continue;
            }
            let way = if index < 4 { self.size } else { self.size * std::f32::consts::SQRT_2 };
            match self.beside(scene, from, field + direction, way) {
                Some(to) => {
                    if index < 4 {
                        is_open[index] = true;
                    }
                    links.push(Link { to, way: self.point(to).distance(here), is_drop: false });
                }
                None if index < 4 && self.walker.drop > self.walker.step_height => {
                    links.extend(self.ledge(scene, from, field, direction));
                }
                None => {}
            }
        }
    }

    /// The way down where the ground ends in some direction.
    fn ledge(&mut self, scene: &PhysicsScene, from: Node, field: IVec2, direction: IVec2) -> Option<Link> {
        let here = self.point(from);
        let deepest = here.z - self.walker.drop;
        // Beside the edge itself nobody can stand.
        for steps in 1..=4 {
            let below: Vec<_> = self.nodes(scene, field + direction * steps).collect();
            let height = |node: &Node| self.spot(*node).height;
            let Some(to) = below.into_iter().find(|node| height(node) <= here.z + self.walker.step_height) else {
                continue;
            };
            let there = self.point(to);
            if there.z < deepest || there.z >= here.z - self.walker.step_height {
                return None;
            }
            // Over the edge, and then down.
            let Walker { radius, half_height, step_height, .. } = self.walker;
            let figure = Figure::new(radius * 0.95, half_height * 0.95);
            let top = Vec3::Z * (half_height + step_height * 0.5);
            let side = Vec3::splat(radius + self.size);
            let (low, high) = (here.min(there) - side, here.max(there) + top * 2.0 + side);
            let around = scene.surroundings(low, high);
            for step in 0..=steps * 2 {
                let over = here.lerp(there.with_z(here.z), step as f32 / (steps * 2) as f32) + top;
                let is_last = step == steps * 2;
                let deep = if is_last { over.z - there.z } else { step_height };
                match around.land(&figure, over, deep) {
                    Landing::Stuck => return None,
                    Landing::Touches { height, .. } if is_last && height - half_height > there.z + step_height => {
                        return None;
                    }
                    _ => {}
                }
            }
            let way = here.distance(there.with_z(here.z)) + (here.z - there.z) * 2.0;
            return Some(Link { to, way, is_drop: true });
        }
        None
    }

    /// The best spot for somebody who is at a place, or wants to be there.
    pub fn node_near(&mut self, scene: &PhysicsScene, place: Vec3) -> Option<Node> {
        let middle = (place.truncate() / self.size).floor().as_ivec2();
        let mut best: Option<(f32, Node)> = None;
        for ring in 0..=NEAR {
            // What is farther away in the plane cannot be better any more.
            if best.is_some_and(|(distance, _)| distance < (ring as f32 - 0.5) * self.size) {
                break;
            }
            for y in -ring..=ring {
                let step = if y.abs() == ring { 1 } else { (ring * 2).max(1) };
                for x in (-ring..=ring).step_by(step as usize) {
                    for node in self.nodes(scene, middle + ivec2(x, y)) {
                        let point = self.point(node);
                        let below = place.z - point.z;
                        if below < -self.walker.step_height || below > HIGH {
                            continue;
                        }
                        let distance = point.truncate().distance(place.truncate()) + below.abs() * 0.3;
                        if best.is_none_or(|(other, _)| distance < other) {
                            best = Some((distance, node));
                        }
                    }
                }
            }
        }
        best.map(|(_, node)| node)
    }
}
