//! The things that move, glow and open.

use std::f32::consts::TAU;
use std::sync::Arc;

use ferrum_asset::{Geometry, Material, Mesh, Point};
use ferrum_core::math::damp;
use ferrum_core::Vec2;
use ferrum_engine::{
    Actor, ActorId, Component, ComponentId, Ctx, Handle, LinearColor, Name, Object, Quat, Rotator, TickGroup, Transform, Vec3, World,
    components::{BoxTrigger, Cloth, Label, Particles, PointLightComponent, SceneComponent, SkeletalMesh, Speaker, StaticMesh, WaterSurface},
};

const GATE_HEIGHT: f32 = 250.0;
const FIRE: LinearColor = LinearColor::new(1.0, 0.42, 0.1);

pub fn embers_left(world: &World) -> usize {
    world.actors_of_type::<Ember>().filter(|(id, _)| world.is_alive(*id)).count()
}

/// A floating spark. Collected by walking into it.
#[derive(Object)]
pub struct Ember {
    #[property(category = "Sound", asset = "sound")]
    taken_sound: Name,
    spin: Handle<SceneComponent>,
}

impl Default for Ember {
    fn default() -> Self {
        Self { taken_sound: "sounds/ember_taken.ron".into(), spin: Handle::default() }
    }
}

impl Actor for Ember {
    fn construct(&mut self, ctx: &mut Ctx) {
        let root = ctx.add("Trigger", BoxTrigger { half_extent: Vec3::splat(45.0) }).cast();
        self.spin = ctx.attach("Spin", SceneComponent, root, Transform::IDENTITY);
        let glow =
            |strength| StaticMesh { emissive: strength, cast_shadow: false, ..StaticMesh::visual("Sphere", FIRE) };
        ctx.attach("Heart", glow(2.6), self.spin.cast(), Transform::IDENTITY.with_scale(Vec3::splat(0.26)));
        for i in 0..3 {
            let angle = i as f32 / 3.0 * TAU;
            let at = Vec3::new(angle.cos(), angle.sin(), 0.0) * 28.0;
            ctx.attach("Spark", glow(2.6), self.spin.cast(), Transform::at(at).with_scale(Vec3::splat(0.08)));
        }
        let light = PointLightComponent {
            intensity: 5.0,
            color: FIRE,
            attenuation_radius: 500.0,
            source_radius: 12.0,
            ..Default::default()
        };
        ctx.attach("Light", light, root, Transform::IDENTITY);
        ctx.attach("Sparks", Particles::new("effects/ember.ron"), root, Transform::IDENTITY);
        ctx.attach("Hum", Speaker::new("sounds/ember.ron"), root, Transform::IDENTITY);
    }

    fn tick(&mut self, ctx: &mut Ctx, _: f32) {
        let time = ctx.world.time() as f32;
        let float = Transform::at(Vec3::Z * 8.0 * (time * 2.0).sin());
        let turned = float.with_rotation(Rotator::new(18.0, time * 140.0, 0.0));
        ctx.world.set_relative_transform(self.spin.cast(), turned);
    }

    fn runs_at_guests(&self) -> bool {
        true
    }

    fn begin_overlap(&mut self, ctx: &mut Ctx, other: ActorId) {
        if ctx.world.is_player(other) {
            let here = Transform::at(ctx.location());
            ctx.world.spawn_effect("effects/ember_taken.ron", here);
            let sound = ctx.world.play_sound(self.taken_sound.as_str(), here.translation);
            // The fewer are left, the higher it rings, and the more of the
            // music is heard.
            let left = embers_left(ctx.world).saturating_sub(1) as f32;
            if let Some(sound) = ctx.world.sound_mut(sound) {
                sound.pitch = (-left / 12.0).exp2();
            }
            ctx.world.music.intensity = 1.0 / (1.0 + left * 0.45);
            ctx.destroy();
        }
    }
}

/// A platform that travels back and forth, resting at both ends.
#[derive(Object)]
pub struct Lift {
    /// From where it is placed to the other end.
    #[property(category = "Lift")]
    travel: Vec3,
    /// How long one way takes, in seconds.
    #[property(category = "Lift", min = 0.1)]
    duration: f32,
    #[property(category = "Lift", min = 0.0)]
    rest: f32,
    #[property(category = "Sound", asset = "sound")]
    stop_sound: Name,
    start: Transform,
    chain: Handle<Speaker>,
    moves: bool,
}

