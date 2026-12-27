//! Car: the district's driveable ride. Throttle pushes it along its nose and
//! steer swings it (the arcade math rivet proved); the Drive key enters and
//! exits, and the camera rides a spring arm on the body.

use ferrum_engine::{
    Actor, Ctx, Handle, Object, Rotator, Transform, Vec3,
    components::{Camera, SpringArm, StaticMesh},
};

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
        let mut vel = ctx.world.physics.velocity(body);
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
        ctx.world.physics.set_velocity(body, vel);
        ctx.world.physics.set_rotation(
            body,
            Rotator::from_yaw(Rotator::from_quat(ctx.transform().rotation).yaw + turn).to_quat(),
        );
        // Debug log: where the car is and how fast, every two seconds.
        if std::env::var_os("F196X_AUTODRIVE").is_some() {
            self.log_t += dt;
            if self.log_t > 2.0 {
                self.log_t = 0.0;
                let here = ctx.location();
                let yaw = Rotator::from_quat(ctx.transform().rotation).yaw;
                println!(
                    "[car] pos=({:.0},{:.0}) yaw={:.0} speed={:.0}",
                    here.x, here.y, yaw, vel.length()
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
        println!("[car] hunter exits at ({:.0},{:.0})", here.x, here.y);
    }
}