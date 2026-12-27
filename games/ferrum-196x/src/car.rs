//! Car: the district's driveable ride. Throttle pushes it along its nose and
//! steer swings it (the arcade math rivet proved); the Drive key enters and
//! exits, and the camera rides a spring arm on the body.

use ferrum_engine::{
    Actor, Ctx, Handle, Object, Rotator, Transform, Value, Vec3,
    components::{Camera, SpringArm, StaticMesh},
};

/// Speed above which the car squashes a citizen it touches.
pub const RUNOVER_SPEED: f32 = 300.0;
/// How close the car's center must be to squash a citizen: the nose alone
/// reaches ~134cm (car half-length 110 + citizen radius 24), a blocked car
/// rests a bit closer, so leave margin.
const RUNOVER_RANGE: f32 = 170.0;
/// Speed above which the car rams an Anomaly in the road.
const RAM_SPEED: f32 = 300.0;
/// How close the car's center must be to ram an Anomaly.
const RAM_RANGE: f32 = 180.0;
/// How far an Anomaly gets shoved sideways by a ram, cm.
const RAM_SHOVE: f32 = 160.0;
/// Damage one ram deals to an Anomaly.
const RAM_DAMAGE: f32 = 40.0;

#[derive(Object)]
pub struct Car {
    /// Push along the nose, per second.
    #[property(category = "Driving", min = 0.0)]
    pub accel: f32,
    /// How hard the nose swings per second at full steer.
    #[property(category = "Driving", min = 0.0)]
    pub steer_rate: f32,
    /// No faster than this, in cm per second.
    #[property(category = "Driving", min = 0.0)]
    pub top_speed: f32,
    #[property(category = "Driving")]
    pub throttle: f32,
    #[property(category = "Driving")]
    pub steer: f32,

    mesh: Handle<StaticMesh>,
    /// Drive clock: debug steer sweep and the auto-exit timer.
    t: f32,
    log_t: f32,
    /// Rolling speed: what the car was doing a moment ago, not what physics
    /// answered back this tick — a block kills the read, not the momentum.
    speed_ema: f32,
    /// The car's own velocity: script-driven, physics never answers back.
    vel: Vec3,
}

impl Default for Car {
    fn default() -> Self {
        Self {
            accel: 900.0,
            steer_rate: 2.0,
            top_speed: 900.0,
            throttle: 0.0,
            steer: 0.0,
            mesh: Handle::default(),
            t: 0.0,
            log_t: 0.0,
            speed_ema: 0.0,
            vel: Vec3::ZERO,
        }
    }
}

