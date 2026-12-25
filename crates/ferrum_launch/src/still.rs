//! Sorts out which meshes of a world stay as they are, so that the renderer has
//! to look at them only once. The world tells which ones have changed.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::Arc,
};

use ferrum_engine::{ActorId, Bookmark, ComponentId, World, components::StaticMesh};
use ferrum_render::{MeshInstance, StillGroup};

/// Frames without any change after which something counts as still.
const CALM: u32 = 30;
/// Stands for things that have not changed since the level was made.
const ALWAYS: u32 = 0;
/// Groups are looked over this often, in frames. Each time costs a little.
const PAUSE: u32 = 10;
/// Things in a group are at most this far from each other, in cm, and there are
/// at most so many.
const CELL: f32 = 6400.0;
const MOST: u64 = 512;

/// Part of the world and part of all numbers.
type Place = (i32, i32, u64);

#[derive(Default)]
pub(crate) struct Still {
    bookmark: Bookmark,
    /// Every mesh of the world that is not in a group, and since when.
    lively: BTreeMap<ComponentId, u32>,
    places: HashMap<ComponentId, Place>,
    groups: BTreeMap<Place, Group>,
    outdated: BTreeSet<Place>,
}

#[derive(Default)]
struct Group {
    parts: BTreeSet<ComponentId>,
    owners: Vec<ActorId>,
    scene: Option<Arc<StillGroup>>,
}

impl Still {
    /// Has to be called for every frame. Whatever belongs to `alive` is not put
    /// into groups. Hidden meshes have no description.
    pub fn update(
        &mut self,
        world: &World,
        frame: u32,
        alive: &HashSet<ActorId>,
        describe: &mut impl FnMut(ComponentId, ActorId, &StaticMesh) -> Option<MeshInstance>,
    ) {
        match world.news().read(&mut self.bookmark) {
            Some(news) => news.for_each(|part| self.look_again(world, part, frame)),
            None => {
                *self = Self { bookmark: self.bookmark, ..Self::default() };
                let all = world.components_of_type::<StaticMesh>();
                self.lively = all.map(|(id, owner, mesh)| (id, first_seen(world, owner, mesh, frame))).collect();
            }
        }
        for id in alive {
            for part in world.components_of(*id) {
                self.wake(*part, frame);
            }
        }
        if frame.is_multiple_of(PAUSE) || self.groups.is_empty() {
            self.settle(world, frame);
        }
        for place in std::mem::take(&mut self.outdated) {
            let Some(group) = self.groups.get_mut(&place) else { continue };
            if group.parts.is_empty() {
                self.groups.remove(&place);
                continue;
            }
            let found = group.parts.iter().filter_map(|id| {
                let owner = world.component_owner(*id)?;
                Some((owner, describe(*id, owner, world.component((*id).cast())?)?))
            });
            let (owners, meshes) = found.unzip();
            (group.owners, group.scene) = (owners, Some(Arc::new(StillGroup::new(meshes))));
        }
    }

    /// Something happened to a part, and so to everything that is attached to it.
    fn look_again(&mut self, world: &World, part: ComponentId, frame: u32) {
        let was_there = self.forget(part);
        if let (Some(owner), Some(mesh)) = (world.component_owner(part), world.component(part.cast())) {
            self.lively.insert(part, if was_there { frame } else { first_seen(world, owner, mesh, frame) });
        }
        for child in world.component_children(part) {
            self.look_again(world, *child, frame);
        }
    }

    /// Whether it was known.
    fn forget(&mut self, part: ComponentId) -> bool {
        let Some(place) = self.places.remove(&part) else { return self.lively.remove(&part).is_some() };
        self.groups.entry(place).or_default().parts.remove(&part);
        self.outdated.insert(place);
        true
    }

    /// Takes a mesh out of its group, if it is in one.
    fn wake(&mut self, part: ComponentId, frame: u32) {
        if self.places.contains_key(&part) {
            self.forget(part);
            self.lively.insert(part, frame);
        } else if let Some(since) = self.lively.get_mut(&part) {
            *since = frame;
        }
    }

    /// Puts what has not changed for a while into groups.
    fn settle(&mut self, world: &World, frame: u32) {
        let is_calm = |_: &ComponentId, since: &mut u32| *since == ALWAYS || *since + CALM <= frame;
        for (part, _) in self.lively.extract_if(.., is_calm) {
            let at = (world.component_transform(part).translation / CELL).floor();
            let place = (at.x as i32, at.y as i32, (part.to_bits() & u64::from(u32::MAX)) / MOST);
            self.places.insert(part, place);
            self.groups.entry(place).or_default().parts.insert(part);
            self.outdated.insert(place);
        }
    }

    /// Meshes that have to be described anew.
    pub fn lively(&self) -> impl Iterator<Item = ComponentId> {
        self.lively.keys().copied()
    }

    /// The rest, and whom they belong to.
    pub fn groups(&self) -> impl Iterator<Item = (&Arc<StillGroup>, &[ActorId])> {
        self.groups.values().filter_map(|group| Some((group.scene.as_ref()?, &group.owners[..])))
    }
}

/// Most things in a level will never do anything. Others have to prove it.
fn first_seen(world: &World, owner: ActorId, mesh: &StaticMesh, frame: u32) -> u32 {
    if may_move(world, owner, mesh) { frame } else { ALWAYS }
}

/// Whatever game code brings along may be moved by it at any time.
pub(crate) fn may_move(world: &World, owner: ActorId, mesh: &StaticMesh) -> bool {
    mesh.movable || mesh.simulate_physics || world.actor_class(owner) != "StaticMeshActor"
}