impl Default for Lift {
    fn default() -> Self {
        Self {
            travel: Vec3::Z * 300.0,
            duration: 3.0,
            rest: 1.5,
            stop_sound: "sounds/lift_stop.ron".into(),
            start: Transform::IDENTITY,
            chain: Handle::default(),
            moves: false,
        }
    }
}

impl Actor for Lift {
    fn construct(&mut self, ctx: &mut Ctx) {
        let root = ctx.add("Mesh", StaticMesh { movable: true, ..Default::default() }).cast();
        self.chain = ctx.attach("Chain", Speaker::off("sounds/lift.ron"), root, Transform::IDENTITY);
    }

    fn begin_play(&mut self, ctx: &mut Ctx) {
        self.start = ctx.transform();
    }

    fn tick(&mut self, ctx: &mut Ctx, _: f32) {
        let one_way = self.duration + self.rest;
        let time = ctx.world.time() as f32 % (2.0 * one_way);
        let share = ((time % one_way - self.rest) / self.duration).clamp(0.0, 1.0);
        let eased = share * share * (3.0 - 2.0 * share);
        let along = if time < one_way { eased } else { 1.0 - eased };
        let mut transform = self.start;
        transform.translation += self.travel * along;
        ctx.set_transform(transform);

        let moves = share > 0.0 && share < 1.0;
        if std::mem::replace(&mut self.moves, moves) && !moves {
            ctx.world.play_sound(self.stop_sound.as_str(), transform.translation);
        }
        // The chain runs as fast as the platform.
        if let Some(chain) = ctx.get_mut(self.chain) {
            chain.active = moves;
            chain.pitch = 0.6 + 2.4 * share * (1.0 - share);
        }
    }

    fn runs_at_guests(&self) -> bool {
        true
    }
}

/// A door that sinks into the ground once every ember is found.
#[derive(Object)]
pub struct Gate {
    #[property(category = "Sound", asset = "sound")]
    end_sound: Name,
    #[saved]
    sunk: f32,
    dust: Handle<Particles>,
    rumble: Handle<Speaker>,
    hint: Handle<Label>,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            end_sound: "sounds/gate_shut.ron".into(),
            sunk: 0.0,
            dust: Handle::default(),
            rumble: Handle::default(),
            hint: Handle::default(),
        }
    }
}

impl Actor for Gate {
    fn construct(&mut self, ctx: &mut Ctx) {
        let mesh = StaticMesh { movable: true, collision: true, ..StaticMesh::model("models/gate.ron") };
        let root = ctx.add("Mesh", mesh).cast();
        self.dust = ctx.attach("Dust", Particles::off("effects/gate_dust.ron"), root, Transform::IDENTITY);
        self.rumble = ctx.attach("Rumble", Speaker::off("sounds/gate.ron"), root, Transform::IDENTITY);
        // Tells whoever comes too early what is missing.
        let hint = Label { reach: 800.0, ..Label::new("engine/label.ron", "#hint.gate") };
        self.hint = ctx.attach("Hint", hint, root, Transform::at(Vec3::new(-40.0, 0.0, 175.0)));
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        let mut transform = ctx.transform();
        let is_open = embers_left(ctx.world) == 0;
        let moves = is_open && self.sunk < GATE_HEIGHT;
        if let Some(hint) = ctx.get_mut(self.hint) {
            hint.visible = !is_open;
        }
        if moves {
            let step = (110.0 * dt).min(GATE_HEIGHT - self.sunk);
            self.sunk += step;
            transform.translation.z -= step;
            ctx.set_transform(transform);
            if self.sunk >= GATE_HEIGHT {
                ctx.world.play_sound(self.end_sound.as_str(), transform.translation + Vec3::Z * GATE_HEIGHT);
            }
        }
        // Dust comes from the slot in the ground, which stays where it is.
        transform.translation.z += self.sunk - GATE_HEIGHT * 0.5;
        ctx.world.place_component(self.dust.cast(), transform);
        ctx.world.place_component(self.rumble.cast(), transform);
        if let Some(rumble) = ctx.get_mut(self.rumble) {
            rumble.active = moves;
        }
        if let Some(dust) = ctx.get_mut(self.dust) {
            dust.active = moves;
        }
    }
}

