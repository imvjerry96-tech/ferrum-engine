//! Lets rain run down a landscape. Every drop takes earth along where it gets
//! faster and leaves it where it slows down, which carves valleys and fills
//! plains.
//!
//! After Hans Theobald Beyer, "Implementation of a method for hydraulic
//! erosion" (2015).

use ferrum_core::{Vec2, vec2};
use rayon::prelude::*;
use serde::Deserialize;

use crate::formula::{hash, unit};

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Erosion {
    /// Drops for every point of the ground.
    pub rain: f32,
    /// How fast water takes earth along, from 0 to 1.
    pub strength: f32,
    /// How many points wide the bed of a stream is.
    pub width: usize,
    pub seed: u32,
}

impl Default for Erosion {
    fn default() -> Self {
        Self { rain: 0.5, strength: 0.3, width: 3, seed: 1 }
    }
}

/// Steps a drop takes until it has dried up.
const STEPS: usize = 40;
/// Drops that start in the same block are followed one after another.
const BLOCK: usize = 128;

/// A block and what drops can reach from there.
struct Region {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    ground: Vec<f32>,
    water: Vec<f32>,
}

/// Changes the heights (in metres) and returns how much water came by, from 0
/// to 1.
pub(crate) fn erode(height: &mut [f32], count: [usize; 2], spacing: f32, erosion: &Erosion) -> Vec<f32> {
    let [nx, ny] = count;
    let brush = brush(erosion.width.clamp(1, 8));
    let margin = STEPS + erosion.width.clamp(1, 8) + 2;
    let blocks = [nx.div_ceil(BLOCK), ny.div_ceil(BLOCK)];
    let rounds = 4;
    let mut water = vec![0.0; nx * ny];
    // Measured in steps between points, so that slopes mean the same everywhere.
    height.iter_mut().for_each(|h| *h /= spacing);
    for round in 0..rounds {
        // Blocks that are worked on at the same time are too far apart to meet.
        for turn in 0..4 {
            let same_turn = (0..blocks[0] * blocks[1])
                .map(|i| [i % blocks[0], i / blocks[0]])
                .filter(|b| b[0] % 2 + b[1] % 2 * 2 == turn);
            let mut regions: Vec<([usize; 2], Region)> =
                same_turn.map(|block| (block, Region::cut(height, count, block, margin))).collect();
            regions.par_iter_mut().for_each(|(block, region)| {
                let (x, y) = (block[0] * BLOCK, block[1] * BLOCK);
                let (w, h) = (BLOCK.min(nx - x), BLOCK.min(ny - y));
                let drops = (erosion.rain * (w * h) as f32 / rounds as f32).round() as i32;
                let seed = erosion.seed.wrapping_mul(7919).wrapping_add((block[1] * blocks[0] + block[0]) as u32);
                for drop in 0..drops {
                    let random = |k: i32| unit(hash(drop, round * 8 + k, seed));
                    let start = vec2(x as f32 + random(0) * w as f32, y as f32 + random(1) * h as f32);
                    region.follow(start - vec2(region.left as f32, region.top as f32), erosion.strength, &brush);
                }
            });
            for (_, region) in &regions {
                region.paste(height, &mut water, nx);
            }
        }
    }
    height.iter_mut().for_each(|h| *h *= spacing);
    let average = water.iter().map(|w| f64::from(*w)).sum::<f64>() / water.len() as f64;
    water.iter().map(|w| 1.0 - (-w / (average as f32 * 4.0).max(1e-6)).exp()).collect()
}

/// Points around a drop and the share each has in what it takes away.
fn brush(radius: usize) -> Vec<(isize, isize, f32)> {
    let r = radius as isize;
    let around = (-r..=r).flat_map(|y| (-r..=r).map(move |x| (x, y)));
    let near: Vec<_> = around
        .map(|(x, y)| (x, y, radius as f32 - ((x * x + y * y) as f32).sqrt()))
        .filter(|(.., weight)| *weight > 0.0)
        .collect();
    let sum: f32 = near.iter().map(|(.., weight)| weight).sum();
    near.into_iter().map(|(x, y, weight)| (x, y, weight / sum)).collect()
}

