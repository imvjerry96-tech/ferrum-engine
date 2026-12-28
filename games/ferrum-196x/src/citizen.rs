//! Citizen: the civilian the whole district revolves around. Wanders its block,
//! cries for help when an Anomaly closes in (which alerts the nearest Hunter),
//! and gets devoured — respawning at home — when an Anomaly's bite lands.

use ferrum_engine::{
    Actor, Ctx, Handle, LinearColor, Object, Transform, Value, Vec3,
    components::{Capsule, CharacterMovement, StaticMesh},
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
    /// Wander clock: drives the patrol direction.
    t: f32,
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
            t: 0.0,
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
        let body = StaticMesh {
            mesh: crate::art::CITIZEN_MESH.into(),
            tint: LinearColor::new(0.35, 0.65, 0.30),
            ..Default::default()
        };
        ctx.attach("Body", body, root, Transform::IDENTITY);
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
        let speed = if self.panic { 1.4 } else { 1.0 };
        if let Some(movement) = ctx.get_mut(self.movement) {
            movement.max_walk_speed = 220.0 * speed;
            movement.add_input(Vec3::new(self.t.sin(), self.t.cos(), 0.0));
        }
    }
}