use std::{collections::BTreeMap, rc::Rc, sync::Arc};

use ferrum_asset::Assets;
use ferrum_object::{Class, StaticClass};

use crate::{Actor, Component, SpawnError, actors, components};

type Known<T> = BTreeMap<&'static str, (&'static Class, fn() -> Box<T>)>;

/// Actor classes that level files can refer to by name, and the components
/// that they can be made of.
#[derive(Clone)]
pub struct ClassRegistry {
    actors: Known<dyn Actor>,
    components: Known<dyn Component>,
    /// By the ending of their files.
    loaders: BTreeMap<&'static str, Rc<dyn ClassLoader>>,
}

/// Makes actors of classes that are files of the content, such as scripts.
pub trait ClassLoader {
    fn create(self: Rc<Self>, assets: &Arc<Assets>, file: &str) -> Result<Box<dyn Actor>, String>;
}

impl Default for ClassRegistry {
    /// Starts with the engine's own classes.
    fn default() -> Self {
        let mut registry = Self { actors: BTreeMap::new(), components: BTreeMap::new(), loaders: BTreeMap::new() };
        registry.register::<actors::StaticMeshActor>();
        registry.register::<actors::SkeletalMeshActor>();
        registry.register::<actors::DirectionalLight>();
        registry.register::<actors::PointLight>();
        registry.register::<actors::SpotLight>();
        registry.register::<actors::SkyAtmosphere>();
        registry.register::<actors::PostProcessVolume>();
        registry.register::<actors::ParticleActor>();
        registry.register::<actors::PhysicsConstraint>();
        registry.register::<actors::PlayerStart>();
        registry.register::<actors::TerrainActor>();
        registry.register::<actors::AmbientSound>();
        registry.register::<actors::LabelActor>();

        registry.register_component::<components::SceneComponent>();
        registry.register_component::<components::StaticMesh>();
        registry.register_component::<components::SkeletalMesh>();
        registry.register_component::<components::Socket>();
        registry.register_component::<components::Capsule>();
        registry.register_component::<components::Cloth>();
        registry.register_component::<components::Decal>();
        registry.register_component::<components::WaterZone>();
        registry.register_component::<components::WaterSurface>();
        registry.register_component::<components::BoxTrigger>();
        registry.register_component::<components::CharacterMovement>();
        registry.register_component::<components::SpringArm>();
        registry.register_component::<components::Camera>();
        registry.register_component::<components::PointLightComponent>();
        registry.register_component::<components::SpotLightComponent>();
        registry.register_component::<components::DirectionalLightComponent>();
        registry.register_component::<components::SkyAtmosphereComponent>();
        registry.register_component::<components::PostProcess>();
        registry.register_component::<components::Particles>();
        registry.register_component::<components::PhysicsConstraintComponent>();
        registry.register_component::<components::Speaker>();
        registry.register_component::<components::Label>();
        registry.register_component::<components::Terrain>();
        registry
    }
}

impl ClassRegistry {
    pub fn register<T: Actor + StaticClass + Default>(&mut self) {
        let class = T::static_class();
        self.actors.insert(class.name, (class, || Box::new(T::default())));
    }

    pub fn register_component<T: Component + StaticClass + Default>(&mut self) {
        let class = T::static_class();
        self.components.insert(class.name, (class, || Box::new(T::default())));
    }

    /// From now on, files with this ending are classes as well.
    pub fn register_loader(&mut self, ending: &'static str, loader: Rc<dyn ClassLoader>) {
        self.loaders.insert(ending, loader);
    }

    pub fn create(&self, assets: &Arc<Assets>, name: &str) -> Result<Box<dyn Actor>, SpawnError> {
        if let Some((_, construct)) = self.actors.get(name) {
            return Ok(construct());
        }
        match name.rsplit_once('.').and_then(|(_, ending)| self.loaders.get(ending)) {
            Some(loader) => loader.clone().create(assets, name).map_err(SpawnError::Content),
            None => {
                Err(SpawnError::UnknownClass { class: name.to_owned(), known: self.actors.keys().copied().collect() })
            }
        }
    }

    /// A component by the name of its class, with or without `Component` at the
    /// end of it.
    pub fn create_component(&self, name: &str) -> Result<Box<dyn Component>, SpawnError> {
        let found = self.components.get(name).or_else(|| self.components.get(format!("{name}Component").as_str()));
        found.map(|(_, construct)| construct()).ok_or_else(|| {
            let known = self.components.keys().map(|name| name.strip_suffix("Component").unwrap_or(name));
            SpawnError::UnknownClass { class: name.to_owned(), known: known.collect() }
        })
    }

    pub fn classes(&self) -> impl Iterator<Item = &'static Class> {
        self.actors.values().map(|(class, _)| *class)
    }

    pub fn component_classes(&self) -> impl Iterator<Item = &'static Class> {
        self.components.values().map(|(class, _)| *class)
    }
}