/// The lamp in the middle of the pool: a fire in a ball of glass that grows
/// with every ember.
#[derive(Object)]
pub struct Beacon {
    #[property(category = "Sound", asset = "sound")]
    lit_sound: Name,
    #[property(category = "Sound", asset = "sound")]
    fireworks_sound: Name,
    fire: Handle<Particles>,
    light: Handle<PointLightComponent>,
    crackle: Handle<Speaker>,
    total: usize,
    #[saved]
    glow: f32,
    #[saved]
    is_lit: bool,
    #[saved]
    celebrated: bool,
}

impl Default for Beacon {
    fn default() -> Self {
        Self {
            lit_sound: "sounds/beacon.ron".into(),
            fireworks_sound: "sounds/fireworks.ron".into(),
            fire: Handle::default(),
            light: Handle::default(),
            crackle: Handle::default(),
            total: 0,
            glow: 0.0,
            is_lit: false,
            celebrated: false,
        }
    }
}

impl Actor for Beacon {
    fn construct(&mut self, ctx: &mut Ctx) {
        let glass =
            StaticMesh { cast_shadow: false, material: "materials/glass.ron".into(), ..StaticMesh::model("Sphere") };
        let root = ctx.add("Glass", glass).cast();
        let light = PointLightComponent {
            intensity: 0.0,
            color: FIRE,
            attenuation_radius: 2500.0,
            source_radius: 30.0,
            ..Default::default()
        };
        self.light = ctx.attach("Light", light, root, Transform::IDENTITY);
        self.fire = ctx.attach("Fire", Particles::off("effects/flame.ron"), root, Transform::IDENTITY);
        self.crackle = ctx.attach("Crackle", Speaker::off("sounds/fire.ron"), root, Transform::IDENTITY);
    }

    fn begin_play(&mut self, ctx: &mut Ctx) {
        self.total = embers_left(ctx.world);
        ctx.world.ui.set("embers.total", self.total as f32);
    }

    fn tick_group(&self) -> TickGroup {
        TickGroup::PostPhysics
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        let left = embers_left(ctx.world);
        ctx.world.ui.set("embers.left", left as f32);
        ctx.world.ui.set("embers.found", (self.total - left.min(self.total)) as f32);
        ctx.world.ui.set("embers.lit", left == 0);
        // Every ember adds a little, and the last one makes it blaze.
        let share = (self.total - left.min(self.total)) as f32 / self.total.max(1) as f32;
        let target = if left == 0 { 1.0 } else { share * 0.3 };
        self.glow = damp(self.glow, target, 1.5, dt);
        let glow = self.glow;
        let time = ctx.world.time() as f32;
        let flicker = 1.0 + 0.1 * (time * 11.0).sin() * (time * 7.3).sin() + 0.06 * (time * 23.0).sin();
        if let Some(light) = ctx.get_mut(self.light) {
            light.intensity = glow * 120.0 * flicker;
        }
        if let Some(fire) = ctx.get_mut(self.fire) {
            fire.active = share > 0.0;
        }
        if let Some(crackle) = ctx.get_mut(self.crackle) {
            crackle.active = share > 0.0;
            crackle.volume = -14.0 + 16.0 * glow;
        }
        if left == 0 && !std::mem::replace(&mut self.is_lit, true) {
            let place = ctx.location();
            ctx.world.play_sound(self.lit_sound.as_str(), place);
        }
        let size = 0.22 + 0.3 * glow;
        let place = Transform::at(Vec3::NEG_Z * 40.0 * size).with_scale(Vec3::splat(size));
        ctx.world.set_relative_transform(self.fire.cast(), place);
        if left == 0 && self.glow > 0.4 && !std::mem::replace(&mut self.celebrated, true) {
            let above = Transform::at(ctx.location() + Vec3::Z * 80.0);
            ctx.world.spawn_effect("effects/fireworks.ron", above);
            ctx.world.play_sound(self.fireworks_sound.as_str(), above.translation + Vec3::Z * 600.0);
        }
    }
}

