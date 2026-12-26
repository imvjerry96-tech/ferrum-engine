//! Finds, loads and remembers content by name.
//!
//! Names are paths inside the content folder: `models/lamp.glb`,
//! `models/props.glb#Crate`, `materials/brick.ron`, `textures/brick.txt`.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread,
    time::SystemTime,
};

use ferrum_core::{Vec2, Vec3};
use ron::extensions::Extensions;
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    AssetId, Bounds, Clip, Effect, Material, Mesh, Model, Motion, SHAPES, Sound, Terrain, Texture, TextureSet, Wave,
    Widget,
    derived::{self, Origin},
    effect::{EffectText, Loaders},
    gltf_import,
    material::{Map, MaterialText},
    model::ModelText,
    motion::MotionText,
    shape,
    song::SongText,
    sound::{Note, SoundText},
    terrain::{self, TerrainText},
    texture,
    widget::{self, ThemeText, WidgetText},
};

/// Reads the text formats of the engine: optional values need no `Some`.
pub fn from_ron<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    let options = ron::Options::default().with_default_extension(Extensions::IMPLICIT_SOME);
    options.from_str(text).map_err(|e| format!("line {}: {}", e.span.start.line, e.code))
}

/// The other way around.
pub fn to_ron<T: Serialize>(value: &T) -> Result<String, String> {
    let style = ron::ser::PrettyConfig::new().extensions(Extensions::IMPLICIT_SOME).struct_names(false);
    ron::ser::to_string_pretty(value, style).map_err(|error| error.to_string())
}

/// Where files come from.
pub trait Source: Send + Sync {
    fn read(&self, path: &str) -> Result<Vec<u8>, String>;
    /// Files right inside a folder.
    fn list(&self, folder: &str) -> Vec<String>;
    /// The paths of all files there are.
    fn all(&self) -> Vec<String>;
    /// Changes when the file does.
    fn version(&self, path: &str) -> Option<SystemTime>;
    /// The place on disk, if there is one.
    fn folder(&self) -> Option<&Path> {
        None
    }
}

/// Does something with many things on several threads. These are not the ones
/// that share out calculations: one that waits for a file must not be the one
/// that others wait for.
pub fn share_out<T: Sync>(threads: usize, items: &[T], work: impl Fn(&T) + Sync) {
    let next = AtomicUsize::new(0);
    let threads = threads.min(thread::available_parallelism().map_or(1, usize::from)).min(items.len());
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                    work(item);
                }
            });
        }
    });
}

/// Tells what there is instead of a file.
pub fn missing(source: &dyn Source, path: &str) -> String {
    let (folder, _) = path.rsplit_once('/').unwrap_or(("", path));
    let files = source.list(folder);
    let place = if folder.is_empty() { "the content folder" } else { folder };
    if files.is_empty() {
        format!("there is no {path}; there are no files in {place}")
    } else {
        format!("there is no {path}; {place} has {}", files.join(", "))
    }
}

/// What every game can use without having the files.
const BUILT_IN: &[(&str, &str)] = &[
    ("engine/label.ron", include_str!("../content/label.ron")),
    ("engine/notice.ron", include_str!("../content/notice.ron")),
    ("engine/online.ron", include_str!("../content/online.ron")),
    ("engine/statistics.ron", include_str!("../content/statistics.ron")),
    ("engine/texts/vi.ron", include_str!("../content/texts/vi.ron")),
];

fn extension(path: &str) -> String {
    path.rsplit_once('.').map_or(String::new(), |(_, extension)| extension.to_ascii_lowercase())
}

struct Folder(PathBuf);

impl Source for Folder {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        fs::read(self.0.join(path)).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => missing(self, path),
            _ => format!("{path}: {e}"),
        })
    }

    fn list(&self, folder: &str) -> Vec<String> {
        let entries = fs::read_dir(self.0.join(folder)).into_iter().flatten().flatten();
        let mut files: Vec<String> = entries.filter_map(|e| e.file_name().into_string().ok()).collect();
        files.sort();
        files
    }

    fn all(&self) -> Vec<String> {
        let mut files = Vec::new();
        let mut folders = vec![String::new()];
        while let Some(folder) = folders.pop() {
            let entries = fs::read_dir(self.0.join(&folder)).into_iter().flatten().flatten();
            for entry in entries {
                let Ok(name) = entry.file_name().into_string() else { continue };
                let path = if folder.is_empty() { name } else { format!("{folder}/{name}") };
                let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
                if is_folder { &mut folders } else { &mut files }.push(path);
            }
        }
        files.sort();
        files
    }

    fn version(&self, path: &str) -> Option<SystemTime> {
        fs::metadata(self.0.join(path)).and_then(|m| m.modified()).ok()
    }

    fn folder(&self) -> Option<&Path> {
        Some(&self.0)
    }
}

