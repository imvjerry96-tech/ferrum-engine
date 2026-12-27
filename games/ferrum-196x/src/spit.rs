use ferrum_engine::{ActorId, Actor, Ctx, Object, Transform, Vec3};

/// A plague spit: a small projectile that flies at a hunter and, on
/// contact, leaves the same burn the cloud does (1.5s at 4dps).
#[derive(Object)]
pub struct Spit {
    pub target: Option<ActorId>,
    pub speed: f32,
    pub life: f32,
    pub done: bool,
}

impl Default for Spit {
    fn default() -> Self {
        Self { target: None, speed: 900.0, life: 3.0, done: false }
    }
}

impl Actor for Spit {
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
            Some(t) if ctx.world.actor::<crate::hunter::Hunter>(t).is_some() => t,
            _ => {
                let mut best: Option<(ActorId, f32)> = None;
                for h in ctx.world.actors_of_class("Hunter") {
                    let d = ctx.world.actor_transform(h).translation.distance(me);
                    if d < 1600.0 && best.map_or(true, |(_, bd)| d < bd) {
                        best = Some((h, d));
                    }
                }
                match best {
                    Some((h, _)) => {
                        self.target = Some(h);
                        h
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
        let seg = next - me;
        let seg_len2 = seg.length_squared();
        let f = if seg_len2 > 0.0 {
            ((tpos - me).dot(seg) / seg_len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if (tpos - (me + seg * f)).length() <= 90.0 || self.life <= 0.0 {
            if let Some(h) = ctx.world.actor_mut::<crate::hunter::Hunter>(target) {
                h.damage = 18.0;
                h.dot_t = 1.5;
                h.dot_dps = 4.0;
                println!("[skill] plague spits on hunter (hp {:.0})", h.hp);
            }
            self.done = true;
            ctx.world.teleport(ctx.actor, Transform::at(tpos + Vec3::new(0.0, 0.0, 60.0)));
        } else {
            ctx.world.teleport(ctx.actor, Transform::at(next));
        }
    }
}