/// What the vault behind the gate was keeping. Reaching it wins the game.
#[derive(Object)]
pub struct Treasure {
    #[property(category = "Sound", asset = "sound")]
    found_sound: Name,
    #[property(category = "Interface", asset = "widget")]
    screen: Name,
    #[saved]
    is_found: bool,
}

impl Default for Treasure {
    fn default() -> Self {
        Self { found_sound: "sounds/beacon.ron".into(), screen: "ui/victory.ron".into(), is_found: false }
    }
}

impl Actor for Treasure {
    fn construct(&mut self, ctx: &mut Ctx) {
        let mesh = StaticMesh { roughness: 0.12, metallic: 1.0, ..StaticMesh::model("Sphere") };
        let root = ctx.add("Mesh", mesh).cast();
        ctx.attach("Trigger", BoxTrigger { half_extent: Vec3::new(120.0, 200.0, 150.0) }, root, Transform::IDENTITY);
    }

    fn begin_overlap(&mut self, ctx: &mut Ctx, other: ActorId) {
        if ctx.world.is_player(other) && embers_left(ctx.world) == 0 && !std::mem::replace(&mut self.is_found, true) {
            let time = ctx.world.time() as f32;
            ctx.world.ui.set("game.time", time);
            // What begins with `saved.` is still known the next time.
            let best = ctx.world.ui.number("saved.best");
            let is_record = best == 0.0 || time < best;
            ctx.world.ui.set("game.record", is_record);
            if is_record {
                ctx.world.ui.set("saved.best", time);
            }
            ctx.world.ui.show(self.screen.as_str());
            let place = ctx.location();
            ctx.world.play_sound(self.found_sound.as_str(), place);
        }
    }
}

/// A crate that bursts into chunks when hit hard or touched by a player.
#[derive(Default, Object)]
pub struct Breakable {
    #[property(category = "Breaking", min = 1)]
    pieces: i32,
    /// How fast the crate has to be moving, or be touched, to burst.
    #[property(category = "Breaking", min = 0.0)]
    burst_speed: f32,
    mesh: Handle<StaticMesh>,
    broken: bool,
}

impl Actor for Breakable {
    fn construct(&mut self, ctx: &mut Ctx) {
        if self.pieces < 1 {
            self.pieces = 8;
        }
        if self.burst_speed <= 0.0 {
            self.burst_speed = 400.0;
        }
        self.mesh = ctx.add("Mesh", StaticMesh { simulate_physics: true, ..StaticMesh::default() });
        let root = self.mesh.cast();
        ctx.attach("Trigger", BoxTrigger { half_extent: Vec3::splat(70.0) }, root, Transform::IDENTITY);
    }

    fn tick(&mut self, ctx: &mut Ctx, _: f32) {
        if self.broken {
            return;
        }
        let (body, _) = match ctx.world.body_of(self.mesh.cast()) {
            Some(found) => found,
            None => return,
        };
        let speed = ctx.world.physics.velocity(body).length();
        if speed > self.burst_speed {
            self.broken = true;
            self.scorch(ctx);
            ctx.world.shatter(ctx.actor, self.pieces.max(1) as u32, speed);
        }
    }

    fn begin_overlap(&mut self, ctx: &mut Ctx, other: ActorId) {
        let speed = ctx.world.speed_of(other);
        if !self.broken && speed > self.burst_speed {
            self.broken = true;
            self.scorch(ctx);
            ctx.world.shatter(ctx.actor, self.pieces.max(1) as u32, speed * 1.5);
        }
    }
}

impl Breakable {
    /// A scorch mark left on the floor where the crate stood.
    fn scorch(&self, ctx: &mut Ctx) {
        let here = ctx.location();
        if let Some((floor, _)) = ctx.world.ground_at(here.x, here.y) {
            ctx.world
                .stamp_decal(Vec3::new(here.x, here.y, floor + 0.5), Vec3::Z, 60.0, 8.0)
                .ok();
        }
    }
}

