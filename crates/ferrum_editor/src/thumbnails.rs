//! Small pictures of everything a game is made of.
//!
//! They are drawn beside the editor, by a renderer of their own, so that
//! nobody has to wait for them.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        mpsc::{Receiver, Sender, channel},
    },
    thread::{self, JoinHandle},
};

use egui::TextureId;
use ferrum_asset::Assets;
use ferrum_audio::report::play_alone;
use ferrum_core::{Rotator, Transform, Vec3};
use ferrum_launch::Game;
use ferrum_render::{Gpu, MeshInstance, Post, RenderScene, Renderer, Sky, Sun, View, wgpu::*};

use crate::{
    content::{Item, Kind},
    document::Document,
    painter::Painter,
    stage::Stage,
};

/// Pixels in each direction.
const SIZE: u32 = 192;
/// How many images go into one, which gets rid of noise and jagged edges.
const IMAGES: usize = 20;
const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// What there is to do, the most urgent last.
#[derive(Default)]
struct Queue {
    jobs: Mutex<(Vec<Item>, bool)>,
    news: Condvar,
}

struct Known {
    id: TextureId,
    /// Has to be kept for as long as it is shown.
    texture: Option<Texture>,
    is_old: bool,
    is_waiting: bool,
}

pub struct Thumbnails {
    gpu: Gpu,
    game: Game,
    assets: Arc<Assets>,
    queue: Arc<Queue>,
    /// None until the first picture is asked for.
    results: Option<Receiver<(Item, Option<Texture>)>>,
    worker: Option<JoinHandle<()>>,
    known: HashMap<Item, Known>,
}

impl Thumbnails {
    pub fn new(gpu: &Gpu, game: Game, assets: Arc<Assets>) -> Self {
        let queue = Arc::default();
        Self { gpu: gpu.clone(), game, assets, queue, results: None, worker: None, known: HashMap::new() }
    }

    /// The picture of something, if it has been drawn already. Asking for it
    /// is what gets it drawn.
    pub fn picture(&mut self, item: &Item) -> Option<TextureId> {
        if !has_picture(item.kind) {
            return None;
        }
        if self.results.is_none() {
            self.begin();
        }
        // The first ones belong to the views of the editor.
        let next = TextureId::User(1000 + self.known.len() as u64);
        let known = self.known.entry(item.clone()).or_insert_with(|| Known {
            id: next,
            texture: None,
            is_old: true,
            is_waiting: false,
        });
        if known.is_old && !known.is_waiting {
            known.is_waiting = true;
            known.is_old = false;
            self.queue.jobs.lock().unwrap_or_else(PoisonError::into_inner).0.push(item.clone());
            self.queue.news.notify_one();
        }
        known.texture.is_some().then_some(known.id)
    }

    fn begin(&mut self) {
        let (sender, results) = channel();
        let (gpu, game, assets, queue) = (self.gpu.clone(), self.game, self.assets.clone(), self.queue.clone());
        let work = move || draw_all(gpu, game, assets, &queue, &sender);
        match thread::Builder::new().name("thumbnails".to_owned()).spawn(work) {
            Ok(worker) => self.worker = Some(worker),
            Err(error) => ferrum_core::warn!("no thumbnails: {error}"),
        }
        self.results = Some(results);
    }

    /// Hands what is finished to whoever draws the editor.
    pub fn take_in(&mut self, painter: &mut Painter) {
        while let Some((item, texture)) = self.results.as_ref().and_then(|results| results.try_recv().ok()) {
            self.put(item, texture, painter);
        }
    }

    fn put(&mut self, item: Item, texture: Option<Texture>, painter: &mut Painter) {
        let Some(known) = self.known.get_mut(&item) else { return };
        known.is_waiting = false;
        if let Some(texture) = texture {
            painter.set_picture(&self.gpu, known.id, &texture.create_view(&Default::default()));
            known.texture = Some(texture);
        }
    }

    /// Waits for everything that was asked for.
    pub fn finish(&mut self, painter: &mut Painter) {
        while self.known.values().any(|known| known.is_waiting) {
            let Some(Ok((item, texture))) = self.results.as_ref().map(Receiver::recv) else { return };
            self.put(item, texture, painter);
        }
    }

    /// Whatever has a picture by now.
    #[cfg(test)]
    pub fn finished(&self) -> HashSet<&str> {
        let known = self.known.iter().filter(|(_, known)| known.texture.is_some());
        known.map(|(item, _)| item.name.as_str()).collect()
    }

