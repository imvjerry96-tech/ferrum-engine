//! Trees and grass that grow by a few rules.
//!
//! Every branch is a bent line that gets thinner. Where branches go is found by
//! letting them grow towards light, or for firs by a fixed pattern.

use std::f32::consts::TAU;

use ferrum_core::{Quat, Vec2, Vec3, vec2, vec3};
use serde::Deserialize;

use crate::{
    Geometry, Point,
    formula::{hash, unit},
    model::noise3,
    shapes::on_sphere,
};

/// The outline that the ends of all branches form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
pub enum Crown {
    /// Oaks and apple trees.
    #[default]
    Ball,
    /// Poplars and cypresses.
    Column,
    /// Stone pines and acacias.
    Umbrella,
    /// Firs, with one straight trunk and branches in rings around it.
    Cone,
}

/// Lengths are in cm.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tree {
    pub height: f32,
    /// Of the trunk near the ground.
    pub radius: f32,
    pub seed: u32,
    pub crown: Crown,
    /// Share of the height below the first branch.
    pub bare: f32,
    /// Radius of the crown, compared to the height.
    pub spread: f32,
    /// Roughly how many ends its branches have.
    pub twigs: u32,
    /// How crooked trunk and branches are.
    pub crooked: f32,
    /// How much branches hang. Below 0 they reach up.
    pub droop: f32,
    /// On the whole tree. 0 for bare ones.
    pub leaves: u32,
    /// Length and width.
    pub leaf: (f32, f32),
    /// Name of the material of leaves.
    pub foliage: String,
    /// Leaves are thin and stand in two rows, as on firs.
    pub needles: bool,
}

impl Default for Tree {
    fn default() -> Self {
        Self {
            height: 900.0,
            radius: 22.0,
            seed: 0,
            crown: Crown::Ball,
            bare: 0.25,
            spread: 0.42,
            twigs: 1200,
            crooked: 0.4,
            droop: 0.0,
            leaves: 24_000,
            leaf: (17.0, 10.0),
            foliage: String::new(),
            needles: false,
        }
    }
}

/// Numbers that look random and come out the same every time.
struct Chance {
    seed: u32,
    count: i32,
}

impl Chance {
    /// From 0 to 1.
    fn one(&mut self) -> f32 {
        self.count += 1;
        unit(hash(self.count, 17, self.seed))
    }

    /// From -1 to 1.
    fn both(&mut self) -> f32 {
        self.one() * 2.0 - 1.0
    }

    fn vector(&mut self) -> Vec3 {
        vec3(self.both(), self.both(), self.both())
    }

    /// Evenly spread within a ball of radius 1.
    fn in_ball(&mut self) -> Vec3 {
        let (around, down) = (self.one(), (1.0 - 2.0 * self.one()).acos());
        on_sphere(around, down) * self.one().cbrt()
    }
}

/// A bent line with a thickness at every point.
#[derive(Clone, Default)]
struct Limb {
    points: Vec<Vec3>,
    radii: Vec<f32>,
}

impl Limb {
    /// Grows from a place into a direction. `bend` says how a direction changes
    /// from one piece to the next.
    fn grow(
        from: Vec3,
        direction: Vec3,
        length: f32,
        pieces: usize,
        radius: (f32, f32),
        mut bend: impl FnMut(Vec3, f32) -> Vec3,
    ) -> Self {
        let (mut at, mut direction) = (from, direction.normalize_or(Vec3::Z));
        let mut limb = Self { points: vec![at], radii: vec![radius.0] };
        for piece in 1..=pieces {
            let t = piece as f32 / pieces as f32;
            at += direction * length / pieces as f32;
            limb.points.push(at);
            limb.radii.push(radius.0 + (radius.1 - radius.0) * t);
            direction = bend(direction, t).normalize_or(direction);
        }
        limb
    }

    fn length(&self) -> f32 {
        self.points.windows(2).map(|ends| ends[0].distance(ends[1])).sum()
    }

    /// Place, direction and thickness at a share of its points.
    fn at(&self, t: f32) -> (Vec3, Vec3, f32) {
        let steps = self.points.len() - 1;
        let place = t.clamp(0.0, 1.0) * steps as f32;
        let i = (place as usize).min(steps - 1);
        let (f, along) = (place - i as f32, self.points[i + 1] - self.points[i]);
        let radius = self.radii[i] + (self.radii[i + 1] - self.radii[i]) * f;
        (self.points[i] + along * f, along.normalize_or(Vec3::Z), radius)
    }

