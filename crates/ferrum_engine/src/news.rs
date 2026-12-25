use std::{
    collections::VecDeque,
    sync::atomic::{AtomicU64, Ordering},
};

use crate::ComponentId;

/// How much is remembered. Who looks at every frame never misses anything.
const LENGTH: usize = 1 << 18;

/// Which parts of actors were added, moved, changed or taken away. Whoever keeps
/// something about them, like the renderer, only has to look at those again.
pub struct News {
    world: u64,
    /// Number of the oldest one that is still known.
    first: u64,
    parts: VecDeque<ComponentId>,
    /// Number of the first one that nobody has read yet.
    unread: AtomicU64,
}

impl Default for News {
    fn default() -> Self {
        static WORLDS: AtomicU64 = AtomicU64::new(1);
        Self {
            world: WORLDS.fetch_add(1, Ordering::Relaxed),
            first: 0,
            parts: VecDeque::new(),
            unread: AtomicU64::new(0),
        }
    }
}

/// How far somebody has read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bookmark {
    world: u64,
    next: u64,
}

impl News {
    pub(crate) fn add(&mut self, part: ComponentId) {
        // Many changes in a row are one, as long as nobody knows about the first.
        if self.parts.back() == Some(&part) && *self.unread.get_mut() < self.next() {
            return;
        }
        if self.parts.len() == LENGTH {
            self.parts.pop_front();
            self.first += 1;
        }
        self.parts.push_back(part);
    }

    /// Number of what comes next.
    fn next(&self) -> u64 {
        self.first + self.parts.len() as u64
    }

    /// Everything after a bookmark, which moves on. `None` if that is too long
    /// ago, or was another world.
    pub fn read<'a>(&'a self, bookmark: &mut Bookmark) -> Option<impl Iterator<Item = ComponentId> + use<'a>> {
        let from = std::mem::replace(bookmark, Bookmark { world: self.world, next: self.next() });
        self.unread.fetch_max(self.next(), Ordering::Relaxed);
        let is_known = from.world == self.world && from.next >= self.first;
        is_known.then(|| self.parts.range((from.next - self.first) as usize..).copied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_miss_nothing_or_know_that_they_did() {
        let part = ComponentId::from_bits;
        let read = |news: &News, bookmark: &mut Bookmark| news.read(bookmark).map(|parts| parts.collect::<Vec<_>>());
        let (mut news, mut bookmark) = (News::default(), Bookmark::default());
        news.add(part(1));
        assert_eq!(read(&news, &mut bookmark), None, "nobody has read this before");
        assert_eq!(read(&news, &mut bookmark), Some(vec![]));
        news.add(part(1));
        news.add(part(2));
        news.add(part(2));
        let mut other = bookmark;
        assert_eq!(read(&news, &mut bookmark), Some(vec![part(1), part(2)]), "twice in a row is once");
        news.add(part(2));
        assert_eq!(read(&news, &mut bookmark), Some(vec![part(2)]), "but not after somebody has looked");
        assert_eq!(read(&news, &mut other), Some(vec![part(1), part(2), part(2)]));
        for i in 0..LENGTH as u64 {
            news.add(part(i % 9));
        }
        assert_eq!(read(&news, &mut bookmark).unwrap().len(), LENGTH);
        for i in 0..LENGTH as u64 + 1 {
            news.add(part(i % 9));
        }
        assert_eq!(read(&news, &mut bookmark), None, "too late");
        assert_eq!(read(&News::default(), &mut bookmark), None, "another world");
    }
}
