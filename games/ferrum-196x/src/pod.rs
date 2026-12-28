//! Spawn pod: a metal cradle that rises out of the ground carrying the
//! hunter, holds, then sinks back. Pure transform actor — no movement.
use ferrum_engine::{Actor, Ctx, Handle, Object, Transform, Vec3, components::StaticMesh};

#[derive(Object)]
pub struct Pod {
    #[property(category = "Pod")]
    pub rise_s: f32,
    #[property(category = "Pod")]
    pub hold_s: f32,
    #[property(category = "Pod")]
    pub sink_s: f32,
    #[state]
    pub t: f32,
    pub body: Handle<StaticMesh>,
}

impl Default for Pod {
    fn default() -> Self {
        Self {
            rise_s: 1.4,
            hold_s: 0.6,
            sink_s: 0.9,
            t: 0.0,
            body: Default::default(),
        }
    }
}

fn ease_out(p: f32) -> f32 {
    1.0 - (1.0 - p).powi(3)
}

impl Actor for Pod {
    fn construct(&mut self, ctx: &mut Ctx) {
        let mesh = ctx.add(
            "Mesh",
            StaticMesh {
                mesh: "models/pod.ron".into(),
                ..Default::default()
            },
        );
        self.body = mesh;
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        self.t += dt;
        let start = Vec3::new(1200.0, 0.0, -700.0);
        let top = Vec3::new(1200.0, 0.0, 40.0);
        let z = if self.t < self.rise_s {
            start.z + (top.z - start.z) * ease_out(self.t / self.rise_s)
        } else if self.t < self.rise_s + self.hold_s {
            top.z
        } else if self.t < self.rise_s + self.hold_s + self.sink_s {
            let p = (self.t - self.rise_s - self.hold_s) / self.sink_s;
            top.z + (start.z - top.z) * p
        } else {
            ctx.world.destroy(ctx.actor);
            return;
        };
        ctx.world.teleport(ctx.actor, Transform::at(Vec3::new(start.x, start.y, z)));
    }
}