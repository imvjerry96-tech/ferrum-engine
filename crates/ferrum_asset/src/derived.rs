//! Remembers what took long to make, so that it is made only once: the role of
//! Unreal's derived data cache.
//!
//! Everything has a name that follows from all it was made of, including the
//! code of this crate. So nothing is ever out of date, and whatever has been
//! kept can be deleted at any time.

use std::{
    collections::BTreeSet,
    convert::Infallible,
    fs,
    hash::{DefaultHasher, Hasher},
    path::PathBuf,
    process,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use bytemuck::Pod;

/// Making it again is as fast as reading it.
const QUICK: Duration = Duration::from_millis(20);
const OLD: Duration = Duration::from_secs(60 * 60 * 24 * 30);

/// A place where finished things are kept.
pub trait Store: Send + Sync {
    fn read(&self, name: &str) -> Option<Vec<u8>>;
    fn write(&self, name: &str, data: &[u8]);
    /// Whether something that took so long to make is worth keeping.
    fn wants(&self, time: Duration) -> bool {
        time > QUICK
    }
}

impl<S: Store + ?Sized> Store for Arc<S> {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        (**self).read(name)
    }

    fn write(&self, name: &str, data: &[u8]) {
        (**self).write(name, data);
    }

    fn wants(&self, time: Duration) -> bool {
        (**self).wants(time)
    }
}

/// Writes down what is needed, so that all of it can go into a pack.
pub struct Collector<S> {
    store: S,
    names: Mutex<BTreeSet<String>>,
}

impl<S: Store> Collector<S> {
    pub fn new(store: S) -> Self {
        Self { store, names: Mutex::default() }
    }

    /// Everything that was read or written so far.
    pub fn names(&self) -> Vec<String> {
        self.names.lock().unwrap().iter().cloned().collect()
    }
}

impl<S: Store> Store for Collector<S> {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let found = self.store.read(name)?;
        self.names.lock().unwrap().insert(name.to_owned());
        Some(found)
    }

    fn write(&self, name: &str, data: &[u8]) {
        self.store.write(name, data);
        self.names.lock().unwrap().insert(name.to_owned());
    }

    /// The computers of players may be slower than this one.
    fn wants(&self, time: Duration) -> bool {
        time > QUICK / 10
    }
}

static STORE: RwLock<Option<Arc<dyn Store>>> = RwLock::new(None);

/// From now on, everything that takes long to make is kept there.
pub fn keep_in(store: impl Store + 'static) {
    *STORE.write().unwrap() = Some(Arc::new(store));
}

/// Keeps things as files. Those that nobody needed for a month are deleted.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        for entry in fs::read_dir(&path).into_iter().flatten().flatten() {
            let is_ours = entry.path().extension().is_some_and(|e| e == EXTENSION);
            let used = entry.metadata().and_then(|data| data.modified()).ok();
            if is_ours && used.and_then(|used| used.elapsed().ok()).is_some_and(|age| age > OLD) {
                // If this fails, it is tried again next time.
                let _ = fs::remove_file(entry.path());
            }
        }
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name).with_extension(EXTENSION)
    }
}

const EXTENSION: &str = "derived";
const ALIGNMENT: usize = 8;

impl Store for Folder {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let path = self.file(name);
        let data = fs::read(&path).ok()?;
        // Shows that it is still in use.
        if let Ok(file) = fs::File::options().append(true).open(path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(data)
    }

    fn write(&self, name: &str, data: &[u8]) {
        // Nobody else must ever see half a file, whether in this process or not.
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let unfinished = self.0.join(format!("{name}-{}-{count}.part", process::id()));
        let result = fs::create_dir_all(&self.0)
            .and_then(|()| fs::write(&unfinished, data))
            .and_then(|()| fs::rename(&unfinished, self.file(name)));
        if let Err(error) = result {
            ferrum_core::warn!("{} cannot be used to remember things: {error}", self.0.display());
        }
    }
}