impl Actor for Car {
    fn construct(&mut self, ctx: &mut Ctx) {
        let body = ctx.add(
            "Mesh",
            StaticMesh {
                mesh: "Cube".into(),
                simulate_physics: true,
                mass_kg: 400.0,
                ..Default::default()
            },
        );
        self.mesh = body;
        let root = body.cast();
        let arm = SpringArm {
            target_arm_length: 500.0,
            use_pawn_control_rotation: true,
            lag_speed: 14.0,
            ..Default::default()
        };
        let arm = ctx.attach("Arm", arm, root, Transform::at(Vec3::Z * 80.0)).cast();
        ctx.attach("Camera", Camera { field_of_view: 80.0 }, arm, Transform::IDENTITY);
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        let (body, _) = match ctx.world.body_of(self.mesh.cast()) {
            Some(found) => found,
            None => return,
        };
        let forward = Rotator::from_quat(ctx.transform().rotation).forward();
        let mut vel = self.vel;
        let along = vel.dot(forward);
        if self.throttle.abs() > 0.0 && along.abs() < self.top_speed {
            vel += forward * (self.throttle * self.accel * dt);
            let over = vel.dot(forward);
            if over.abs() > self.top_speed {
                vel += forward * (self.top_speed - over.abs()) * over.signum();
            }
        }
        // Grip scales with speed: a parked car barely turns.
        let grip = (along / (self.top_speed * 0.4)).clamp(-1.0, 1.0);
        let turn = -self.steer * self.steer_rate * grip * dt;
        let cos = turn.cos();
        let sin = turn.sin();
        let vx = vel.x * cos - vel.y * sin;
        let vy = vel.x * sin + vel.y * cos;
        vel.x = vx;
        vel.y = vy;
        // Running over a civilian at speed squashes them and drags the car.
        // The gate reads a rolling speed: at a block onset the read velocity
        // is already dead, but the momentum from a moment ago is what
        // squashes — a 400kg car does not stop for a pedestrian.
        self.speed_ema += (vel.length() - self.speed_ema) * (dt * 8.0).min(1.0);
        if self.speed_ema > RUNOVER_SPEED {
            let here = ctx.location();
            let near = ctx
                .world
                .actors_of_class("Citizen")
                .into_iter()
                .map(|id| (id, ctx.world.actor_transform(id).translation))
                .min_by(|a, b| {
                    a.1.distance(here)
                        .partial_cmp(&b.1.distance(here))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            if let Some((cid, cpos)) = near
                && cpos.distance(here) < RUNOVER_RANGE
            {
                ctx.world
                    .set_property(cid, "damage", &Value::Float(100.0))
                    .ok();
                println!("[car] runs over a citizen");
                vel *= 0.6;
            }
        }
        // Anomalies standing in the road get rammed: damage plus a shove
        // aside, or their capsule is a wall the car welds to for good.
        if self.speed_ema > RAM_SPEED {
            let here = ctx.location();
            let heading = vel.normalize_or_zero();
            let near = ctx
                .world
                .actors_of_class("Anomaly")
                .into_iter()
                .map(|id| (id, ctx.world.actor_transform(id).translation))
                .min_by(|a, b| {
                    a.1.distance(here)
                        .partial_cmp(&b.1.distance(here))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            if let Some((aid, apos)) = near
                && apos.distance(here) < RAM_RANGE
            {
                ctx.world
                    .set_property(aid, "damage", &Value::Float(f64::from(RAM_DAMAGE)))
                    .ok();
                if let Some(comp) = ctx.world.component_named(aid, "Mesh")
                    && let Some((body, _)) = ctx.world.body_of(comp)
                {
                    let rot = ctx.world.physics.rotation(body);
                    let shoved = apos + heading * RAM_SHOVE;
                    ctx.world.physics.teleport(body, shoved, rot);
                }
                println!("[car] rams an anomaly");
                vel *= 0.5;
            }
        }
        // Arcade integration: the pose is written every tick and physics
        // never answers back — no friction cliff, no welded capsule, no
        // sleep. The dynamic body only exists so props can collide with it.
        if vel.length() > self.top_speed {
            vel = vel.normalize_or_zero() * self.top_speed;
        }
        self.vel = vel;
        let rot =
            Rotator::from_yaw(Rotator::from_quat(ctx.transform().rotation).yaw + turn).to_quat();
        let here = ctx.location();
        let next = Vec3::new(here.x + vel.x * dt, here.y + vel.y * dt, here.z);
        ctx.world.physics.teleport(body, next, rot);
        // Debug log: where the car is and how fast, every two seconds.
        if std::env::var_os("F196X_AUTODRIVE").is_some() {
            self.log_t += dt;
            if self.log_t > 2.0 {
                self.log_t = 0.0;
                let here = ctx.location();
                let yaw = Rotator::from_quat(ctx.transform().rotation).yaw;
                let citizen = ctx
                    .world
                    .actors_of_class("Citizen")
                    .into_iter()
                    .map(|id| ctx.world.actor_transform(id).translation.distance(here))
                    .fold(f32::MAX, f32::min);
                println!(
                    "[car] pos=({:.0},{:.0}) yaw={:.0} speed={:.0} ema={:.0} citizen={:.0}",
                    here.x, here.y, yaw, vel.length(), self.speed_ema, citizen
                );
            }
        }
    }

    fn player_input(&mut self, ctx: &mut Ctx, dt: f32) {
        let move_steer = ctx.world.input.action("Move");
        let mut throttle = move_steer.value.y;
        let mut steer = move_steer.value.x;
        if std::env::var_os("F196X_AUTODRIVE").is_some() {
            // Debug drive: full throttle, sweeping steer so the car loops.
            self.t += dt;
            throttle = 1.0;
            steer = (self.t * 0.6).sin();
        }
        self.throttle = throttle;
        self.steer = steer;
        let auto_exit = std::env::var_os("F196X_AUTOEXIT").is_some() && self.t > 5.0;
        if ctx.world.input.action("Drive").started || auto_exit {
            self.exit(ctx);
        }
    }
}

impl Car {
    /// Smoothed speed, for the referee's runover fixture.
    pub fn ema(&self) -> f32 {
        self.speed_ema
    }

    /// Hand the player back to the nearest Hunter, standing beside the car.
    fn exit(&mut self, ctx: &mut Ctx) {
        let Some(hunter) = ctx.world.actors_of_class("Hunter").first().copied() else {
            return;
        };
        let here = ctx.location();
        ctx.world.possess(hunter);
        ctx.world.teleport(hunter, Transform::at(here + Vec3::new(0.0, 300.0, 60.0)));
        // Park it: a parked car must not creep off on stale throttle.
        self.throttle = 0.0;
        self.steer = 0.0;
        self.t = 0.0;
        self.vel = Vec3::ZERO;
        println!("[car] hunter exits at ({:.0},{:.0})", here.x, here.y);
    }
}