    /// Leaves out points that hardly change its shape.
    fn simplified(self) -> Self {
        let mut out = Self { points: vec![self.points[0]], radii: vec![self.radii[0]] };
        let mut last = 0;
        for i in 1..self.points.len() {
            let is_end = i + 1 == self.points.len();
            let off = |k: usize| {
                let (a, b) = (self.points[last], self.points[(i + 1).min(self.points.len() - 1)]);
                let t = ((self.points[k] - a).dot(b - a) / (b - a).length_squared().max(1e-6)).clamp(0.0, 1.0);
                self.points[k].distance(a + (b - a) * t)
            };
            if is_end || (last + 1..=i).any(|k| off(k) > self.radii[k] * 0.5 + 0.25) {
                out.points.push(self.points[i]);
                out.radii.push(self.radii[i]);
                last = i;
            }
        }
        out
    }

    /// Adds its surface. `foot` widens the lower end like roots do.
    fn build(&self, out: &mut Geometry, sides: u32, foot: f32) {
        let count = self.points.len();
        let first = out.points.len() as u32;
        let (mut side, mut length) = (Vec3::X, 0.0);
        let around = (self.radii[0] * TAU / 100.0).round().max(1.0);
        for i in 0..count {
            let along = (self.points[(i + 1).min(count - 1)] - self.points[i.saturating_sub(1)]).normalize_or(Vec3::Z);
            side = (side - along * side.dot(along)).normalize_or(along.any_orthonormal_vector());
            let other = along.cross(side);
            if i > 0 {
                length += self.points[i].distance(self.points[i - 1]);
            }
            for k in 0..=sides {
                let (sin, cos) = (k as f32 / sides as f32 * TAU).sin_cos();
                let normal = side * cos + other * sin;
                // Ridges run down into the roots.
                let low = (1.0 - length / (self.radii[0] * 7.0)).max(0.0).powi(3) * foot;
                let ridge = 1.0 + low * (1.0 + 0.45 * (cos * 3.0 + sin * 2.0).sin());
                let uv = vec2(k as f32 / sides as f32 * around, length / 100.0);
                let position = self.points[i] + normal * self.radii[i] * ridge;
                out.points.push(Point { position, normal, uv, ..Default::default() });
            }
        }
        let columns = sides + 1;
        for i in 0..count as u32 - 1 {
            for k in 0..sides {
                let a = first + i * columns + k;
                out.triangle(a, a + 1, a + columns + 1);
                out.triangle(a, a + columns + 1, a + columns);
            }
        }
    }
}

/// What a tree is made of. Only thick wood stands in the way.
pub(crate) struct Grown {
    pub trunk: Geometry,
    pub branches: Geometry,
    pub leaves: Geometry,
}

/// Where a branch divides or bends while a tree grows.
struct Node {
    at: Vec3,
    parent: usize,
    children: Vec<usize>,
    /// Ends of branches further out.
    tips: u32,
}

impl Tree {
    pub(crate) fn grow(&self) -> Result<Grown, String> {
        for (what, value) in [("height", self.height), ("radius", self.radius), ("spread", self.spread)] {
            if value.is_nan() || value <= 0.0 {
                return Err(format!("{what} must be above 0, not {value}"));
            }
        }
        if self.leaves > 300_000 || self.twigs > 20_000 {
            return Err("a tree has up to 300000 leaves and 20000 twigs".to_owned());
        }
        let mut chance = Chance { seed: self.seed, count: 0 };
        // The first is the trunk; those with a flag carry leaves.
        let limbs = if self.crown == Crown::Cone { self.in_rings(&mut chance) } else { self.to_the_light(&mut chance) };
        let mut grown = Grown {
            trunk: Geometry::default(),
            branches: Geometry { passable: true, ..Default::default() },
            leaves: Geometry { passable: true, ..Default::default() },
        };
        for (i, (limb, _)) in limbs.iter().enumerate() {
            let radius = limb.radii[0];
            let sides = [(9.0, 14), (4.0, 9), (1.6, 6), (0.9, 4)].iter().find(|(r, _)| radius > *r).map_or(3, |s| s.1);
            // One would bump into boughs as thick as this.
            let solid = i == 0 || radius > 7.0;
            let out = if solid { &mut grown.trunk } else { &mut grown.branches };
            limb.clone().simplified().build(out, sides, if i == 0 { 0.35 } else { 0.0 });
        }
        if self.leaves > 0 {
            self.dress(&mut grown, &limbs, &mut chance);
        }
        Ok(grown)
    }

