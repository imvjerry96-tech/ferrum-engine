//! Support hardware: the hunter-side drone and the combat robots. The drone
//! hovers over the nearest hunter and shoots support; the robots stick to
//! the squad and claw anything that comes close (the GDD's "drone hỗ trợ"
//! and "robot combat" tiers).
use ferrum_engine::{
    components::Label, components::StaticMesh, Actor, Ctx, Handle, Object, Value,
};
use ferrum_core::{LinearColor, Vec3};

/// Drone: hover height, fire interval, support damage and reach.
const DRONE_H: f32 = 450.0;
const DRONE_T: f32 = 1.5;
const DRONE_DMG: f32 = 8.0;
const DRONE_R: f32 = 900.0;
/// Robot: follow speed, claw interval, claw damage and reach.
const ROBOT_SPEED: f32 = 520.0;
const ROBOT_CD: f32 = 1.2;
const ROBOT_DMG: f32 = 22.0;
const ROBOT_R: f32 = 500.0;

/// A support drone: hovers over the nearest hunter, shoots the anomalies.
#[derive(Object)]
pub struct Drone {
    #[state]
    fire_t: f32,
    #[state]
    log_t: f32,
    mesh: Handle<StaticMesh>,
}

impl Default for Drone {
    fn default() -> Self {
        Self {
            fire_t: 0.0,
            log_t: 0.0,
            mesh: Handle::default(),
        }
    }
}

impl Actor for Drone {
    fn construct(&mut self, ctx: &mut Ctx) {
        self.mesh = ctx.add(
            "Mesh",
            StaticMesh {
                mesh: "Cube".into(),
                color: LinearColor::new(0.35, 0.75, 0.85),
                emissive: 0.7,
                ..Default::default()
            },
        );
        let mut marker = Label::new("engine/label.ron", "DRONE");
        marker.full_size = 0.0;
        marker.through_walls = true;
        ctx.add("Label", marker);
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        // Ride along above the nearest hunter.
        let me = ctx.location();
        let anchor = nearest_hunter(ctx);
        let want = anchor + Vec3::new(0.0, 0.0, DRONE_H);
        ctx.world.teleport(ctx.actor, ferrum_core::Transform::at(want));
        self.fire_t -= dt;
        if self.fire_t > 0.0 {
            return;
        }
        self.fire_t = DRONE_T;
        let mut n = 0usize;
        for a in ctx.world.actors_of_class("Anomaly") {
            let d = ctx.world.actor_transform(a).translation.distance(me);
            if d <= DRONE_R {
                let cur = match ctx.world.property(a, "damage") {
                    Some(Value::Float(v)) => v as f32,
                    _ => 0.0,
                };
                ctx.world
                    .set_property(
                        a,
                        "damage",
                        &Value::Float(f64::from(cur + DRONE_DMG)),
                    )
                    .ok();
                n += 1;
            }
        }
        if n > 0 {
            self.log_t -= DRONE_T;
            if self.log_t <= 0.0 {
                self.log_t = 4.0;
                println!("[drone] firing support: {} anomalies", n);
            }
        }
    }
}

/// A combat robot: sticks to the squad and claws what comes close.
#[derive(Object)]
pub struct Robot {
    #[state]
    claw_t: f32,
    #[state]
    log_t: f32,
    mesh: Handle<StaticMesh>,
}

impl Default for Robot {
    fn default() -> Self {
        Self {
            claw_t: 0.0,
            log_t: 0.0,
            mesh: Handle::default(),
        }
    }
}

impl Actor for Robot {
    fn construct(&mut self, ctx: &mut Ctx) {
        self.mesh = ctx.add(
            "Mesh",
            StaticMesh {
                mesh: "models/bot.ron".into(),
                color: LinearColor::new(1.0, 1.0, 1.0),
                emissive: 0.0,
                ..Default::default()
            },
        );
        let mut marker = Label::new("engine/label.ron", "BOT");
        marker.full_size = 0.0;
        marker.through_walls = true;
        ctx.add("Label", marker);
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        let me = ctx.location();
        // Stick to the nearest hunter with a little offset.
        let anchor = nearest_hunter(ctx) + Vec3::new(150.0, 150.0, 0.0);
        let dir = anchor - me;
        let d = Vec3::ZERO.distance(dir);
        if d > 120.0 {
            let step = dir / d * (ROBOT_SPEED * dt).min(d);
            ctx.world
                .teleport(ctx.actor, ferrum_core::Transform::at(me + step));
        }
        self.claw_t -= dt;
        if self.claw_t > 0.0 {
            return;
        }
        self.claw_t = ROBOT_CD;
        let mut target = None;
        let mut bd = f32::MAX;
        for a in ctx.world.actors_of_class("Anomaly") {
            let p = ctx.world.actor_transform(a).translation;
            let ad = p.distance(me);
            if ad <= ROBOT_R && ad < bd {
                bd = ad;
                target = Some(a);
            }
        }
        if let Some(t) = target {
            let cur = match ctx.world.property(t, "damage") {
                Some(Value::Float(v)) => v as f32,
                _ => 0.0,
            };
            ctx.world
                .set_property(t, "damage", &Value::Float(f64::from(cur + ROBOT_DMG)))
                .ok();
            if self.log_t <= 0.0 {
                self.log_t = 2.0;
                println!("[robot] claws an anomaly at d={:.0}", bd);
            }
        }
        self.log_t -= dt;
    }
}

