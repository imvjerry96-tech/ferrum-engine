//! The referee: counts living nests, living Anomalies and the pack's
//! biomass, then calls the match — Hunters win when every nest is rubble,
//! the Anomalies win once their biomass crosses the threshold.
//! Also runs the lobby: class picks and the start gate live here.
use crate::hunter::Hunter;
use crate::spotter::{Camera, Trap};
use crate::car;
use crate::hunter;
use crate::support;
use ferrum_core::{Transform, Vec3};
use ferrum_engine::{Actor, ActorId, Ctx, Object, Value, World};

/// Lobby seconds before the match starts on its own.
const LOBBY_S: f32 = 8.0;

/// Biomass the Anomalies need to win the match.
const BIOMASS_WIN: f32 = 500.0;
/// Biomass that calls the mecha in for the plant duel.
const MECHA_BIO: f32 = 500.0;
/// Anomaly sacrifice: the pack banks this much before giving up a nest.
const SAC_BIO: f32 = 600.0;
/// Biomass the sacrificed nest dumps into the pack (trips the titan gate).
const SAC_SURGE: f32 = 250.0;

/// Tech-tree kit prices: the Rifle is free, the rest are funded by credits.
fn kit_cost(cls: f32) -> f32 {
    match cls as i32 {
        1 => 50.0,
        2 => 100.0,
        3 => 150.0,
        4 => 150.0,
        5 => 200.0,
        6 => 150.0,
        _ => 0.0,
    }
}
/// Seconds between scoreboard lines.
const LOG_EVERY: f32 = 5.0;

#[derive(Object, Default)]
pub struct Match {
    /// 1 once the lobby is over and the match is running.
    #[property(category = "Faction")]
    pub started: f32,
    /// Set once one side has won; the match then only remembers.
    #[state]
    over: bool,
    /// True once the mecha has been called in.
    #[state]
    mecha_called: bool,
    /// One anomaly nest sacrificed into the surge, at most.
    sac_a_done: bool,
    /// One-shot flag for the F196X_RIDE knob.
    ride_done: bool,
    /// One-shot flag for the F196X_VPOSE knob.
    vpose_done: bool,
    /// One-shot flag for the F196X_CIVRUN fixture.
    civrun_done: bool,
    /// The fixture citizen, pinned calm so it does not flee the car.
    civrun_target: Option<ActorId>,
    /// Where the fixture citizen is pinned.
    civrun_pos: Option<Vec3>,
    /// One-shot flag for the F196X_CIVFIGHT fixture.
    fight_done: bool,
    /// One-shot flag for the F196X_SPIT fixture.
    spit_done: bool,
    /// One-shot flag for the F196X_ARROW fixture.
    arrow_done: bool,
    /// One reactor burned to call the mecha in, at most.
    sac_h_done: bool,
    /// Slice 50 hook: a burned reactor blacks the district out.
    pub blacked: bool,
    /// True once the F196X_WIPE dev sweep has zeroed the pack.
    #[state]
    wipe_done: bool,
    /// Nest health at the previous tick, for the grind credit delta.
    #[state]
    prev_nest: f32,
    /// Credits accumulated since the last nest-grind log.
    #[state]
    credit_log: f32,
    /// Match clock, for the scoreboard.
    #[state]
    t: f32,
    /// Scoreboard clock.
    #[state]
    log_t: f32,
    /// Fire-light flicker clock.
    fl: f32,
}

