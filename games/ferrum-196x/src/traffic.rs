//! Traffic: ambient vehicles looping fixed routes so the city breathes.
//!
//! Six kinds share one body: bike, car, bus, train, flyer, boat. Each kind
//! walks a rectangle loop (city avenue ring, outer rail ring, canal loop) at
//! its own speed; the driver figure is baked into the mesh, so a vehicle on
//! screen always reads as somebody using it.
use ferrum_engine::{
    Actor, Ctx, Handle, Object, Rotator, Transform, Vec3,
    components::StaticMesh, Component, ComponentId,
};

const CITY: [(f32, f32); 4] = [(-6300.0, -5500.0), (7700.0, -5500.0), (7700.0, 4300.0), (-6300.0, 4300.0)];
const RAIL: [(f32, f32); 4] = [(-9500.0, -8700.0), (10900.0, -8700.0), (10900.0, 7500.0), (-9500.0, 7500.0)];
const CANAL: [(f32, f32); 4] = [(-2500.0, -18400.0), (2500.0, -18400.0), (2500.0, -17600.0), (-2500.0, -17600.0)];

fn corner(rect: [(f32, f32); 4]) -> Vec<Vec3> {
    rect.iter().map(|c| Vec3::new(c.0, c.1, 0.0)).collect()
}

/// Point and heading at distance `d` along a rectangular loop.
fn rect_at(pts: &[Vec3], d: f32) -> (Vec3, Vec3) {
    let mut acc = 0.0;
    let n = pts.len();
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let seg = (b - a).length();
        if acc + seg >= d || i == n - 1 {
            let t = ((d - acc) / seg).clamp(0.0, 1.0);
            let pos = a.lerp(b, t);
            return (pos, (b - a).normalize());
        }
        acc += seg;
    }
    (pts[0], (pts[1] - pts[0]).normalize())
}

fn perimeter(pts: &[Vec3]) -> f32 {
    let mut p = 0.0;
    for i in 0..pts.len() {
        p += (pts[(i + 1) % pts.len()] - pts[i]).length();
    }
    p
}

/// kind 0 bike, 1 car, 2 bus, 3 train, 4 flyer, 5 boat.
#[derive(Object)]
pub struct Traffic {
    #[property(category = "Traffic")]
    pub kind: f32,
    #[property(category = "Traffic", min = 0.0)]
    pub speed: f32,
    /// Distance walked along the loop, in units.
    #[property(category = "Traffic")]
    pub t: f32,
    /// Smoothed heading: corners are lane changes, not instant 90-degree snaps.
    yaw: f32,
    body: Handle<StaticMesh>,
}

impl Default for Traffic {
    fn default() -> Self {
        Self { kind: 1.0, speed: 520.0, t: 0.0, yaw: 0.0, body: Handle::default() }
    }
}

impl Component for Traffic {
    fn range(&self) -> f32 {
        30000.0
    }
}

impl Actor for Traffic {
    fn construct(&mut self, ctx: &mut Ctx) {
        let mesh = match self.kind as i32 {
            0 => crate::art::TRAFFIC_BIKE,
            1 => crate::art::TRAFFIC_CAR,
            2 => crate::art::TRAFFIC_BUS,
            3 => crate::art::TRAFFIC_TRAIN,
            4 => crate::art::TRAFFIC_FLYER,
            _ => crate::art::TRAFFIC_BOAT,
        };
        let body = StaticMesh { mesh: mesh.into(), ..Default::default() };
        self.body = ctx.attach("Body", body, ComponentId::default(), Transform::IDENTITY);
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        let (pts, per, z) = match self.kind as i32 {
            3 => (corner(RAIL), perimeter(&corner(RAIL)), 60.0),
            4 => (corner(CITY), perimeter(&corner(CITY)), 700.0),
            5 => (corner(CANAL), perimeter(&corner(CANAL)), 560.0),
            _ => (corner(CITY), perimeter(&corner(CITY)), 60.0),
        };
        self.t = (self.t + self.speed * dt) % per;
        let (p, dir) = rect_at(&pts, self.t);
        let mut x = p.x;
        let mut y = p.y;
        if self.kind == 0.0 {
            // bikes weave between the lanes, slowly enough to read as a wobble
            let w = (self.t * 0.004).sin() * 50.0;
            x += -dir.y * w;
            y += dir.x * w;
        }
        let target = dir.y.atan2(dir.x).to_degrees();
        let mut d = target - self.yaw;
        while d > 180.0 { d -= 360.0; }
        while d < -180.0 { d += 360.0; }
        let max_turn = 240.0 * dt;
        self.yaw += d.clamp(-max_turn, max_turn);
        ctx.world.teleport(
            ctx.actor,
            Transform {
                translation: Vec3::new(x, y, z),
                rotation: Rotator::from_yaw(self.yaw).to_quat(),
                scale: Vec3::ONE,
            },
        );
    }
}