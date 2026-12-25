//! Actor classes that come with the engine.

use ferrum_core::Name;
use ferrum_object::{Handle, Object};

use crate::{
    Actor, Ctx, TickGroup,
    components::{
        DirectionalLightComponent, Label, Particles, PhysicsConstraintComponent, PointLightComponent, PostProcess,
        SkeletalMesh, SkyAtmosphereComponent, Speaker, SpotLightComponent, StaticMesh, Terrain,
    },
};

/// Defines an actor that is nothing but a holder for one component.
macro_rules! single_component_actor {
    ($(#[$doc:meta])* $actor:ident, $label:literal, $component:ty $(, $everywhere:ident)?) => {
        $(#[$doc])*
        #[derive(Default, Object)]
        pub struct $actor;

        impl Actor for $actor {
            fn construct(&mut self, ctx: &mut Ctx) {
                ctx.add($label, <$component>::default());
            }

            fn ticks(&self) -> bool {
                false
            }

            $(fn is_everywhere(&self) -> bool {
                stringify!($everywhere) == "everywhere"
            })?
        }
    };
}

single_component_actor!(
    /// A mesh placed in the level: floors, walls, crates.
    StaticMeshActor,
    "Mesh",
    StaticMesh
);
single_component_actor!(
    /// A mesh with joints that plays its movements by itself.
    SkeletalMeshActor,
    "Mesh",
    SkeletalMesh
);
single_component_actor!(
    /// The sun.
    DirectionalLight,
    "Light",
    DirectionalLightComponent,
    everywhere
);
single_component_actor!(
    /// A light bulb.
    PointLight,
    "Light",
    PointLightComponent
);
single_component_actor!(
    /// A lamp that shines one way.
    SpotLight,
    "Light",
    SpotLightComponent
);
single_component_actor!(
    /// Sky and fog.
    SkyAtmosphere,
    "Sky",
    SkyAtmosphereComponent,
    everywhere
);
single_component_actor!(
    /// Exposure, bloom and other settings of the final image.
    PostProcessVolume,
    "Settings",
    PostProcess,
    everywhere
);

single_component_actor!(
    /// Something that is heard from a place in the level.
    AmbientSound,
    "Sound",
    Speaker
);
single_component_actor!(
    /// A text or picture that is seen at a place in the level.
    LabelActor,
    "Label",
    Label
);
single_component_actor!(
    /// A hinge, a hook, a rope or a spring that holds two actors together.
    PhysicsConstraint,
    "Constraint",
    PhysicsConstraintComponent
);
single_component_actor!(
    /// Hills and valleys with everything that grows on them.
    TerrainActor,
    "Terrain",
    Terrain,
    everywhere
);

/// An effect in the level, or one that the game sets off.
#[derive(Default, Object)]
pub struct ParticleActor {
    /// Disappears together with its last particle.
    #[property(category = "Effect")]
    pub once: bool,
    effect: Name,
    particles: Handle<Particles>,
}

impl ParticleActor {
    /// See [`World::spawn_effect`](crate::World::spawn_effect).
    pub(crate) fn once(effect: &str) -> Self {
        Self { once: true, effect: effect.into(), particles: Handle::default() }
    }
}

impl Actor for ParticleActor {
    fn construct(&mut self, ctx: &mut Ctx) {
        self.particles = ctx.add("Particles", Particles::new(self.effect.as_str()));
    }

    fn is_everywhere(&self) -> bool {
        self.once
    }

    fn tick_group(&self) -> TickGroup {
        TickGroup::PostPhysics
    }

    fn tick(&mut self, ctx: &mut Ctx, _: f32) {
        if self.once && ctx.get(self.particles).is_none_or(|particles| particles.is_over(ctx.world.assets())) {
            ctx.destroy();
        }
    }
}

/// Where the player's pawn appears.
#[derive(Default, Object)]
pub struct PlayerStart;

impl Actor for PlayerStart {
    fn ticks(&self) -> bool {
        false
    }

    fn is_everywhere(&self) -> bool {
        true
    }
}
