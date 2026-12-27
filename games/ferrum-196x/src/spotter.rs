//! Scan cameras and ground traps: the Hunters' counter-play layer against
//! the hiding anomalies. A camera's scan marks every anomaly in radius as
//! spotted (the Shifter drops its disguise, the Abyssal surfaces); a trap
//! marks everything inside it, which the anomaly then grinds on.
use ferrum_engine::{
    components::Label, components::StaticMesh, Actor, Ctx, Handle, Object, Value,
};
use ferrum_core::LinearColor;

/// Scan radius and scan period of a camera.
const CAM_R: f32 = 1800.0;
const CAM_T: f32 = 3.0;
/// Trap radius and damage poked per second inside it.
const TRAP_R: f32 = 700.0;
const TRAP_DPS: f32 = 12.0;

/// A fixed scan camera: pings anomalies inside CAM_R every CAM_T seconds.
#[derive(Object)]
pub struct Camera {
    /// Set by the referee when a burned reactor blacks the district out.
    #[property(category = "State")]
    pub blacked: f32,
    /// One-shot log flag for the blackout offline message.
    off_logged: bool,
    #[state]
    scan_t: f32,
    mesh: Handle<StaticMesh>,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            scan_t: 0.0,
            mesh: Handle::default(),
            off_logged: false,
            blacked: 0.0,
        }
    }
}

impl Actor for Camera {
    fn construct(&mut self, ctx: &mut Ctx) {
        self.mesh = ctx.add(
            "Mesh",
            StaticMesh {
                mesh: "Cube".into(),
                // Cold scan-blue, lit so the player reads it as hardware.
                color: LinearColor::new(0.20, 0.55, 0.75),
                emissive: 0.6,
                ..Default::default()
            },
        );
        let mut marker = Label::new("engine/label.ron", "CAM");
        marker.full_size = 0.0;
        marker.through_walls = true;
        ctx.add("Label", marker);
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        if self.blacked > 0.5 {
            if !self.off_logged {
                self.off_logged = true;
                println!("[camera] blackout: scan offline");
            }
            return;
        }
        self.scan_t -= dt;
        if self.scan_t > 0.0 {
            return;
        }
        self.scan_t = CAM_T;
        let me = ctx.location();
        let mut n = 0usize;
        for a in ctx.world.actors_of_class("Anomaly") {
            let d = ctx.world.actor_transform(a).translation.distance(me);
            if d <= CAM_R {
                ctx.world
                    .set_property(a, "spotted", &Value::Float(1.0))
                    .ok();
                n += 1;
            }
        }
        if n > 0 {
            println!("[camera] scan: {} anomalies spotted", n);
        }
    }
}

/// A ground trap: marks anomalies inside TRAP_R; the marked anomaly is
/// slowed and the trap pokes damage into it every tick.
#[derive(Object)]
pub struct Trap {
    /// Set by the referee when a burned reactor blacks the district out.
    #[property(category = "State")]
    pub blacked: f32,
    /// One-shot log flag for the blackout offline message.
    off_logged: bool,
    mesh: Handle<StaticMesh>,
}

impl Default for Trap {
    fn default() -> Self {
        Self {
            mesh: Handle::default(),
            off_logged: false,
            blacked: 0.0,
        }
    }
}

impl Actor for Trap {
    fn construct(&mut self, ctx: &mut Ctx) {
        self.mesh = ctx.add(
            "Mesh",
            StaticMesh {
                mesh: "Cube".into(),
                // Hazard yellow: reads as "step around this".
                color: LinearColor::new(0.75, 0.65, 0.15),
                emissive: 0.5,
                ..Default::default()
            },
        );
        let mut marker = Label::new("engine/label.ron", "TRAP");
        marker.full_size = 0.0;
        marker.through_walls = true;
        ctx.add("Label", marker);
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        if self.blacked > 0.5 {
            if !self.off_logged {
                self.off_logged = true;
                println!("[trap] blackout: coil dead");
            }
            return;
        }
        let me = ctx.location();
        for a in ctx.world.actors_of_class("Anomaly") {
            let d = ctx.world.actor_transform(a).translation.distance(me);
            let inside = d <= TRAP_R;
            ctx.world
                .set_property(
                    a,
                    "trapped",
                    &Value::Float(if inside { 1.0 } else { 0.0 }),
                )
                .ok();
            if inside {
                let cur = match ctx.world.property(a, "damage") {
                    Some(Value::Float(v)) => v as f32,
                    _ => 0.0,
                };
                ctx.world
                    .set_property(
                        a,
                        "damage",
                        &Value::Float(f64::from(cur + TRAP_DPS * dt)),
                    )
                    .ok();
            }
        }
    }
}