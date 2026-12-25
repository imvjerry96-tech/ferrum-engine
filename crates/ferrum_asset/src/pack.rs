//! A whole game in one file: the role of Unreal's `.pak` files.
//!
//! A pack can stand alone or at the end of another file, such as the program
//! that plays it. Its contents are cut into blocks that are compressed on their
//! own, so many threads can read them at the same time.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Seek, SeekFrom, Write},
    path::Path,
    sync::Arc,
    time::SystemTime,
};

use miniz_oxide::{deflate::compress_to_vec_zlib, inflate::decompress_to_vec_zlib_with_limit};
use rayon::prelude::*;

use crate::{Source, derived::Store, library::missing};

/// At the very end, after the place and the size of the list of contents.
const MARK: &[u8; 8] = b"FERRUM\x01\x00";
const TAIL: u64 = 24;
/// Bytes that are compressed together.
const BLOCK: usize = 1 << 18;
/// How hard to try, from 1 to 10.
const EFFORT: u8 = 8;

/// Content files start with this, things from [`derived`](crate::derived) with
/// the other.
const CONTENT: &str = "content/";
const DERIVED: &str = "derived/";
/// Which code made the latter. Other code has no use for it.
const CODE: &str = "code";

/// Makes numbers in a block easier to compress. All of them are undone exactly.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Filter {
    None,
    /// First the first byte of every item, then the second ones and so on. With
    /// the flag, only how each differs from the one before.
    Items {
        size: u8,
        differences: bool,
    },
    /// Samples of a sound with 16 bits: what is new compared to a guess from
    /// the ones before in the same channel.
    Samples {
        channels: u8,
        order: u8,
    },
}

impl Filter {
    const ALL: [Self; 12] = [
        Self::None,
        Self::Items { size: 4, differences: false },
        Self::Items { size: 4, differences: true },
        Self::Items { size: 8, differences: false },
        Self::Items { size: 8, differences: true },
        Self::Items { size: 16, differences: false },
        Self::Items { size: 16, differences: true },
        Self::Items { size: 32, differences: false },
        Self::Items { size: 32, differences: true },
        Self::Samples { channels: 1, order: 1 },
        Self::Samples { channels: 2, order: 1 },
        Self::Samples { channels: 2, order: 2 },
    ];

    fn apply(self, data: &[u8]) -> Vec<u8> {
        match self {
            Self::None => data.to_vec(),
            Self::Items { size, differences } => {
                let size = usize::from(size);
                let before = |i: usize| if differences && i >= size { data[i - size] } else { 0 };
                planes(data.len(), size).map(|i| data[i].wrapping_sub(before(i))).collect()
            }
            Self::Samples { channels, order } => {
                let (samples, rest) = data.as_chunks::<2>();
                let samples: Vec<i16> = samples.iter().map(|s| i16::from_le_bytes(*s)).collect();
                let new: Vec<u16> = (0..samples.len())
                    .map(|i| samples[i].wrapping_sub(guess(&samples, i, channels, order)))
                    // Small numbers of both signs have the same high byte.
                    .map(|new| (new << 1 ^ new >> 15) as u16)
                    .collect();
                let low = new.iter().map(|n| *n as u8);
                low.chain(new.iter().map(|n| (n >> 8) as u8)).chain(rest.iter().copied()).collect()
            }
        }
    }

    fn undo(self, data: Vec<u8>) -> Vec<u8> {
        match self {
            Self::None => data,
            Self::Items { size, differences } => {
                let size = usize::from(size);
                let mut out = vec![0; data.len()];
                planes(data.len(), size).zip(&data).for_each(|(i, byte)| out[i] = *byte);
                if differences {
                    (size..out.len()).for_each(|i| out[i] = out[i].wrapping_add(out[i - size]));
                }
                out
            }
            Self::Samples { channels, order } => {
                let count = data.len() / 2;
                let mut samples = Vec::with_capacity(count);
                for i in 0..count {
                    let new = u16::from(data[i]) | u16::from(data[count + i]) << 8;
                    let new = (new >> 1) as i16 ^ -((new & 1) as i16);
                    samples.push(new.wrapping_add(guess(&samples, i, channels, order)));
                }
                samples.into_iter().flat_map(i16::to_le_bytes).chain(data[count * 2..].iter().copied()).collect()
            }
        }
    }
}

/// Every byte of `len` once: all that are the first of an item, and so on.
fn planes(len: usize, size: usize) -> impl Iterator<Item = usize> {
    (0..size).flat_map(move |first| (first..len).step_by(size))
}

