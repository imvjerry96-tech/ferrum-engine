//! Anomaly: the prey that turns hunter. Slice 2 gives it health, a death that
//! costs experience and wakes it at the nest, and a hunt AI that closes on the
//! nearest Hunter.

use ferrum_engine::{
    Actor, Ctx, Handle, LinearColor, Object, Transform, Value, Vec3,
    components::{Capsule, CharacterMovement, StaticMesh},
};

/// Seconds an Anomaly stays down: that window is the wipe-out win path.
const RESPAWN_S: f32 = 15.0;

/// Hunters further than this are ignored: the pack patrols instead of
/// chasing across the whole map.
const HUNT_CHASE: f32 = 1500.0;


/// Experience lost when an Anomaly dies (GDD: death costs XP, respawn at nest).
const XP_PENALTY: f32 = 50.0;
/// Where a dead Anomaly wakes up: beside the nest, outside its collision
/// sphere — spawning inside a body is how the Hunter fell through the floor.
/// Respawn spot: close enough to the plant that a dead channeler is back
/// in the glow in a few seconds — at 4km the walk-back ate the whole
/// channel window once the pack started engaging.
const RESPAWN: Vec3 = Vec3::new(1400.0, -1400.0, 300.0);
/// How close the hunt AI gets before it drifts again — also its claw range.
const HUNT_STOP: f32 = 150.0;
/// Hit points per claw.
const CLAW_DAMAGE: f32 = 10.0;
/// Experience per claw (GDD: the hunt feeds the Anomaly).
const CLAW_XP: f32 = 2.0;
/// Seconds between claws.
const CLAW_COOLDOWN: f32 = 1.0;
/// Distance at which a citizen counts as edible.
const EAT_RANGE: f32 = 400.0;

/// The atom plant (PlantHall in the level): the Anomalies' seize objective.
const PLANT: Vec3 = Vec3::new(0.0, 0.0, 300.0);
/// Standing spot where the pack rallies to channel.
const PLANT_ARRIVE: Vec3 = Vec3::new(6200.0, 200.0, 100.0);
/// Glow radius in which standing still channels biomass.
const PLANT_RANGE: f32 = 900.0;
/// Biomass per second per channeler while channeling the plant.
const CHANNEL_XP: f32 = 0.8;

