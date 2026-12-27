use ferrum_engine::{ActorId, Actor, Ctx, Object, Transform, Vec3};

/// A scout arrow: flies fast and hits hard on contact, mirroring the plague
/// spit but on the hunter side.
#[derive(Object)]
pub struct Arrow {
    pub target: Option<ActorId>,
    pub speed: f32,
    pub life: f32,
    pub done: bool,
}

impl Default for Arrow {
    fn default() -> Self {
        Self { target: None, speed: 1400.0, life: 2.5, done: false }
    }
}

impl Actor for Arrow {
    fn tick_group(&self) -> ferrum_engine::TickGroup {
        ferrum_engine::TickGroup::PrePhysics
    }

    fn tick(&mut self, ctx: &mut Ctx, dt: f32) {
        if self.done {
            return;
        }
        self.life -= dt;
        let me = ctx.world.actor_transform(ctx.actor).translation;
        let target = match self.target {
            Some(t) if ctx.world.actor::<crate::anomaly::Anomaly>(t).is_some() => t,
            _ => {
                let mut best: Option<(ferrum_engine::ActorId, f32)> = None;
                for a in ctx.world.actors_of_class("Anomaly") {
                    let d = ctx.world.actor_transform(a).translation.distance(me);
                    if d < 2600.0 && best.map_or(true, |(_, bd)| d < bd) {
                        best = Some((a, d));
                    }
                }
                match best {
                    Some((a, _)) => {
                        self.target = Some(a);
                        a
                    }
                    None => {
                        self.done = true;
                        ctx.world.teleport(ctx.actor, Transform::at(Vec3::new(0.0, -17900.0, 0.0)));
                        return;
                    }
                }
            }
        };
        let tpos = ctx.world.actor_transform(target).translation;
        let v = tpos - me;
        let dir = if v.length() > 1.0 { v / v.length() } else { Vec3::ZERO };
        let next = me + dir * (self.speed * dt);
        // Segment test: coarse ticks overshoot the endpoint window otherwise
        // (the arrow would sail past the target without registering a hit).
        let seg = next - me;
        let seg_len2 = seg.length_squared();
        let f = if seg_len2 > 0.0 {
            ((tpos - me).dot(seg) / seg_len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let closest = me + seg * f;
        if (tpos - closest).length() <= 90.0 || self.life <= 0.0 {
            if let Some(a) = ctx.world.actor_mut::<crate::anomaly::Anomaly>(target) {
                a.damage = 32.0;
                println!("[skill] scout arrow hits (hp {:.0})", a.hp);
            }
            self.done = true;
            ctx.world.teleport(ctx.actor, Transform::at(tpos + Vec3::new(0.0, 0.0, 60.0)));
        } else {
            ctx.world.teleport(ctx.actor, Transform::at(next));
        }
    }
}
