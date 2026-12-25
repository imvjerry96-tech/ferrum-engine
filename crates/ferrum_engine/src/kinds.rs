use std::{
    any::{Any, TypeId},
    collections::{BTreeSet, HashMap},
};

use ferrum_object::Handle;

/// Finds things by their type without looking at all others. Keeps them in the
/// order of their slots, as the arena does.
pub(crate) struct Kinds<T>(HashMap<TypeId, BTreeSet<Handle<T>>>);

impl<T> Default for Kinds<T> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<T> Kinds<T> {
    pub fn add(&mut self, object: &dyn Any, id: Handle<T>) {
        self.0.entry(object.type_id()).or_default().insert(id);
    }

    /// Something may well be gone by the time its place is given up.
    pub fn remove(&mut self, object: Option<&dyn Any>, id: Handle<T>) {
        match object {
            Some(object) => {
                self.0.get_mut(&object.type_id()).map(|known| known.remove(&id));
            }
            None => self.0.values_mut().for_each(|known| {
                known.remove(&id);
            }),
        }
    }

    pub fn all<U: 'static>(&self) -> impl Iterator<Item = Handle<T>> {
        self.0.get(&TypeId::of::<U>()).into_iter().flatten().copied()
    }
}
