//! Citizen: the civilian the whole district revolves around. Wanders its block,
//! cries for help when an Anomaly closes in (which alerts the nearest Hunter),
//! and gets devoured — respawning at home — when an Anomaly's bite lands.

use ferrum_engine::{
    Actor, Ctx, Handle, LinearColor, Name, Object, Transform, Value, Vec3,
    components::{Capsule, CharacterMovement, SkeletalMesh, StaticMesh},
};

/// Distance at which a citizen spots an Anomaly and screams.
const CRY_RANGE: f32 = 800.0;

#[derive(Object)]
pub struct Citizen {
    /// Current hit points; an Anomaly's bite empties this in one go.
    #[property(category = "Health", min = 0.0)]
    pub hp: f32,
    #[property(category = "Health", min = 1.0)]
    pub max_hp: f32,
    /// Damage applied since the last tick.
    #[property(category = "Health", min = 0.0)]
    pub damage: f32,
    /// Faction number: 0 Hunters, 1 Anomalies, 2 civilians.
    #[property(category = "Faction")]
    pub team: f32,

    movement: Handle<CharacterMovement>,
    /// Skinned body: Walk clip while wandering, Idle while paused.
    body: Handle<SkeletalMesh>,
    /// Wander clock: drives the patrol direction.
    t: f32,
    /// Held heading: citizens walk a straight line, not an endless circle.
    dir: Vec3,
    /// Seconds until the next heading change.
    re_t: f32,
    /// Seconds left standing still (crowds pause, they do not dance).
    idle_t: f32,
    /// Retarget counter feeding the deterministic hash below.
    seed: f32,
    /// Screaming since the last Anomaly sighting; panics = wanders faster.
    panic: bool,
    /// Where the citizen respawns after being devoured.
    home: Vec3,
}

impl Default for Citizen {
    fn default() -> Self {
        Self {
            hp: 100.0,
            max_hp: 100.0,
            damage: 0.0,
            team: 2.0,
            movement: Handle::default(),
            body: Handle::default(),
            t: 0.0,
            dir: Vec3::ZERO,
            re_t: 0.0,
            idle_t: 0.0,
            seed: 1.0,
            panic: false,
            home: Vec3::ZERO,
        }
    }
}

impl Actor for Citizen {
    fn construct(&mut self, ctx: &mut Ctx) {
        self.home = ctx.location();
        let capsule = ctx.add(
            "Capsule",
            Capsule { radius: 24.0, half_height: 60.0, collides: true },
        );
        let root = capsule.cast();
        self.movement = ctx.add(
            "Movement",
            CharacterMovement {
                max_walk_speed: 220.0,
                jump_z_velocity: 560.0,
                air_control: 0.3,
                orient_rotation_to_movement: true,
                rotation_rate: 540.0,
                ..Default::default()
            },
        );
        let body = SkeletalMesh {
            mesh: crate::art::HUNTER_V2.into(),
            motion: crate::art::HUNTER_V2_WALK.into(),
            tint: LinearColor::new(0.35, 0.65, 0.30),
            ..Default::default()
        };
        self.body = ctx.attach("Body", body, root, Transform::IDENTITY);
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        // Stairs: the vertical slice lives on max_step_height.
        if let Some(m) = ctx.get_mut(self.movement) {
            m.max_step_height = 90.0;
        }
        // Lobby: civilians stay home until the referee says start.
        if !crate::referee::started(ctx.world) {
            return;
        }
        if self.damage > 0.0 {
            self.hp -= self.damage;
            self.damage = 0.0;
        }
        if self.hp <= 0.0 {
            self.hp = self.max_hp;
            self.panic = false;
            println!("[citizen] devoured: respawns at home");
            ctx.world.teleport(ctx.actor, Transform::at(self.home));
            return;
        }
        self.wander(ctx, dt);
    }
}

impl Citizen {
    /// Patrol the block; scream and alert the nearest Hunter when hunted.
    fn wander(&mut self, ctx: &mut Ctx, dt: f32) {
        self.t += dt;
        let me = ctx.location();
        // construct() runs before the level placement lands, so the respawn
        // home is captured on the first wander tick instead
        if self.home == Vec3::ZERO {
            self.home = me;
        }
        let anomalies = ctx.world.actors_of_class("Anomaly");
        if !self.panic {
            let near = anomalies
                .into_iter()
                .map(|id| (id, ctx.world.actor_transform(id).translation))
                .min_by(|a, b| {
                    a.1.distance(me)
                        .partial_cmp(&b.1.distance(me))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            if let Some((_, pos)) = near
                && pos.distance(me) < CRY_RANGE
            {
                self.panic = true;
                println!(
                    "[citizen] cries for help at ({:.0},{:.0})",
                    me.x, me.y
                );
                // Alert the nearest Hunter: it runs here when idle.
                let hunters = ctx.world.actors_of_class("Hunter");
                if let Some((hid, _)) = hunters
                    .into_iter()
                    .map(|id| (id, ctx.world.actor_transform(id).translation))
                    .min_by(|a, b| {
                        a.1.distance(me)
                            .partial_cmp(&b.1.distance(me))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                {
                    ctx.world
                        .set_property(hid, "alerted", &Value::Bool(true))
                        .ok();
                    ctx.world
                        .set_property(hid, "alert_x", &Value::Float(f64::from(me.x)))
                        .ok();
                    ctx.world
                        .set_property(hid, "alert_y", &Value::Float(f64::from(me.y)))
                        .ok();
                    println!("[citizen] alerts the hunter to ({:.0},{:.0})", me.x, me.y);
                }
            }
        }
        // Held heading with occasional pauses: a sin/cos input spins every
        // civilian into the same endless circle, which read as chaos.
        self.idle_t -= dt;
        self.re_t -= dt;
        // a pause that ended must hand over to a heading, not a dead stand
        if self.idle_t <= 0.0 && self.dir == Vec3::ZERO {
            self.re_t = 0.0;
        }
        if self.re_t <= 0.0 {
            self.seed += 1.0;
            self.re_t = 3.0 + hash01(self.home.x + self.home.y + self.seed * 7.77) * 4.0;
            let a = hash01(self.home.x * 0.31 + self.seed * 3.13) * std::f32::consts::TAU;
            self.dir = Vec3::new(a.cos(), a.sin(), 0.0);
            if hash01(self.home.y * 0.71 + self.seed * 1.61) < 0.25 {
                self.idle_t = 1.0 + hash01(self.seed * 2.37) * 2.0;
                self.dir = Vec3::ZERO;
            }
        }
        if let Some(b) = ctx.get_mut(self.body) {
            let want: Name = if self.idle_t > 0.0 {
                crate::art::HUNTER_V2_IDLE.into()
            } else {
                crate::art::HUNTER_V2_WALK.into()
            };
            if b.motion != want {
                b.motion = want;
            }
        }
        let speed = if self.panic { 1.6 } else { 1.0 };
        if let Some(movement) = ctx.get_mut(self.movement) {
            movement.max_walk_speed = 150.0 * speed;
            if self.idle_t <= 0.0 {
                movement.add_input(self.dir);
            }
        }
    }
}
/// Deterministic 0..1 hash: citizens need varied headings without a RNG field.
fn hash01(x: f32) -> f32 {
    let v = (x * 12.9898).sin() * 43758.5453;
    v - v.floor()
}
