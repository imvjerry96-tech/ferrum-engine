//! The first Hunter: a capsule that walks, jumps and sprints, with the
//! camera on a spring arm behind it. Placeholder body until Phase 8 art.

use ferrum_engine::{
    Name,
    Actor, ActorId, Ctx, Handle, LinearColor, Object, Rotator, Transform, Value, Vec3,
    components::{Camera, Capsule, CharacterMovement, SkeletalMesh, SpringArm, StaticMesh},
};

/// Experience lost when a Hunter dies (GDD: death costs XP, respawn at start).
const XP_PENALTY: f32 = 50.0;
/// Experience earned per Anomaly killed.
const KILL_XP: f32 = 25.0;
/// Where a dead Hunter wakes: the district's PlayerStart.
const START: Vec3 = Vec3::new(1200.0, 0.0, 100.0);
/// Countdown on the HUD between death and the pod rising.
const RESPAWN_S: f32 = 4.0;
/// How long the pod takes to rise out of the ground with the hunter inside.
const RISE_S: f32 = 1.4;
/// Distance at which a citizen's alert counts as reached.
const ARRIVE: f32 = 200.0;
/// How close the Hunter must stand to tap into a car.
const ENTER_RANGE: f32 = 250.0;
/// How close an Anomaly must be for a bot to fight it instead of sieging
/// the nearest nest.
const SIEGE_RANGE: f32 = 600.0;
/// Fight-mode engagement window: the pack closes on anomalies this far
/// instead of ignoring everything past the melee window.
const ENGAGE_R: f32 = 14000.0;
/// Beyond this distance bots route over the waypoint graph, not straight.
const ROUTE_S: f32 = 4000.0;
/// A pack within this range holds bots off the nest grind.
const DISTRACT_S: f32 = 3500.0;

/// A jump pressed slightly too early still counts on landing.
const JUMP_MEMORY: f32 = 0.12;

/// Half the collision capsule's cylinder, and its radius.
const HALF_HEIGHT: f32 = 80.0;
const RADIUS: f32 = 34.0;

/// Base kit numbers: class multipliers apply on top of these so switching
/// class mid-lobby never compounds.
const BASE_WALK: f32 = 480.0;
const BASE_SPRINT: f32 = 760.0;
const BASE_DAMAGE: f32 = 40.0;
const BASE_COOLDOWN: f32 = 0.6;
const BASE_HP: f32 = 100.0;

// Walk the waypoint graph instead of a flat patrol list (slice 27).
use crate::path;

/// The reach gates for grinding a nest: given the nest's height and hiding
/// place, which Hunter class can actually land a hit. Pure so the rules are
/// testable without a world. `Some(reason)` = this Hunter misses; `None` =
/// it can hit. No caller-side exceptions: the old `|| is_nest` escape and the
/// massed-assault override are gone, so these gates decide every swing.
pub(crate) fn nest_miss(
    nest_z: f32,
    in_water: bool,
    cls: f32,
    hunter_z: f32,
) -> Option<&'static str> {
    if nest_z > 400.0 && cls != 5.0 && hunter_z < 250.0 {
        Some("roof nest: jetpack or climb")
    } else if in_water && cls != 4.0 {
        Some("water hides the nest: laser or orbital")
    } else if (nest_z - hunter_z).abs() > 500.0 {
        Some("out of reach")
    } else {
        None
    }
}

/// Half-angle (as a cosine) of the cone the swing's aim must fall inside to
/// poke a nest: wide enough to feel forgiving, narrow enough that aiming at
/// an anomaly across the plaza does not grind the nest underfoot.
const NEST_AIM_COS: f32 = 0.5;

/// Index of the nest a swing should poke: the closest living nest inside
/// `reach` whose direction from `me` lies within the aim cone. Pure so the
/// targeting is testable without a world.
fn pick_swing_nest(me: Vec3, aim: Vec3, reach: f32, nests: &[Vec3]) -> Option<usize> {
    let aim = aim.normalize_or_zero();
    let mut best: Option<(usize, f32)> = None;
    for (i, p) in nests.iter().enumerate() {
        let d = p.distance(me);
        if d >= reach {
            continue;
        }
        let dir = (p - me).normalize_or_zero();
        if dir.dot(aim) <= NEST_AIM_COS {
            continue;
        }
        if best.map_or(true, |(_, bd)| d < bd) {
            best = Some((i, d));
        }
    }
    best.map(|(i, _)| i)
}

/// One of the six Hunters on the board.
#[derive(Object)]
pub struct Hunter {
    /// Set by the referee when a burned reactor blacks the district out.
    #[property(category = "State")]
    pub blacked: f32,
    /// 0 = alive, 1 = dead (respawn countdown), 2 = rising from the pod.
    #[state]
    pub phase: i32,
    /// Spawn position, captured on the first tick: bots pop back here when
    /// they die instead of riding the player's pod.
    home_x: f32,
    home_y: f32,
    home_z: f32,
    /// Previous position, to pick Walk vs Idle clip.
    last_pos: Vec3,
    #[state]
    pub dead_t: f32,
    #[state]
    pub rise_t: f32,
    #[property(category = "Movement", min = 0.0)]
    walk_speed: f32,
    #[property(category = "Movement", min = 0.0)]
    sprint_speed: f32,
    /// Degrees per unit of mouse movement.
    #[property(category = "Input", min = 0.0)]
    look_sensitivity: f32,
    /// Hit points per swing.
    #[property(category = "Combat", min = 0.0)]
    attack_damage: f32,
    /// Reach of the swing, in centimetres.
    #[property(category = "Combat", min = 0.0)]
    attack_range: f32,
    /// Seconds between swings.
    #[property(category = "Combat", min = 0.0)]
    attack_cooldown: f32,
    /// Lingering plague burn: ticks down after the cloud lets go.
    /// Scout arrow cooldown.
    arrow_cd: f32,
    pub dot_t: f32,
    pub dot_dps: f32,
    dot_log: f32,
    /// Current hit points; Anomalies poke this through "damage".
    #[property(category = "Health", min = 0.0)]
    pub hp: f32,
    #[property(category = "Health", min = 1.0)]
    pub max_hp: f32,
    /// Damage applied since the last tick.
    #[property(category = "Health", min = 0.0)]
    pub damage: f32,
    /// Hunt score: earned per Anomaly killed, lost on death.
    #[property(category = "Health", min = 0.0)]
    pub xp: f32,
    /// Tech-tree credits: kills and nest grind fund kit purchases.
    #[property(category = "Faction", min = 0.0)]
    pub credits: f32,
    /// Set by a citizen's cry: run here when the player isn't steering.
    #[property(category = "Alert")]
    pub alerted: bool,
    #[property(category = "Alert")]
    pub alert_x: f32,
    #[property(category = "Alert")]
    pub alert_y: f32,