/// An arcade car: throttle pushes it along its nose, steer turns it.
#[derive(Default, Object)]
pub struct Car {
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
    /// One wheel's radius, in cm.
    #[property(category = "Driving", min = 1.0)]
    pub wheel_radius: f32,
    /// Distance between the left and right wheels, in cm.
    #[property(category = "Driving", min = 1.0)]
    pub track: f32,
    /// Distance between the front and rear axles, in cm.
    #[property(category = "Driving", min = 1.0)]
    pub wheelbase: f32,
    /// How far the wheels have rolled, in radians.
    #[property(category = "Driving")]
    pub spin: f32,
    pulse: u8,
    last_spin: f32,
    last_place: Vec3,
    steer_angle: f32,
    mesh: Handle<StaticMesh>,
}

impl Actor for Car {
    fn construct(&mut self, ctx: &mut Ctx) {
        if self.accel <= 0.0 {
            self.accel = 900.0;
        }
        if self.steer_rate <= 0.0 {
            self.steer_rate = 2.0;
        }
        if self.top_speed <= 0.0 {
            self.top_speed = 900.0;
        }
        if self.wheel_radius <= 0.0 {
            self.wheel_radius = 30.0;
        }
        if self.track <= 0.0 {
            self.track = 120.0;
        }
        if self.wheelbase <= 0.0 {
            self.wheelbase = 160.0;
        }
        // The wheels are drawn under a name this car fills in; a plane stands in
        // until the first tick has something to show.
        if ctx.world.assets().mesh("CarWheels").is_err() {
            let plane = ctx.world.assets().mesh("Plane").expect("planes are built in");
            ctx.world.assets().remember_mesh("CarWheels", plane);
        }
        self.mesh = ctx.add("Mesh", StaticMesh { simulate_physics: true, mass_kg: 400.0, ..StaticMesh::default() });
        ctx.add("Look", StaticMesh { mesh: "CarWheels".into(), collision: false, ..StaticMesh::default() });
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
        let grip = (along / (self.top_speed * 0.4)).clamp(-1.0, 1.0);
        let turn = -self.steer * self.steer_rate * grip * dt;
        let cos = turn.cos();
        let sin = turn.sin();
        let vx = vel.x * cos - vel.y * sin;
        let vy = vel.x * sin + vel.y * cos;
        vel.x = vx;
        vel.y = vy;
        ctx.world.physics.set_velocity(body, vel);
        ctx.world.physics.set_rotation(body, Rotator::from_yaw(Rotator::from_quat(ctx.transform().rotation).yaw + turn).to_quat());
        let radius = self.wheel_radius.max(1.0);
        self.spin += along * dt / radius;
        self.steer_angle += (self.steer * 0.5 - self.steer_angle) * (dt * 10.0).min(1.0);
        self.wheel_pulse(ctx);
    }
}

/// The car's body box and four wheels, rebuilt so they roll.
impl Car {
    /// Ten times a second, and only while the car actually moves: swapping a
    /// cached mesh sixty times a second shakes the caches the footsteps read.
    fn wheel_pulse(&mut self, ctx: &mut Ctx) {
        let here = ctx.transform();
        let moving = (self.spin - self.last_spin).abs() > 1e-4
            || here.translation.distance_squared(self.last_place) > 1e-2;
        self.pulse = (self.pulse + 1) % 6;
        if !moving || self.pulse != 0 {
            return;
        }
        self.last_spin = self.spin;
        self.last_place = here.translation;
        self.draw_wheels(ctx);
    }