/// The nearest living hunter, or the origin when none is left.
fn nearest_hunter(ctx: &Ctx) -> Vec3 {
    let me = ctx.location();
    let mut best = Vec3::ZERO;
    let mut bd = f32::MAX;
    for h in ctx.world.actors_of_class("Hunter") {
        let p = ctx.world.actor_transform(h).translation;
        let d = p.distance(me);
        if d < bd {
            bd = d;
            best = p;
        }
    }
    best
}

/// The late-game Mecha: called in at the plant once the biomass line crosses
/// the threshold, it marches on the risen Titan and trades blows 1-1.
#[derive(Object)]
pub struct Mecha {
    /// Hit points left; the duel is a grind in both directions on paper.
    #[property(category = "Health", min = 0.0)]
    pub hp: f32,
    #[state]
    blow_t: f32,
    mesh: Handle<StaticMesh>,
}

impl Default for Mecha {
    fn default() -> Self {
        Self {
            hp: 400.0,
            blow_t: 0.0,
            mesh: Handle::default(),
        }
    }
}

/// Duel reach, blow interval and blow damage.
const MECHA_R: f32 = 700.0;
const MECHA_CD: f32 = 1.5;
const MECHA_DMG: f32 = 40.0;
const MECHA_SPEED: f32 = 450.0;
/// The plant the mecha lands at and idles over.
const PLANT: Vec3 = Vec3::new(0.0, 0.0, 100.0);

impl Actor for Mecha {
    fn construct(&mut self, ctx: &mut Ctx) {
        self.mesh = ctx.add(
            "Mesh",
            StaticMesh {
                mesh: "Cube".into(),
                color: LinearColor::new(0.85, 0.80, 0.55),
                emissive: 0.5,
                ..Default::default()
            },
        );
        let mut marker = Label::new("engine/label.ron", "MECHA");
        marker.full_size = 0.0;
        marker.through_walls = true;
        ctx.add("Label", marker);
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        let me = ctx.location();
        // March on the risen titan; idle over the plant until one rises.
        let mut target = None;
        let mut bd = f32::MAX;
        for a in ctx.world.actors_of_class("Anomaly") {
            if ctx.world.property(a, "risen") == Some(Value::Float(1.0)) {
                let p = ctx.world.actor_transform(a).translation;
                let d = p.distance(me);
                if d < bd {
                    bd = d;
                    target = Some(p);
                }
            }
        }
        let want = target.unwrap_or(PLANT);
        let dir = want - me;
        let d = Vec3::ZERO.distance(dir);
        if d > MECHA_R * 0.6 {
            let step = dir / d * (MECHA_SPEED * dt).min(d);
            ctx.world
                .teleport(ctx.actor, ferrum_core::Transform::at(me + step));
        }
        if target.is_none() {
            return;
        }
        // In duel range: trade blows on the cooldown.
        self.blow_t -= dt;
        if self.blow_t > 0.0 || d > MECHA_R {
            return;
        }
        self.blow_t = MECHA_CD;
        let tid = ctx
            .world
            .actors_of_class("Anomaly")
            .into_iter()
            .find(|a| {
                ctx.world.property(*a, "risen") == Some(Value::Float(1.0))
                    && ctx.world.actor_transform(*a).translation.distance(me) <= MECHA_R
            });
        if let Some(t) = tid {
            let cur = match ctx.world.property(t, "hp") {
                Some(Value::Float(v)) => v as f32,
                _ => 0.0,
            };
            ctx.world
                .set_property(t, "hp", &Value::Float(f64::from(cur - MECHA_DMG)))
                .ok();
            println!(
                "[mecha] trading blows with the titan (hp {:.0})",
                cur - MECHA_DMG
            );
        }
    }
}