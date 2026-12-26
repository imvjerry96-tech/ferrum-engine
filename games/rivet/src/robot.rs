use ferrum_core::math::{damp, wrap_degrees};
use ferrum_engine::{Value, 
    Actor, Ctx, Handle, LinearColor, Name, Object, Part, Rotator, Transform, Vec3,
    components::{
        Camera, Capsule, CharacterMovement, Label, PointLightComponent, SkeletalMesh, Socket, Speaker, SpringArm,
    },
};

use crate::props::embers_left;

const HALF_HEIGHT: f32 = 80.0;
/// From the middle of the capsule to the ground it walks on.
const FEET: f32 = -HALF_HEIGHT - 2.0;
/// A jump that is pressed slightly too early still counts on landing.
const JUMP_MEMORY: f32 = 0.12;

/// The middle of the pool on its surface, and how far the water reaches.
const POOL: Vec3 = Vec3::new(200.0, 0.0, -8.0);
const POOL_SIZE: Vec3 = Vec3::new(420.0, 320.0, 100.0);

/// Everybody who plays together has another colour.
pub const COLORS: [&str; 6] = [
    "models/robot.ron",
    "models/robot_red.ron",
    "models/robot_blue.ron",
    "models/robot_yellow.ron",
    "models/robot_plum.ron",
    "models/robot_white.ron",
];

const GLOW: LinearColor = LinearColor::new(1.0, 0.5, 0.14);

/// The player: a lamplighter with a lantern for a belly.
#[derive(Object)]
pub struct Robot {
    #[property(category = "Movement", min = 0.0)]
    walk_speed: f32,
    #[property(category = "Movement", min = 0.0)]
    sprint_speed: f32,
    #[property(category = "Sound", asset = "sound")]
    step_sound: Name,
    #[property(category = "Sound", asset = "sound")]
    jump_sound: Name,
    #[property(category = "Sound", asset = "sound")]
    land_sound: Name,
    #[property(category = "Sound", asset = "sound")]
    cheer_sound: Name,
    /// Degrees per unit of mouse movement.
    #[property(category = "Input", min = 0.0)]
    look_sensitivity: f32,
    /// Degrees per second with a stick pushed all the way.
    #[property(category = "Input", min = 0.0)]
    turn_speed: f32,

    movement: Handle<CharacterMovement>,
    capsule: Handle<Capsule>,
    body: Handle<SkeletalMesh>,
    motor: Handle<Speaker>,
    name: Handle<Label>,
    #[state]
    jump_pressed: f32,
    /// Speed over ground as the legs show it.
    pace: f32,
    /// Where the head looks, compared to the body.
    look: Rotator,
    /// How far the body still lags behind a sudden change in height.
    drop: f32,
    height: Option<f32>,
    #[saved]
    cheered: bool,
}

impl Default for Robot {
    fn default() -> Self {
        Self {
            walk_speed: 480.0,
            sprint_speed: 760.0,
            look_sensitivity: 0.1,
            turn_speed: 210.0,
            step_sound: "sounds/step.ron".into(),
            jump_sound: "sounds/jump.ron".into(),
            land_sound: "sounds/land.ron".into(),
            cheer_sound: "sounds/cheer.ron".into(),
            movement: Handle::default(),
            capsule: Handle::default(),
            body: Handle::default(),
            motor: Handle::default(),
            name: Handle::default(),
            jump_pressed: 0.0,
            pace: 0.0,
            look: Rotator::ZERO,
            drop: 0.0,
            height: None,
            cheered: false,
        }
    }
}

impl Actor for Robot {
    fn construct(&mut self, ctx: &mut Ctx) {
        let capsule = ctx.add(
            "Capsule",
            Capsule { radius: 34.0, half_height: HALF_HEIGHT, collides: true },
        );
        self.capsule = capsule;
        let root = capsule.cast();
        self.movement = ctx.add(
            "Movement",
            CharacterMovement {
                max_walk_speed: self.walk_speed,
                jump_z_velocity: 660.0,
                air_control: 0.4,
                orient_rotation_to_movement: true,
                rotation_rate: 720.0,
                ..Default::default()
            },
        );
        let arm = SpringArm {
            target_arm_length: 420.0,
            use_pawn_control_rotation: true,
            lag_speed: 14.0,
            ..Default::default()
        };
        let arm = ctx.attach("Arm", arm, root, Transform::at(Vec3::Z * 55.0)).cast();
        ctx.attach("Camera", Camera { field_of_view: 80.0 }, arm, Transform::IDENTITY);

        let body = SkeletalMesh::new(COLORS[0], "motions/robot.ron");
        self.body = ctx.attach("Body", body, root, Transform::at(Vec3::Z * FEET));
        let hips = ctx.attach("Hips", Socket::new("hips"), self.body.cast(), Transform::IDENTITY).cast();
        let light = PointLightComponent {
            intensity: 3.0,
            color: GLOW,
            attenuation_radius: 700.0,
            source_radius: 14.0,
            ..Default::default()
        };
        ctx.attach("Lantern", light, hips, Transform::at(Vec3::new(30.0, 0.0, 24.0)));
        self.motor = ctx.attach("Motor", Speaker::new("sounds/servo.ron"), hips, Transform::IDENTITY);
        let name = Label { visible: false, for_others: true, reach: 5000.0, ..Label::new("ui/name.ron", "") };
        self.name = ctx.attach("Name", name, root, Transform::at(Vec3::Z * 112.0));
    }

