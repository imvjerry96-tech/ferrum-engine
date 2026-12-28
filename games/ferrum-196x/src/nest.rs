//! The Anomaly nest: a red sphere the Hunters can grind down. Every nest
//! turned to rubble wins the match for the Hunters.
use ferrum_engine::{Actor, Ctx, Handle, Object, components::Label, components::StaticMesh};
use ferrum_core::LinearColor;

/// Hit points a nest spawns with. Single source of truth: the level no longer
/// overrides hp/max_hp, so every nest starts here.
const MAX_HP: f32 = 1500.0;

#[derive(Object)]
pub struct Nest {
    /// Hit points left; zero and the nest is rubble.
    #[property(category = "Health", min = 0.0)]
    pub hp: f32,
    /// Health the nest spawns with.
    #[property(category = "Health", min = 0.0)]
    pub max_hp: f32,
    /// Damage poked in this tick by swings or car rams.
    #[property(category = "Health", min = 0.0)]
    pub damage: f32,
    mesh: Handle<StaticMesh>,
}

impl Default for Nest {
    fn default() -> Self {
        Self {
            hp: MAX_HP,
            max_hp: MAX_HP,
            damage: 0.0,
            mesh: Handle::default(),
        }
    }
}

impl Actor for Nest {
    fn construct(&mut self, ctx: &mut Ctx) {
        self.mesh = ctx.add(
            "Mesh",
            StaticMesh {
                mesh: "Sphere".into(),
                // Glowing biomass core: dark red with a slow inner light,
                // the key art's nest cluster centre.
                color: LinearColor::new(0.55, 0.10, 0.18),
                emissive: 0.45,
                ..Default::default()
            },
        );
        // World-space marker: dies with the nest when it is rubble.
        let mut marker = Label::new("engine/label.ron", "NEST");
        marker.full_size = 0.0;
        marker.through_walls = true;
        ctx.add("Label", marker);
    }

    fn tick(&mut self, ctx: &mut Ctx, _dt: f32) {
        if self.damage > 0.0 {
            self.hp -= self.damage;
            self.damage = 0.0;
        }
        if self.hp <= 0.0 {
            println!("[nest] destroyed");
            ctx.world.destroy(ctx.actor);
        }
    }
}