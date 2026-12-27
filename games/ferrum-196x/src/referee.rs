//! The referee: counts living nests, living Anomalies and the pack's
//! biomass, then calls the match — Hunters win when every nest is rubble,
//! the Anomalies win once their biomass crosses the threshold.
//! Also runs the lobby: class picks and the start gate live here.
use crate::hunter;
use crate::support;
use ferrum_core::{Transform, Vec3};
use ferrum_engine::{Actor, Ctx, Object, Value, World};

/// Lobby seconds before the match starts on its own.
const LOBBY_S: f32 = 8.0;

/// Biomass the Anomalies need to win the match.
const BIOMASS_WIN: f32 = 800.0;
/// Biomass that calls the mecha in for the plant duel.
const MECHA_BIO: f32 = 500.0;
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
    /// True once the F196X_WIPE dev sweep has zeroed the pack.
    #[state]
    wipe_done: bool,
    /// Match clock, for the scoreboard.
    #[state]
    t: f32,
    /// Scoreboard clock.
    #[state]
    log_t: f32,
}

impl Actor for Match {
    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        if self.over {
            return;
        }
        self.t += dt;
        // Lobby: class picks and the start gate; everyone else idles.
        if self.started < 0.5 {
            ctx.world.ui.set("phase", 0.0);
            for (act, cls) in [("Class1", 1.0), ("Class2", 2.0), ("Class3", 0.0)] {
                if ctx.world.input.action(act).active
                    && let Some(pawn) = ctx.world.player.pawn
                    && let Some(h) = ctx.world.actor_mut::<hunter::Hunter>(pawn)
                {
                    h.cls = cls;
                    h.apply_kit();
                    println!("[match] player picks {}", hunter::class_name(h.cls));
                }
            }
            if ctx.world.input.action("Start").active || self.t > LOBBY_S {
                self.started = 1.0;
                println!("[match] started");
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
        // Late-game call-in: once the line crosses the threshold the mecha
        // lands at the plant and duels whatever titan is up.
        if biomass >= MECHA_BIO && !self.mecha_called {
            self.mecha_called = true;
            ctx.world
                .spawn(support::Mecha::default(), Transform::at(Vec3::new(6800.0, 200.0, 400.0)));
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
        ctx.world.ui.set("nest_hp", nest_hp);
        ctx.world.ui.set("biomass", biomass);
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