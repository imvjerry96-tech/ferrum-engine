use ferrum_core::{LinearColor, Name};
use ferrum_object::Object;

use crate::{Assets, Component, ComponentId, Ctx, TickGroup};

/// Fire, smoke, sparks or dust, as an effect file describes them.
#[derive(Object)]
pub struct Particles {
    #[property(category = "Effect", asset = "effect")]
    pub effect: Name,
    /// Gives off particles. Those in the air live on when it is switched off.
    #[property(category = "Effect")]
    pub active: bool,
    /// Hidden ones fly on.
    #[property(category = "Effect")]
    pub visible: bool,
    /// Multiplied with all colours of the effect.
    #[property(category = "Effect")]
    pub tint: LinearColor,
    time: f64,
    emitted: f64,
    /// When it was started last.
    started: f64,
    #[state]
    starts: u32,
    /// Those that something has come of.
    seen: u32,
    is_held: bool,
}

impl Default for Particles {
    fn default() -> Self {
        Self::new("")
    }
}

impl Particles {
    pub fn new(effect: &str) -> Self {
        Self {
            effect: effect.into(),
            active: true,
            visible: true,
            tint: LinearColor::WHITE,
            time: 0.0,
            emitted: 0.0,
            started: 0.0,
            starts: 0,
            seen: 0,
            is_held: false,
        }
    }

    /// The same, waiting to be started.
    pub fn off(effect: &str) -> Self {
        Self { active: false, ..Self::new(effect) }
    }

    /// Plays the effect from its beginning. What is in the air stays there.
    pub fn restart(&mut self) {
        if !self.is_held {
            self.active = true;
            self.starts += 1;
            self.begin_anew();
        }
    }

    fn begin_anew(&mut self) {
        self.emitted = 0.0;
        self.started = self.time;
        self.seen = self.starts;
    }

    /// Seconds since it was made.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// Seconds spent giving off particles since the last start.
    pub fn emitted(&self) -> f64 {
        self.emitted
    }

    /// How often it was started again.
    pub fn starts(&self) -> u32 {
        self.starts
    }

    /// The last particle is gone and no new ones will come. Always false for
    /// effects that go on forever.
    pub fn is_over(&self, assets: &Assets) -> bool {
        let length = assets.effect(self.effect.as_str()).map(|effect| effect.length());
        // An effect that cannot be loaded has nothing to show either.
        length.map_or(true, |length| length.is_some_and(|length| self.time - self.started > f64::from(length)))
    }
}

impl Component for Particles {
    fn tick_group(&self) -> Option<TickGroup> {
        Some(TickGroup::PostPhysics)
    }

    fn is_show(&self) -> bool {
        true
    }

    fn hold(&mut self, is_held: bool) {
        self.is_held = is_held;
        self.seen = self.starts;
    }

    fn tick(&mut self, _: &mut Ctx, _: ComponentId, dt: f32) {
        // Somebody on another computer has started it.
        if self.starts != self.seen {
            self.begin_anew();
        }
        self.time += f64::from(dt);
        if self.active {
            self.emitted += f64::from(dt);
        }
    }
}
