//! A pool an actor stands in: things inside it float and slow down.
//! And a sheet of moving water to look at.

use std::sync::Arc;

use ferrum_asset::{Geometry, Material, Mesh, Point};
use ferrum_core::{Name, Vec2, Vec3};
use ferrum_object::Object;

use crate::{Component, Ctx, Solids, Collision, TickGroup};

/// Still water at the actor's height: things below the surface are pushed up.
#[derive(Object)]
pub struct WaterZone {
    /// How far the pool reaches from the actor, in each horizontal direction.
    #[property(category = "Shape", min = 1.0)]
    pub half: Vec3,
    /// The height of the surface.
    #[property(category = "Shape")]
    pub level: f32,
    /// How hard the water pushes per unit of depth, per second.
    #[property(category = "Shape", min = 0.0)]
    pub lift: f32,
    /// How much the water slows things that are in it.
    #[property(category = "Shape", min = 0.0)]
    pub drag: f32,
}

impl Default for WaterZone {
    fn default() -> Self {
        Self { half: Vec3::new(500.0, 500.0, 0.0), level: 0.0, lift: 3200.0, drag: 10.0 }
    }
}

impl Component for WaterZone {
    fn collision(&self, _: Vec3, _: &Solids) -> Option<Collision> {
        None
    }
}

/// A sheet of water that moves: waves run across it and the renderer sees them.
#[derive(Object)]
pub struct WaterSurface {
    /// Points across the sheet.
    #[property(category = "Water", min = 2)]
    pub cols: i32,
    /// Points down the sheet.
    #[property(category = "Water", min = 2)]
    pub rows: i32,
    /// How wide the sheet is in each direction, in cm.
    #[property(category = "Water", min = 1.0)]
    pub span_x: f32,
    #[property(category = "Water", min = 1.0)]
    pub span_y: f32,
    /// How high the waves stand, in cm.
    #[property(category = "Water", min = 0.0)]
    pub amp: f32,
    /// Distance between wave crests, in cm.
    #[property(category = "Water", min = 1.0)]
    pub wave_len: f32,
    /// How fast the waves run, in radians per second.
    #[property(category = "Water", min = 0.0)]
    pub speed: f32,
    /// The name to draw the sheet under; empty keeps it invisible.
    #[property(category = "Water")]
    pub sheet: Name,
    time: f32,
    pulse: u32,
}

impl Default for WaterSurface {
    fn default() -> Self {
        Self { cols: 12, rows: 12, span_x: 1000.0, span_y: 1000.0, amp: 4.0, wave_len: 200.0, speed: 3.0, sheet: Name::default(), time: 0.0, pulse: 0 }
    }
}

impl Component for WaterSurface {
    fn tick_group(&self) -> Option<TickGroup> {
        Some(TickGroup::PostPhysics)
    }

    fn tick(&mut self, ctx: &mut Ctx, this: crate::ComponentId, dt: f32) {
        let _ = this;
        if self.sheet.as_str().is_empty() {
            return;
        }
        self.time += dt;
        let cols = self.cols.max(2) as usize;
        let rows = self.rows.max(2) as usize;
        let step_x = self.span_x / (cols - 1) as f32;
        let step_y = self.span_y / (rows - 1) as f32;
        let (span_x, span_y, amp, wave_len, speed, time) =
            (self.span_x, self.span_y, self.amp, self.wave_len, self.speed, self.time);
        let points: Vec<Point> = (0..rows)
            .flat_map(|row| {
                (0..cols).map(move |col| {
                    let x = col as f32 * step_x - span_x * 0.5;
                    let y = row as f32 * step_y - span_y * 0.5;
                    let z = amp * ((2.0 * std::f32::consts::PI * x) / wave_len - time * speed).sin();
                    Point { position: Vec3::new(x, y, z), uv: Vec2::ZERO, ..Point::default() }
                })
            })
            .collect();
        let indices: Vec<u32> = (0..rows - 1)
            .flat_map(|row| {
                (0..cols - 1).flat_map(move |col| {
                    let a = row * cols + col;
                    [[a, a + 1, a + cols], [a + 1, a + cols + 1, a + cols]]
                })
            })
            .map(|tri| [tri[0] as u32, tri[1] as u32, tri[2] as u32])
            .flatten()
            .collect();
        let geometry = Geometry { points, indices, passable: true, ..Geometry { points: Vec::new(), skin: Vec::new(), indices: Vec::new(), material: 0, passable: true, relief: None, morphs: Vec::new(), weights: Vec::new() } };
        // Re-drawing every tick is wasted work; ten a second is already smooth.
        self.pulse = (self.pulse + 1) % 6;
        if self.pulse == 0 {
            let mesh = Mesh::build(self.sheet.as_str(), vec![geometry], vec![Arc::new(Material::default())], None);
            ctx.world.assets().remember_mesh(self.sheet.as_str(), Arc::new(mesh));
        }
    }
}