/// Goes on as the samples before did.
fn guess(samples: &[i16], i: usize, channels: u8, order: u8) -> i16 {
    let before = |k: usize| i.checked_sub(k * usize::from(channels)).map_or(0, |i| samples[i]);
    match order {
        1 => before(1),
        _ => before(1).wrapping_mul(2).wrapping_sub(before(2)),
    }
}

/// Finds out which filter helps most with a part of the block, then uses it for
/// all of it.
fn compress(block: &[u8]) -> (u8, Vec<u8>) {
    let middle = block.len() / 2;
    // Items keep their place if this starts at a multiple of their size.
    let start = middle.saturating_sub(8192) / 32 * 32;
    let sample = &block[start..(start + 16384).min(block.len())];
    let size = |filter: &Filter| compress_to_vec_zlib(&filter.apply(sample), 4).len();
    let best = (0..Filter::ALL.len()).min_by_key(|i| size(&Filter::ALL[*i])).unwrap_or(0);
    (best as u8, compress_to_vec_zlib(&Filter::ALL[best].apply(block), EFFORT))
}

#[derive(Clone, Copy)]
struct Block {
    /// From the start of the pack.
    at: u64,
    stored: u32,
    filter: u8,
}

struct Entry {
    size: u64,
    blocks: Vec<Block>,
}

/// Writes a pack to the end of something.
pub struct Packer<W> {
    out: W,
    written: u64,
    entries: BTreeMap<String, Entry>,
}

impl<W: Write> Packer<W> {
    pub fn new(out: W) -> io::Result<Self> {
        let mut packer = Self { out, written: 0, entries: BTreeMap::new() };
        packer.add(CODE.to_owned(), env!("FERRUM_ASSET_CODE").as_bytes())?;
        Ok(packer)
    }

    pub fn content(&mut self, path: &str, data: &[u8]) -> io::Result<()> {
        self.add(format!("{CONTENT}{path}"), data)
    }

    pub fn derived(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
        self.add(format!("{DERIVED}{name}"), data)
    }

    fn add(&mut self, name: String, data: &[u8]) -> io::Result<()> {
        let compressed: Vec<(u8, Vec<u8>)> = data.par_chunks(BLOCK).map(compress).collect();
        let mut blocks = Vec::new();
        for (filter, data) in compressed {
            blocks.push(Block { at: self.written, stored: data.len() as u32, filter });
            self.out.write_all(&data)?;
            self.written += data.len() as u64;
        }
        self.entries.insert(name, Entry { size: data.len() as u64, blocks });
        Ok(())
    }

    /// Returns how large the pack is.
    pub fn finish(mut self) -> io::Result<u64> {
        let mut list = Vec::new();
        for (name, entry) in &self.entries {
            list.extend((name.len() as u32).to_le_bytes());
            list.extend(name.as_bytes());
            list.extend(entry.size.to_le_bytes());
            for block in &entry.blocks {
                list.extend(block.at.to_le_bytes());
                list.extend(block.stored.to_le_bytes());
                list.push(block.filter);
            }
        }
        let list = compress_to_vec_zlib(&list, EFFORT);
        self.out.write_all(&list)?;
        self.out.write_all(&self.written.to_le_bytes())?;
        self.out.write_all(&(list.len() as u64).to_le_bytes())?;
        self.out.write_all(MARK)?;
        self.out.flush()?;
        Ok(self.written + list.len() as u64 + TAIL)
    }
}

/// A pack that is there to be read.
pub struct Pack {
    file: File,
    /// Where it begins in its file. What comes before belongs to others.
    pub start: u64,
    entries: BTreeMap<String, Entry>,
}

impl Pack {
    /// Looks for a pack at the end of a file. Nothing if there is none.
    pub fn open(path: &Path) -> Result<Option<Self>, String> {
        let tell = |error: io::Error| format!("{}: {error}", path.display());
        let mut file = File::open(path).map_err(tell)?;
        let end = file.seek(SeekFrom::End(0)).map_err(tell)?;
        if end < TAIL {
            return Ok(None);
        }
        let mut tail = [0; TAIL as usize];
        read_at(&file, end - TAIL, &mut tail).map_err(tell)?;
        if !tail.ends_with(MARK) {
            return Ok(None);
        }
        let number = |at: usize| u64::from_le_bytes(tail[at..at + 8].try_into().expect("eight bytes"));
        let damaged = || format!("{} is damaged; get it again", path.display());
        let (at, size) = (number(0), number(8));
        let whole = at.checked_add(size).and_then(|n| n.checked_add(TAIL)).filter(|whole| *whole <= end);
        let start = end - whole.ok_or_else(damaged)?;
        let mut list = vec![0; size as usize];
        read_at(&file, start + at, &mut list).map_err(tell)?;
        let list = decompress_to_vec_zlib_with_limit(&list, 1 << 30).map_err(|_| damaged())?;
        let entries = read_list(&list, at).ok_or_else(damaged)?;
        Ok(Some(Self { file, start, entries }))
    }