/// All that something is made of.
pub(crate) struct Origin([DefaultHasher; 2]);

impl Origin {
    pub fn new(kind: &str) -> Self {
        let mut origin = Self([DefaultHasher::new(), DefaultHasher::new()]);
        // The second number starts differently and so stays different.
        origin.0[1].write_u8(1);
        origin.with(env!("FERRUM_ASSET_CODE").as_bytes()).with(kind.as_bytes())
    }

    pub fn with<T: Pod>(mut self, items: &[T]) -> Self {
        for number in &mut self.0 {
            number.write_usize(items.len());
            number.write(bytemuck::cast_slice(items));
        }
        self
    }

    fn name(&self) -> String {
        format!("{:016x}{:016x}", self.0[0].finish(), self.0[1].finish())
    }
}

/// Finds something that was made before, or makes it.
pub(crate) fn remember<T>(
    origin: impl FnOnce() -> Origin,
    read: impl FnOnce(&mut Reader) -> Option<T>,
    write: impl FnOnce(&T, &mut Writer),
    make: impl FnOnce() -> T,
) -> T {
    let Ok(value) = try_remember(origin, read, write, || Ok::<T, Infallible>(make()));
    value
}

/// The same for things that cannot always be made. Failures are not kept.
pub(crate) fn try_remember<T, E>(
    origin: impl FnOnce() -> Origin,
    read: impl FnOnce(&mut Reader) -> Option<T>,
    write: impl FnOnce(&T, &mut Writer),
    make: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let Some(store) = STORE.read().unwrap().clone() else { return make() };
    remember_in(&*store, &origin().name(), read, write, make)
}

/// Reads what [`note`] has written down, unless `read` finds that it is not
/// true any more.
pub(crate) fn recall<T>(origin: &Origin, read: impl FnOnce(&mut Reader) -> Option<T>) -> Option<T> {
    let store = STORE.read().unwrap().clone()?;
    read(&mut Reader(&store.read(&origin.name())?))
}

/// Writes something down under a name that does not follow from what it was
/// made of.
pub(crate) fn note(origin: &Origin, write: impl FnOnce(&mut Writer)) {
    if let Some(store) = STORE.read().unwrap().clone() {
        let mut writer = Writer::default();
        write(&mut writer);
        store.write(&origin.name(), &writer.0);
    }
}

fn remember_in<T, E>(
    store: &dyn Store,
    name: &str,
    read: impl FnOnce(&mut Reader) -> Option<T>,
    write: impl FnOnce(&T, &mut Writer),
    make: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    if let Some(data) = store.read(name) {
        let mut reader = Reader(&data);
        match read(&mut reader) {
            Some(value) if reader.0.is_empty() => return Ok(value),
            _ => ferrum_core::warn!("{name} is damaged and will be made again"),
        }
    }
    let started = Instant::now();
    let value = make()?;
    if store.wants(started.elapsed()) {
        let mut writer = Writer::default();
        write(&value, &mut writer);
        store.write(name, &writer.0);
    }
    Ok(value)
}

#[derive(Default)]
pub(crate) struct Writer(Vec<u8>);

impl Writer {
    pub fn put<T: Pod>(&mut self, items: &[T]) {
        self.0.extend((items.len() as u64).to_le_bytes());
        self.0.extend(bytemuck::cast_slice::<T, u8>(items));
        // Numbers at the same places in every item are easier to compress.
        self.0.resize(self.0.len().next_multiple_of(ALIGNMENT), 0);
    }
}

#[cfg(test)]
impl Writer {
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

pub(crate) struct Reader<'a>(&'a [u8]);

#[cfg(test)]
impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self(data)
    }
}