/// Files that only exist in memory.
struct Texts(BTreeMap<String, String>);

impl Source for Texts {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.0.get(path).map(|text| text.clone().into_bytes()).ok_or_else(|| missing(self, path))
    }

    fn list(&self, folder: &str) -> Vec<String> {
        let inside = |path: &String| {
            let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
            (parent == folder).then(|| name.to_owned())
        };
        self.0.keys().filter_map(inside).collect()
    }

    fn all(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    fn version(&self, _: &str) -> Option<SystemTime> {
        None
    }
}

struct Entry<T: ?Sized> {
    value: Result<Arc<T>, String>,
    files: Vec<(String, Option<SystemTime>)>,
    /// Nobody has asked for it since somebody looked.
    is_idle: AtomicBool,
}

/// A slot is empty for as long as somebody works on it.
type Slot<T> = Arc<OnceLock<Entry<T>>>;

struct Cache<T: ?Sized>(Mutex<HashMap<String, Slot<T>>>);

impl<T: ?Sized> Default for Cache<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: ?Sized> Cache<T> {
    fn has(&self, name: &str) -> bool {
        self.0.lock().unwrap().get(name).is_some_and(|slot| slot.get().is_some())
    }

    /// `parts` tells whether somebody has a part of it, but not the whole.
    fn forget_unused(&self, parts: impl Fn(&T) -> bool) {
        self.0.lock().unwrap().retain(|_, slot| {
            // What is being loaded has no entry yet.
            let Some(entry) = slot.get() else { return true };
            let is_used = entry.value.as_ref().is_ok_and(|value| Arc::strong_count(value) > 1 || parts(value));
            is_used || !entry.is_idle.swap(true, Ordering::Relaxed)
        });
    }

    /// Puts a freshly made value in place of whatever was cached under this name,
    /// so the next ask gets the new one. Parts already held keep the old one.
    fn replace(&self, name: &str, value: Result<Arc<T>, String>) {
        let entry = Entry { value, files: Vec::new(), is_idle: AtomicBool::new(false) };
        self.0.lock().unwrap().insert(name.to_owned(), Arc::new(OnceLock::from(entry)));
    }
}

/// The content of a game. Shared freely between threads.
pub struct Assets {
    source: Box<dyn Source>,
    models: Cache<Model>,
    /// Meshes made at runtime, like a cloth sheet rebuilding itself.
    sheets: Cache<Mesh>,
    /// Meshes asked for but not yet read: a few arrive per pump.
    queue: Mutex<Vec<String>>,
    sizes: Cache<Bounds>,
    motions: Cache<Motion>,
    materials: Cache<Material>,
    effects: Cache<Effect>,
    terrains: Cache<Terrain>,
    sounds: Cache<Sound>,
    waves: Cache<Wave>,
    pictures: Cache<Texture>,
    paintings: Cache<TextureSet>,
    /// Image files as parts of materials.
    maps: Cache<Texture>,
    texts: Cache<str>,
    widgets: Cache<Widget>,
    themes: Cache<ThemeText>,
    fonts: Cache<Font>,
    languages: Cache<BTreeMap<String, String>>,
    changes: AtomicU64,
}

/// A font file: TrueType or OpenType.
pub struct Font {
    pub id: AssetId,
    pub name: String,
    pub data: Arc<Vec<u8>>,
}

impl Default for Assets {
    /// Nothing but the built-in shapes.
    fn default() -> Self {
        Self::from_texts(&[])
    }
}

thread_local! {
    /// Everything that is being loaded right now, one thing for the sake of the
    /// one before, with the files that were read for it.
    static READING: RefCell<Vec<(usize, Vec<String>)>> = const { RefCell::new(Vec::new()) };
}

impl Assets {
    pub fn from_folder(folder: impl Into<PathBuf>) -> Self {
        Self::from_source(Folder(folder.into()))
    }

    /// Content written in code: pairs of a path and a text. Handy in tests.
    pub fn from_texts(files: &[(&str, &str)]) -> Self {
        Self::from_source(Texts(files.iter().map(|(path, text)| ((*path).to_owned(), (*text).to_owned())).collect()))
    }

    pub fn from_source(source: impl Source + 'static) -> Self {
        Self {
            source: Box::new(source),
            models: Cache::default(),
            sheets: Cache::default(),
            queue: Mutex::default(),
            sizes: Cache::default(),
            motions: Cache::default(),
            materials: Cache::default(),
            effects: Cache::default(),
            terrains: Cache::default(),
            sounds: Cache::default(),
            waves: Cache::default(),
            pictures: Cache::default(),
            maps: Cache::default(),
            paintings: Cache::default(),
            texts: Cache::default(),
            widgets: Cache::default(),
            themes: Cache::default(),
            fonts: Cache::default(),
            languages: Cache::default(),
            changes: AtomicU64::new(0),
        }
    }