    fn read(&self, name: &str) -> Option<Result<Vec<u8>, String>> {
        let entry = self.entries.get(name)?;
        let size = entry.size as usize;
        let block = |(i, block): (usize, &Block)| -> Result<Vec<u8>, String> {
            let expected = BLOCK.min(size - i * BLOCK);
            let mut data = vec![0; block.stored as usize];
            read_at(&self.file, self.start + block.at, &mut data).map_err(|e| e.to_string())?;
            let data = decompress_to_vec_zlib_with_limit(&data, expected).ok().filter(|data| data.len() == expected);
            let (filter, data) =
                Filter::ALL.get(usize::from(block.filter)).zip(data).ok_or("it is damaged; get the game again")?;
            Ok(filter.undo(data))
        };
        let blocks: Result<Vec<Vec<u8>>, String> = entry.blocks.par_iter().enumerate().map(block).collect();
        Some(blocks.map(|blocks| blocks.concat()))
    }

    fn names(&self, kind: &str) -> impl Iterator<Item = &str> {
        self.entries.range(kind.to_owned()..).map_while(move |(name, _)| name.strip_prefix(kind))
    }

    /// Whether what it has besides content files can be used by this program.
    pub fn fits(&self) -> bool {
        self.read(CODE).is_some_and(|code| code.is_ok_and(|code| code == env!("FERRUM_ASSET_CODE").as_bytes()))
    }
}

fn read_list(mut list: &[u8], end: u64) -> Option<BTreeMap<String, Entry>> {
    fn take<const N: usize>(list: &mut &[u8]) -> Option<[u8; N]> {
        let (first, rest) = list.split_first_chunk()?;
        *list = rest;
        Some(*first)
    }
    let list = &mut list;
    let mut entries = BTreeMap::new();
    while !list.is_empty() {
        let length = u32::from_le_bytes(take(list)?) as usize;
        let (name, rest) = list.split_at_checked(length)?;
        *list = rest;
        let name = str::from_utf8(name).ok()?.to_owned();
        let size = u64::from_le_bytes(take(list)?);
        let mut blocks = Vec::new();
        for _ in 0..size.div_ceil(BLOCK as u64) {
            let at = u64::from_le_bytes(take(list)?);
            let stored = u32::from_le_bytes(take(list)?);
            let [filter] = take(list)?;
            if at.checked_add(u64::from(stored))? > end {
                return None;
            }
            blocks.push(Block { at, stored, filter });
        }
        entries.insert(name, Entry { size, blocks });
    }
    Some(entries)
}

/// Reads from a place without moving anybody else's.
#[cfg(unix)]
fn read_at(file: &File, at: u64, data: &mut [u8]) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, data, at)
}

#[cfg(windows)]
fn read_at(file: &File, mut at: u64, mut data: &mut [u8]) -> io::Result<()> {
    while !data.is_empty() {
        let count = std::os::windows::fs::FileExt::seek_read(file, data, at)?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        data = &mut data[count..];
        at += count as u64;
    }
    Ok(())
}

/// The content files in a pack.
pub struct PackedContent(pub Arc<Pack>);

impl Source for PackedContent {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let found = self.0.read(&format!("{CONTENT}{path}")).ok_or_else(|| missing(self, path))?;
        found.map_err(|e| format!("{path}: {e}"))
    }

    fn list(&self, folder: &str) -> Vec<String> {
        let start = if folder.is_empty() { String::new() } else { format!("{folder}/") };
        let names = self.0.names(CONTENT).filter_map(|name| name.strip_prefix(&start));
        let mut names: Vec<String> = names.map(|name| name.split('/').next().unwrap_or(name).to_owned()).collect();
        names.dedup();
        names
    }

    fn all(&self) -> Vec<String> {
        self.0.names(CONTENT).map(str::to_owned).collect()
    }

    /// Nothing in a pack ever changes.
    fn version(&self, _: &str) -> Option<SystemTime> {
        None
    }
}

/// What was made from content before it was packed. What is missing is kept
/// elsewhere, if there is a place.
pub struct PackedStore<S> {
    pub pack: Arc<Pack>,
    pub rest: Option<S>,
}

