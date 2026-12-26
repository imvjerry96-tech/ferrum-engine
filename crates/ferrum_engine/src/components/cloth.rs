//! A sheet of cloth hung from its top row: springs, gravity and a floor.

use ferrum_core::Vec3;
use ferrum_object::Object;

use crate::{Component, Ctx, TickGroup};

/// A grid of points joined by springs, pinned along its top row.
#[derive(Object)]
pub struct Cloth {
    /// Points across the sheet.
    #[property(category = "Cloth", min = 2)]
    pub cols: i32,
    /// Points down the sheet.
    #[property(category = "Cloth", min = 2)]
    pub rows: i32,
    /// Distance between neighbouring points, in cm.
    #[property(category = "Cloth", min = 1.0)]
    pub spacing: f32,
    /// How hard a spring pulls back, per second squared.
    #[property(category = "Cloth", min = 0.0)]
    pub stiffness: f32,
    /// How much motion the sheet keeps.
    #[property(category = "Cloth", min = 0.0)]
    pub damping: f32,
    points: Vec<Vec3>,
    before: Vec<Vec3>,
    pinned: Vec<Vec3>,
}

impl Default for Cloth {
    fn default() -> Self {
        Self { cols: 8, rows: 8, spacing: 20.0, stiffness: 240.0, damping: 0.98, points: Vec::new(), before: Vec::new(), pinned: Vec::new() }
    }
}

impl Component for Cloth {
    fn tick_group(&self) -> Option<TickGroup> {
        Some(TickGroup::PostPhysics)
    }

    fn tick(&mut self, ctx: &mut Ctx, this: crate::ComponentId, dt: f32) {
        let _ = this;
        if self.points.is_empty() {
            let here = ctx.transform().translation;
            let (cols, rows) = ((self.cols.max(2)) as usize, (self.rows.max(2)) as usize);
            for row in 0..rows {
                for col in 0..cols {
                    let place = here + Vec3::new(col as f32 * self.spacing, -(row as f32) * self.spacing, 0.0);
                    self.points.push(place);
                    self.before.push(place);
                    if row == 0 {
                        self.pinned.push(place);
                    }
                }
            }
            return;
        }
        let dt = dt.clamp(0.0, 1.0 / 30.0);
        let gravity = -980.0 * dt * dt;
        for i in 0..self.points.len() {
            if self.pinned.contains(&self.points[i]) {
                continue;
            }
            let p = self.points[i];
            let v = (p - self.before[i]) * self.damping;
            self.before[i] = p;
            self.points[i] = p + v + Vec3::Z * gravity;
        }
        // Springs pull neighbours back together, a few times so the sheet holds.
        let links: Vec<(usize, usize, f32)> = {
            let cols = self.cols.max(2) as usize;
            let mut links = Vec::new();
            for row in 0..(self.rows.max(2) as usize) {
                for col in 0..cols {
                    let i = row * cols + col;
                    if col + 1 < cols {
                        links.push((i, i + 1, self.spacing));
                    }
                    if row + 1 < self.rows.max(2) as usize {
                        links.push((i, i + cols, self.spacing));
                    }
                }
            }
            links
        };
        for _ in 0..3 {
            for &(a, b, rest) in links.iter() {
                let delta = self.points[b] - self.points[a];
                let len = delta.length();
                if len < 1e-4 {
                    continue;
                }
                let k = (self.stiffness / 240.0).clamp(0.05, 1.0) * 0.5;
                let pull = delta * ((len - rest) / len) * k;
                let a_pinned = self.pinned.contains(&self.points[a]);
                let b_pinned = self.pinned.contains(&self.points[b]);
                if !a_pinned {
                    self.points[a] += pull * if b_pinned { 2.0 } else { 1.0 };
                }
                if !b_pinned {
                    self.points[b] -= pull * if a_pinned { 2.0 } else { 1.0 };
                }
            }
        }
        // The floor stops the sheet from sinking through it.
        for i in 0..self.points.len() {
            let floor = ctx.world.ground_at(self.points[i].x, self.points[i].y).map_or(0.0, |(h, _)| h);
            if self.points[i].z < floor {
                self.points[i].z = floor;
            }
        }
    }

}

impl Cloth {
    /// Where the cloth is, point by point, for drawing or for tests.
    pub fn points(&self) -> &[Vec3] {
        &self.points
    }
}