    /// 1 = AI Hunter: steers at the nearest Anomaly and swings on its own.
    #[property(category = "Faction")]
    pub bot: f32,
    /// 0 = Rifle, 1 = Scout (fast, light, rapid), 2 = Heavy (slow, hard, thick).
    #[property(category = "Faction")]
    pub cls: f32,
    /// Body mesh handle, retargeted when the kit changes class.
    pub body: Handle<SkeletalMesh>,
    /// Faction number: 0 Hunters, 1 Anomalies, 2 civilians.
    #[property(category = "Faction")]
    pub team: f32,
    /// Clock for the climb probe (F196X_CLIMB).
    #[state]
    climb_stage: f32,
    /// Seconds blocked so far; past 1.2 the bot arcs around the blocker.
    #[state]
    arc_t: f32,
    /// Which way the arc leans: +1 / -1, flips on every re-stuck.
    #[state]
    arc_side: f32,
    /// Clock for the 1.5s progress window.
    #[state]
    probe_t: f32,
    /// Distance to the steer target when the window opened.
    #[state]
    probe_dist: f32,
    /// Index into PATROL while a Scout skirmishes from the viaduct.
    #[state]
    wp: f32,
    /// True while running toward a citizen's cry.
    #[state]
    answering: bool,
    /// Throttle for the route log.
    #[state]
    route_log: f32,
    /// Throttle for the nest tier-resist log.
    nest_log: f32,
    /// Mind-control: seconds left on the flip (set by the Anomaly).
    #[property(category = "Faction")]
    pub mind_t: f32,
    /// Orbital strike cooldown (tech tree).
    #[state]
    strike_cd: f32,
    /// Jetpack hover-climb throttle.
    #[state]
    hover_t: f32,
    /// Jetpack hover log throttle.
    #[state]
    hover_log: f32,
    movement: Handle<CharacterMovement>,
    capsule: Handle<Capsule>,
    #[state]
    jump_pressed: f32,
    #[state]
    cooldown: f32,
}

impl Default for Hunter {
    fn default() -> Self {
        Self {
            phase: 0,
            dead_t: 0.0,
            rise_t: 0.0,
            home_x: 0.0,
            home_y: 0.0,
            home_z: 0.0,
            last_pos: Vec3::ZERO,
            walk_speed: 480.0,
            sprint_speed: 760.0,
            look_sensitivity: 0.1,
            attack_damage: 40.0,
            attack_range: 350.0,
            attack_cooldown: 0.6,
            arrow_cd: 0.0,
            dot_t: 0.0,
            dot_dps: 0.0,
            dot_log: 0.0,
            hp: 100.0,
            max_hp: 100.0,
            damage: 0.0,
            xp: 0.0,
            credits: 0.0,
            alerted: false,
            alert_x: 0.0,
            alert_y: 0.0,
            strike_cd: 0.0,
            hover_t: 0.0,
            hover_log: 0.0,
            mind_t: 0.0,
            bot: 0.0,
            cls: 0.0,
            body: Handle::default(),
            team: 0.0,
            climb_stage: 0.0,
            arc_t: 0.0,
            arc_side: 1.0,
            probe_t: 0.0,
            probe_dist: 0.0,
            wp: 0.0,
            answering: false,
            route_log: 0.0,
            blacked: 0.0,
            nest_log: 0.0,
            movement: Handle::default(),
            capsule: Handle::default(),
            jump_pressed: 0.0,
            cooldown: 0.0,
        }
    }
}

