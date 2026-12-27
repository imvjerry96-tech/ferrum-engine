//! The referee: counts living nests, living Anomalies and the pack's
//! biomass, then calls the match — Hunters win when every nest is rubble,
//! the Anomalies win once their biomass crosses the threshold.
use ferrum_engine::{Actor, Ctx, Object, Value};

/// Biomass the Anomalies need to win the match.
const BIOMASS_WIN: f32 = 300.0;
/// Seconds between scoreboard lines.
const LOG_EVERY: f32 = 5.0;

#[derive(Object, Default)]
pub struct Match {
    /// Set once one side has won; the match then only remembers.
    #[state]
    over: bool,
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
        self.log_t += dt;
        let mut biomass = 0.0;
        let mut anomalies = 0;
        for id in ctx.world.actors_of_class("Anomaly") {
            if let Some(Value::Float(hp)) = ctx.world.property(id, "hp")
                && hp > 0.0
            {
                anomalies += 1;
            }
            if let Some(Value::Float(xp)) = ctx.world.property(id, "xp") {
                biomass += xp as f32;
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
            self.over = true;
        } else if biomass >= self.biomass_win() {
            println!("[match] anomalies win: biomass {:.0}", biomass);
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