    /// The content folder, unless the game is packed into one file.
    pub fn folder(&self) -> Option<&Path> {
        self.source.folder()
    }

    pub fn list(&self, folder: &str) -> Vec<String> {
        self.source.list(folder)
    }

    /// The paths of all files there are.
    pub fn files(&self) -> Vec<String> {
        self.source.all()
    }

    /// Changes when the file does.
    pub fn version(&self, path: &str) -> Option<SystemTime> {
        self.source.version(path)
    }

    /// Whether there is such a file. If not, the error tells what there is.
    pub fn find(&self, path: &str) -> Result<(), String> {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let is_there = BUILT_IN.iter().any(|(known, _)| *known == path)
            || self.source.version(path).is_some()
            || self.source.list(folder).iter().any(|file| file == name);
        if is_there { Ok(()) } else { Err(missing(&*self.source, path)) }
    }

    /// Goes up whenever a file that was in use has changed.
    pub fn changes(&self) -> u64 {
        self.changes.load(Ordering::Relaxed)
    }

    pub fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let safe = !path.starts_with('/') && !path.split(['/', '\\']).any(|part| part == ".." || part.contains(':'));
        if !safe {
            return Err(format!("{path} leads out of the content folder"));
        }
        if let Some((_, text)) = BUILT_IN.iter().find(|(name, _)| *name == path) {
            return Ok(text.as_bytes().to_vec());
        }
        READING.with_borrow_mut(|open| {
            if let Some((_, files)) = open.last_mut() {
                files.push(path.to_owned());
            }
        });
        self.source.read(path)
    }

    pub fn read_text(&self, path: &str) -> Result<String, String> {
        String::from_utf8(self.read(path)?).map_err(|_| format!("{path} is not a text file"))
    }

    /// Loads something by the kind of content it is, to see whether that works.
    pub fn check(&self, kind: &str, name: &str) -> Result<(), String> {
        match kind {
            "mesh" => self.mesh(name).map(drop),
            "material" => self.material(name).map(drop),
            "clip" => self.clip(name).map(drop),
            "motion" => self.motion(name).map(drop),
            "effect" => self.effect(name).map(drop),
            "terrain" => self.terrain(name).map(drop),
            "sound" => self.sound(name).map(drop),
            "widget" => self.widget(name).map(drop),
            "font" => self.font(name).map(drop),
            _ => self.read(name).map(drop),
        }
    }

    /// The same without loading it: only sees whether its file is there.
    pub fn find_kind(&self, kind: &str, name: &str) -> Result<(), String> {
        match kind {
            "mesh" if shape(name).is_some() => Ok(()),
            _ => self.find(name.split_once('#').map_or(name, |(path, _)| path)),
        }
    }

    /// Whether something is in memory, so that it can be used at once.
    pub fn is_loaded(&self, kind: &str, name: &str) -> bool {
        match kind {
            "mesh" => shape(name).is_some() || self.models.has(name),
            "material" => self.materials.has(name),
            "motion" => self.motions.has(name),
            "clip" => name.split_once('#').is_some_and(|(path, _)| self.models.has(path)),
            "effect" => self.effects.has(name),
            "terrain" => self.terrains.has(name),
            "sound" => self.sounds.has(name),
            "widget" => self.widgets.has(name),
            "font" => self.fonts.has(name),
            _ => true,
        }
    }

    /// A built-in shape, a model from a file, or a mesh made at runtime.
    pub fn mesh(&self, name: &str) -> Result<Arc<Mesh>, String> {
        if self.sheets.has(name) {
            let found = self.sheets.0.lock().unwrap().get(name).and_then(|slot| slot.get()).and_then(|entry| entry.value.clone().ok());
            if let Some(mesh) = found {
                return Ok(mesh);
            }
        }
        match shape(name) {
            Some(mesh) => Ok(mesh),
            None => self.model(name).map(|model| model.mesh.clone()),
        }
    }

    /// The box around a model. Once somebody has measured it, that is known
    /// without loading the model.
    pub fn bounds(&self, name: &str) -> Result<Bounds, String> {
        if let Some(mesh) = shape(name) {
            return Ok(mesh.bounds);
        }
        let measured = self.load(&self.sizes, name, || {
            if let Some((bounds, files)) = self.measured(name) {
                READING.with_borrow_mut(|open| open.last_mut().expect("it is being loaded").1.extend(files));
                return Ok(bounds);
            }
            let bounds = self.model(name)?.mesh.bounds;
            let files = READING.with_borrow(|open| open.last().expect("it is being loaded").1.clone());
            derived::note(&Origin::new("bounds").with(name.as_bytes()), |out| {
                out.put(&[bounds.min, bounds.max, bounds.center, Vec3::splat(bounds.radius)]);
                out.put(&files.iter().map(|file| self.age(file)).collect::<Vec<_>>());
                out.put(files.join("\n").as_bytes());
            });
            Ok(bounds)
        });
        measured.map(|bounds| *bounds)
    }

    /// What somebody noted about the size of a model, if none of its files has
    /// changed since.
    fn measured(&self, name: &str) -> Option<(Bounds, Vec<String>)> {
        derived::recall(&Origin::new("bounds").with(name.as_bytes()), |from| {
            let [min, max, center, radius] = from.take::<Vec3>()?.try_into().ok()?;
            let ages = from.take::<u64>()?;
            let files: Vec<String> = String::from_utf8(from.take()?).ok()?.lines().map(str::to_owned).collect();
            let is_right = files.len() == ages.len() && files.iter().zip(ages).all(|(file, age)| self.age(file) == age);
            is_right.then_some((Bounds { min, max, center, radius: radius.x }, files))
        })
    }

    /// The version of a file as a number.
    fn age(&self, file: &str) -> u64 {
        let version = self.source.version(file).and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok());
        version.map_or(0, |time| time.as_nanos() as u64)
    }

    pub fn model(&self, name: &str) -> Result<Arc<Model>, String> {
        self.load(&self.models, name, || {
            let (path, object) = name.split_once('#').map_or((name, None), |(path, object)| (path, Some(object)));
            match extension(path).as_str() {
                "glb" | "gltf" => {
                    let folder = path.rsplit_once('/').map_or(String::new(), |(folder, _)| format!("{folder}/"));
                    gltf_import::import(name, &self.read(path)?, object, |uri| self.read(&format!("{folder}{uri}")))
                }
                "ron" => {
                    let text = self.model_text(path)?;
                    let materials: Vec<_> = text.materials.values().map(|file| ("material", file.as_str())).collect();
                    if materials.len() > 1 {
                        self.warm(&materials);
                    }
                    text.build(name, |file| self.material(file), |file| self.model(file))
                }
                _ => Err(format!("a mesh is one of {} or a .glb, .gltf or .ron file", SHAPES.join(", "))),
            }
        })
    }

    /// What a model file says, together with those that it is like.
    fn model_text(&self, path: &str) -> Result<ModelText, String> {
        let mut text: ModelText = from_ron(&self.read_text(path)?)?;
        let mut files = vec![path.to_owned()];
        while !text.like.is_empty() {
            let file = std::mem::take(&mut text.like);
            if files.contains(&file) {
                return Err(format!("{} are like each other in circles", files.join(" and ")));
            }
            let other = self.read_text(&file).and_then(|other| from_ron(&other).map_err(|e| format!("{file}: {e}")))?;
            text = text.over(other)?;
            files.push(file);
        }
        Ok(text)
    }

    /// A movement of a model, as in `models/robot.glb#Walk`.
    pub fn clip(&self, name: &str) -> Result<Arc<Clip>, String> {
        let (path, clip) = name.split_once('#').ok_or_else(|| format!("{name}: a clip is written as file#Name"))?;
        let model = self.model(path)?;
        model.clip(clip).cloned().ok_or_else(|| {
            let known: Vec<&str> = model.clips.iter().map(|clip| clip.name.as_str()).collect();
            let known = if known.is_empty() { "none".to_owned() } else { known.join(", ") };
            format!("{path} has no clip {clip}; there are {known}")
        })
    }

    /// A file that says which clip plays when, or simply a single clip.
    pub fn motion(&self, name: &str) -> Result<Arc<Motion>, String> {
        self.load(&self.motions, name, || match name.split_once('#') {
            Some((path, _)) => Ok(Motion::of_clip(self.model(path)?, self.clip(name)?)),
            None => {
                let text: MotionText = from_ron(&self.read_text(name)?)?;
                text.build(name, |file| self.model(file), |clip| self.clip(clip))
            }
        })
    }

    pub fn material(&self, name: &str) -> Result<Arc<Material>, String> {
        self.load(&self.materials, name, || {
            let text: MaterialText = from_ron(&self.read_text(name)?)?;
            text.build(
                name,
                |file| self.painting(file).map(|set| (*set).clone()),
                |map| self.map(map),
                |file| self.read_text(file),
            )
        })
    }

    /// Fire, smoke, sparks and the like.
    pub fn effect(&self, name: &str) -> Result<Arc<Effect>, String> {
        self.load(&self.effects, name, || {
            let text: EffectText = from_ron(&self.read_text(name)?)?;
            text.build(
                name,
                &Loaders {
                    paint: &|file| self.painting(file),
                    picture: &|file| self.map(Map::Colors(file)),
                    mesh: &|file| self.mesh(file),
                    read: &|file| self.read_text(file),
                },
            )
        })
    }

    /// A landscape with everything that grows on it.
    pub fn terrain(&self, name: &str) -> Result<Arc<Terrain>, String> {
        self.load(&self.terrains, name, || {
            let text: TerrainText = from_ron(&self.read_text(name)?)?;
            text.build(
                name,
                &terrain::Loaders {
                    read: &|file| self.read_text(file),
                    heights: &|file| texture::decode_heights(&self.read(file)?).map_err(|e| format!("{file}: {e}")),
                    material: &|file| self.material(file),
                    mesh: &|file| self.mesh(file),
                    warm: &|names| self.warm(names),
                },
            )
        })
    }

    /// A landscape with paint applied to the ground, replacing what was cached
    /// under this name so the next ask gets the painted one.
    pub fn terrain_painted(&self, name: &str, paints: &[(Vec2, f32, f32)]) -> Result<Arc<Terrain>, String> {
        let text: TerrainText = from_ron(&self.read_text(name)?)?;
        let built = text
            .build_painted(
                name,
                &terrain::Loaders {
                    read: &|file| self.read_text(file),
                    heights: &|file| texture::decode_heights(&self.read(file)?).map_err(|e| format!("{file}: {e}")),
                    material: &|file| self.material(file),
                    mesh: &|file| self.mesh(file),
                    warm: &|names| self.warm(names),
                },
                paints,
            )
            .map_err(|e| if e.starts_with(name) { e } else { format!("{name}: {e}") })?;
        let arc = Arc::new(built);
        self.terrains.replace(name, Ok(arc.clone()));
        // Let the editor know the content moved, so its caches let go of the old one.
        self.changes.fetch_add(1, Ordering::Relaxed);
        Ok(arc)
    }

    /// A model whose mesh carries the sculpted vertices, replacing what was
    /// cached under this name so the viewport redraws the new shape at once.
    pub fn model_sculpted(&self, name: &str, vertices: &[crate::mesh::Vertex]) -> Result<Arc<Model>, String> {
        let base = self.model(name)?;
        let mesh = base.mesh.with_vertices(vertices.to_vec());
        let made = Model { mesh: Arc::new(mesh), clips: base.clips.clone(), layers: base.layers.clone() };
        let arc = Arc::new(made);
        self.models.replace(name, Ok(arc.clone()));
        // Let the editor know the content moved, so its caches let go of the old one.
        self.changes.fetch_add(1, Ordering::Relaxed);
        Ok(arc)
    }

    /// Asks for a mesh without waiting for it; pumps bring it in.
    pub fn request_mesh(&self, name: &str) {
        let mut queue = self.queue.lock().unwrap();
        if !queue.iter().any(|queued| queued == name) && !self.sheets.has(name) {
            queue.push(name.to_owned());
        }
    }

    /// Whether an asked-for mesh is still on its way.
    pub fn mesh_pending(&self, name: &str) -> bool {
        self.queue.lock().unwrap().iter().any(|queued| queued == name)
    }

    /// Reads up to `budget` asked-for meshes from disk. Returns how many arrived.
    pub fn pump_meshes(&self, budget: usize) -> usize {
        let mut arrived = 0;
        for _ in 0..budget {
            let next = self.queue.lock().unwrap().first().cloned();
            let Some(name) = next else { break };
            self.queue.lock().unwrap().remove(0);
            if self.mesh(name.as_str()).is_ok() {
                arrived += 1;
            }
        }
        arrived
    }

    /// Puts a mesh made at runtime under a name, so the next ask gets it.
    pub fn remember_mesh(&self, name: &str, mesh: Arc<Mesh>) {
        self.sheets.replace(name, Ok(mesh));
        // Let the editor know the content moved, so its caches let go of the old one.
        self.changes.fetch_add(1, Ordering::Relaxed);
    }

    /// A wave (.txt with formulas, .wav, .ogg, .flac or .mp3), a file that says
    /// how waves are heard (.ron), or music (.song).
    pub fn sound(&self, name: &str) -> Result<Arc<Sound>, String> {
        self.load(&self.sounds, name, || match extension(name).as_str() {
            "ron" => {
                let text: SoundText = from_ron(&self.read_text(name)?)?;
                text.build(name, |file, variant| self.wave(file, variant), |file| self.sound(file))
            }
            "song" => {
                let text = self.read_text(name)?;
                from_ron::<SongText>(&text)?.build(name, &text, |file| self.read_text(file))
            }
            _ => self.wave(name, 0).map(Sound::of_wave),
        })
    }

    /// Formulas can be played in several variants.
    pub fn wave(&self, name: &str, variant: u32) -> Result<Arc<Wave>, String> {
        let key = if variant == 0 { name.to_owned() } else { format!("{name}, take {variant}") };
        self.load(&self.waves, &key, || match extension(name).as_str() {
            "txt" => Wave::from_formulas(name, &self.read_text(name)?, Note { variant, ..Note::default() }),
            "wav" | "ogg" | "flac" | "mp3" => Wave::decode(name, &self.read(name)?, false),
            _ => Err("a sound is a .txt, .wav, .ogg, .flac, .mp3, .ron or .song file".to_owned()),
        })
    }

    /// All pictures of a surface, painted by formulas.
    pub fn painting(&self, name: &str) -> Result<Arc<TextureSet>, String> {
        self.load(&self.paintings, name, || TextureSet::paint(name, &self.read_text(name)?))
    }

    /// An image file, pixel by pixel.
    pub fn picture(&self, name: &str) -> Result<Arc<Texture>, String> {
        self.load(&self.pictures, name, || Texture::decode(name, true, &self.read(name)?))
    }

    /// Image files for a surface, ready for the graphics card.
    pub fn map(&self, map: Map) -> Result<Arc<Texture>, String> {
        match map {
            Map::Colors(file) => self.load(&self.maps, file, || Texture::colors(file, &self.read(file)?)),
            Map::Normals(file) => {
                self.load(&self.maps, &format!("{file}, normals"), || Texture::normals(file, &self.read(file)?))
            }
            Map::Surface(file, normals) => {
                let name = format!("{}, surface with {}", file.unwrap_or("no file"), normals.unwrap_or("no normals"));
                self.load(&self.maps, &name, || {
                    let read = |file: Option<&str>| file.map(|file| self.read(file)).transpose();
                    let (file, normals) = (read(file)?, read(normals)?);
                    Texture::surface(&name, file.as_deref(), file.as_deref(), normals.as_deref())
                })
            }
        }
    }

    /// A menu, a bar or anything else that is drawn over the game.
    pub fn widget(&self, name: &str) -> Result<Arc<Widget>, String> {
        self.load(&self.widgets, name, || {
            let text: WidgetText = from_ron(&self.read_text(name)?)?;
            let picture = |file: &str| match extension(file).as_str() {
                "txt" => self.painting(file)?.color.clone().ok_or_else(|| format!("{file} paints no color")),
                _ => self.picture(file),
            };
            text.build(
                name,
                &widget::Loaders {
                    theme: &|file| self.load(&self.themes, file, || from_ron(&self.read_text(file)?)),
                    picture: &picture,
                    check: &|kind, file| self.check(kind, file),
                    translated: &|key| {
                        let missing = |language: &String| {
                            self.language(language).map(|texts| !texts.contains_key(key)).unwrap_or(false)
                        };
                        match self.languages().into_iter().find(missing) {
                            Some(language) => Err(format!("texts/{language}.ron has no text for #{key}")),
                            None => Ok(()),
                        }
                    },
                },
            )
        })
    }

    pub fn font(&self, name: &str) -> Result<Arc<Font>, String> {
        self.load(&self.fonts, name, || {
            let data = self.read(name)?;
            if ![&b"\0\x01\0\0"[..], b"OTTO", b"true", b"ttcf"].iter().any(|start| data.starts_with(start)) {
                return Err("a font is a .ttf or .otf file".to_owned());
            }
            Ok(Font { id: AssetId::new(), name: name.to_owned(), data: Arc::new(data) })
        })
    }

    /// The languages that there are texts for, such as `en` and `vi`.
    pub fn languages(&self) -> Vec<String> {
        let files = self.list("texts");
        files.iter().filter_map(|file| file.strip_suffix(".ron")).map(str::to_owned).collect()
    }

    /// All texts of a language by their keys, from `texts/en.ron` and the like.
    pub fn language(&self, language: &str) -> Result<Arc<BTreeMap<String, String>>, String> {
        let file = format!("texts/{language}.ron");
        self.load(&self.languages, &file, || from_ron(&self.read_text(&file)?))
    }

    /// Something that the engine says to players, in their language. Widgets
    /// can show it. The texts of a game come first, under the name of the
    /// English sentence.
    pub fn sentence(&self, language: &str, sentence: &str) -> String {
        if self.language(language).is_ok_and(|texts| texts.contains_key(sentence)) {
            return format!("#{sentence}");
        }
        let file = format!("engine/texts/{language}.ron");
        let own = self.load(&self.languages, &file, || from_ron::<BTreeMap<String, String>>(&self.read_text(&file)?));
        own.ok().and_then(|texts| texts.get(sentence).cloned()).unwrap_or_else(|| {
            let mut letters = sentence.chars();
            letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect()
        })
    }

    pub fn text(&self, name: &str) -> Result<Arc<str>, String> {
        self.load_as(&self.texts, name, || self.read_text(name).map(Arc::from))
    }

    /// Loads many things at once, given as pairs of a kind and a name, to have
    /// them ready when they are needed. That is also when mistakes show up.
    pub fn warm(&self, names: &[(&str, &str)]) {
        // The answers are remembered and given again later.
        share_out(usize::MAX, names, |(kind, name)| drop(self.check(kind, name)));
    }

    fn load<T>(
        &self,
        cache: &Cache<T>,
        name: &str,
        build: impl FnOnce() -> Result<T, String>,
    ) -> Result<Arc<T>, String> {
        self.load_as(cache, name, || build().map(Arc::new))
    }

    fn load_as<T: ?Sized>(
        &self,
        cache: &Cache<T>,
        name: &str,
        build: impl FnOnce() -> Result<Arc<T>, String>,
    ) -> Result<Arc<T>, String> {
        let slot = cache.0.lock().unwrap().entry(name.to_owned()).or_default().clone();
        let number = Arc::as_ptr(&slot).addr();
        if slot.get().is_none() && READING.with_borrow(|open| open.iter().any(|(busy, _)| *busy == number)) {
            return Err(format!("{name} is a part of itself"));
        }
        // Whoever comes while another thread is at it waits for that one.
        let entry = slot.get_or_init(|| {
            READING.with_borrow_mut(|open| open.push((number, Vec::new())));
            let value = build().map_err(|e| if e.starts_with(name) { e } else { format!("{name}: {e}") });
            let mut files = READING.with_borrow_mut(|open| open.pop().unwrap_or_default().1);
            files.sort();
            files.dedup();
            let files = files.into_iter().map(|file| (file.clone(), self.source.version(&file))).collect();
            Entry { value, files, is_idle: AtomicBool::new(false) }
        });
        READING.with_borrow_mut(|open| {
            if let Some((_, outer)) = open.last_mut() {
                outer.extend(entry.files.iter().map(|(file, _)| file.clone()));
            }
        });
        entry.is_idle.store(false, Ordering::Relaxed);
        entry.value.clone()
    }

    /// Drops what nobody has used for a while: since the last call, and for as
    /// long as nobody but this library had it.
    pub fn forget_unused(&self) {
        fn is_shared<T>(part: &Arc<T>) -> bool {
            Arc::strong_count(part) > 1
        }
        // What is made of others goes first, so that they can go next time.
        self.motions.forget_unused(|_| false);
        self.models.forget_unused(|model| is_shared(&model.mesh) || model.clips.iter().any(is_shared));
        self.effects.forget_unused(|_| false);
        self.terrains.forget_unused(|_| false);
        self.materials.forget_unused(|_| false);
        self.sounds.forget_unused(|_| false);
        self.waves.forget_unused(|_| false);
        self.paintings.forget_unused(|set| set.pictures().any(is_shared));
        self.pictures.forget_unused(|_| false);
        self.maps.forget_unused(|_| false);
    }

    /// Looks for files that changed since they were loaded and forgets what
    /// was made from them. Returns their names.
    pub fn refresh(&self) -> Vec<String> {
        let mut changed = Vec::new();
        self.forget(&self.models, &mut changed);
        self.forget(&self.sizes, &mut changed);
        self.forget(&self.motions, &mut changed);
        self.forget(&self.materials, &mut changed);
        self.forget(&self.effects, &mut changed);
        self.forget(&self.terrains, &mut changed);
        self.forget(&self.sounds, &mut changed);
        self.forget(&self.waves, &mut changed);
        self.forget(&self.pictures, &mut changed);
        self.forget(&self.maps, &mut changed);
        self.forget(&self.paintings, &mut changed);
        self.forget(&self.texts, &mut changed);
        self.forget(&self.widgets, &mut changed);
        self.forget(&self.themes, &mut changed);
        self.forget(&self.fonts, &mut changed);
        self.forget(&self.languages, &mut changed);
        changed.sort();
        changed.dedup();
        if !changed.is_empty() {
            self.changes.fetch_add(1, Ordering::Relaxed);
        }
        changed
    }

    fn forget<T: ?Sized>(&self, cache: &Cache<T>, changed: &mut Vec<String>) {
        cache.0.lock().unwrap().retain(|_, slot| {
            let Some(entry) = slot.get() else { return true };
            let before = changed.len();
            for (file, version) in &entry.files {
                if self.source.version(file) != *version {
                    changed.push(file.clone());
                }
            }
            changed.len() == before
        });
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("ferrum-assets-{name}-{}", std::process::id()));
            for folder in ["models", "materials", "textures"] {
                fs::create_dir_all(path.join(folder)).unwrap();
            }
            Self(path)
        }

        /// Clocks of file systems are coarse, so the time is set by hand.
        fn write(&self, file: &str, text: &str, age: u64) {
            let path = self.0.join(file);
            fs::write(&path, text).unwrap();
            let time = SystemTime::now() - Duration::from_secs(age);
            fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn many_threads_load_a_file_only_once() {
        struct Counted(Arc<AtomicU64>);
        impl Source for Counted {
            fn read(&self, path: &str) -> Result<Vec<u8>, String> {
                self.0.fetch_add(1, Ordering::Relaxed);
                thread::sleep(Duration::from_millis(20));
                match path {
                    "textures/a.txt" => Ok(b"size = 4\ncolor = rgb(u, v, 0)".to_vec()),
                    _ => Ok(b"(texture: \"textures/a.txt\")".to_vec()),
                }
            }
            fn list(&self, _: &str) -> Vec<String> {
                Vec::new()
            }
            fn all(&self) -> Vec<String> {
                Vec::new()
            }
            fn version(&self, _: &str) -> Option<SystemTime> {
                None
            }
        }
        let reads = Arc::new(AtomicU64::new(0));
        let assets = Assets::from_source(Counted(reads.clone()));
        let names: Vec<String> = (0..4).map(|i| format!("materials/{i}.ron")).collect();
        let twice: Vec<(&str, &str)> = names.iter().chain(&names).map(|name| ("material", name.as_str())).collect();
        let started = std::time::Instant::now();
        assets.warm(&twice);
        // Four materials at the same time, and then the texture all of them want.
        assert!(started.elapsed() < Duration::from_millis(100), "{:?}", started.elapsed());
        let picture = |name: &String| assets.material(name).unwrap().textures.color.as_ref().unwrap().id;
        assert!(names.iter().all(|name| picture(name) == picture(&names[0])), "all share one texture");
        assert_eq!(reads.load(Ordering::Relaxed), 5);
    }

    #[test]
    fn nothing_can_be_a_part_of_itself() {
        let part = |file: &str| format!("(parts: [(shape: Model(\"{file}\"))])");
        let (a, b) = (part("models/b.ron"), part("models/a.ron"));
        let assets = Assets::from_texts(&[("models/a.ron", &a), ("models/b.ron", &b)]);
        let error = assets.mesh("models/a.ron").unwrap_err();
        assert!(error.ends_with("models/a.ron is a part of itself"), "{error}");
    }

    #[test]
    fn a_change_reaches_everything_made_from_the_file() {
        let scratch = Scratch::new("reload");
        scratch.write("textures/spots.txt", "size = 8\ncolor = #ff0000", 90);
        scratch.write("materials/spots.ron", r#"(texture: "textures/spots.txt", roughness: 0.3)"#, 90);
        scratch.write(
            "models/ball.ron",
            r#"(materials: {"skin": "materials/spots.ron"}, parts: [(shape: Ball(size: (9, 9, 9)), material: "skin")])"#,
            90,
        );
        let assets = Assets::from_folder(&scratch.0);
        let ball = assets.mesh("models/ball.ron").unwrap();
        assert_eq!(ball.materials[0].roughness, 0.3);
        let red = ball.materials[0].textures.color.as_ref().unwrap().average;
        assert!(red.x > 0.99 && red.y < 0.01);
        assert!(Arc::ptr_eq(&ball, &assets.mesh("models/ball.ron").unwrap()), "loaded only once");
        assert!(assets.refresh().is_empty());

        scratch.write("textures/spots.txt", "size = 8\ncolor = #00ff00", 10);
        assert_eq!(assets.refresh(), ["textures/spots.txt"]);
        let green = assets.mesh("models/ball.ron").unwrap();
        assert_ne!(green.id, ball.id);
        assert!(green.materials[0].textures.color.as_ref().unwrap().average.y > 0.99);
    }

    #[test]
    fn mistakes_lead_to_the_right_file() {
        let scratch = Scratch::new("errors");
        scratch.write("models/box.ron", "(parts: [(shape: Box(size: (1, 1, 1)), colour: 5)])", 9);
        scratch.write("materials/a.ron", r#"(texture: "textures/missing.txt")"#, 9);
        scratch.write("textures/brick.txt", "color = 1", 9);
        let assets = Assets::from_folder(&scratch.0);
        let error = assets.mesh("models/box.ron").err().unwrap();
        assert!(error.starts_with("models/box.ron: line 1: Unexpected field named `colour`"), "{error}");
        let error = assets.material("materials/a.ron").err().unwrap();
        assert_eq!(
            error,
            "materials/a.ron: textures/missing.txt: there is no textures/missing.txt; textures has brick.txt"
        );
        let error = assets.mesh("Teapot").err().unwrap();
        assert!(error.contains("one of Cube, Sphere, Cylinder, Capsule, Plane or a .glb"), "{error}");
        assert!(assets.read("../secret").unwrap_err().contains("leads out of the content folder"));
        assert!(assets.clip("models/box.ron").err().unwrap().contains("file#Name"));
    }
}