    /// Radius of the crown compared to its widest place, by height within it.
    fn outline(&self, h: f32) -> f32 {
        let round = |middle: f32, below: f32| {
            let off = if h < middle { (middle - h) / below } else { (h - middle) / (1.0 - middle) };
            (1.0 - off * off).max(0.0).sqrt()
        };
        match self.crown {
            Crown::Ball => round(0.42, 0.52),
            Crown::Column => round(0.35, 0.45).powf(0.8),
            Crown::Umbrella => round(0.35, 0.36),
            Crown::Cone => (1.0 - h).powf(0.9),
        }
    }

    /// Branches grow towards free places within the crown, after Adam Runions,
    /// Brendan Lane and Przemyslaw Prusinkiewicz, "Modeling Trees with a Space
    /// Colonization Algorithm" (2007).
    fn to_the_light(&self, chance: &mut Chance) -> Vec<(Limb, bool)> {
        let step = self.height / 70.0;
        let (low, wide) = (self.bare * self.height, self.spread * self.height);
        let near = self.room();
        // Twigs end this far before the place they grow to.
        let crown_height = self.height - low + near * 0.6;

        let mut places = Vec::new();
        let lumps = self.seed.wrapping_mul(31);
        while places.len() < self.twigs.max(1) as usize {
            let p = chance.in_ball();
            // More at the outside, where the light is.
            let p = p * p.length().powf(-0.35);
            let h = p.z * 0.5 + 0.5;
            // Crowns are lumpy, with room between their boughs.
            let lump = 0.82 + 0.36 * noise3(p.normalize_or(Vec3::Z) * 1.6 + 5.0, lumps);
            let out = p.truncate() / (1.0 - p.z * p.z).max(0.02).sqrt();
            let radius = self.outline(h) * wide * lump;
            places.push(out.extend(0.0) * radius + Vec3::Z * (low + h * crown_height * (0.9 + 0.1 * lump)));
        }
        // The trunk alone, up to where the crown gets going.
        let leader = if self.crown == Crown::Column { 0.8 } else { 0.22 };
        let node = |at: Vec3, parent: usize| Node { at, parent, children: Vec::new(), tips: 0 };
        let mut nodes = vec![node(Vec3::NEG_Z * self.height * 0.02, 0)];
        let mut direction = Vec3::Z + chance.vector().with_z(0.0) * self.crooked * 0.3;
        while nodes[nodes.len() - 1].at.z < low + crown_height * leader {
            let last = nodes.len() - 1;
            nodes.push(node(nodes[last].at + direction.normalize() * step, last));
            nodes[last].children.push(last + 1);
            direction = direction.normalize() + chance.vector() * self.crooked * 0.4 + Vec3::Z * 0.12;
        }
        let first = nodes.iter().position(|n| n.at.z >= low * 0.92).unwrap_or(0);
        // Every free place with the node next to it.
        let mut free: Vec<(Vec3, usize, f32)> = Vec::with_capacity(places.len());
        let closest = |p: Vec3, nodes: &[Node], from: usize| {
            let distances = nodes.iter().enumerate().skip(from).map(|(i, n)| (i, n.at.distance_squared(p)));
            distances.min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, f32::INFINITY))
        };
        for p in places {
            let (nearest, distance) = closest(p, &nodes, first);
            free.push((p, nearest, distance));
        }
        for _ in 0..400 {
            let mut pulls = vec![Vec3::ZERO; nodes.len()];
            free.iter().for_each(|(p, nearest, _)| pulls[*nearest] += (*p - nodes[*nearest].at).normalize_or_zero());
            let before = nodes.len();
            let mut stuck = vec![false; before];
            for (i, pull) in pulls.into_iter().enumerate().filter(|(_, pull)| *pull != Vec3::ZERO) {
                let bent =
                    pull.normalize_or_zero() + chance.vector() * self.crooked * 0.45 - Vec3::Z * self.droop * 0.4;
                let next = nodes[i].at + bent.normalize_or(Vec3::Z) * step;
                // Pulled to two sides at once, it would grow the same way forever.
                stuck[i] = nodes[i].children.iter().any(|child| nodes[*child].at.distance(next) < step * 0.6);
                if !stuck[i] {
                    let number = nodes.len();
                    nodes[i].children.push(number);
                    nodes.push(node(next, i));
                }
            }
            free.retain(|(_, nearest, _)| !stuck[*nearest]);
            for (p, nearest, distance) in &mut free {
                let (new, new_distance) = closest(*p, &nodes, before);
                if new_distance < *distance {
                    (*nearest, *distance) = (new, new_distance);
                }
            }
            free.retain(|(_, _, distance)| *distance > near * near);
            if free.is_empty() {
                break;
            }
        }
        self.limbs(nodes)
    }

    /// Follows the thickest branch at every fork, which gives long lines.
    fn limbs(&self, mut nodes: Vec<Node>) -> Vec<(Limb, bool)> {
        for i in (0..nodes.len()).rev() {
            nodes[i].tips = nodes[i].tips.max(1);
            let (parent, tips) = (nodes[i].parent, nodes[i].tips);
            if i > 0 {
                nodes[parent].tips += tips;
            }
        }
        for i in 0..nodes.len() {
            let mut children = std::mem::take(&mut nodes[i].children);
            children.sort_by_key(|child| std::cmp::Reverse(nodes[*child].tips));
            nodes[i].children = children;
        }
        for _ in 0..3 {
            let smooth = |i: usize| match nodes[i].children.first() {
                Some(next) if i > 0 => (nodes[nodes[i].parent].at + nodes[i].at * 2.0 + nodes[*next].at) / 4.0,
                _ => nodes[i].at,
            };
            let places: Vec<Vec3> = (0..nodes.len()).map(smooth).collect();
            nodes.iter_mut().zip(places).for_each(|(node, at)| node.at = at);
        }
        // Leonardo da Vinci noticed that all branches together are as thick as
        // the trunk. Here the exponent makes both ends come out right.
        let tip = 0.35;
        let power = (self.radius / tip).max(1.1).ln() / (nodes[0].tips as f32).max(2.0).ln();
        let radius = |tips: u32| tip * (tips as f32).powf(power);
        let mut limbs = Vec::new();
        let mut starts = vec![(0, None)];
        while let Some((first, from)) = starts.pop() {
            let mut limb = Limb::default();
            if let Some(from) = from {
                let from: usize = from;
                limb.points.push(nodes[from].at);
                limb.radii.push(radius(nodes[first].tips) * 1.15);
            }
            let mut at = first;
            loop {
                limb.points.push(nodes[at].at);
                limb.radii.push(radius(nodes[at].tips));
                let Some((next, others)) = nodes[at].children.split_first() else { break };
                starts.extend(others.iter().map(|other| (*other, Some(at))));
                at = *next;
            }
            if limb.points.len() > 1 {
                limbs.push((limb, true));
            }
        }
        limbs
    }

    /// A straight trunk with flat branches in loose rings.
    fn in_rings(&self, chance: &mut Chance) -> Vec<(Limb, bool)> {
        let wide = self.spread * self.height;
        let crooked = self.crooked;
        let trunk = Limb::grow(
            Vec3::NEG_Z * self.height * 0.02,
            Vec3::Z,
            self.height * 1.02,
            16,
            (self.radius, self.radius * 0.06),
            |d, _| d + chance.vector() * crooked * 0.08 + Vec3::Z * 0.4,
        );
        let mut limbs = vec![(trunk.clone(), false)];
        let boughs = (self.twigs / 18).clamp(8, 400);
        let start = chance.one() * TAU;
        for i in 0..boughs {
            // Closer together towards the top, five to a ring.
            let ring = ((i / 5) as f32 + 0.5 + chance.both() * 0.35) / (boughs.div_ceil(5)) as f32;
            let up = ring.powf(0.9).clamp(0.0, 1.0);
            let (from, along, thickness) = trunk.at((0.02 + self.bare + (0.97 - self.bare) * up) / 1.02);
            let turn = start + (i % 5) as f32 * TAU / 5.0 + (i / 5) as f32 * 2.4 + chance.both() * 0.3;
            let outwards = Quat::from_axis_angle(along, turn) * along.any_orthonormal_vector();
            let length = (self.outline(up) * wide * (0.8 + 0.3 * chance.one())).max(self.leaf.0);
            let rise = -0.35 + 1.1 * up + chance.both() * 0.12 - self.droop;
            let radius = (thickness * 0.4).min(length * 0.02).max(0.5);
            // First they hang, then their ends rise to the light.
            let bough = Limb::grow(from, outwards + Vec3::Z * rise, length, 7, (radius, 0.25), |d, t| {
                d + chance.vector() * crooked * 0.25 + Vec3::Z * (t - 0.35) * 0.28
            });
            let twigs = (4.0 + 18.0 * length / wide) as i32;
            for k in 0..twigs {
                let t = 0.16 + 0.84 * (k as f32 + 0.5) / twigs as f32;
                let (from, along, thickness) = bough.at(t);
                let side = along.cross(Vec3::Z).normalize_or(Vec3::X) * if k % 2 == 0 { 1.0 } else { -1.0 };
                let own = (length * 0.42 * (1.12 - t) * (0.8 + 0.4 * chance.one())).max(self.leaf.0 * 0.8);
                let direction = along * 0.75 + side - Vec3::Z * (0.12 + chance.one() * 0.2);
                let twig = Limb::grow(from, direction, own, 2, (thickness.min(0.6), 0.15), |d, _| {
                    d + along * 0.15 + chance.vector() * crooked * 0.3
                });
                limbs.push((twig, true));
            }
            limbs.push((bough, true));
        }
        // The tip of the trunk is a twig as well.
        let (from, along, thickness) = trunk.at(0.9);
        let tip = self.height * 0.1;
        limbs.push((Limb::grow(from, along, tip, 3, (thickness.min(0.8), 0.2), |d, _| d), true));
        limbs
    }

    /// Spreads leaves over all thin wood, on short shoots unless they are needles.
    fn dress(&self, grown: &mut Grown, limbs: &[(Limb, bool)], chance: &mut Chance) {
        const THIN: f32 = 1.4;
        let twigs: Vec<Limb> = limbs
            .iter()
            .filter(|(_, leaves)| *leaves)
            .filter_map(|(limb, _)| {
                let first = limb.radii.iter().position(|r| *r < THIN)?;
                let first = first.min(limb.points.len() - 2);
                Some(Limb { points: limb.points[first..].to_vec(), radii: limb.radii[first..].to_vec() })
            })
            .collect();
        let whole: f32 = twigs.iter().map(Limb::length).sum();
        let (low, top) = (self.bare * self.height, self.height);
        let middle = Vec3::Z * (low + (top - low) * 0.42);
        let crown = vec3(self.spread * self.height, self.spread * self.height, (top - low) * 0.56).max(Vec3::ONE);
        let together = if self.needles { 1 } else { 7.min(self.leaves) };
        let shoots = self.leaves / together;
        // Long enough to fill the room between two twigs.
        let reach = self.room() * 0.62;
        let gap = whole / shoots as f32;
        let (mut until_next, mut count) = (gap * 0.5, 0);
        for ends in twigs.iter().flat_map(|twig| twig.points.windows(2)) {
            let (along, length) = ((ends[1] - ends[0]).normalize_or(Vec3::Z), ends[0].distance(ends[1]));
            while until_next < length {
                let from = ends[0] + along * until_next;
                until_next += gap;
                count += 1;
                if self.needles {
                    self.leaf(&mut grown.leaves, from, along, count, (middle, crown), chance);
                    continue;
                }
                let around = Quat::from_axis_angle(along, count as f32 * 2.399_963) * along.any_orthonormal_vector();
                let outwards = ((from - middle) / crown).normalize_or(Vec3::Z);
                let direction = around + along * 0.5 + outwards * 0.4 - Vec3::Z * self.droop * 0.5;
                let own = reach * (0.35 + 0.65 * chance.one());
                let shoot = Limb::grow(from, direction, own, 2, (0.32, 0.15), |d, _| {
                    d + chance.vector() * self.crooked * 0.6 - Vec3::Z * 0.12
                });
                shoot.build(&mut grown.branches, 3, 0.0);
                for k in 0..together {
                    let (from, along, _) = shoot.at(0.2 + 0.8 * k as f32 / (together - 1).max(1) as f32);
                    self.leaf(&mut grown.leaves, from, along, k, (middle, crown), chance);
                }
            }
            until_next -= length;
        }
    }

    /// How far twigs stay away from each other.
    fn room(&self) -> f32 {
        let wide = self.spread * self.height;
        let volume = 2.6 * wide * wide * (1.0 - self.bare) * self.height;
        (volume / self.twigs.max(1) as f32).cbrt().max(self.height / 58.0)
    }

    fn leaf(
        &self,
        out: &mut Geometry,
        from: Vec3,
        along: Vec3,
        number: u32,
        (middle, crown): (Vec3, Vec3),
        chance: &mut Chance,
    ) {
        let size = 0.7 + 0.6 * chance.one();
        let (long, wide) = (self.leaf.0 * size, self.leaf.1 * size);
        let place = (from - middle) / crown;
        let outwards = place.normalize_or(Vec3::Z);
        let direction = if self.needles {
            // Two rows, like a comb.
            let flat = along.cross(Vec3::Z).normalize_or(Vec3::X) * if number.is_multiple_of(2) { 1.0 } else { -1.0 };
            along * 0.7 + Quat::from_axis_angle(along, chance.both() * 0.8) * flat
        } else {
            let around = Quat::from_axis_angle(along, number as f32 * 2.399_963) * along.any_orthonormal_vector();
            along * 0.3 + around + outwards * 0.35 - Vec3::Z * (0.15 + 0.5 * chance.one())
        };
        let direction = direction.normalize_or(Vec3::Z);
        // Leaves turn their faces to the light.
        let up = (Vec3::Z + outwards * 0.5 + chance.vector() * 0.6).normalize_or(Vec3::Z);
        let across = direction.cross(up).normalize_or(Vec3::X);
        let face = across.cross(direction).normalize_or(Vec3::Z);
        // Less light gets to the inside.
        let shade = (0.6 + 0.45 * place.length()).min(1.0) * (0.9 + 0.2 * chance.one());
        let warm = chance.both() * 0.1;
        let color = vec3(shade * (1.0 + warm), shade, shade * (1.0 - warm)).min(Vec3::ONE).extend(1.0);
        let first = out.points.len() as u32;
        // Lit as if the crown was one round thing, with a little of each leaf.
        let mut point = |position: Vec3, uv: Vec2, lean: f32| {
            let normal = (face * 0.55 + across * lean + outwards * 0.7).normalize_or(Vec3::Z);
            out.points.push(Point { position, normal, uv, color, ..Default::default() });
        };
        if self.needles {
            // Three points: wide where it starts, a tip at the end.
            point(from - across * wide * 0.5, vec2(0.0, 1.0), -0.2);
            point(from + across * wide * 0.5, vec2(1.0, 1.0), 0.2);
            point(from + direction * long, vec2(0.5, 0.0), 0.0);
            out.indices.extend([first, first + 1, first + 2]);
        } else {
            // Two halves, folded a little along the middle.
            let from = from + direction * long * 0.12;
            let widest = from + direction * long * 0.42 + face * wide * 0.1;
            point(from, vec2(0.5, 1.0), 0.0);
            point(widest - across * wide * 0.5, vec2(0.0, 0.55), -0.3);
            point(from + direction * long - Vec3::Z * long * 0.12, vec2(0.5, 0.0), 0.0);
            point(widest + across * wide * 0.5, vec2(1.0, 0.55), 0.3);
            out.indices.extend([first, first + 3, first + 2, first, first + 2, first + 1]);
        }
    }
}