impl Region {
    fn cut(height: &[f32], count: [usize; 2], block: [usize; 2], margin: usize) -> Self {
        let [left, top] = block.map(|b| (b * BLOCK).saturating_sub(margin));
        let right = (block[0] * BLOCK + BLOCK + margin).min(count[0]);
        let bottom = (block[1] * BLOCK + BLOCK + margin).min(count[1]);
        let width = right - left;
        let rows = (top..bottom).flat_map(|y| &height[y * count[0] + left..y * count[0] + right]);
        let ground: Vec<f32> = rows.copied().collect();
        Self { left, top, width, height: bottom - top, water: vec![0.0; ground.len()], ground }
    }

    /// Regions of the same turn have nothing in common, so none undoes another.
    fn paste(&self, height: &mut [f32], water: &mut [f32], across: usize) {
        for y in 0..self.height {
            let (from, to) = (y * self.width, (self.top + y) * across + self.left);
            height[to..to + self.width].copy_from_slice(&self.ground[from..from + self.width]);
            for x in 0..self.width {
                water[to + x] += self.water[from + x];
            }
        }
    }

    /// Height and slope between four points.
    fn look(&self, p: Vec2) -> (f32, Vec2) {
        let i = p.y as usize * self.width + p.x as usize;
        let f = p.fract();
        let [a, b, c, d] = [i, i + 1, i + self.width, i + self.width + 1].map(|i| self.ground[i]);
        let slope = vec2((b - a) * (1.0 - f.y) + (d - c) * f.y, (c - a) * (1.0 - f.x) + (d - b) * f.x);
        (a + slope.x * f.x + (c - a) * f.y, slope)
    }

    fn is_inside(&self, p: Vec2) -> bool {
        p.x >= 0.0 && p.y >= 0.0 && p.x < (self.width - 1) as f32 && p.y < (self.height - 1) as f32
    }

    fn follow(&mut self, mut p: Vec2, strength: f32, brush: &[(isize, isize, f32)]) {
        let (mut direction, mut speed, mut water, mut earth) = (Vec2::ZERO, 1.0_f32, 1.0, 0.0);
        if !self.is_inside(p) {
            return;
        }
        for _ in 0..STEPS {
            let (height, slope) = self.look(p);
            direction = (direction * 0.1 - slope * 0.9).normalize_or_zero();
            let next = p + direction;
            if direction == Vec2::ZERO || !self.is_inside(next) {
                break;
            }
            let i = p.y as usize * self.width + p.x as usize;
            self.water[i] += water;
            let rise = self.look(next).0 - height;
            // Fast water on a steep slope can carry the most.
            let most = (-rise).max(0.02) * speed * water * 4.0;
            if rise > 0.0 || earth > most {
                // Fills the hollow it came to, or lets go of what is too much.
                let left = if rise > 0.0 { earth.min(rise) } else { (earth - most) * 0.3 };
                earth -= left;
                let f = p.fract();
                self.ground[i] += left * (1.0 - f.x) * (1.0 - f.y);
                self.ground[i + 1] += left * f.x * (1.0 - f.y);
                self.ground[i + self.width] += left * (1.0 - f.x) * f.y;
                self.ground[i + self.width + 1] += left * f.x * f.y;
            } else {
                // Never digs deeper than the place it goes to.
                let taken = ((most - earth) * strength).min(-rise);
                for (dx, dy, share) in brush {
                    let (x, y) = (p.x as isize + dx, p.y as isize + dy);
                    if x >= 0 && y >= 0 && x < self.width as isize && y < self.height as isize {
                        self.ground[y as usize * self.width + x as usize] -= taken * share;
                    }
                }
                earth += taken;
            }
            speed = (speed * speed - rise * 0.1).max(0.0).sqrt().min(6.0);
            water *= 0.97;
            p = next;
        }
    }
}