impl Actor for Hunter {
    fn construct(&mut self, ctx: &mut Ctx) {
        // F196X_CLASS picks the player's kit for headless runs.
        if self.bot < 0.5
            && let Ok(c) = std::env::var("F196X_CLASS")
            && let Ok(v) = c.trim().parse::<f32>()
        {
            self.cls = v;
        }
        self.apply_kit();
        println!(
            "[class] Hunter {} id={} speed={:.0} dmg={:.0} cd={:.2} hp={:.0}",
            class_name(self.cls),
            ctx.actor.to_bits(),
            self.walk_speed,
            self.attack_damage,
            self.attack_cooldown,
            self.max_hp
        );
        let capsule = ctx.add(
            "Capsule",
            Capsule { radius: RADIUS, half_height: HALF_HEIGHT, collides: true },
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
        // Skinned humanoid from Blender; the kit mesh variants are the
        // .glb drop-in point for weaponled art later.
        let body = SkeletalMesh {
            mesh: crate::art::hero_glb(self.cls).into(),
            motion: crate::art::hero_walk(self.cls).into(),
            tint: LinearColor::new(0.75, 0.78, 0.82),
            ..Default::default()
        };
        self.body = ctx.attach("Body", body, root, Transform::IDENTITY);
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        // Walk clip while moving, Idle clip while standing.
        let here = ctx.location();
        let moved = here.distance(self.last_pos) > 0.5;
        self.last_pos = here;
        if let Some(b) = ctx.get_mut(self.body) {
            let want: Name = if moved {
                crate::art::hero_walk(self.cls).into()
            } else {
                crate::art::hero_idle(self.cls).into()
            };
            if b.motion != want {
                b.motion = want;
            }
        }
        if self.home_z == 0.0 && self.phase == 0 {
            let p = ctx.transform().translation;
            self.home_x = p.x;
            self.home_y = p.y;
            self.home_z = p.z;
        }
        // Dead: freeze in place while the countdown runs, then rise from the
        // pod at the start pad. No input, no movement, no bot brain.
        if self.phase == 1 {
            self.dead_t -= dt;
            if self.bot < 0.5 {
                ctx.world.ui.set("respawn", self.dead_t.max(0.0).round());
            }
            if self.dead_t <= 0.0 {
                if self.bot < 0.5 {
                    self.phase = 2;
                    self.rise_t = RISE_S;
                    ctx.world.ui.set("respawn", 0.0);
                    let pad = Vec3::new(START.x, START.y, -700.0);
                    ctx.world.teleport(ctx.actor, Transform::at(pad));
                    ctx.world.spawn(crate::pod::Pod::default(), Transform::at(pad));
                    println!("[hunter] pod rising at the start pad");
                } else {
                    // Bots never touch the player HUD and never ride the pod:
                    // they pop back at the spot they spawned in.
                    self.phase = 0;
                    ctx.world.teleport(ctx.actor, Transform::at(Vec3::new(self.home_x, self.home_y, self.home_z)));
                    if let Some(m) = ctx.get_mut(self.body) {
                        m.visible = true;
                    }
                    println!("[hunter] bot respawned at home");
                }
            }
            return;
        }
        if self.phase == 2 {
            self.rise_t -= dt;
            let p = (1.0 - self.rise_t / RISE_S).clamp(0.0, 1.0);
            let z = -700.0 + (START.z + 700.0) * (1.0 - (1.0 - p).powi(3));
            ctx.world.teleport(ctx.actor, Transform::at(Vec3::new(START.x, START.y, z)));
            if self.rise_t <= 0.0 {
                self.phase = 0;
                ctx.world.teleport(ctx.actor, Transform::at(START));
                if let Some(m) = ctx.get_mut(self.body) {
                    m.visible = true;
                }
                println!("[hunter] risen from the pod at the start pad");
            }
            return;
        }
        // Mind control ticks down; freedom restores the faction.
        if self.mind_t > 0.0 {
            self.mind_t -= dt;
            if self.mind_t <= 0.0 {
                ctx.world
                    .set_property(ctx.actor, "team", &Value::Float(0.0))
                    .ok();
                println!("[hunter] breaks free of the mind control");
            }
        }
        // Class movement modifiers and the jetpack hover climb.
        self.class_movement(ctx, dt);
        // In-game HUD: health bar and XP, bottom-left, refreshed every frame.
        ctx.world.ui.show("ui/hud.ron");
        ctx.world.ui.set("hp", self.hp.round());
        ctx.world.ui.set("max_hp", self.max_hp.round());
        ctx.world.ui.set("xp", self.xp.round());
        if self.bot < 0.5 {
            ctx.world.ui.set("cls", self.cls);
            ctx.world.ui.set("credits", self.credits.round());
        }
        // The vertical slice lives on max_step_height: stairs and kerbs.
        if let Some(m) = ctx.get_mut(self.movement) {
            m.max_step_height = 90.0;
        }
        // Lobby: the squad holds position until the referee says start.
        if !crate::referee::started(ctx.world) {
            return;
        }
        self.arrow_cd -= dt;
        let is_scout = (self.cls as i32) == 1;
        if is_scout && self.arrow_cd <= 0.0 {
            let me0 = ctx.world.actor_transform(ctx.actor).translation;
            let mut nd: f32 = 99999.0;
            for an in ctx.world.actors_of_class("Anomaly") {
                nd = nd.min(me0.distance(ctx.world.actor_transform(an).translation));
            }
            let me = ctx.world.actor_transform(ctx.actor).translation;
            let mut best: Option<(ferrum_engine::ActorId, f32)> = None;
            for a in ctx.world.actors_of_class("Anomaly") {
                let d = ctx.world.actor_transform(a).translation.distance(me);
                if d < 12000.0 && best.map_or(true, |(_, bd)| d < bd) {
                    best = Some((a, d));
                }
            }
            if let Some((a, _)) = best {
                self.arrow_cd = 0.45;
                let apos = ctx.world.actor_transform(a).translation;
                let v = apos - me;
                let dir = if v.length() > 1.0 { v / v.length() } else { Vec3::ZERO };
                let _ = ctx.world.spawn(
                    crate::arrow::Arrow { target: Some(a), ..Default::default() },
                    Transform::at(me + dir * 160.0),
                );
                println!("[skill] scout fires at ({:.0},{:.0})", apos.x, apos.y);
            }
        }
        // Orbital strike (tech tree): one call per cooldown aimed at the
        // nearest anomaly; the player casts with F, bots when charged.
        self.strike_cd = (self.strike_cd - dt).max(0.0);
        let wants_strike = self.strike_cd <= 0.0
            && (self.bot > 0.5 || ctx.world.input.action("Skill").started);
        if wants_strike {
            let me = ctx.world.actor_transform(ctx.actor).translation;
            let mut center = me;
            let mut best = f32::MAX;
            for id in ctx.world.actors_of_class("Anomaly") {
                let p = ctx.world.actor_transform(id).translation;
                let d = p.distance(me);
                if d < best {
                    best = d;
                    center = p;
                }
            }
            if best <= crate::skill::STRIKE_R * 1.5 {
                let hits = crate::skill::aoe_poke(
                    ctx.world,
                    center,
                    crate::skill::STRIKE_R,
                    crate::skill::STRIKE_DMG,
                    "Anomaly",
                );
                let nhits = crate::skill::strike_nest(ctx.world, center, crate::skill::STRIKE_DMG * 0.5);
                // A burned reactor drags the orbital cooldown out threefold.
                let cd = crate::skill::STRIKE_CD * if self.blacked > 0.5 { 3.0 } else { 1.0 };
                self.strike_cd = cd;
                println!(
                    "[skill] orbital strike: {} anomalies, {} nests hit, cd {:.0}s",
                    hits,
                    nhits,
                    self.strike_cd
                );
            } else if self.bot > 0.5 {
                self.strike_cd = 5.0;
            }
        }
        if self.dot_t > 0.0 {
            self.dot_t -= dt;
            self.dot_log -= dt;
            self.hp -= self.dot_dps * dt;
            if self.dot_log <= 0.0 {
                self.dot_log = 1.0;
                println!("[skill] plague ticks on hunter (hp {:.0})", self.hp);
            }
        }
        if self.damage > 0.0 {
            self.hp -= self.damage;
            self.damage = 0.0;
            println!("[hunter] hp={:.0}", self.hp);
        }
        if self.hp <= 0.0 {
            self.xp = (self.xp - XP_PENALTY).max(0.0);
            self.hp = self.max_hp;
            self.phase = 1;
            self.dead_t = RESPAWN_S;
            if self.bot < 0.5 {
                ctx.world.ui.set("respawn", self.dead_t.round());
            }
            if let Some(m) = ctx.get_mut(self.body) {
                m.visible = false;
            }
            println!("[hunter] died: xp={:.0}, respawn in {:.0}s", self.xp, self.dead_t);
            return;
        }
        // Swings come from the Attack button; F196X_AUTOATTACK lets headless
        // runs verify the damage/death/respawn chain without a mouse.
        self.cooldown -= dt;
        let wants = ctx.world.input.action("Attack").active
            || std::env::var_os("F196X_AUTOATTACK").is_some();
        if wants && self.cooldown <= 0.0 {
            self.cooldown = self.attack_cooldown;
            // The below-grade nests sit under the ground slab, out of the
            // trace's reach: a nest inside swing range and inside the aim
            // cone takes the poke directly, the way the bots' siege does.
            let aim = ctx.world.player.control_rotation.forward();
            if !self.swing_nest(ctx, aim) {
                self.try_attack(ctx, None);
            }
        }
        // Bot Hunters: the faction's other half fights without a mouse.
        if self.bot > 0.5 {
            self.bot_ai(ctx, dt);
        }
    }

    fn player_input(&mut self, ctx: &mut Ctx, dt: f32) {
        let (steer, look, sprint, jump) = {
            let input = &ctx.world.input;
            (
                input.action("Move").value,
                input.action("Look").value,
                input.action("Sprint").active,
                input.action("Jump").started,
            )
        };
        self.jump_pressed = if jump { JUMP_MEMORY } else { self.jump_pressed - dt };

        ctx.world.player.add_look(look.x * self.look_sensitivity, -look.y * self.look_sensitivity);
        let heading = Rotator::from_yaw(ctx.world.player.control_rotation.yaw);
        // Run to a citizen's cry when the player isn't steering.
        let mut alert_dir = Vec3::ZERO;
        if steer.length_squared() < 1e-6 && self.alerted {
            let me = ctx.location();
            let to = Vec3::new(self.alert_x, self.alert_y, 0.0) - me.with_z(0.0);
            if to.length() > ARRIVE {
                alert_dir = to.normalize_or_zero();
            } else {
                self.alerted = false;
                println!("[hunter] reached the alert");
            }
        }

        let speed = if sprint { self.sprint_speed } else { self.walk_speed };
        // The Drive key taps into a car standing close by.
        let drive = ctx.world.input.action("Drive").started
            || std::env::var_os("F196X_AUTODRIVE").is_some();
        if drive {
            let me = ctx.location();
            let near = ctx
                .world
                .actors_of_class("Car")
                .into_iter()
                .map(|id| (id, ctx.world.actor_transform(id).translation))
                .min_by(|a, b| {
                    a.1.distance(me)
                        .partial_cmp(&b.1.distance(me))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            if let Some((cid, cpos)) = near
                && cpos.distance(me) < ENTER_RANGE
            {
                ctx.world.possess(cid);
                println!("[hunter] enters the car");
                return;
            }
        }
        let jumping = self.jump_pressed > 0.0;
        if let Some(movement) = ctx.get_mut(self.movement) {
            movement.max_walk_speed = speed;
            movement.add_input(heading.forward() * steer.y + heading.right() * steer.x + alert_dir);
            if jumping && !movement.is_falling() {
                movement.jump();
                self.jump_pressed = 0.0;
            }
        }
    }
}

/// The kit name behind a Hunter's class number.
pub fn class_name(cls: f32) -> &'static str {
    match cls as i32 {
        1 => "Scout",
        2 => "Heavy",
        3 => "Saber",
        4 => "Laser",
        5 => "Jetpack",
        6 => "Bike",
        _ => "Rifle",
    }
}

impl Hunter {
    /// Class movement modifiers and the jetpack hover climb. Called from
    /// tick so bots (bot_ai) and the player share one path.
    fn class_movement(&mut self, ctx: &mut Ctx, dt: f32) {
        if let Some(movement) = ctx.get_mut(self.movement) {
            // Jetpack: floaty gravity and a big jump; bike: flat and fast,
            // no step climbing at all.
            if self.cls == 5.0 {
                movement.gravity_scale = 0.35;
                movement.jump_z_velocity = 900.0;
            }
            if self.cls == 6.0 {
                movement.max_step_height = 0.0;
                movement.max_walk_speed = self.sprint_speed;
            }
        }
        // Jetpack hover: while under the hover band, climb a step at a time.
        if self.cls == 5.0 {
            let here = ctx.location();
            self.hover_t -= dt;
            self.hover_log -= dt;
            if here.z < 300.0 && self.hover_t <= 0.0 {
                self.hover_t = 0.4;
                ctx.world.teleport(
                    ctx.actor,
                    ferrum_core::Transform::at(here + Vec3::new(0.0, 0.0, 70.0)),
                );
            }
            if here.z > 100.0 && self.hover_log <= 0.0 {
                self.hover_log = 4.0;
                println!("[hunter] jet pack holds z={:.0}", here.z);
            }
        }
    }

    /// (Re)apply the class kit from the base numbers: idempotent, so the
    /// lobby can switch class without compounding multipliers.
    pub fn apply_kit(&mut self) {
        let (sp, dmg, cd, hp) = match self.cls as i32 {
            1 => (1.35, 0.7, 0.7, 1.0),
            2 => (0.8, 1.6, 1.4, 1.3),
            3 => (1.15, 2.6, 0.8, 1.0),
            4 => (1.0, 1.2, 0.6, 0.9),
            5 => (1.0, 1.0, 1.0, 1.1),
            6 => (1.6, 0.9, 0.9, 0.9),
            _ => (1.0, 1.0, 1.0, 1.0),
        };
        self.walk_speed = BASE_WALK * sp;
        self.sprint_speed = BASE_SPRINT * sp;
        self.attack_damage = BASE_DAMAGE * dmg;
        self.attack_cooldown = BASE_COOLDOWN * cd;
        self.max_hp = BASE_HP * hp;
        self.hp = self.max_hp;
    }

    /// Bot Hunter: steer at the nearest Anomaly and swing when in reach.
    fn bot_ai(&mut self, ctx: &mut Ctx, dt: f32) {
        let me = ctx.location();
        // F196X_CLIMB walks a bot up the KioskEast stairs to prove the
        // vertical slice: stair mouth first, roof second.
        if std::env::var_os("F196X_CLIMB").is_some() {
            // One lane per bot so five capsules do not pile up at the mouth.
            let lane = (ctx.actor.to_bits() % 3) as f32 - 1.0;
            let mouth = Vec3::new(18760.0, 800.0 + lane * 120.0, 35.0);
            let roof = Vec3::new(20900.0, 800.0 + lane * 120.0, 650.0);
            let target = if self.climb_stage < 0.5 {
                if me.distance(mouth) < 250.0 {
                    self.climb_stage = 1.0;
                    roof
                } else {
                    mouth
                }
            } else {
                if self.climb_stage < 1.5 && me.z > 550.0 && me.x > 3850.0 {
                    println!("[bot] climbed to the kiosk top z={:.0}", me.z);
                    self.climb_stage = 2.0;
                }
                roof
            };
            let dir = target - me;
            let tdist = dir.length();
            self.steer(ctx, dir / tdist.max(1.0), dt, tdist);
            return;
        }
        let near = ctx
            .world
            .actors_of_class("Anomaly")
            .into_iter()
            .map(|id| (id, ctx.world.actor_transform(id).translation))
            // An Abyssal under the canal is hidden from the hunt.
            .filter(|(id, _)| {
                !matches!(ctx.world.property(*id, "hidden"), Some(Value::Float(v)) if v > 0.5)
            })
            .min_by(|a, b| {
                // Focus-fire: converge on the lowest-HP anomaly within a
                // focus radius (else nearest) so the pack kills one target
                // instead of spreading across many.
                let fa = if a.1.distance(me) < 1500.0 { 0 } else { 1 };
                let fb = if b.1.distance(me) < 1500.0 { 0 } else { 1 };
                let ha = match ctx.world.property(a.0, "hp") {
                    Some(Value::Float(h)) => h,
                    _ => f64::INFINITY,
                };
                let hb = match ctx.world.property(b.0, "hp") {
                    Some(Value::Float(h)) => h,
                    _ => f64::INFINITY,
                };
                fa.cmp(&fb)
                    .then(ha.partial_cmp(&hb).unwrap_or(std::cmp::Ordering::Equal))
                    .then(
                        a.1.distance(me)
                            .partial_cmp(&b.1.distance(me))
                            .unwrap_or(std::cmp::Ordering::Equal),
                    )
            });
        // Mind-controlled: the flip treats its own faction as the prey.
        let near = if self.mind_t > 0.0 {
            let mut pick: Option<(ferrum_engine::ActorId, Vec3)> = None;
            for h in ctx.world.actors_of_class("Hunter") {
                if h == ctx.actor {
                    continue;
                }
                let p = ctx.world.actor_transform(h).translation;
                let d = p.distance(me);
                if pick.map_or(true, |(_, pp)| d < pp.distance(me)) {
                    pick = Some((h, p));
                }
            }
            pick
        } else {
            near
        };
        // The pack only lets the nest grind start when it is distracted:
        // five bots focused on one nest delete it in ~45s, which made the
        // biomass line (8 min) dead on arrival. Siege is forced by env.
        let siege_forced = std::env::var_os("F196X_SIEGE").is_some();
        let pack_near = near.map_or(false, |(_, p)| p.distance(me) < DISTRACT_S);
        // Scouts skirmish from the viaduct: patrol the deck unless an
        // Anomaly is close enough to fight.
        // Fight mode engages: without a wide window the hunter-vs-anomaly
        // combat stack only ever ran under fixtures — bots walked past
        // anomalies all match long.
        let fight = near.filter(|(_, p)| {
            std::env::var_os("F196X_SIEGE").is_none() && p.distance(me) < ENGAGE_R
        });
        // Answer a citizen's cry before anything else: the GDD's rescue loop.
        // Rescue outranks the fight — the cry point usually sits inside the
        // anomaly disc, so gating on `fight.is_none()` made the detour
        // unfinishable: the bot walked halfway and then dove back into combat.
        if self.alerted {
            let tp = Vec3::new(self.alert_x, self.alert_y, me.z);
            let to = tp - me;
            let dl = to.length();
            if dl > ARRIVE {
                if !self.answering {
                    self.answering = true;
                    if dl > ROUTE_S {
                        println!(
                            "[bot] answers the call to ({:.0},{:.0}) via graph",
                            self.alert_x, self.alert_y
                        );
                    } else {
                        println!(
                            "[bot] answers the call to ({:.0},{:.0})",
                            self.alert_x, self.alert_y
                        );
                    }
                }
                // Far cry: walk the graph, not straight through the blocks.
                let step = if dl > ROUTE_S {
                    path::hop(me, tp).map_or(to, |h| h - me)
                } else {
                    to
                };
                if let Some(movement) = ctx.get_mut(self.movement) {
                    movement.add_input(step.with_z(0.0).normalize_or_zero());
                }
                return;
            }
            self.alerted = false;
            self.answering = false;
            println!("[bot] reached the alert");
        } else if !self.alerted {
            self.answering = false;
        }
        if fight.is_none() && (self.cls as i32) == 1 {
            // Walk the waypoint graph: street → stairs → roof → back.
            let wp = path::node(self.wp as usize);
            let v = wp - me;
            if v.length() < 150.0 {
                self.wp = path::next(self.wp as usize) as f32;
                println!(
                    "[bot] scout patrol node={:.0} z={:.0}",
                    self.wp, me.z
                );
                if me.z > 550.0 {
                    println!("[bot] scout on the roof z={:.0}", me.z);
                }
            }
            let flat = v.with_z(0.0);
            // Patrol is a scripted clear route: no arc, no stuck logic.
            if let Some(movement) = ctx.get_mut(self.movement) {
                movement.add_input(flat.normalize_or_zero());
            }
            return;
        }
        // Siege mode targets the nearest living nest outright (F196X_SIEGE
        // proves the Hunters' win path headless); otherwise fight first and
        // siege only when the pack is not close.
        let forced_nest = if siege_forced {
            ctx.world
                .actors_of_class("Nest")
                .into_iter()
                .filter(|id| {
                    matches!(
                        ctx.world.property(*id, "hp"),
                        Some(Value::Float(h)) if h > 0.0
                    )
                })
                .map(|id| (id, ctx.world.actor_transform(id).translation))
                // Prefer a nest a ground bot can actually reach: skip the
                // roof nest (z>400) so the assault lands instead of stalling
                // on "roof nest: jetpack or climb".
                .min_by(|a, b| {
                    // Shared target: lowest-z living nest wins for EVERY bot
                    // (below-grade first, reachable) so the pack masses on one
                    // nest instead of splitting per-bot.
                    a.1.z.partial_cmp(&b.1.z)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(
                            a.1.distance(me)
                                .partial_cmp(&b.1.distance(me))
                                .unwrap_or(std::cmp::Ordering::Equal),
                        )
                })
        } else {
            None
        };
        let Some((tid, apos, is_nest)) = forced_nest
            .map(|(i, p)| (i, p, true))
            .or_else(|| fight.map(|(i, p)| (i, p, false)))
            .or_else(|| {
                if !siege_forced && pack_near {
                    // Hold the line only while the mass is thin: a real
                    // assault (>=5 hunters committed on the nearest nest)
                    // overrides the distraction.
                    let assault = ctx
                        .world
                        .actors_of_class("Nest")
                        .iter()
                        .filter(|id| {
                            matches!(
                                ctx.world.property(**id, "hp"),
                                Some(Value::Float(h)) if h > 0.0
                            )
                        })
                        .map(|id| ctx.world.actor_transform(*id).translation)
                        .any(|np| {
                            ctx.world
                                .actors_of_class("Hunter")
                                .iter()
                                .filter(|h| {
                                    ctx.world.actor_transform(**h).translation.distance(np) < ENGAGE_R
                                })
                                .count() as f32
                                >= 3.0
                        });
                    if !assault {
                        return None; // hold the line while the pack is close
                    }
                }
                ctx.world
                    .actors_of_class("Nest")
                    .into_iter()
                    .filter(|id| {
                        matches!(
                            ctx.world.property(*id, "hp"),
                            Some(Value::Float(h)) if h > 0.0
                        )
                    })
                    .map(|id| (id, ctx.world.actor_transform(id).translation))
                    .min_by(|a, b| {
                        a.1.distance(me)
                            .partial_cmp(&b.1.distance(me))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(i, p)| (i, p, true))
            }) else {
            return;
        };
        let dir = apos - me;
        let dist = dir.length();
        if dist < self.attack_range + 150.0 {
            // A bot pressed against a big collider stops a body-radius short
            // of its own attack range, so the gate leaves room for that.
            if self.cooldown <= 0.0 {
                self.cooldown = self.attack_cooldown;
                self.nest_log -= dt;
                let in_water = apos.z < 0.0
                    && apos.distance(crate::anomaly::WATER) <= crate::anomaly::WATER_R;
                // The reach gates decide every nest swing — no caller-side
                // bypass. The old `|| is_nest` escape and the massed-assault
                // override are gone; fight targets carry no nest gates.
                let miss = if is_nest {
                    nest_miss(apos.z, in_water, self.cls, me.z)
                } else {
                    None
                };
                match miss {
                    None => {
                        if is_nest {
                            // Below-grade and roof nests sit out of the trace's
                            // reach (the ground slab eats the beam), so a nest in
                            // swing range takes the poke directly.
                            let cur = match ctx.world.property(tid, "damage") {
                                Some(Value::Float(v)) => v as f32,
                                _ => 0.0,
                            };
                            ctx.world
                                .set_property(
                                    tid,
                                    "damage",
                                    &Value::Float(f64::from(cur + self.attack_damage)),
                                )
                                .ok();
                        } else {
                            self.try_attack(ctx, Some(dir / dist.max(1.0)));
                        }
                    }
                    Some(reason) => {
                        if self.nest_log <= 0.0 {
                            self.nest_log = 4.0;
                            println!("[hunter] {}", reason);
                        }
                    }
                }
            }
        } else if dist > ROUTE_S {
            // Far target: walk the node graph instead of steering straight
            // into whatever wall sits between town and the target. Progress
            // is measured against the hop, not the target: a detour keeps the
            // target distance flat and would read as "stuck".
            let (step, tdist) = match path::hop(me, apos) {
                Some(h) => {
                    let v = h - me;
                    let hd = v.length();
                    if self.route_log <= 0.0 {
                        self.route_log = 3.0;
                        println!(
                            "[bot] routes via graph to ({:.0},{:.0})",
                            apos.x, apos.y
                        );
                    }
                    (v / hd.max(1.0), hd)
                }
                None => (dir / dist, dist),
            };
            self.route_log -= dt;
            self.steer(ctx, step, dt, tdist);
        } else {
            self.steer(ctx, dir / dist, dt, dist);
        }
    }

    /// Steer toward `dir` at a target `tdist` away, arcing around whatever
    /// keeps blocking us: a wall slide keeps velocity up but never gets the
    /// bot *around* the blocker, so poor progress over a 1.5s window flips
    /// the bot into a sideways arc for a beat.
    fn steer(&mut self, ctx: &mut Ctx, dir: Vec3, dt: f32, tdist: f32) {
        if self.probe_t <= 0.0 {
            self.probe_t = 1.5;
            self.probe_dist = tdist;
        } else {
            self.probe_t -= dt;
            if self.probe_t <= 0.0 {
                let progressed = self.probe_dist - tdist;
                if progressed < 50.0 {
                    if std::env::var_os("F196X_STUCKLOG").is_some() {
                        let me = ctx.world.actor_transform(ctx.actor).translation;
                        println!(
                            "[bot] stuck: +{:.0}cm at ({:.0},{:.0},{:.0})",
                            progressed, me.x, me.y, me.z
                        );
                    }
                    self.arc_side = -self.arc_side;
                    self.arc_t = 1.3;
                }
                self.probe_dist = tdist;
                self.probe_t = 1.5;
            }
        }
        let mut steer = dir;
        if self.arc_t > 0.0 {
            if std::env::var_os("F196X_NOARC").is_none() {
                self.arc_t -= dt;
                let perp = Vec3::new(-dir.y, dir.x, 0.0) * self.arc_side;
                steer = (dir + perp * 0.9).normalize();
            } else {
                self.arc_t -= dt;
            }
        }
        if let Some(movement) = ctx.get_mut(self.movement) {
            movement.add_input(steer);
        }
    }

    /// A below-grade or roof nest sits out of the trace's reach (the ground
    /// slab eats the beam), so a nest inside swing range and inside the aim
    /// cone takes the poke directly — the same bypass the bots' siege uses.
    /// Returns whether the swing landed on a nest.
    fn swing_nest(&mut self, ctx: &mut Ctx, aim: Vec3) -> bool {
        let me = ctx.location();
        let reach = self.attack_range + 150.0;
        let mut nests: Vec<(ActorId, Vec3)> = Vec::new();
        for id in ctx.world.actors_of_class("Nest") {
            if matches!(
                ctx.world.property(id, "hp"),
                Some(Value::Float(h)) if h > 0.0
            ) {
                nests.push((id, ctx.world.actor_transform(id).translation));
            }
        }
        let positions: Vec<Vec3> = nests.iter().map(|(_, p)| *p).collect();
        let Some(idx) = pick_swing_nest(me, aim, reach, &positions) else {
            return false;
        };
        let (tid, apos) = nests[idx];
        let in_water = apos.z < 0.0
            && apos.distance(crate::anomaly::WATER) <= crate::anomaly::WATER_R;
        match nest_miss(apos.z, in_water, self.cls, me.z) {
            Some(reason) => {
                if self.nest_log <= 0.0 {
                    self.nest_log = 4.0;
                    println!("[hunter] {reason}");
                }
                false
            }
            None => {
                let cur = match ctx.world.property(tid, "damage") {
                    Some(Value::Float(v)) => v as f32,
                    _ => 0.0,
                };
                ctx.world
                    .set_property(
                        tid,
                        "damage",
                        &Value::Float(f64::from(cur + self.attack_damage)),
                    )
                    .ok();
                true
            }
        }
    }

    /// One swing: trace forward and poke "damage" into whoever was hit.
    fn try_attack(&mut self, ctx: &mut Ctx, aim: Option<Vec3>) {
        let eye = ctx.location() + Vec3::Z * 60.0;
        let yaw = ctx.world.player.control_rotation.yaw;
        let fallback = Rotator::from_yaw(yaw).forward();
        // Bots pass their own aim; the player swings where the mouse points,
        // and F196X_AUTOATTACK faces the nearest Anomaly for headless runs.
        let dir = aim.unwrap_or_else(|| {
            if std::env::var_os("F196X_AUTOATTACK").is_some() {
                let me = eye;
                ctx.world
                    .actors_of_class("Anomaly")
                    .into_iter()
                    .map(|id| (id, ctx.world.actor_transform(id).translation))
                    .min_by(|a, b| {
                        a.1.distance(me)
                            .partial_cmp(&b.1.distance(me))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(_, pos)| (pos - me).normalize_or_zero())
                    .unwrap_or(fallback)
            } else {
                fallback
            }
        });
        // Start the trace well behind the eye: a bot pressed against a big
        // collider (the nest sphere) stands with its eye near the mesh, and
        // a trace starting inside never sees a front face.
        let mut from = eye - dir * 400.0;
        // Keep the trace origin above the ground slab: with an upward pitch
        // the pulled-back origin sinks below z=0 and the trace hits the
        // slab first, poking damage into the ground instead of the target.
        from.z = from.z.max(40.0);
        let to = from + dir * (self.attack_range + 700.0);
        let Some(hit) = ctx.world.physics.line_trace(from, to, Some(ctx.actor.to_bits())) else {
            return;
        };
        if hit.owner == 0 {
            return;
        }
        let target = ActorId::from_bits(hit.owner);
        // Teams: a swing never fires into its own faction.
        if let Some(Value::Float(t)) = ctx.world.property(target, "team")
            && (t as i32) == self.team as i32
        {
            return;
        }
        // Saber: cleaves spawns and shapeshifters — the GDD's close-quarters
        // answer to clones, zombies and the Shifter; Laser: pierces armor
        // (Brute, Titan) and flyers (Sky Terror, anything above the roofs).
        let mut dmg = self.attack_damage;
        if self.cls == 3.0 {
            if let Some(Value::Float(c)) = ctx.world.property(target, "cls") {
                let c = c as i32;
                if c == 5 || c == 9 || c == 10 || c == 13 {
                    dmg *= 2.0;
                    println!("[hunter] saber cleaves a shifter or spawn (x2)");
                }
            }
        }
        if self.cls == 4.0 {
            let tz = ctx.world.actor_transform(target).translation.z;
            let armored = matches!(
                ctx.world.property(target, "cls"),
                Some(Value::Float(f)) if (f as i32) == 1 || (f as i32) == 12
            );
            if tz > 400.0 || armored || ctx.world.property(target, "cls") == Some(Value::Float(4.0))
            {
                dmg *= 2.0;
                println!("[hunter] laser pierces the flyer or armor (x2)");
            }
            // The beam leaves a slowing burn on whatever it pierces.
            if let Some(a) = ctx.world.actor_mut::<crate::anomaly::Anomaly>(target) {
                if a.slow_t <= 0.0 {
                    println!("[skill] laser slows an anomaly");
                }
                a.slow_t = 3.0;
            }
        }
        // A swing that empties the target's health is a kill: bank the XP.
        if let Some(Value::Float(hp)) = ctx.world.property(target, "hp")
            && hp <= f64::from(dmg)
        {
            self.xp += KILL_XP;
            self.credits += 10.0;
            println!("[hunter] kill: xp={:.0} credits={:.0}", self.xp, self.credits);
        }
        ctx.world
            .set_property(target, "damage", &Value::Float(f64::from(dmg)))
            .ok();
        let tcls = ctx.world.property(target, "cls").map_or(-1.0, |v| match v {
            Value::Float(f) => f as f64,
            _ => -1.0,
        });
        println!(
            "[hunter] attack: owner={} damage={} tcls={:.0} tz={:.0}",
            hit.owner,
            dmg,
            tcls,
            ctx.world.actor_transform(target).translation.z
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{nest_miss, pick_swing_nest};

    use ferrum_engine::Vec3;

    #[test]
    fn water_nest_needs_laser() {
        // A below-grade nest hidden in water: only the laser class (4) lands.
        assert!(nest_miss(-300.0, true, 0.0, 0.0).is_some());
        assert_eq!(nest_miss(-300.0, true, 4.0, 0.0), None);
    }

    #[test]
    fn roof_nest_needs_jetpack_or_height() {
        // A roof nest (z>400): a ground hunter without the jetpack class (5)
        // misses; a jetpack hunter up at the roof lands it.
        assert!(nest_miss(700.0, false, 0.0, 100.0).is_some());
        assert_eq!(nest_miss(700.0, false, 5.0, 600.0), None);
    }

    #[test]
    fn out_of_reach_when_height_gap_too_big() {
        // Deep nest far below the hunter; no water/roof qualifier needed.
        assert!(nest_miss(-900.0, false, 0.0, 100.0).is_some());
        assert!(nest_miss(1200.0, false, 5.0, 100.0).is_some());
    }

    #[test]
    fn dry_nest_within_reach_is_hit() {
        // The common case: a below-grade, non-water nest within reach.
        assert_eq!(nest_miss(-350.0, false, 0.0, 100.0), None);
        assert_eq!(nest_miss(100.0, false, 0.0, 100.0), None);
    }

    #[test]
    fn swing_nest_takes_the_one_in_aim_and_range() {
        // Looking straight down: the nest below is in the cone and in range;
        // the one up and behind is outside the cone.
        let me = Vec3::ZERO;
        let aim = Vec3::new(0.0, 0.0, -1.0);
        let nests = [Vec3::new(0.0, 0.0, -400.0), Vec3::new(300.0, 0.0, 300.0)];
        assert_eq!(pick_swing_nest(me, aim, 500.0, &nests), Some(0));
    }

    #[test]
    fn swing_nest_prefers_the_closer_nest() {
        // Two qualifying nests below: the nearer one wins.
        let me = Vec3::ZERO;
        let aim = Vec3::new(0.0, 0.0, -1.0);
        let nests = [Vec3::new(0.0, 0.0, -400.0), Vec3::new(0.0, 0.0, -200.0)];
        assert_eq!(pick_swing_nest(me, aim, 500.0, &nests), Some(1));
    }

    #[test]
    fn swing_nest_skips_out_of_range_and_out_of_cone() {
        // Far below is out of range; directly above is out of the cone.
        let me = Vec3::ZERO;
        let aim = Vec3::new(0.0, 0.0, -1.0);
        let nests = [Vec3::new(0.0, 0.0, -600.0), Vec3::new(0.0, 0.0, 400.0)];
        assert_eq!(pick_swing_nest(me, aim, 500.0, &nests), None);
    }
}