/// A patch of blades. Lengths are in cm.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Grass {
    /// Side of the patch.
    pub size: f32,
    pub blades: u32,
    /// Of the longest blade.
    pub height: f32,
    pub width: f32,
    /// How far the tips hang over, compared to the height.
    pub bend: f32,
    /// How many blades grow from one place.
    pub tuft: u32,
    pub seed: u32,
}

impl Default for Grass {
    fn default() -> Self {
        Self { size: 100.0, blades: 60, height: 35.0, width: 1.4, bend: 0.45, tuft: 1, seed: 0 }
    }
}

impl Grass {
    pub(crate) fn grow(&self) -> Result<Geometry, String> {
        if !(1..=20_000).contains(&self.blades) || self.height.is_nan() || self.height <= 0.0 {
            return Err(format!("grass needs 1 to 20000 blades and a height above 0, not {}", self.blades));
        }
        let mut out = Geometry { passable: true, ..Default::default() };
        let mut chance = Chance { seed: self.seed, count: 0 };
        let mut root = Vec3::ZERO;
        for blade in 0..self.blades {
            if blade % self.tuft.max(1) == 0 {
                root = vec3(chance.both(), chance.both(), 0.0) * self.size * 0.5;
            }
            let (sin, cos) = (chance.one() * TAU).sin_cos();
            let (over, across) = (vec3(cos, sin, 0.0), vec3(-sin, cos, 0.0));
            let from = root + if self.tuft > 1 { over * self.width * 1.5 } else { Vec3::ZERO };
            let height = self.height * (0.45 + 0.55 * chance.one());
            let bend = height * self.bend * (0.4 + 0.9 * chance.one());
            let width = self.width * (0.7 + 0.6 * chance.one()) * 0.5;
            let hue = chance.both() * 0.1;
            let first = out.points.len() as u32;
            let face = (over * 0.4 + Vec3::Z).normalize();
            // Bends more and more towards the tip.
            for (t, side) in [(0.0, -1.0), (0.0, 1.0), (0.5, -0.85), (0.5, 0.85), (1.0, 0.0)] {
                let position =
                    from + over * bend * t * t + Vec3::Z * height * t * (1.0 - 0.18 * t * self.bend.min(1.5));
                let light = 0.3 + 0.7 * t;
                out.points.push(Point {
                    position: position + across * width * side,
                    normal: (face + across * side * 0.3).normalize(),
                    uv: vec2(side * 0.5 + 0.5, 1.0 - t),
                    color: vec3(light * (1.0 + hue), light, light * (1.0 - hue)).extend(1.0),
                    ..Default::default()
                });
            }
            out.indices.extend([0, 1, 3, 0, 3, 2, 2, 3, 4].map(|i| first + i));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trees_are_as_large_as_asked_and_always_the_same() {
        for crown in [Crown::Ball, Crown::Cone, Crown::Column, Crown::Umbrella] {
            let needles = crown == Crown::Cone;
            let tree = Tree { crown, needles, height: 1000.0, seed: 5, twigs: 600, leaves: 8000, ..Tree::default() };
            let grown = tree.grow().unwrap();
            let all = || grown.branches.points.iter().chain(&grown.leaves.points).map(|p| p.position);
            let top = all().map(|p| p.z).fold(0.0, f32::max);
            assert!((930.0..1080.0).contains(&top), "{crown:?} is {top} high");
            let widest = all().map(|p| p.truncate().length()).fold(0.0, f32::max);
            assert!((330.0..560.0).contains(&widest), "{crown:?} is {widest} wide");
            let lowest = grown.leaves.points.iter().map(|p| p.position.z).fold(f32::INFINITY, f32::min);
            assert!(lowest > 100.0, "{crown:?}: leaves at {lowest}");
            let leaves = grown.leaves.indices.len() / if needles { 3 } else { 6 };
            assert!((7980..=8010).contains(&leaves), "{leaves} leaves");
            assert!(grown.leaves.passable && grown.branches.passable && !grown.trunk.passable);
            assert_eq!(grown.leaves.points, tree.grow().unwrap().leaves.points);
            for point in grown.trunk.points.iter().chain(&grown.branches.points).chain(&grown.leaves.points) {
                assert!(point.normal.is_normalized() && point.position.is_finite());
            }
            // Branches fill the crown evenly in all directions.
            let mut quarters = [0; 4];
            grown.leaves.points.iter().for_each(|p| {
                quarters[usize::from(p.position.x > 0.0) * 2 + usize::from(p.position.y > 0.0)] += 1;
            });
            let (least, most) = (quarters.iter().min().unwrap(), quarters.iter().max().unwrap());
            assert!(least * 3 > *most, "{crown:?}: {quarters:?}");
        }
        let small = Tree { twigs: 200, leaves: 500, ..Tree::default() };
        let other = Tree { seed: 6, ..small.clone() }.grow().unwrap();
        assert_ne!(other.leaves.points, small.grow().unwrap().leaves.points);
    }

    #[test]
    fn blades_stand_on_the_ground_within_their_patch() {
        let grass = Grass { blades: 200, tuft: 5, ..Grass::default() }.grow().unwrap();
        assert_eq!((grass.points.len(), grass.indices.len()), (1000, 1800));
        for blade in grass.points.chunks(5) {
            assert!(blade[0].position.z == 0.0 && blade[4].position.z > 8.0 && blade[4].position.z <= 35.0);
            assert!(blade[0].color.x < blade[4].color.x, "darker near the ground");
            assert!(blade.iter().all(|p| p.normal.z > 0.5 && p.position.truncate().abs().max_element() < 85.0));
        }
    }
}