impl Actor for Match {
    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        if self.over {
            return;
        }
        self.t += dt;
        // Burning-debris lights flicker: two incommensurate sines, per-light phase.
        self.fl += dt;
        for (i, id) in ctx.world.actors_of_class("PointLight").iter().copied().enumerate() {
            let n = ctx.world.actor_name(id);
            if n.starts_with("FireGlow") || n.starts_with("CarGlow") {
                let ph = i as f32 * 1.7;
                let v = 4.0 * (0.78 + 0.30 * (self.fl * 3.3 + ph).sin() + 0.12 * (self.fl * 8.1 + ph).sin());
                let _ = ctx.world.set_property(id, "Light.intensity", &Value::Float(f64::from(v)));
            }
        }
        // Lobby: class picks and the start gate; everyone else idles.
        if self.started < 0.5 {
            ctx.world.ui.set("phase", 0.0);
            let mut pack_credits = 0.0;
            if let Some(pawn) = ctx.world.player.pawn
                && let Some(h) = ctx.world.actor_mut::<hunter::Hunter>(pawn)
            {
                pack_credits = h.credits;
            }
            ctx.world.ui.set("credits", pack_credits);
            for (act, cls) in [
                ("Class1", 1.0),
                ("Class2", 2.0),
                ("Class3", 0.0),
                ("Class4", 3.0),
                ("Class5", 4.0),
                ("Class6", 5.0),
                ("Class7", 6.0),
            ] {
                if ctx.world.input.action(act).active
                    && let Some(pawn) = ctx.world.player.pawn
                    && let Some(h) = ctx.world.actor_mut::<hunter::Hunter>(pawn)
                {
                    let cost = kit_cost(cls);
                    if h.credits >= cost {
                        h.credits -= cost;
                        let bh = h.body;
                        h.cls = cls;
                        h.apply_kit();
                        println!(
                            "[match] player buys {} for {:.0} credits ({:.0} left)",
                            hunter::class_name(cls),
                            cost,
                            h.credits
                        );
                        if let Some(m) = ctx.get_mut(bh) {
                            m.mesh = crate::art::hunter_mesh(cls).into();
                        }
                    } else {
                        println!(
                            "[match] kit locked: {} costs {:.0}, pack has {:.0}",
                            hunter::class_name(cls),
                            cost,
                            h.credits
                        );
                    }
                }
            }
            if ctx.world.input.action("Start").active || self.t > LOBBY_S {
                self.started = 1.0;
                println!("[match] started");
                println!("[match] layout: base->mid 240m = {:.0}s bike / {:.0}s foot", 24000.0 / 768.0, 24000.0 / 480.0);
            }
            return;
        }
        ctx.world.ui.set("phase", 1.0);
        self.log_t += dt;
        // Dev sweep: F196X_WIPE zeroes the pack at t=20 to prove the wipe line.
        if std::env::var_os("F196X_WIPE").is_some() && self.t >= 20.0 && !self.wipe_done {
            self.wipe_done = true;
            for a in ctx.world.actors_of_class("Anomaly") {
                ctx.world
                    .set_property(a, "hp", &Value::Float(0.0))
                    .ok();
            }
        }
        let mut biomass = 0.0;
        let mut anomalies = 0;
        for id in ctx.world.actors_of_class("Anomaly") {
            if let Some(Value::Float(hp)) = ctx.world.property(id, "hp")
                && hp > 0.0
            {
                anomalies += 1;
            }
            if let Some(Value::Float(b)) = ctx.world.property(id, "biomass") {
                biomass += b as f32;
            }
        }
        let nests = ctx
            .world
            .actors_of_class("Nest")
            .iter()
            .filter(|id| {
                matches!(
                    ctx.world.property(**id, "hp"),
                    Some(Value::Float(h)) if h > 0.0
                )
            })
            .count();
        // F196X_RIDE: possess the nearest car at kickoff so headless runs can
        // watch the drive math (ram/runover) without a player at the wheel.
        if std::env::var_os("F196X_RIDE").is_some() && !self.ride_done {
            self.ride_done = true;
            if let Some(car) = ctx.world.actors_of_class("Car").first().copied() {
                println!("[match] ride knob: possessing the car");
                ctx.world.possess(car);
            }
        }
        // F196X_VPOSE="x,y,z": teleport the possessed pawn once so headless
        // screenshots can sweep the district from a chosen vantage.
        if !self.vpose_done {
            if let Ok(pose) = std::env::var("F196X_VPOSE") {
                // The pawn only exists after the first tick: wait for it.
                if let Some(pawn) = ctx.world.player.pawn {
                    self.vpose_done = true;
                    let parts: Vec<f32> =
                        pose.split(',').filter_map(|p| p.trim().parse().ok()).collect();
                    if parts.len() == 3 {
                        let pose = Vec3::new(parts[0], parts[1], parts[2]);
                        ctx.world.teleport(pawn, Transform::at(pose));
                        // CharacterMovement owns the physics body and snaps the
                        // pawn back every tick: move the body too.
                        if let Some(comp) = ctx.world.component_named(pawn, "Capsule")
                            && let Some((body, _)) = ctx.world.body_of(comp)
                        {
                            let rot = ctx.world.physics.rotation(body);
                            ctx.world.physics.teleport(body, pose, rot);
                        }
                        println!(
                            "[match] vpose teleport to ({:.0},{:.0},{:.0})",
                            parts[0], parts[1], parts[2]
                        );
                    }
                }
            }
        }
        // Pin the fixture citizen in place: a panicking citizen outruns the
        // closing car (670 vs 900 cm/s) and the runover gate never closes.
        // Panic is re-raised inside the citizen's own tick before ours runs,
        // so the body teleport is the pin that actually holds.
        if let Some(id) = self.civrun_target
            && let Some(pos) = self.civrun_pos
        {
            // world.teleport fires the teleported() hook so CharacterMovement
            // resyncs its internal position; a raw body teleport gets snapped
            // back by the next movement tick.
            ctx.world.teleport(id, Transform::at(pos));
        }
        // F196X_SPIT: test fixture — a single plague spit launched from the
        // plant onto the nearest hunter, to prove the projectile flight +
        // DoT path without waiting for the plague to camp naturally.
        if !self.spit_done && self.t > LOBBY_S + 1.0 {
            if std::env::var_os("F196X_SPIT").is_some() {
                self.spit_done = true;
                if let Some(h) = ctx.world.actors_of_class("Hunter").into_iter().next() {
                    let hp = ctx.world.actor_transform(h).translation;
                    let _ = ctx.world.spawn(
                        crate::spit::Spit::default(),
                        Transform::at(hp + Vec3::new(0.0, 0.0, 200.0)),
                    );
                    println!("[match] spit fixture aimed at hunter {:#x}", h.to_bits());
                }
            }
        }
        // F196X_ARROW: test fixture — drop an anomaly near the player and
        // fire a scout arrow from the player onto it.
        if !self.arrow_done && self.t > LOBBY_S + 1.0 {
            if std::env::var_os("F196X_ARROW").is_some() {
                self.arrow_done = true;
                if let Some(a) = ctx.world.actors_of_class("Anomaly").into_iter().next() {
                    let ap = ctx.world.actor_transform(a).translation;
                    let _ = ctx.world.spawn(
                        crate::arrow::Arrow { target: Some(a), ..Default::default() },
                        Transform::at(ap + Vec3::new(0.0, 0.0, 300.0)),
                    );
                    println!("[match] arrow fixture: arrow fired from ({:.0},{:.0})", ap.x, ap.y);
                }
            }
        }
        // F196X_CIVFIGHT: test fixture — the bot packs never actually meet
        // anomalies (siege keeps them on nests, chase range never closes), so
        // drop a plague and a stray anomaly onto the laser bot to exercise
        // the status gates headless.
        if !self.fight_done && self.t > LOBBY_S + 1.0 {
            if std::env::var_os("F196X_CIVFIGHT").is_some() {
                self.fight_done = true;
                let lpos = ctx
                    .world
                    .actors_of_class("Hunter")
                    .into_iter()
                    .filter_map(|h| {
                        ctx.world
                            .actor::<Hunter>(h)
                            .map(|a| (h, a.cls, ctx.world.actor_transform(h).translation))
                    })
                    .find(|(_, cls, _)| *cls == 4.0)
                    .map(|(_, _, p)| p);
                if let Some(lp) = lpos {
                    let mut moved = 0;
                    for a in ctx.world.actors_of_class("Anomaly") {
                        if moved >= 2 {
                            break;
                        }
                        let cls = match ctx.world.property(a, "cls") {
                            Some(Value::Float(v)) => v as i32,
                            _ => -1,
                        };
                        if moved == 0 && cls != 2 {
                            continue; // plague first: its cloud feeds the DoT
                        }
                        let off = if moved == 0 { Vec3::X * 150.0 } else { Vec3::X * -150.0 };
                        ctx.world.teleport(a, Transform::at(lp + off));
                        moved += 1;
                    }
                    println!("[match] civfight fixture: {moved} anomalies dropped on the laser bot");
                }
            }
        }
        // F196X_CIVRUN="x,y": test fixture — once the ridden car clears the
        // runover speed gate, drop a citizen exactly on its path so the
        // runover gate fires headless (citizens panic-flee otherwise).
        if !self.civrun_done {
            if let Ok(at) = std::env::var("F196X_CIVRUN") {
                let parts: Vec<f32> =
                    at.split(',').filter_map(|p| p.trim().parse().ok()).collect();
                if parts.len() == 2
                    && let Some(car) = ctx.world.actors_of_class("Car").first().copied()
                    && ctx
                        .world
                        .actor::<car::Car>(car)
                        .is_some_and(|c| c.ema() > car::RUNOVER_SPEED)
                {
                    self.civrun_done = true;
                    let tr = ctx.world.actor_transform(car);
                    let fwd = tr.rotation * Vec3::X;
                    let pos = tr.translation + fwd * 300.0;
                    self.civrun_target =
                        Some(ctx.world.spawn(crate::citizen::Citizen::default(), Transform::at(pos)));
                    self.civrun_pos = Some(pos);
                    println!(
                        "[match] civrun fixture: citizen dropped at ({:.0},{:.0})",
                        pos.x, pos.y
                    );
                }
            }
        }
        // The dump's trump card: protect the nests, or sacrifice one into a
        // biomass surge that feeds the titan. F196X_SAC=A forces it headless.
        let sac_a = std::env::var("F196X_SAC").map(|v| v == "A" || v == "AH").unwrap_or(false);
        if !self.sac_a_done
            && self.t >= 20.0
            && (sac_a || biomass >= SAC_BIO)
            && nests >= 2
        {
            let alive: Vec<_> = ctx
                .world
                .actors_of_class("Nest")
                .into_iter()
                .filter(|id| {
                    matches!(
                        ctx.world.property(*id, "hp"),
                        Some(Value::Float(h)) if h > 0.0
                    )
                })
                .collect();
            let weakest = alive.iter().min_by(|a, b| {
                    let ha = ctx.world.property(**a, "hp").and_then(|v| match v {
                        Value::Float(h) => Some(h),
                        _ => None,
                    });
                    let hb = ctx.world.property(**b, "hp").and_then(|v| match v {
                        Value::Float(h) => Some(h),
                        _ => None,
                    });
                    ha.partial_cmp(&hb).unwrap_or(std::cmp::Ordering::Equal)
                });
            if let Some(id) = weakest {
                ctx.world.set_property(*id, "hp", &Value::Float(0.0)).ok();
                // The surge lands on one pack member: the titan gate sums
                // team biomass, so one big share trips it just the same.
                if let Some(a) = ctx.world.actors_of_class("Anomaly").first().copied() {
                    let cur = match ctx.world.property(a, "biomass") {
                        Some(Value::Float(v)) => v as f32,
                        _ => 0.0,
                    };
                    ctx.world
                        .set_property(a, "biomass", &Value::Float(f64::from(cur + SAC_SURGE)))
                        .ok();
                }
                println!("[match] nest sacrificed: the pack feeds the surge");
                self.sac_a_done = true;
            }
        }
        // Hunter sacrifice: key 8 burns a reactor to call the mecha in early;
        // F196X_SAC=H forces it headless. Slice 50 hangs the blackout here.
        let sac_h = std::env::var("F196X_SAC").map(|v| v == "H" || v == "AH").unwrap_or(false);
        if !self.sac_h_done
            && self.t >= 20.0
            && (sac_h || ctx.world.input.action("Sacrifice").active)
        {
            self.sac_h_done = true;
            self.blacked = true;
            println!("[match] blackout: the district goes dark");
            for id in ctx.world.actors_of_class("Camera") {
                if let Some(c) = ctx.world.actor_mut::<Camera>(id) {
                    c.blacked = 1.0;
                }
            }
            for id in ctx.world.actors_of_class("Trap") {
                if let Some(t) = ctx.world.actor_mut::<Trap>(id) {
                    t.blacked = 1.0;
                }
            }
            for id in ctx.world.actors_of_class("Hunter") {
                if let Some(h) = ctx.world.actor_mut::<Hunter>(id) {
                    h.blacked = 1.0;
                }
            }
            if let Some(sky) = ctx.world.actors_of_class("SkyAtmosphere").first().copied() {
                ctx.world
                    .set_property(sky, "Sky.luminance", &Value::Float(0.35))
                    .ok();
                // Omega Protocol: the radioactive red sky bleeds through the
                // blackout — the ground reflects the crimson back up.
                ctx.world
                    .set_property(
                        sky,
                        "Sky.ground_albedo",
                        &Value::Vector(Vec3::new(0.45, 0.12, 0.08)),
                    )
                    .ok();
                println!("[match] blackout: sky dims");
            }
            // The sun itself turns crimson so the sky and the fog read
            // radioactive through the dark.
            if let Some(sun) = ctx.world.actors_of_class("DirectionalLight").first().copied() {
                ctx.world
                    .set_property(
                        sun,
                        "Light.color",
                        &Value::Vector(Vec3::new(1.0, 0.28, 0.16)),
                    )
                    .ok();
                println!("[match] omega: the sun turns crimson");
            }
            // The Omega sky burns crimson: lift the dimmed atmosphere back up
            // so the grade reads as radioactive red, not blackout black.
            if let Some(sky) = ctx.world.actors_of_class("SkyAtmosphere").first().copied() {
                ctx.world
                    .set_property(sky, "Sky.luminance", &Value::Float(0.8))
                    .ok();
            }
            // The final image is graded to the Omega crimson sky.
            if let Some(pp) = ctx.world.actors_of_class("PostProcessVolume").first().copied() {
                ctx.world
                    .set_property(pp, "Settings.crimson", &Value::Float(1.0))
                    .ok();
                println!("[match] omega: the sky turns crimson");
            }
            ctx.world
                .spawn(support::Mecha::default(), Transform::at(Vec3::new(0.0, 0.0, 400.0)));
            println!("[match] reactor sacrificed: mecha called in");
        }
        // Late-game call-in: once the line crosses the threshold the mecha
        // lands at the plant and duels whatever titan is up.
        if biomass >= MECHA_BIO && !self.mecha_called {
            self.mecha_called = true;
            ctx.world
                .spawn(support::Mecha::default(), Transform::at(Vec3::new(0.0, 0.0, 400.0)));
            println!("[match] mecha called in: the plant duel begins");
        }
        // The match line on the HUD: nest health, biomass and the clock.
        let nest_hp = ctx
            .world
            .actors_of_class("Nest")
            .first()
            .and_then(|h| ctx.world.property(*h, "hp"))
            .and_then(|v| match v {
                Value::Float(h) => Some(h as f32),
                _ => None,
            })
            .unwrap_or(0.0);
        ctx.world.ui.set("nest_hp", nest_hp.round());
        ctx.world.ui.set("biomass", biomass.round());
        // Nest grind funds the pack: every 25 nest damage is a credit.
        let dn = self.prev_nest - nest_hp;
        if dn > 0.0 {
            if let Some(pawn) = ctx.world.player.pawn
                && let Some(h) = ctx.world.actor_mut::<hunter::Hunter>(pawn)
            {
                h.credits += dn / 40.0;
                self.credit_log += dn / 25.0;
                if self.credit_log >= 40.0 {
                    self.credit_log = 0.0;
                    println!("[match] nest grind credits: pack {:.0}", h.credits);
                }
            }
        }
        self.prev_nest = nest_hp;
        ctx.world.ui.set("clock", self.t as i32 as f32);
        if self.log_t > LOG_EVERY {
            self.log_t = 0.0;
            println!(
                "[match] t={:.0} nests={} anomalies={} biomass={:.0}",
                self.t, nests, anomalies, biomass
            );
        }
        if nests == 0 {
            println!("[match] hunters win: every nest is down");
            ctx.world.ui.set("result", 1.0);
            self.over = true;
        } else if anomalies == 0 {
            println!("[match] hunters win: the pack is wiped");
            ctx.world.ui.set("result", 1.0);
            self.over = true;
        } else if biomass >= self.biomass_win() {
            println!("[match] anomalies win: biomass {:.0}", biomass);
            ctx.world.ui.set("result", 2.0);
            self.over = true;
        }
        if self.over {
            // End screen: summary counts, world tags off, verdict overlay on.
            let hunters_alive = ctx
                .world
                .actors_of_class("Hunter")
                .iter()
                .copied()
                .filter(|id| {
                    matches!(ctx.world.property(*id, "hp"), Some(Value::Float(h)) if h > 0.0)
                })
                .count();
            ctx.world.ui.set("hunters", hunters_alive as f32);
            ctx.world.ui.set("anomalies", anomalies as f32);
            let label_owners: Vec<_> = ctx
                .world
                .components_of_type::<ferrum_engine::components::Label>()
                .map(|(_, owner, _)| owner)
                .collect();
            for id in label_owners {
                let _ = ctx.world.set_property(id, "Label.visible", &Value::Bool(false));
            }
            ctx.world.ui.show("ui/gameover.ron");
        }
    }
}

impl Match {
    /// F196X_BIOMASS lifts the line so headless runs can watch the siege
    /// path run to its end instead of being cut off by the biomass win.
    fn biomass_win(&self) -> f32 {
        std::env::var("F196X_BIOMASS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(BIOMASS_WIN)
    }
}

/// True once the lobby is over; actors idle until then.
pub fn started(world: &World) -> bool {
    world
        .actors_of_class("Match")
        .first()
        .and_then(|h| world.property(*h, "started"))
        .map_or(true, |v| matches!(v, Value::Float(x) if x > 0.5))
}