/// Channel radius, overridable for headless verification.
fn plant_range() -> f32 {
    std::env::var("F196X_PLANTRANGE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(PLANT_RANGE)
}
/// Hit points per bite — citizens go down in one.
const EAT_DAMAGE: f32 = 100.0;
/// Experience per citizen devoured.
const EAT_XP: f32 = 60.0;

/// Sewer jump: cooldown and the chase radius that triggers it.
const JUMP_CD: f32 = 8.0;
const JUMP_CHASE: f32 = 1500.0;
/// Sky terror hover height and climb rate.
const SKY_HOVER: f32 = 700.0;
const SKY_CLIMB: f32 = 350.0;
/// Shifter: hunters this close see through the disguise.
const SHIFTER_REVEAL: f32 = 600.0;
/// Abyssal: the canal it slips under, and the drag damage on a claw.
pub const WATER: Vec3 = Vec3::new(0.0, -18000.0, 0.0);
pub const WATER_R: f32 = 6000.0;
const DRAG_DMG: f32 = 80.0;
/// Mind-controller: reach, flip duration and cooldown.
const MIND_R: f32 = 900.0;
const MIND_T: f32 = 8.0;
const MIND_CD: f32 = 12.0;
/// Necro-biomass: raise interval and the zombie cap.
const NECRO_T: f32 = 6.0;
const NECRO_MAX: usize = 3;
/// Cloner: echo interval and cap; Mimic: copy interval and reach.
const CLONE_T: f32 = 8.0;
const CLONE_MAX: usize = 2;
const MIMIC_T: f32 = 10.0;
const MIMIC_R: f32 = 1200.0;
/// Titan: the team biomass that feeds the rise.
const TITAN_BIO: f32 = 250.0;
/// Seconds between bites.
const EAT_COOLDOWN: f32 = 2.0;
/// Experience needed to reach tier 2 and tier 3.
const TIER2_XP: f32 = 100.0;
const TIER3_XP: f32 = 250.0;
/// Extra hit points and claw damage per tier.
const TIER_HP: f32 = 50.0;
const TIER_DAMAGE: f32 = 5.0;
/// Extra walk speed per tier, cm per second.
const TIER_SPEED: f32 = 60.0;

#[derive(Object)]
pub struct Anomaly {
    /// Current hit points; Hunters poke this through "damage".
    #[property(category = "Health", min = 0.0)]
    pub hp: f32,
    #[property(category = "Health", min = 1.0)]
    pub max_hp: f32,
    /// Damage applied since the last tick.
    #[property(category = "Health", min = 0.0)]
    pub damage: f32,
    /// Biomass score: the hunt feeds it, death costs it.
    #[property(category = "Health", min = 0.0)]
    pub xp: f32,
    /// Evolution tier: 0 base, 1 and 2 unlock with enough biomass.
    #[property(category = "Health", min = 0.0)]
    pub tier: f32,
    /// 0 = Stalker (fast, light claws), 1 = Brute (slow, heavy claws, thick).
    #[property(category = "Faction")]
    pub cls: f32,
    /// Faction number: 0 Hunters, 1 Anomalies, 2 civilians.
    #[property(category = "Faction")]
    pub team: f32,

    movement: Handle<CharacterMovement>,
    /// Seconds of sideways arc left; set when a progress window fails.
    #[state]
    arc_t: f32,
    /// Which way the arc leans: +1 / -1, flips on every re-stuck.
    #[state]
    arc_side: f32,
    /// Clock for the 1.5s progress window.
    #[state]
    probe_t: f32,
    /// Distance to the chase target when the window opened.
    #[state]
    probe_dist: f32,
    /// Countdown while this Anomaly lies down between wipes.
    #[state]
    respawn_t: f32,
    /// Patrol clock: drives the wander direction when no Hunter is near.
    t: f32,
    /// Seconds until the next claw when in reach.
    claw: f32,
    /// Seconds until the next bite when a citizen is in reach.
    eat: f32,
    /// Log throttle for the plant channel.
    channel_t: f32,
    /// Spitter cooldown for the plague projectile.
    spit_t: f32,
    /// Log throttle for the plague cloud.
    #[state]
    plague_t: f32,
    /// Sewer jump cooldown and the sky-terror rise log.
    #[state]
    jump_cd: f32,
    #[state]
    sky_logged: bool,
    /// Shifter disguise state and the re-disguise timer.
    #[state]
    disguised: bool,
    #[state]
    reveal_t: f32,
    /// Walk speed at spawn, so the disguise crawl can restore it.
    #[state]
    base_speed: f32,
    /// Mind-controller flip cooldown and necro raise timer.
    #[state]
    mind_cd: f32,
    #[state]
    necro_t: f32,
    /// Mimic copy timer and the copied hunter damage.
    #[state]
    mimic_t: f32,
    #[state]
    mimic_dmg: f32,
    /// Cloner echo timer and the titan rise flag.
    #[state]
    clone_t: f32,
    #[state]
    titan_logged: bool,
    /// Trap grind log throttle.
    #[state]
    trap_t: f32,
    /// The body mesh, swapped while disguised.
    body: Handle<StaticMesh>,
    /// Team biomass score: devours + channels; claw xp feeds tiers only.
    #[property(category = "Faction")]
    pub biomass: f32,
    /// Camera scan mark: forces the disguise and the water hide open.
    #[property(category = "Faction")]
    pub spotted: f32,
    /// Laser burn: slows the chase for a few seconds.
    pub slow_t: f32,
    /// Trap mark: slowed and ground while inside a trap.
    #[property(category = "Faction")]
    pub trapped: f32,
    /// Set once the titan has risen: the mecha's duel target.
    #[property(category = "Faction")]
    pub risen: f32,
}

impl Default for Anomaly {
    fn default() -> Self {
        Self {
            hp: 100.0,
            max_hp: 100.0,
            damage: 0.0,
            xp: 0.0,
            tier: 0.0,
            cls: 0.0,
            team: 1.0,
            movement: Handle::default(),
            t: 0.0,
            claw: 0.0,
            arc_t: 0.0,
            arc_side: 1.0,
            probe_t: 0.0,
            probe_dist: 0.0,
            respawn_t: 0.0,
            eat: 0.0,
            channel_t: 0.0,
            spit_t: 0.0,
            plague_t: 0.0,
            jump_cd: 0.0,
            sky_logged: false,
            disguised: true,
            reveal_t: 0.0,
            base_speed: 0.0,
            mind_cd: 0.0,
            necro_t: 0.0,
            mimic_t: 0.0,
            mimic_dmg: 0.0,
            clone_t: 0.0,
            titan_logged: false,
            trap_t: 0.0,
            body: Handle::default(),
            biomass: 0.0,
            spotted: 0.0,
            slow_t: 0.0,
            trapped: 0.0,
            risen: 0.0,
        }
    }
}

impl Actor for Anomaly {
    fn construct(&mut self, ctx: &mut Ctx) {
        // Brutes are thicker; the kit's speed/damage multipliers fold into
        // the tick formulas so tiers and classes stack cleanly.
        if self.cls as i32 == 1 {
            self.max_hp *= 1.4;
            self.hp = self.max_hp;
        }
        println!(
            "[class] Anomaly {} id={} hp={:.0} speed x{:.2} dmg x{:.1}",
            class_name(self.cls),
            ctx.actor.to_bits(),
            self.max_hp,
            kit(self.cls).0,
            kit(self.cls).1
        );
        let capsule = ctx.add(
            "Capsule",
            Capsule { radius: 34.0, half_height: 80.0, collides: true },
        );
        let root = capsule.cast();
        self.movement = ctx.add(
            "Movement",
            CharacterMovement {
                max_walk_speed: 380.0,
                jump_z_velocity: 660.0,
                air_control: 0.4,
                orient_rotation_to_movement: true,
                rotation_rate: 720.0,
                ..Default::default()
            },
        );
        let body = StaticMesh {
            mesh: crate::art::ANOMALY_MESH.into(),
            tint: LinearColor::new(0.78, 0.62, 0.78),
            ..Default::default()
        };
        self.body = ctx.attach("Body", body, root, Transform::IDENTITY);
        // The disguise crawl needs the spawn speed to restore afterwards.
        if let Some(m) = ctx.get_mut(self.movement) {
            self.base_speed = m.max_walk_speed;
            if self.cls == 5.0 {
                m.max_walk_speed = self.base_speed * 0.35;
            }
        }
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        // Titan: enough team biomass and the pack's apex rise at the plant.
        // Checked at the top of the tick: the channel block returns early and
        // a channeling titan would otherwise never see this gate.
        if self.cls == 12.0 && !self.titan_logged {
            let mut team = 0.0;
            for a in ctx.world.actors_of_class("Anomaly") {
                if let Some(Value::Float(b)) = ctx.world.property(a, "biomass") {
                    team += b as f32;
                }
            }
            if team >= TITAN_BIO {
                self.titan_logged = true;
                self.risen = 1.0;
                let mut t = ctx.world.actor_transform(ctx.actor);
                t.scale = Vec3::new(2.5, 2.5, 2.5);
                ctx.world.teleport(ctx.actor, t);
                println!(
                    "[anomaly] behemoth rises: team biomass {:.0} feeds it",
                    team
                );
            }
        }
        // Stairs: the vertical slice lives on max_step_height.
        if let Some(m) = ctx.get_mut(self.movement) {
            m.max_step_height = 90.0;
        }
        // Lobby: the pack circles until the referee says start.
        if !crate::referee::started(ctx.world) {
            return;
        }
        if self.damage > 0.0 {
            // Plant contest: channeling anomalies tank a cut of every hit,
            // scaled by the crowd — the more holders in the glow, the
            // harder the pack has to work per kill. Engaged bots delete
            // plant holders in seconds, so a flat cut leaves the biomass
            // line never breathing.
            let me = ctx.world.actor_transform(ctx.actor).translation;
            let crowd = ctx
                .world
                .actors_of_class("Anomaly")
                .iter()
                .filter(|id| ctx.world.actor_transform(**id).translation.distance(PLANT) <= plant_range())
                .count() as f32;
            let cut = if me.distance(PLANT) <= plant_range() {
                0.35 / (1.0 + 0.15 * (crowd - 1.0).max(0.0))
            } else {
                1.0
            };
            self.hp -= self.damage * cut;
            self.damage = 0.0;
            println!("[anomaly] hp={:.0}", self.hp);
        }
        // Plague Spreader: a cloud that chews on hunters standing in it.
        if self.cls == 2.0 && self.respawn_t <= 0.0 {
            let pos = ctx.world.actor_transform(ctx.actor).translation;
            let hits = crate::skill::aoe_poke(
                ctx.world,
                pos,
                crate::skill::PLAGUE_R,
                crate::skill::PLAGUE_DPS * dt,
                "Hunter",
            );
            // Hunters the cloud touches carry a burn for a moment after
            // they step out of it.
            if hits > 0 {
                for hid in ctx.world.actors_of_class("Hunter") {
                    if ctx.world.actor_transform(hid).translation.distance(pos)
                        <= crate::skill::PLAGUE_R
                        && let Some(h) = ctx.world.actor_mut::<crate::hunter::Hunter>(hid)
                    {
                        h.dot_t = 1.5;
                        h.dot_dps = 4.0;
                    }
                }
            }
            self.plague_t -= dt;
            if self.plague_t <= 0.0 {
                self.plague_t = 2.0;
                if hits > 0 {
                    println!("[anomaly] plague cloud: {} hunters", hits);
                }
            }
        }
        // Sewer Jumper: under pressure, slip through the pipes to the graph
        // node farthest from the pack.
        if self.cls == 3.0 && self.respawn_t <= 0.0 {
            self.jump_cd = (self.jump_cd - dt).max(0.0);
            if self.jump_cd <= 0.0 {
                let me = ctx.world.actor_transform(ctx.actor).translation;
                let mut nearest = f32::MAX;
                for h in ctx.world.actors_of_class("Hunter") {
                    nearest = nearest.min(ctx.world.actor_transform(h).translation.distance(me));
                }
                if nearest < JUMP_CHASE {
                    let mut best_i = 0usize;
                    let mut best_d = f32::MIN;
                    for (i, node) in crate::path::NODES.iter().enumerate() {
                        let mut d = f32::MAX;
                        for h in ctx.world.actors_of_class("Hunter") {
                            d = d.min(
                                ctx.world
                                    .actor_transform(h)
                                    .translation
                                    .distance(Vec3::new(node.0, node.1, node.2)),
                            );
                        }
                        if d > best_d {
                            best_d = d;
                            best_i = i;
                        }
                    }
                    let node = crate::path::NODES[best_i];
                    ctx.world
                        .teleport(ctx.actor, Transform::at(Vec3::new(node.0, node.1, node.2)));
                    self.jump_cd = JUMP_CD;
                    println!(
                        "[anomaly] sewer jump to node {} (min hunter d={:.0})",
                        best_i, best_d
                    );
                } else {
                    self.jump_cd = 1.0;
                }
            }
        }
        // Sky Terror: gravity off, hover above the roofs and rake from there.
        if self.cls == 4.0 && self.respawn_t <= 0.0 {
            if let Some(m) = ctx.get_mut(self.movement) {
                m.gravity_scale = 0.0;
            }
            let t = ctx.world.actor_transform(ctx.actor);
            let dz = (SKY_HOVER - t.translation.z).clamp(-SKY_CLIMB * dt, SKY_CLIMB * dt);
            if dz.abs() > 0.5 {
                ctx.world.teleport(
                    ctx.actor,
                    Transform::at(Vec3::new(
                        t.translation.x,
                        t.translation.y,
                        t.translation.z + dz,
                    )),
                );
            }
            if !self.sky_logged && t.translation.z > SKY_HOVER - 50.0 {
                self.sky_logged = true;
                println!("[anomaly] sky terror holds z={:.0}", t.translation.z);
            }
        }
        // Shifter: wears a crate until a hunter is close, then reveals and
        // ambushes; slips back into disguise after the coast is clear.
        if self.cls == 5.0 && self.respawn_t <= 0.0 {
            let me = ctx.world.actor_transform(ctx.actor).translation;
            let mut near = f32::MAX;
            for h in ctx.world.actors_of_class("Hunter") {
                near = near.min(ctx.world.actor_transform(h).translation.distance(me));
            }
            if (near < SHIFTER_REVEAL || self.spotted > 0.0) && self.disguised {
                self.disguised = false;
                self.reveal_t = 4.0;
                self.spotted = 0.0;
                if let Some(m) = ctx.get_mut(self.body) {
                    m.mesh = crate::art::ANOMALY_MESH.into();
                    m.tint = LinearColor::new(0.78, 0.62, 0.78);
                }
                if let Some(m) = ctx.get_mut(self.movement) {
                    m.max_walk_speed = self.base_speed;
                }
                println!("[anomaly] shifter revealed at d={:.0}", near);
            } else if !self.disguised {
                self.reveal_t -= dt;
                if self.reveal_t <= 0.0 && near > SHIFTER_REVEAL {
                    self.disguised = true;
                    if let Some(m) = ctx.get_mut(self.body) {
                        m.mesh = "Cube".into();
                        m.tint = LinearColor::new(0.35, 0.35, 0.38);
                    }
                    if let Some(m) = ctx.get_mut(self.movement) {
                        m.max_walk_speed = self.base_speed * 0.35;
                    }
                    println!("[anomaly] shifter dons a crate again");
                }
            }
        }
        // Abyssal: slips under the canal, hidden from the hunt, and drags.
        if self.cls == 6.0 && self.respawn_t <= 0.0 {
            let me = ctx.world.actor_transform(ctx.actor).translation;
            let in_water = me.distance(WATER) <= WATER_R;
            let scanned = in_water && self.spotted > 0.0;
            if scanned {
                self.spotted = 0.0;
                println!("[anomaly] a scan forces the abyssal to the surface");
            }
            let hidden = in_water && !scanned;
            ctx.world
                .set_property(ctx.actor, "hidden", &Value::Float(if hidden { 1.0 } else { 0.0 }))
                .ok();
            if in_water && !self.sky_logged {
                self.sky_logged = true;
                println!("[anomaly] abyssal slips under the water");
            } else if !in_water && self.sky_logged {
                self.sky_logged = false;
            }
        }
        // Mind-controller: flip the nearest hunter to the anomaly side for a
        // few seconds; the flip then hunts its own faction.
        if self.cls == 7.0 && self.respawn_t <= 0.0 {
            self.mind_cd -= dt;
            if self.mind_cd <= 0.0 {
                let me = ctx.world.actor_transform(ctx.actor).translation;
                let mut pick: Option<(ferrum_engine::ActorId, f32)> = None;
                for h in ctx.world.actors_of_class("Hunter") {
                    let d = ctx.world.actor_transform(h).translation.distance(me);
                    if d < MIND_R && pick.map_or(true, |(_, pd)| d < pd) {
                        pick = Some((h, d));
                    }
                }
                if let Some((h, d)) = pick {
                    ctx.world
                        .set_property(h, "team", &Value::Float(1.0))
                        .ok();
                    ctx.world
                        .set_property(h, "mind_t", &Value::Float(f64::from(MIND_T)))
                        .ok();
                    self.mind_cd = MIND_CD;
                    println!(
                        "[anomaly] mind-controller flips a hunter at d={:.0} ({}s)",
                        d, MIND_T
                    );
                }
            }
        }
        // Necro-biomass: raise zombies from the district's dead, capped.
        if self.cls == 8.0 && self.respawn_t <= 0.0 {
            self.necro_t -= dt;
            if self.necro_t <= 0.0 {
                self.necro_t = NECRO_T;
                let mut total = 0usize;
                for a in ctx.world.actors_of_class("Anomaly") {
                    if ctx.world.property(a, "cls") == Some(Value::Float(9.0)) {
                        total += 1;
                    }
                }
                if total < NECRO_MAX && std::env::var_os("F196X_WIPE").is_none() {
                    // Raise them at the front: beside the nearest hunter, so
                    // the wave actually meets the Saber's edge.
                    let me = ctx.world.actor_transform(ctx.actor).translation;
                    let mut front = me;
                    let mut bd = f32::MAX;
                    for h in ctx.world.actors_of_class("Hunter") {
                        let p = ctx.world.actor_transform(h).translation;
                        let d = p.distance(me);
                        if d < bd {
                            bd = d;
                            front = p;
                        }
                    }
                    let pos = front + Vec3::new(200.0, 200.0, 0.0);
                    let mut z = Anomaly::default();
                    z.cls = 9.0;
                    z.hp = 100.0;
                    z.max_hp = 100.0;
                    ctx.world.spawn(z, Transform::at(pos));
                    println!("[anomaly] necro raises a zombie ({} total)", total + 1);
                }
            }
        }
        // Cloner: casts echoes that confuse the hunt's target choice.
        if self.cls == 10.0 && self.respawn_t <= 0.0 {
            self.clone_t -= dt;
            if self.clone_t <= 0.0 {
                self.clone_t = CLONE_T;
                let mut total = 0usize;
                for a in ctx.world.actors_of_class("Anomaly") {
                    if ctx.world.property(a, "cls") == Some(Value::Float(13.0)) {
                        total += 1;
                    }
                }
                if total < CLONE_MAX && std::env::var_os("F196X_WIPE").is_none() {
                    let pos = ctx.world.actor_transform(ctx.actor).translation
                        + Vec3::new(120.0, 120.0, 0.0);
                    let mut e = Anomaly::default();
                    e.cls = 13.0;
                    e.hp = 60.0;
                    e.max_hp = 60.0;
                    ctx.world.spawn(e, Transform::at(pos));
                    println!("[anomaly] cloner casts an echo ({} total)", total + 1);
                }
            }
        }
        // Energy Mimic: copies the nearest hunter's swing damage.
        if self.cls == 11.0 && self.respawn_t <= 0.0 {
            self.mimic_t -= dt;
            if self.mimic_t <= 0.0 {
                self.mimic_t = MIMIC_T;
                let me = ctx.world.actor_transform(ctx.actor).translation;
                let mut pick: Option<(ferrum_engine::ActorId, f32)> = None;
                for h in ctx.world.actors_of_class("Hunter") {
                    let d = ctx.world.actor_transform(h).translation.distance(me);
                    if d < MIMIC_R && pick.map_or(true, |(_, pd)| d < pd) {
                        pick = Some((h, d));
                    }
                }
                if let Some((h, _)) = pick {
                    if let Some(Value::Float(dmg)) = ctx.world.property(h, "attack_damage") {
                        self.mimic_dmg = dmg as f32;
                        println!(
                            "[anomaly] energy mimic copies hunter tech: dmg {:.0}",
                            self.mimic_dmg
                        );
                    }
                }
            }
        }
        // Traps grind and the shifter's disguise crawls: one absolute speed
        // read from the spawn base so nothing compounds.
        let slow_mul = if self.slow_t > 0.0 {
            self.slow_t -= dt;
            0.6
        } else {
            1.0
        };
        if self.cls == 5.0 || self.trapped > 0.0 || slow_mul < 1.0 {
            if let Some(m) = ctx.get_mut(self.movement) {
                let factor = if self.trapped > 0.0 {
                    0.4
                } else if self.cls == 5.0 && self.disguised {
                    0.35
                } else {
                    1.0
                };
                m.max_walk_speed = self.base_speed * factor * slow_mul;
            }
            if self.trapped > 0.0 {
                self.trap_t -= dt;
                if self.trap_t <= 0.0 {
                    self.trap_t = 2.0;
                    println!("[anomaly] grinds inside a trap");
                }
            }
        }
        if self.respawn_t > 0.0 {
            self.respawn_t -= dt;
            if self.respawn_t <= 0.0 {
                self.hp = self.max_hp;
                println!("[anomaly] wakes at the nest");
                ctx.world.teleport(ctx.actor, Transform::at(RESPAWN));
            }
            return;
        }
        if self.hp <= 0.0 {
            self.xp = (self.xp - XP_PENALTY).max(0.0);
            self.respawn_t = RESPAWN_S;
            println!(
                "[anomaly] died: xp={:.0}, wakes in {:.0}s",
                self.xp, RESPAWN_S
            );
            return;
        }
        // Biomass buys evolution: more hit points, sharper claws, longer legs.
        let next_tier = if self.tier < 1.0 { TIER2_XP } else { TIER3_XP };
        if self.tier < 2.0 && self.xp >= next_tier {
            self.tier += 1.0;
            self.max_hp += TIER_HP;
            self.hp = self.max_hp;
            println!("[anomaly] evolves to tier {:.0} (xp={:.0})", self.tier, self.xp);
        }
        self.hunt(ctx, dt);
    }
}

impl Anomaly {
    /// Close on the nearest Hunter, claw it in reach, or patrol when none is near.
    fn hunt(&mut self, ctx: &mut Ctx, dt: f32) {
        self.t += dt;
        let me = ctx.location();
        // A civilian in reach gets eaten first: biomass feeds the Anomaly.
        let citizen = ctx
            .world
            .actors_of_class("Citizen")
            .into_iter()
            .map(|id| (id, ctx.world.actor_transform(id).translation))
            .min_by(|a, b| {
                a.1.distance(me)
                    .partial_cmp(&b.1.distance(me))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        if let Some((cid, cpos)) = citizen
            && cpos.distance(me) <= EAT_RANGE
        {
            self.eat -= dt;
            if self.eat <= 0.0 {
                self.eat = EAT_COOLDOWN;
                self.xp += EAT_XP;
                self.biomass += EAT_XP;
                ctx.world
                    .set_property(cid, "damage", &Value::Float(f64::from(EAT_DAMAGE)))
                    .ok();
                println!("[anomaly] devours a citizen: xp={:.0}", self.xp);
            }
            return;
        }
        // Plague spits launch before the chase early-return: a plague that
        // is already hunting must still throw a projectile at the hunter
        // it is chasing.
        if self.spit_t > 0.0 {
            self.spit_t -= dt;
        }
        if self.cls == 2.0 && self.spit_t <= 0.0 {
            self.spit_t = 2.2;
            let me = ctx.world.actor_transform(ctx.actor).translation;
            let mut best: Option<(ferrum_engine::ActorId, f32)> = None;
            for h in ctx.world.actors_of_class("Hunter") {
                let d = ctx.world.actor_transform(h).translation.distance(me);
                if d < 1500.0 && best.map_or(true, |(_, bd)| d < bd) {
                    best = Some((h, d));
                }
            }
            if let Some((h, _)) = best {
                let _ = ctx.world.spawn(
                    crate::spit::Spit { target: Some(h), ..Default::default() },
                    Transform::at(me + Vec3::new(0.0, 0.0, 120.0)),
                );
            }
        }
        let nearest = ctx
            .world
            .actors_of_class("Hunter")
            .into_iter()
            .map(|id| (id, ctx.world.actor_transform(id).translation))
            .filter(|(_, p)| p.distance(me) <= HUNT_CHASE)
            .min_by(|a, b| {
                a.1.distance(me)
                    .partial_cmp(&b.1.distance(me))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        // The atom plant is the Anomalies' objective: standing in its glow
        // channels biomass straight into the pack (GDD: seize the plant).
        // More channelers sync harder: each gains base rate × the crowd.
        let range = plant_range();
        if me.distance(PLANT) <= range {
            let channelers = ctx
                .world
                .actors_of_class("Anomaly")
                .iter()
                .filter(|id| ctx.world.actor_transform(**id).translation.distance(PLANT) <= range)
                .count() as f32;
            self.xp += CHANNEL_XP * channelers * dt;
            // Biomass is a team score: each channeler adds the base rate, so
            // a crowd is linear (n × 1/s) instead of squared (n × n).
            self.biomass += CHANNEL_XP * dt;
            self.channel_t -= dt;
            if self.channel_t <= 0.0 {
                self.channel_t = 2.0;
                println!(
                    "[anomaly] channels the plant: id={} xp={:.0} n={:.0}",
                    ctx.actor.to_bits(),
                    self.xp,
                    channelers
                );
            }
            return;
        }
        // The plague camps the plant instead of roaming: it is the zone
        // controller, so it holds the glow and spits at anyone who comes.
        let plant_channelers = ctx
            .world
            .actors_of_class("Anomaly")
            .iter()
            .filter(|id| ctx.world.actor_transform(**id).translation.distance(PLANT) <= plant_range())
            .count() as f32;
        // Keep the pack anchored: if fewer than two channelers hold the plant,
        // everyone away from it rallies back instead of chasing a hunter
        // across the map (the biomass win line needs a steady crowd).
        let rally = plant_channelers < 2.0 && me.distance(PLANT) > plant_range() * 2.0;
        let chase_target = if self.cls == 2.0 && me.distance(PLANT) > plant_range() + 150.0 {
            Some((ctx.actor, PLANT))
        } else if rally {
            Some((ctx.actor, PLANT))
        } else {
            nearest
        };
        let (dir, tdist) = match chase_target {
            Some((id, pos)) if pos.distance(me) <= HUNT_STOP => {
                // In reach: stop and claw on a cooldown.
                self.claw -= dt;
                if self.claw <= 0.0 {
                    self.claw = CLAW_COOLDOWN;
                    self.xp += CLAW_XP;
                    let damage = (CLAW_DAMAGE + TIER_DAMAGE * self.tier) * kit(self.cls).1
                        * (if self.cls == 11.0 {
                            1.0 + self.mimic_dmg / 100.0
                        } else {
                            1.0
                        })
                        * (if self.cls == 12.0 && self.titan_logged {
                            2.0
                        } else {
                            1.0
                        });
                    ctx.world
                        .set_property(id, "damage", &Value::Float(f64::from(damage)))
                        .ok();
                    println!("[anomaly] claws hunter: xp={:.0}", self.xp);
                    // Abyssal in the canal: the claw drags the hunter under.
                    if self.cls == 6.0 && me.distance(WATER) <= WATER_R {
                        let cur = match ctx.world.property(id, "damage") {
                            Some(Value::Float(v)) => v as f32,
                            _ => 0.0,
                        };
                        ctx.world
                            .set_property(id, "damage", &Value::Float(f64::from(cur + DRAG_DMG)))
                            .ok();
                        println!("[anomaly] abyssal drags a hunter under");
                    }
                }
                (Vec3::ZERO, 0.0)
            }
            Some((_, pos)) => {
                let v = (pos - me).with_z(0.0);
                (v.normalize_or_zero(), v.length())
            }
            None => {
                // No hunter in chase range: rally to the plant and channel
                // there — seizing the plant is the pack's other win line.
                let v = PLANT_ARRIVE - me;
                if v.length() < 250.0 {
                    (Vec3::ZERO, 0.0)
                } else {
                    (v.with_z(0.0).normalize_or_zero(), v.length())
                }
            }
        };
        // Arc around blockers: poor progress over a 1.5s window leans the
        // pack sideways for a beat, same trick the Hunters use. Only while
        // chasing — a scripted patrol must not arc off the stair centreline.
        let mut steer = dir;
        let chasing = nearest.is_some();
        if tdist > 0.0 && chasing {
            if self.probe_t <= 0.0 {
                self.probe_t = 1.5;
                self.probe_dist = tdist;
            } else {
                self.probe_t -= dt;
                if self.probe_t <= 0.0 {
                    let progressed = self.probe_dist - tdist;
                    if progressed < 50.0 {
                        if std::env::var_os("F196X_STUCKLOG").is_some() {
                            println!("[pack] stuck: +{:.0}cm in 1.5s", progressed);
                        }
                        self.arc_side = -self.arc_side;
                        self.arc_t = 1.3;
                    }
                    self.probe_dist = tdist;
                    self.probe_t = 1.5;
                }
            }
        }
        if self.arc_t > 0.0 {
            self.arc_t -= dt;
            if std::env::var_os("F196X_NOARC").is_none() && chasing && steer != Vec3::ZERO {
                let perp = Vec3::new(-dir.y, dir.x, 0.0) * self.arc_side;
                steer = (dir + perp * 0.9).normalize();
            }
        }
        if let Some(movement) = ctx.get_mut(self.movement) {
            movement.max_walk_speed = (380.0 + TIER_SPEED * self.tier) * kit(self.cls).0;
            movement.add_input(steer);
        }
    }
}

/// (speed, damage) multipliers per Anomaly class: Stalker runs and rakes
/// lightly, Brute lumbers and hits like a truck.
pub fn kit(cls: f32) -> (f32, f32) {
    match cls as i32 {
        1 => (0.85, 1.5),
        2 => (0.9, 0.6),
        3 => (1.1, 0.9),
        4 => (1.15, 1.0),
        5 => (1.0, 1.0),
        6 => (1.05, 1.1),
        7 => (1.0, 1.0),
        8 => (0.95, 0.9),
        9 => (0.9, 0.7),
        10 => (1.0, 1.0),
        11 => (1.0, 1.0),
        12 => (0.8, 1.6),
        13 => (1.0, 0.8),
        _ => (1.3, 0.8),
    }
}

/// The kit name behind an Anomaly's class number.
pub fn class_name(cls: f32) -> &'static str {
    match cls as i32 {
        1 => "Brute",
        2 => "Plague",
        3 => "Jumper",
        4 => "SkyTerror",
        5 => "Shifter",
        6 => "Abyssal",
        7 => "Mind",
        8 => "Necro",
        9 => "Zombie",
        10 => "Cloner",
        11 => "Mimic",
        12 => "Titan",
        13 => "Echo",
        _ => "Stalker",
    }
}