    fn player_input(&mut self, ctx: &mut Ctx, dt: f32) {
        let (steer, look, turn, sprint, ragdoll, jump) = {
            let input = &ctx.world.input;
            (
                input.action("Move").value,
                input.action("Look").value,
                input.action("Turn").value,
                input.action("Sprint").active,
                input.action("Ragdoll"),
                input.action("Jump").started,
            )
        };
        let ragdolled = ctx.get(self.body).map_or(false, |body| body.ragdolling());
        if ragdoll.started && !ragdolled {
            self.ragdoll(ctx);
        } else if ragdolled && !ragdoll.active {
            self.stand(ctx);
        }
        if ctx.get(self.body).map_or(false, |body| body.ragdolling()) {
            return;
        }
        self.jump_pressed = if jump { JUMP_MEMORY } else { self.jump_pressed - dt };

        // Near a car, the Move stick drives the car and the robot stands by.
        let me = ctx.location();
        let nearest = ctx
            .world
            .actors_of_class("Car")
            .into_iter()
            .map(|id| (id, ctx.world.actor_transform(id).translation.distance(me)))
            .filter(|(_, far)| *far < 250.0)
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        if let Some((car, _)) = nearest {
            ctx.world.set_property(car, "throttle", &Value::Float(f64::from(steer.y))).ok();
            ctx.world.set_property(car, "steer", &Value::Float(f64::from(steer.x))).ok();
            return;
        }

        ctx.world.player.add_look(look.x * self.look_sensitivity, -look.y * self.look_sensitivity);
        // A stick says how fast to turn, a mouse how far.
        ctx.world.player.add_look(turn.x * self.turn_speed * dt, turn.y * self.turn_speed * 0.6 * dt);
        let heading = Rotator::from_yaw(ctx.world.player.control_rotation.yaw);
        let speed = if sprint { self.sprint_speed } else { self.walk_speed };
        let jump = self.jump_pressed > 0.0;
        if let Some(movement) = ctx.get_mut(self.movement) {
            movement.max_walk_speed = speed;
            movement.add_input(heading.forward() * steer.y + heading.right() * steer.x);
            if jump && !movement.is_falling() {
                movement.jump();
                self.jump_pressed = 0.0;
                let place = ctx.location();
                ctx.world.play_sound(self.jump_sound.as_str(), place);
            }
        }
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        if ctx.get(self.body).map_or(false, |body| body.ragdolling()) {
            return;
        }
        self.dress(ctx);
        self.animate(ctx, dt);
    }

    fn teleported(&mut self, _: &mut Ctx) {
        self.height = None;
    }

    fn animation_event(&mut self, ctx: &mut Ctx, event: &str) {
        let Some(place) = self.lower_foot(ctx) else { return };
        let offset = (place - POOL).abs();
        let is_wet = place.z < POOL.z && offset.cmplt(POOL_SIZE).all();
        let surface = if is_wet { Name::new("water") } else { self.ground(ctx, place) };
        ctx.world.play_sound_against(self.step_sound.as_str(), place, surface.as_str());
        if event == "land" {
            ctx.world.play_sound(self.land_sound.as_str(), place);
        }
        let effect = match event {
            _ if is_wet => "effects/splash.ron",
            "land" => "effects/land.ron",
            "step" if self.pace > 300.0 => "effects/step.ron",
            _ => return,
        };
        ctx.world.spawn_effect(effect, Transform::at(if is_wet { place.with_z(POOL.z) } else { place }));
    }
}

impl Robot {
    /// Drops the robot into the physics world as separate bodies.
    fn ragdoll(&mut self, ctx: &mut Ctx) {
        if let Err(error) = ctx.world.ragdoll(ctx.actor, self.body) {
            ferrum_core::warn!("ragdoll: {error}");
            return;
        }
        if let Some(movement) = ctx.get_mut(self.movement) {
            movement.enabled = false;
        }
        if let Some(capsule) = ctx.world.component_mut(self.capsule) {
            capsule.collides = false;
        }
        ctx.world.rebuild_body(self.capsule.cast());
    }