impl Reader<'_> {
    pub fn take<T: Pod>(&mut self) -> Option<Vec<T>> {
        let (count, rest) = self.0.split_first_chunk::<8>()?;
        let count = usize::try_from(u64::from_le_bytes(*count)).ok()?;
        let (data, rest) = rest.split_at_checked(count.checked_mul(size_of::<T>())?)?;
        self.0 = rest.get(data.len().next_multiple_of(ALIGNMENT) - data.len()..)?;
        let mut items = vec![T::zeroed(); count];
        bytemuck::cast_slice_mut(&mut items).copy_from_slice(data);
        Some(items)
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, thread::sleep};

    use super::*;

    #[derive(Default)]
    struct Shelf(Mutex<HashMap<String, Vec<u8>>>);

    impl Store for Shelf {
        fn read(&self, name: &str) -> Option<Vec<u8>> {
            self.0.lock().unwrap().get(name).cloned()
        }

        fn write(&self, name: &str, data: &[u8]) {
            self.0.lock().unwrap().insert(name.to_owned(), data.to_vec());
        }
    }

    fn numbers(store: &dyn Store, name: &str, time: Duration) -> (Vec<u32>, bool) {
        let mut was_made = false;
        let make = || {
            sleep(time);
            was_made = true;
            Ok::<_, Infallible>(vec![3, 1, 4])
        };
        let Ok(numbers) =
            remember_in(store, name, |from| from.take(), |numbers: &Vec<u32>, out| out.put(numbers), make);
        (numbers, was_made)
    }

    #[test]
    fn slow_things_are_made_once() {
        let shelf = Shelf::default();
        let slow = QUICK * 2;
        assert_eq!(numbers(&shelf, "a", slow), (vec![3, 1, 4], true));
        assert_eq!(numbers(&shelf, "a", slow), (vec![3, 1, 4], false), "remembered");
        assert_eq!(numbers(&shelf, "b", Duration::ZERO), (vec![3, 1, 4], true));
        assert_eq!(numbers(&shelf, "b", Duration::ZERO), (vec![3, 1, 4], true), "not worth keeping");
        shelf.0.lock().unwrap().get_mut("a").unwrap().pop();
        assert_eq!(numbers(&shelf, "a", slow), (vec![3, 1, 4], true), "damaged");
        assert_eq!(numbers(&shelf, "a", slow), (vec![3, 1, 4], false), "repaired");
    }

    #[test]
    fn everything_that_was_needed_can_be_collected() {
        let shelf = Arc::new(Shelf::default());
        shelf.write("old", &[1]);
        shelf.write("unused", &[1]);
        let collector = Collector::new(shelf);
        assert!(collector.read("old").is_some() && collector.read("missing").is_none());
        numbers(&collector, "new", QUICK / 2);
        assert_eq!(collector.names(), ["new", "old"]);
    }

    #[test]
    fn files_that_nobody_needs_go_away() {
        let path = std::env::temp_dir().join(format!("ferrum-derived-{}", process::id()));
        let folder = Folder::new(&path);
        folder.write("new", &[1]);
        folder.write("old", &[2]);
        let long_ago = SystemTime::now() - OLD * 2;
        fs::File::options().append(true).open(folder.file("old")).unwrap().set_modified(long_ago).unwrap();
        fs::write(path.join("notes.txt"), "not ours").unwrap();
        let folder = Folder::new(&path);
        assert_eq!((folder.read("new"), folder.read("old")), (Some(vec![1]), None));
        assert!(path.join("notes.txt").exists());
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn names_follow_from_everything_that_matters() {
        let name = |kind: &str, items: &[u32]| Origin::new(kind).with(items).name();
        assert_eq!(name("mesh", &[1, 2]), name("mesh", &[1, 2]));
        assert_ne!(name("mesh", &[1, 2]), name("mesh", &[2, 1]));
        assert_ne!(name("mesh", &[1, 2]), name("tree", &[1, 2]));
        assert_ne!(
            Origin::new("a").with(&[1u8]).with(&[2u8, 3]).name(),
            Origin::new("a").with(&[1u8, 2]).with(&[3u8]).name()
        );
        let halves = Origin::new("a");
        assert_ne!(halves.0[0].finish(), halves.0[1].finish());
    }
}