    fn draw_wheels(&mut self, ctx: &mut Ctx) {
        const SEGMENTS: u32 = 10;
        let here = ctx.transform();
        let rotation = here.rotation;
        let radius = self.wheel_radius.max(1.0);
        let half_track = self.track * 0.5;
        let half_base = self.wheelbase * 0.5;
        // The wheels touch the floor under the car, wherever that is.
        let drop = -(here.translation.z - radius);
        let width = radius * 0.6;
        let mut points = Vec::with_capacity(8 + 4 * (SEGMENTS as usize * 2 + 2));
        let mut indices = Vec::with_capacity(12 + 4 * (SEGMENTS as usize * 4));
        let box_center = here.translation + rotation * Vec3::new(0.0, 0.0, drop * 0.5 + 10.0);
        let box_size = Vec3::new(self.wheelbase + 40.0, self.track + 10.0, (-drop + 20.0).max(30.0));
        let base = points.len() as u32;
        for sz in [-1.0, 1.0] {
            for sy in [-1.0, 1.0] {
                for sx in [-1.0, 1.0] {
                    let local = Vec3::new(sx * box_size.x * 0.5, sy * box_size.y * 0.5, sz * box_size.z * 0.5);
                    points.push(Point { position: box_center + rotation * local, uv: Vec2::ZERO, ..Point::default() });
                }
            }
        }
        indices.extend_from_slice(&[
            [base + 0, base + 1, base + 3], [base + 0, base + 3, base + 2],
            [base + 4, base + 6, base + 7], [base + 4, base + 7, base + 5],
            [base + 0, base + 4, base + 5], [base + 0, base + 5, base + 1],
            [base + 2, base + 3, base + 7], [base + 2, base + 7, base + 6],
            [base + 0, base + 2, base + 6], [base + 0, base + 6, base + 4],
            [base + 1, base + 5, base + 7], [base + 1, base + 7, base + 3],
        ].concat());
        for (front, side) in [(true, -1.0), (true, 1.0), (false, -1.0), (false, 1.0)] {
            let steer = Quat::from_axis_angle(Vec3::Z, if front { self.steer_angle } else { 0.0 });
            let axle = rotation * steer;
            let center = here.translation
                + rotation * Vec3::new(if front { half_base } else { -half_base }, side * half_track, drop);
            let inner = points.len() as u32;
            for k in 0..SEGMENTS {
                let angle = k as f32 * TAU / SEGMENTS as f32 + self.spin;
                for edge in [-1.0, 1.0] {
                    let local = Vec3::new(edge * width * 0.5, radius * angle.cos(), radius * angle.sin());
                    points.push(Point { position: center + axle * local, uv: Vec2::ZERO, ..Point::default() });
                }
            }
            let cap_a = points.len() as u32;
            points.push(Point { position: center + axle * Vec3::new(-width * 0.5, 0.0, 0.0), uv: Vec2::ZERO, ..Point::default() });
            let cap_b = points.len() as u32;
            points.push(Point { position: center + axle * Vec3::new(width * 0.5, 0.0, 0.0), uv: Vec2::ZERO, ..Point::default() });
            for k in 0..SEGMENTS {
                let a = inner + k * 2;
                let b = inner + ((k + 1) % SEGMENTS) * 2;
                indices.extend_from_slice(&[[a, b, b + 1], [a, b + 1, a + 1], [cap_a, b, a], [cap_b, a + 1, b + 1]].concat());
            }
        }
        let geometry = Geometry {
            points,
            indices,
            ..Geometry { points: Vec::new(), skin: Vec::new(), indices: Vec::new(), material: 0, passable: true, relief: None, morphs: Vec::new(), weights: Vec::new() }
        };
        let mesh = Mesh::build("CarWheels", vec![geometry], vec![Arc::new(Material::default())], None);
        ctx.world.assets().remember_mesh("CarWheels", Arc::new(mesh));
    }
}

/// A banner of cloth hanging in the courtyard, rebuilt into a mesh every tick.
#[derive(Default, Object)]
pub struct Sheet;

impl Actor for Sheet {
    fn construct(&mut self, ctx: &mut Ctx) {
        // The sheet is drawn under a name the cloth fills in; a plane stands in
        // until the first tick has something to show.
        if ctx.world.assets().mesh("ClothSheet").is_err() {
            let plane = ctx.world.assets().mesh("Plane").expect("planes are built in");
            ctx.world.assets().remember_mesh("ClothSheet", plane);
        }
        let mut cloth = Cloth::default();
        cloth.sheet = "ClothSheet".into();
        ctx.add("Cloth", cloth);
        ctx.add("Look", StaticMesh { mesh: "ClothSheet".into(), collision: false, ..StaticMesh::default() });
    }
}

/// The pool's water: a sheet of waves drawn over the pool.
#[derive(Default, Object)]
pub struct PondWater;

impl Actor for PondWater {
    fn construct(&mut self, ctx: &mut Ctx) {
        if ctx.world.assets().mesh("WaterSheet").is_err() {
            let plane = ctx.world.assets().mesh("Plane").expect("planes are built in");
            ctx.world.assets().remember_mesh("WaterSheet", plane);
        }
        let mut surface = WaterSurface::default();
        surface.span_x = 800.0;
        surface.span_y = 600.0;
        surface.amp = 3.0;
        surface.sheet = "WaterSheet".into();
        ctx.add("WaterSurface", surface);
        ctx.add("Look", StaticMesh { mesh: "WaterSheet".into(), collision: false, ..StaticMesh::default() });
    }
}