    /// Puts the robot back into its motion.
    fn stand(&mut self, ctx: &mut Ctx) {
        ctx.world.stand(self.body);
        if let Some(movement) = ctx.get_mut(self.movement) {
            movement.enabled = true;
        }
        if let Some(capsule) = ctx.world.component_mut(self.capsule) {
            capsule.collides = true;
        }
        ctx.world.rebuild_body(self.capsule.cast());
    }

    /// Where the foot that is on the ground touches it.
    fn lower_foot(&self, ctx: &Ctx) -> Option<Vec3> {
        let body = ctx.get(self.body)?;
        let feet = ["left_foot", "right_foot"].map(|name| body.joint(name));
        let [left, right] = [feet[0]?.translation, feet[1]?.translation];
        let lower = if left.z < right.z { left } else { right };
        let place = ctx.world.component_transform(self.body.cast()).to_matrix().transform_point3(lower);
        // Joints sit in the ankles.
        Some(place - Vec3::Z * 8.0)
    }

    /// What it stands on.
    fn ground(&self, ctx: &Ctx, place: Vec3) -> Name {
        let (above, below) = (place + Vec3::Z * 40.0, place - Vec3::Z * 40.0);
        let hit = ctx.world.physics.line_trace(above, below, Some(ctx.actor.to_bits()));
        hit.map(|hit| ctx.world.surface_at(&hit)).unwrap_or_default()
    }

    /// Shows who controls it.
    fn dress(&self, ctx: &mut Ctx) {
        let Some(player) = ctx.world.player_of(ctx.actor) else { return };
        let (id, mut name) = (player.id, player.name.clone());
        let is_shared = ctx.world.part() != Part::Alone;
        let color = COLORS[id as usize % COLORS.len()];
        if let Some(body) = ctx.get_mut(self.body)
            && body.mesh.as_str() != color
        {
            body.mesh = color.into();
        }
        if name.is_empty() {
            "#player.nameless".clone_into(&mut name);
        }
        if let Some(label) = ctx.get_mut(self.name)
            && (label.visible != is_shared || label.text != name)
        {
            label.values.insert("player.number".to_owned(), (id as f32 + 1.0).into());
            (label.visible, label.text) = (is_shared, name);
        }
    }

    /// Tells the motion file how fast it goes and where to look.
    fn animate(&mut self, ctx: &mut Ctx, dt: f32) {
        let Some(movement) = ctx.get(self.movement) else { return };
        let (velocity, falling) = (movement.velocity(), movement.is_falling());
        self.pace = damp(self.pace, velocity.with_z(0.0).length(), 14.0, dt);

        // Stairs lift the capsule in jerks. The body follows more gently.
        let place = ctx.transform();
        if let (Some(before), false) = (self.height, falling) {
            self.drop = (self.drop + before - place.translation.z).clamp(-40.0, 40.0);
        }
        self.height = Some(place.translation.z);
        self.drop = damp(self.drop, 0.0, 16.0, dt);
        ctx.world.set_relative_transform(self.body.cast(), Transform::at(Vec3::Z * (FEET + self.drop)));

        // The head looks where the player does, as far as a neck can turn.
        let view = ctx.world.player.control_rotation;
        let aside = wrap_degrees(view.yaw - place.rotator().yaw);
        let target = if aside.abs() > 110.0 { 0.0 } else { aside.clamp(-65.0, 65.0) };
        self.look.yaw = damp(self.look.yaw, target, 8.0, dt);
        self.look.pitch = damp(self.look.pitch, (view.pitch * 0.5).clamp(-20.0, 25.0), 8.0, dt);

        let (pace, look) = (self.pace, self.look);
        if let Some(motor) = ctx.get_mut(self.motor) {
            let effort = (pace / self.sprint_speed).min(1.2);
            motor.pitch = 0.7 + 0.8 * effort;
            motor.volume = -9.0 + 10.0 * effort;
        }
        let all_found = embers_left(ctx.world) == 0;
        if all_found && !self.cheered {
            ctx.world.play_sound_on(self.cheer_sound.as_str(), self.body.cast());
        }
        if let Some(body) = ctx.get_mut(self.body) {
            body.set("speed", pace);
            body.set("falling", f32::from(falling));
            body.set("rising", f32::from(velocity.z > 0.0));
            body.turn("head", look);
            body.feet_on_ground = if falling { 0.0 } else { 1.0 };
            if all_found && !std::mem::replace(&mut self.cheered, true) {
                body.play("Cheer", Some("chest"), 0.2);
            }
        }
    }
}
