use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use ferrum_asset::{AssetId, Assets, Mesh};
use ferrum_core::{Quat, Vec3};
use ferrum_physics::{Shape, Solid};

/// Turns models into shapes that things can collide with. Each is worked out
/// once, however many actors use it.
pub struct Solids {
    pub(crate) assets: Arc<Assets>,
    known: Mutex<HashMap<(AssetId, Fit), Arc<Known>>>,
    /// Only for those that write down what they are asked for.
    asked: Option<Mutex<Vec<(String, Fit)>>>,
}

#[derive(Default)]
struct Known {
    solid: OnceLock<Option<Solid>>,
    /// Nobody has asked for it since somebody looked.
    is_idle: AtomicBool,
}

/// How closely a collision shape follows a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fit {
    /// Wrapped tightly, bridging all dents. Physics can move this.
    Hull,
    /// Every triangle. For things that stay or are moved by game code.
    Exact,
}

impl Solids {
    pub(crate) fn new(assets: Arc<Assets>) -> Self {
        Self { assets, known: Mutex::default(), asked: None }
    }

    /// Has no shapes, but remembers which ones somebody wants to have.
    pub(crate) fn wishes(assets: Arc<Assets>) -> Self {
        Self { asked: Some(Mutex::default()), ..Self::new(assets) }
    }

    pub(crate) fn take_wishes(&self) -> Vec<(String, Fit)> {
        self.asked.as_ref().map(|asked| std::mem::take(&mut *asked.lock().unwrap())).unwrap_or_default()
    }

    /// Whether a shape is there already, so that it can be used at once.
    pub(crate) fn has(&self, name: &str, fit: Fit) -> bool {
        // Without the model, asking for it would load it.
        let Some(mesh) = self.assets.is_loaded("mesh", name).then(|| self.assets.mesh(name).ok()).flatten() else {
            return false;
        };
        let known = self.known.lock().unwrap();
        known.get(&(mesh.id, fit)).is_some_and(|known| known.solid.get().is_some())
    }

    /// Drops the shapes that nobody has asked for since the last call, and that
    /// no body has.
    pub(crate) fn forget_unused(&self) {
        self.known.lock().unwrap().retain(|_, known| {
            let Some(solid) = known.solid.get() else { return true };
            solid.as_ref().is_some_and(Solid::is_shared) || !known.is_idle.swap(true, Ordering::Relaxed)
        });
    }

    /// `None` if there is no such model, or nothing of it is solid.
    pub fn of_model(&self, name: &str, fit: Fit, scale: Vec3) -> Option<Shape> {
        if let Some(asked) = &self.asked {
            asked.lock().unwrap().push((name.to_owned(), fit));
            return Some(Shape::Sphere { radius: 1.0 });
        }
        let mesh = self.assets.mesh(name).ok()?;
        let known = self.known.lock().unwrap().entry((mesh.id, fit)).or_default().clone();
        known.is_idle.store(false, Ordering::Relaxed);
        known.solid.get_or_init(|| build(&mesh, fit)).clone()?.scaled(scale).map(Shape::Solid)
    }

    /// The ground of a landscape and the trunks that stand on it.
    pub fn of_terrain(&self, name: &str, scale: Vec3) -> Option<Shape> {
        if self.asked.is_some() {
            return None;
        }
        let terrain = self.assets.terrain(name).ok()?;
        let ground = &terrain.ground;
        let heights: Vec<f32> = ground.heights().iter().map(|height| height * 100.0).collect();
        let solid = Solid::ground(&heights, ground.count, (ground.size() * 100.0).to_array(), &ground.holes)?;
        let mut parts = vec![(Vec3::ZERO, Quat::IDENTITY, Shape::Solid(solid.scaled(scale)?))];
        for (middle, radius, half_height) in terrain.plants.iter().flat_map(|plant| plant.trunks()) {
            let trunk = Shape::Capsule { radius: radius * scale.x.max(scale.y), half_height: half_height * scale.z };
            parts.push((middle * scale, Quat::IDENTITY, trunk));
        }
        Some(Shape::Group(parts))
    }
}

fn build(mesh: &Mesh, fit: Fit) -> Option<Solid> {
    let (points, triangles) = mesh.solid();
    match fit {
        Fit::Hull => Solid::hull(&points),
        Fit::Exact => Solid::triangles(points, triangles),
    }
}