impl<S: Store> Store for PackedStore<S> {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        match self.pack.read(&format!("{DERIVED}{name}")) {
            Some(found) => found.ok(),
            None => self.rest.as_ref()?.read(name),
        }
    }

    fn write(&self, name: &str, data: &[u8]) {
        if let Some(rest) = &self.rest {
            rest.write(name, data);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf, process};

    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            Self(std::env::temp_dir().join(format!("ferrum-pack-{name}-{}", process::id())))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    /// Something like the vertices, sounds and texts that are in real packs.
    fn things() -> Vec<(&'static str, Vec<u8>)> {
        let wave = |i: usize| ((i as f32 * 0.03).sin() * 9000.0) as i16;
        let sound = (0..200_000).flat_map(|i| [wave(i), wave(i * 2) / 2]).flat_map(i16::to_le_bytes).collect();
        let points = (0..30_000).flat_map(|i| [i as f32 * 0.5, (i / 100) as f32, 1.0, 0.0]);
        let points = points.flat_map(f32::to_le_bytes).chain([1, 2, 3]).collect();
        vec![("sound", sound), ("points", points), ("nothing", Vec::new()), ("odd", vec![5; 7])]
    }

    #[test]
    fn filters_can_be_undone() {
        for (name, data) in things() {
            for filter in Filter::ALL {
                assert!(filter.undo(filter.apply(&data)) == data, "{filter:?} spoils {name}");
            }
        }
        let extremes: Vec<u8> =
            [i16::MIN, i16::MAX, 0, -1, i16::MAX, i16::MIN].into_iter().flat_map(i16::to_le_bytes).collect();
        for filter in Filter::ALL {
            assert_eq!(filter.undo(filter.apply(&extremes)), extremes, "{filter:?}");
        }
    }

    #[test]
    fn a_pack_behind_a_program_gives_everything_back() {
        let scratch = Scratch::new("whole");
        let mut file = File::create(&scratch.0).unwrap();
        file.write_all(b"this is a program").unwrap();
        let mut packer = Packer::new(&mut file).unwrap();
        packer.content("levels/a.ron", b"(actors: [])").unwrap();
        packer.content("levels/deep/b.ron", b"()").unwrap();
        packer.content("notes.txt", b"hello").unwrap();
        for (name, data) in things() {
            packer.derived(name, &data).unwrap();
        }
        let size = packer.finish().unwrap();
        assert_eq!(fs::metadata(&scratch.0).unwrap().len(), size + 17);
        let raw: usize = things().iter().map(|(_, data)| data.len()).sum();
        assert!((size as usize) < raw / 5, "{size} of {raw} bytes are left");

        let pack = Arc::new(Pack::open(&scratch.0).unwrap().expect("a pack"));
        let content = PackedContent(pack.clone());
        assert_eq!(content.read("levels/a.ron").unwrap(), b"(actors: [])");
        assert_eq!(content.all(), ["levels/a.ron", "levels/deep/b.ron", "notes.txt"]);
        assert_eq!(
            (content.list(""), content.list("levels")),
            (vec!["levels".to_owned(), "notes.txt".to_owned()], vec!["a.ron".to_owned(), "deep".to_owned()])
        );
        assert_eq!(content.read("levels/c.ron").unwrap_err(), "there is no levels/c.ron; levels has a.ron, deep");
        assert!(pack.fits() && pack.start == 17);
        let store = PackedStore::<crate::derived::Folder> { pack, rest: None };
        for (name, data) in things() {
            assert!(Store::read(&store, name).unwrap() == data, "{name}");
        }
        assert!(Store::read(&store, "else").is_none());
    }

    #[test]
    fn damaged_packs_are_noticed() {
        let scratch = Scratch::new("damaged");
        let mut whole = Vec::new();
        let mut packer = Packer::new(&mut whole).unwrap();
        packer.content("a.txt", &(0..=255).collect::<Vec<u8>>()).unwrap();
        packer.finish().unwrap();
        let open = |data: &[u8]| {
            fs::write(&scratch.0, data).unwrap();
            Pack::open(&scratch.0)
        };
        assert!(open(&whole).unwrap().is_some());
        assert!(open(&whole[..whole.len() - 1]).unwrap().is_none(), "the end is missing");
        assert!(open(b"short").unwrap().is_none());
        // Something is missing in the middle.
        let gap = [&whole[..3], &whole[40..]].concat();
        let broken = open(&gap).map(|pack| pack.map(|pack| PackedContent(pack.into()).read("a.txt")));
        assert!(matches!(broken, Err(_) | Ok(Some(Err(_)))), "{:?}", broken.is_ok());
    }
}