    /// Draws anew what is made of these files, once somebody looks at it.
    pub fn files_changed(&mut self, files: &[String], items: &[Item]) {
        let texts = items.iter().filter(|item| item.kind.is_text());
        let texts: Vec<_> = texts.filter_map(|item| Some((item, self.assets.read_text(&item.name).ok()?))).collect();
        let mut changed: HashSet<&str> = files.iter().map(String::as_str).collect();
        loop {
            let is_new = |(item, text): &&(&Item, String)| {
                !changed.contains(item.name.as_str()) && changed.iter().any(|file| text.contains(file))
            };
            let more: Vec<_> = texts.iter().filter(is_new).map(|(item, _)| item.name.as_str()).collect();
            if more.is_empty() {
                break;
            }
            changed.extend(more);
        }
        for (item, known) in &mut self.known {
            known.is_old |= changed.contains(item.name.split('#').next().unwrap_or_default());
        }
    }
}

impl Drop for Thumbnails {
    fn drop(&mut self) {
        self.queue.jobs.lock().unwrap_or_else(PoisonError::into_inner).1 = true;
        self.queue.news.notify_all();
        // Drivers do not survive a program that ends while somebody still draws.
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn has_picture(kind: Kind) -> bool {
    !matches!(kind, Kind::Music | Kind::Widget | Kind::Font | Kind::Text)
}

fn draw_all(gpu: Gpu, game: Game, assets: Arc<Assets>, queue: &Queue, results: &Sender<(Item, Option<Texture>)>) {
    let mut studio = None;
    loop {
        let item = {
            let mut jobs = queue.jobs.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if jobs.1 {
                    return;
                }
                if let Some(item) = jobs.0.pop() {
                    break item;
                }
                jobs = queue.news.wait(jobs).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let picture = match item.kind {
            Kind::Sound => assets.sound(&item.name).ok().map(|sound| paint(&gpu, &wave(&play_alone(&sound, 3.0, 0)))),
            Kind::Painting => {
                let painting = assets.painting(&item.name).ok();
                painting.and_then(|set| Some(paint(&gpu, &shrink(set.color.as_ref().or(set.normal.as_ref())?))))
            }
            Kind::Picture => assets.picture(&item.name).ok().map(|picture| paint(&gpu, &shrink(&picture))),
            _ => studio.get_or_insert_with(|| Studio::new(gpu.clone(), game, assets.clone())).draw(&item),
        };
        if results.send((item, picture)).is_err() {
            return;
        }
    }
}

/// A place to look at things by themselves.
struct Studio {
    game: Game,
    assets: Arc<Assets>,
    renderer: Renderer,
}

impl Studio {
    fn new(gpu: Gpu, game: Game, assets: Arc<Assets>) -> Self {
        Self { game, assets, renderer: Renderer::new(gpu) }
    }

    fn draw(&mut self, item: &Item) -> Option<Texture> {
        let scene = self.scene(item)?;
        self.renderer.cut();
        (0..IMAGES).for_each(|_| self.renderer.render(&scene, [SIZE; 2]));
        let texture = texture(self.renderer.gpu());
        self.renderer.show(&texture.create_view(&Default::default()), FORMAT);
        Some(texture)
    }

    /// Nothing for what cannot be seen.
    fn scene(&self, item: &Item) -> Option<RenderScene> {
        if item.kind == Kind::Level && self.assets.read_text(&item.name).is_ok_and(|text| text.contains("PlayerStart"))
        {
            // Those are too big for this.
            return None;
        }
        let ball = Item { kind: Kind::Shape, name: "Sphere".to_owned() };
        let mut entry = if item.kind == Kind::Material { &ball } else { item }.entry(&self.assets)?;
        if item.kind == Kind::Material {
            entry.properties.insert("Mesh.material".to_owned(), ferrum_engine::Value::Text(item.name.clone()));
        }
        let mut document = Document::parse("(name: \"\", actors: [])").ok()?;
        let id = document.insert("", entry, None);
        let mut stage = Stage::new(self.game.classes(), self.assets.clone());
        stage.follow(&document);
        // Long enough for a fire to burn, but not until a splash is over.
        let effect = Some(item).filter(|item| item.kind == Kind::Effect);
        let length = effect.and_then(|item| self.assets.effect(&item.name).ok()?.length());
        let time = length.map_or(1.5, |length| (length * 0.3).clamp(0.05, 1.5));
        (0..30).for_each(|_| stage.show(time / 30.0));
        let mut scene = stage.scene(&[]);
        if scene.all_meshes().next().is_none() && scene.effects.is_empty() && scene.fields.is_empty() {
            return None;
        }
        let (min, max) = stage.bounds_of(id).unwrap_or((Vec3::new(-60.0, -60.0, 0.0), Vec3::new(60.0, 60.0, 130.0)));
        let (middle, radius) = ((min + max) * 0.5, ((max - min).length() * 0.5).clamp(5.0, 200_000.0));
        let rotation = Rotator::new(-20.0, 145.0, 0.0);
        let field_of_view = 28.0_f32;
        let distance = radius / (field_of_view.to_radians() * 0.5).sin() * 1.02;
        scene.view = View { location: middle - rotation.forward() * distance, rotation, field_of_view };
        let floor = Transform {
            translation: Vec3::new(middle.x, middle.y, min.z - radius * 0.002),
            scale: Vec3::new(radius, radius, 1.0),
            ..Transform::IDENTITY
        };
        let mut floor = MeshInstance::new(u64::MAX, self.assets.mesh("Plane").ok()?, floor);
        (floor.color, floor.roughness) = (Vec3::splat(0.045), 0.9);
        scene.meshes.push(floor);
        scene.sun = Some(Sun {
            direction: Rotator::new(-48.0, 195.0, 0.0).forward(),
            color: Vec3::new(1.0, 0.95, 0.88) * 9.0,
            angle: 3.0,
            shadow_distance: distance + radius * 4.0,
            haze: 0.0,
        });
        scene.sky = Some(Sky {
            luminance: 2.2,
            fog_density: 0.0,
            fog_falloff: 0.2,
            fog_reach: None,
            stars: 0.0,
            fog_spread: 0.0,
            ground_albedo: Vec3::splat(0.2),
        });
        scene.post = Post { bloom: 0.03, ..Post::default() };
        Some(scene)
    }
}

fn texture(gpu: &Gpu) -> Texture {
    gpu.device.create_texture(&TextureDescriptor {
        label: Some("thumbnail"),
        size: Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: FORMAT,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

type Pixels = Vec<[u8; 4]>;

fn paint(gpu: &Gpu, pixels: &Pixels) -> Texture {
    let texture = texture(gpu);
    gpu.queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(pixels),
        TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * SIZE), rows_per_image: None },
        texture.size(),
    );
    texture
}

/// How loud a sound is from its beginning to its end.
fn wave(moments: &[[f32; 2]]) -> Pixels {
    const BACK: [u8; 4] = [24, 26, 30, 255];
    let loudest = |moments: &[[f32; 2]]| moments.iter().flatten().fold(0.0f32, |most, x| most.max(x.abs()));
    // Silence at the end says nothing.
    let end = moments.iter().rposition(|moment| moment[0].abs().max(moment[1].abs()) > 0.002).map_or(0, |i| i + 1);
    let part = (end / SIZE as usize).max(1);
    let loud: Vec<_> = moments[..end].chunks(part).map(loudest).collect();
    let most = loud.iter().copied().fold(1e-3, f32::max);
    let row = |y: u32| {
        let height = (y as f32 + 0.5 - SIZE as f32 * 0.5).abs() / (SIZE as f32 * 0.42);
        let loud = &loud;
        (0..SIZE as usize).map(move |x| {
            // Bars with gaps between them.
            let bar = loud.get(x / 4 * 4..).map_or(0.0, |rest| rest.iter().take(4).copied().fold(0.0, f32::max)) / most;
            let is_inside = x % 4 != 3 && height < bar.max(0.012);
            if is_inside { [232, 116 + (60.0 * (1.0 - bar)) as u8, 59, 255] } else { BACK }
        })
    };
    (0..SIZE).flat_map(row).collect()
}

/// A picture in the size of a thumbnail.
fn shrink(picture: &ferrum_asset::Texture) -> Pixels {
    // The smallest version that is still big enough.
    let fits = |level: &usize| (picture.width >> level).min(picture.height >> level) >= SIZE;
    let level = (0..picture.levels.len()).rev().find(fits).unwrap_or(0);
    let (width, height) = ((picture.width >> level).max(1), (picture.height >> level).max(1));
    let pixels = picture.pixels(level);
    let pixels = pixels.as_chunks::<4>().0;
    let side = width.min(height);
    let pick = |x: u32, y: u32| {
        let at = |i: u32, all: u32| (all - side) / 2 + i * side / SIZE;
        let [r, g, b, _] = pixels[(at(y, height) * width + at(x, width)) as usize];
        [r, g, b, 255]
    };
    (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y))).map(|(x, y)| pick(x, y)).collect()
}