/// Hair that hangs from a robot's head: cards rebuilt as the head moves.
#[derive(Object)]
pub struct Hair {
    /// The robot the hair follows; the first robot when empty.
    #[property(category = "Hair")]
    pub target: Name,
    /// The joint on the robot the hair hangs from.
    #[property(category = "Hair")]
    pub head: Name,
    /// How many cards of hair there are.
    #[property(category = "Hair", min = 2)]
    pub strands: i32,
    /// How long each card is, in cm.
    #[property(category = "Hair", min = 1.0)]
    pub length: f32,
    pulse: u8,
}

impl Default for Hair {
    fn default() -> Self {
        Self { target: Name::default(), head: "head".into(), strands: 14, length: 60.0, pulse: 0 }
    }
}

impl Component for Hair {
    fn tick_group(&self) -> Option<TickGroup> {
        Some(TickGroup::PostPhysics)
    }

    fn tick(&mut self, ctx: &mut Ctx, _this: ComponentId, _dt: f32) {
        // Rebuilding the cards every tick is wasted work; ten times a second is
        // already smoother than the eye.
        self.pulse = (self.pulse + 1) % 6;
        if self.pulse != 0 {
            return;
        }
        let Some(head) = self.head_here(ctx.world) else { return; };
        let strands = self.strands.max(2) as usize;
        let mut points = Vec::with_capacity(strands * 4);
        let mut indices = Vec::with_capacity(strands * 6);
        for card in 0..strands {
            let angle = card as f32 * TAU / strands as f32;
            let dir = Vec3::new(angle.cos(), angle.sin(), -0.35).normalize();
            let side = dir.cross(Vec3::Z).normalize() * 4.0;
            let end = head.translation + dir * self.length + Vec3::new(0.0, 0.0, -self.length * 0.25);
            let base = points.len() as u32;
            points.push(Point { position: head.translation + side, uv: Vec2::ZERO, ..Point::default() });
            points.push(Point { position: head.translation - side, uv: Vec2::ZERO, ..Point::default() });
            points.push(Point { position: end + side * 0.6, uv: Vec2::ZERO, ..Point::default() });
            points.push(Point { position: end - side * 0.6, uv: Vec2::ZERO, ..Point::default() });
            indices.extend_from_slice(&[[base, base + 1, base + 3], [base, base + 3, base + 2]].concat());
        }
        let geometry = Geometry {
            points,
            indices,
            ..Geometry { points: Vec::new(), skin: Vec::new(), indices: Vec::new(), material: 0, passable: true, relief: None, morphs: Vec::new(), weights: Vec::new() }
        };
        let mesh = Mesh::build("HairSheet", vec![geometry], vec![Arc::new(Material::default())], None);
        ctx.world.assets().remember_mesh("HairSheet", Arc::new(mesh));
    }
}

impl Hair {
    /// Where the head the hair follows is, in the world.
    fn head_here(&self, world: &World) -> Option<Transform> {
        let id = if self.target.as_str().is_empty() {
            *world.actors_of_class("Robot").first()?
        } else {
            world.actor_ids().into_iter().find(|id| world.actor_name(*id) == self.target.as_str())?
        };
        let body = world.find_component::<SkeletalMesh>(id)?;
        world.component::<SkeletalMesh>(body)?.joint(self.head.as_str())
    }
}

/// An actor wearing hair: a sheet of cards the renderer can see.
#[derive(Default, Object)]
pub struct HairCap;

impl Actor for HairCap {
    fn construct(&mut self, ctx: &mut Ctx) {
        // The cards are drawn under a name the component fills in; a plane stands
        // in until the first tick has something to show.
        if ctx.world.assets().mesh("HairSheet").is_err() {
            let plane = ctx.world.assets().mesh("Plane").expect("planes are built in");
            ctx.world.assets().remember_mesh("HairSheet", plane);
        }
        ctx.add("Hair", Hair::default());
        ctx.add("Look", StaticMesh { mesh: "HairSheet".into(), collision: false, ..StaticMesh::default() });
    }
}
