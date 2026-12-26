//! Landscapes described by formulas.
//!
//! ```ron
//! (
//!     size: (600, 600), // metres
//!     formulas: "terrain/valley.txt",
//!     paths: {"road": [(-40, 0, 0), (-90, 30, 2), (-160, 10, 5)]},
//!     erosion: (rain: 0.5),
//!     layers: [(material: "materials/grass.ron"), (material: "materials/cliff.ron", where: "rock")],
//!     plants: [(model: "models/pine.ron", spacing: 6, where: "forest", trunk: (25, 400))],
//! )
//! ```
//!
//! In the file with formulas `x` and `y` are metres from the middle. The line
//! `height` gives the ground its shape, in metres:
//!
//! ```text
//! hills = 60 * fbm_at(x / 200, y / 200, 7)
//! height = mix(road_z, hills, smoothstep(3, 20, road))
//! rock = smoothstep(32, 42, slope)
//! forest = noise_at(x / 40, y / 40) > 0.5 and slope < 30 and road > 6
//! ```
//!
//! Every path has two names: its own is the distance to it, and with `_z` at
//! the end the height it has there. Lines about what covers the ground also
//! know `slope` in degrees, `bulge`, how far a place stands out from what is
//! around it, and with erosion `flow`, how much water comes by (up to 1), and
//! `settled`, how much earth the water left there. A line `hole` cuts openings.

use std::{collections::BTreeMap, sync::Arc, thread};

use ferrum_core::{IVec2, Quat, Transform, Vec2, Vec3, ivec2, vec2, vec3};
use rayon::prelude::*;
use serde::Deserialize;

use crate::{
    AssetId, BuildOptions, Field, Formulas, Geometry, Layers, Mapping, Material, Mesh, Placed, Point, Texture,
    erosion::{self, Erosion},
    formula::{Array, Domain, Values, hash, unit},
    material::MAX_LAYERS,
    model::smooth_path,
};

/// Squares along each side of a piece of ground.
const TILE: usize = 128;
/// Triangles of a piece for ray tracing.
const TILE_PROXY: usize = 8000;
/// Pictures get no larger than this.
const MAX_PICTURE: usize = 4096;
/// Names that mean something else in formulas about the ground.
const GIVEN: [&str; 6] = ["height", "slope", "bulge", "flow", "settled", "picture"];

/// A finished landscape. Its middle is at the origin.
pub struct Terrain {
    pub id: AssetId,
    pub name: String,
    pub ground: Arc<Ground>,
    /// Pieces that fit together at any level of detail.
    pub tiles: Vec<Arc<Mesh>>,
    pub plants: Vec<Plant>,
}

/// Something that grows on the ground.
pub struct Plant {
    pub field: Arc<Field>,
    /// Radius and height, in cm, of what stands in the way.
    pub trunk: Option<(f32, f32)>,
}

/// The shape of the ground and everything that was worked out about it.
pub struct Ground {
    /// Points along x and y.
    pub count: [usize; 2],
    /// Metres between two points.
    pub spacing: f32,
    /// For every square between four points whether it is missing. Empty if
    /// there are no holes.
    pub holes: Vec<bool>,
    formulas: Formulas,
    /// Numbers for every point, by name. The first is the height.
    maps: Vec<(String, Vec<f32>)>,
}

type Triple = (f32, f32, f32);

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainText {
    /// Metres along x and y.
    pub size: (f32, f32),
    /// Metres between two points of the ground.
    #[serde(default = "one")]
    pub spacing: f32,
    pub formulas: String,
    /// An image of heights, known as `picture` in formulas: 0 for black, 1 for white.
    #[serde(default)]
    pub picture: Option<String>,
    /// Smooth lines through points in metres.
    #[serde(default)]
    pub paths: BTreeMap<String, Vec<Triple>>,
    #[serde(default)]
    pub erosion: Option<Erosion>,
    /// Each covers the ones before it.
    #[serde(default)]
    pub layers: Vec<LayerText>,
    /// Changes the finished surface, like the shader of a material.
    #[serde(default)]
    pub shader: Option<String>,
    #[serde(default)]
    pub parameters: Vec<f32>,
    #[serde(default)]
    pub plants: Vec<PlantText>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerText {
    pub material: String,
    /// Name of a line that says how much of it there is. Everywhere without.
    #[serde(default, rename = "where")]
    pub place: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantText {
    pub model: String,
    /// Metres between neighbours where they grow as densely as they can.
    pub spacing: f32,
    /// Name of a line with the chance that a place is taken.
    #[serde(default, rename = "where")]
    pub place: Option<String>,
    #[serde(default = "plant_scale")]
    pub scale: (f32, f32),
    /// 1 grows straight up, 0 stands at right angles to the ground.
    #[serde(default = "one")]
    pub upright: f32,
    /// How deep it sits in the ground, in cm.
    #[serde(default)]
    pub sink: f32,
    /// How much brightness and colour differ from one to the next.
    #[serde(default = "plant_vary")]
    pub vary: f32,
    /// Metres. Small things are only there when they are near.
    #[serde(default)]
    pub reach: Option<f32>,
    #[serde(default = "yes")]
    pub shadow: bool,
    /// Whether mirrors show it. Left out for small things.
    #[serde(default)]
    pub reflected: Option<bool>,
    /// Radius and height, in cm, of what stands in the way.
    #[serde(default)]
    pub trunk: Option<(f32, f32)>,
    #[serde(default)]
    pub seed: u32,
}

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}

fn plant_scale() -> (f32, f32) {
    (0.8, 1.2)
}

fn plant_vary() -> f32 {
    0.12
}

/// Heights row by row, and how many make up a row.
pub type Heights = (Vec<f32>, usize);

/// Loads many things at once: pairs of a kind and a name.
pub type Warm<'a> = dyn Fn(&[(&str, &str)]) + Sync + 'a;

/// How to get at the files a landscape is made from.
pub struct Loaders<'a> {
    pub read: &'a dyn Fn(&str) -> Result<String, String>,
    /// An image as heights from 0 to 1, with its width.
    pub heights: &'a dyn Fn(&str) -> Result<Heights, String>,
    pub material: &'a dyn Fn(&str) -> Result<Arc<Material>, String>,
    pub mesh: &'a dyn Fn(&str) -> Result<Arc<Mesh>, String>,
    pub warm: &'a Warm<'a>,
}

impl TerrainText {
    pub fn build(&self, name: &str, load: &Loaders) -> Result<Terrain, String> {
        // All that takes long can go on at the same time.
        let materials = self.layers.iter().map(|layer| ("material", layer.material.as_str()));
        let models = self.plants.iter().map(|plant| ("mesh", plant.model.as_str()));
        let content: Vec<_> = materials.chain(models).collect();
        let warm = load.warm;
        thread::scope(|scope| {
            scope.spawn(|| warm(&content));
            self.build_now(name, load)
        })
    }

    fn build_now(&self, name: &str, load: &Loaders) -> Result<Terrain, String> {
        let ground = Arc::new(self.ground(load)?);
        let material = Arc::new(self.material(name, &ground, load)?);
        let plants = self
            .plants
            .iter()
            .enumerate()
            .map(|(i, plant)| plant.build(i as u32, &ground, load).map_err(|e| format!("plant {}: {e}", i + 1)))
            .collect::<Result<_, _>>()?;
        Ok(Terrain {
            id: AssetId::new(),
            name: name.to_owned(),
            tiles: tiles(name, &ground, &material),
            plants,
            ground,
        })
    }

    /// Builds a landscape with paint applied to the ground before the tiles are cut.
    /// Each paint is a centre, a radius and a height, all in centimetres from the
    /// middle of the ground; the height is added with a soft falloff to the edges.
    pub fn build_painted(
        &self,
        name: &str,
        load: &Loaders,
        paints: &[(Vec2, f32, f32)],
    ) -> Result<Terrain, String> {
        let mut ground = self.ground(load)?;
        for (centre, radius, amount) in paints {
            ground.paint(*centre, *radius, *amount);
        }
        let ground = Arc::new(ground);
        let material = Arc::new(self.material(name, &ground, load)?);
        let plants = self
            .plants
            .iter()
            .enumerate()
            .map(|(i, plant)| plant.build(i as u32, &ground, load).map_err(|e| format!("plant {}: {e}", i + 1)))
            .collect::<Result<_, _>>()?;
        Ok(Terrain {
            id: AssetId::new(),
            name: name.to_owned(),
            tiles: tiles(name, &ground, &material),
            plants,
            ground,
        })
    }

    fn ground(&self, load: &Loaders) -> Result<Ground, String> {
        let steps = [self.size.0, self.size.1].map(|size| (size / self.spacing).round());
        if !steps.iter().all(|n| (1.0..=16_384.0).contains(n)) {
            let [x, y] = steps;
            return Err(format!(
                "each side is cut into 1 to 16384 steps, not {x} by {y}; size and spacing are in metres"
            ));
        }
        let count = steps.map(|n| n as usize + 1);
        let text = (load.read)(&self.formulas)?;
        let inside = |e: String| if e.starts_with(&self.formulas) { e } else { format!("{}: {e}", self.formulas) };
        let formulas = Formulas::parse(&text).map_err(inside)?;
        let shape =
            formulas.until("height").ok_or_else(|| inside("a line that starts with height is missing".into()))?;

        // What is known before the shape is.
        let mut maps = Vec::new();
        if let Some(file) = &self.picture {
            let (heights, width) = (load.heights)(file)?;
            maps.push(("picture".to_owned(), stretch(&heights, width, count)));
        }
        let mut ground = Ground { count, spacing: self.spacing, holes: Vec::new(), formulas, maps };
        for (path, line) in &self.paths {
            if GIVEN.contains(&path.as_str()) || line.len() < 2 {
                return Err(format!("path {path}: it needs another name, or two points and more"));
            }
            let line: Vec<Vec3> = smooth_path(&line.iter().map(|p| Vec3::from(*p)).collect::<Vec<_>>());
            let nearest: Vec<Vec2> =
                (0..count[0] * count[1]).into_par_iter().map(|i| near(&line, ground.point(i))).collect();
            ground.maps.push((path.clone(), nearest.iter().map(|n| n.x).collect()));
            ground.maps.push((format!("{path}_z"), nearest.iter().map(|n| n.y).collect()));
        }

        let mut height = ground.map_of(&shape, "height").map_err(inside)?;
        let (mut flow, mut settled) = (None, None);
        if let Some(erosion) = &self.erosion {
            let before = height.clone();
            flow = Some(erosion::erode(&mut height, count, self.spacing, erosion));
            settled = Some(height.iter().zip(&before).map(|(now, old)| now - old).collect());
        }
        let slope = |i: usize| normal(&height, count, self.spacing, i).z.clamp(-1.0, 1.0).acos().to_degrees();
        let slope = (0..height.len()).into_par_iter().map(slope).collect();
        let around = blur(&height, count, (8.0 / self.spacing).round().max(1.0) as usize);
        let bulge = height.iter().zip(&around).map(|(h, a)| h - a).collect();
        let named = |name: &str, map: Option<Vec<f32>>| map.map(|map| (name.to_owned(), map));
        ground.maps.splice(
            0..0,
            [
                named("height", Some(height)),
                named("slope", Some(slope)),
                named("bulge", Some(bulge)),
                named("flow", flow),
                named("settled", settled),
            ]
            .into_iter()
            .flatten(),
        );
        if ground.formulas.defines("hole") {
            let formulas = ground.formulas.needed_for(&["hole"], &GIVEN);
            let [nx, ny] = [count[0] - 1, count[1] - 1];
            let half = Vec2::splat(self.spacing * 0.5);
            let middles: Vec<Vec2> = (0..nx * ny).map(|i| ground.point(i / nx * count[0] + i % nx) + half).collect();
            let holes = ground.ask(&formulas, "hole", &middles).map_err(inside)?;
            ground.holes = holes.iter().map(|hole| *hole > 0.5).collect();
        }
        Ok(ground)
    }

    fn material(&self, name: &str, ground: &Ground, load: &Loaders) -> Result<Material, String> {
        if self.layers.len() > MAX_LAYERS {
            return Err(format!("there is room for {MAX_LAYERS} layers, not {}", self.layers.len()));
        }
        let materials: Vec<Arc<Material>> =
            self.layers.iter().map(|layer| (load.material)(&layer.material)).collect::<Result<_, _>>()?;
        if let Some(material) = materials.iter().find(|m| !matches!(m.mapping, Mapping::World { .. })) {
            return Err(format!("{} needs `mapping: World(size: ...)` to cover the ground", material.name));
        }
        let mut parameters = [0.0; 8];
        parameters.iter_mut().zip(&self.parameters).for_each(|(to, from)| *to = *from);
        let shader = self.shader.as_deref().map(load.read).transpose()?.map(Arc::from);
        let [nx, ny] = ground.count;
        let finished = Material { name: name.to_owned(), roughness: 0.9, shader, parameters, ..Material::default() };
        if materials.is_empty() {
            return Ok(finished);
        }

        // Two pixels between points show where one layer ends better than one.
        let fine = if nx.max(ny) * 2 <= MAX_PICTURE { 2 } else { 1 };
        let (width, height) = (nx * fine, ny * fine);
        let places: Vec<&str> = self.layers.iter().filter_map(|layer| layer.place.as_deref()).collect();
        ground.check(&places, &self.formulas)?;
        let formulas = ground.formulas.needed_for(&places, &GIVEN);
        let rows = (0..height).into_par_iter().map(|row| {
            let at = |i: usize| (i as f32 + 0.5) / fine as f32 - 0.5;
            let points: Vec<Vec2> = (0..width).map(|x| ground.place(vec2(at(x), at(row)))).collect();
            let values = ground.run(&formulas, &points)?;
            let mut weights = vec![[0.0_f32; MAX_LAYERS]; width];
            for (i, layer) in self.layers.iter().enumerate() {
                for (x, weights) in weights.iter_mut().enumerate() {
                    let share = layer.place.as_ref().map_or(1.0, |place| values[place].channel(0).at(x));
                    // Not a number counts as nothing.
                    let share = if share > 0.0 { share.min(1.0) } else { 0.0 };
                    weights[..i].iter_mut().for_each(|below| *below *= 1.0 - share);
                    weights[i] = share;
                }
            }
            Ok(weights)
        });
        let rows: Vec<Vec<[f32; MAX_LAYERS]>> =
            rows.collect::<Result<_, String>>().map_err(|e| format!("{}: {e}", self.formulas))?;
        let picture = |first: usize| {
            let bytes = |w: &[f32; MAX_LAYERS]| [0, 1, 2, 3].map(|i| (w[first + i] * 255.0).round() as u8);
            let pixels = rows.iter().flatten().flat_map(bytes).collect();
            let label = format!("{name}, layers from {}", first + 1);
            Arc::new(Texture::new(label, false, width as u32, height as u32, pixels))
        };
        let layers = Layers {
            weights: [Some(picture(0)), (materials.len() > 4).then(|| picture(4))],
            shape: Some(Arc::new(ground.shape(name))),
            materials,
        };
        Ok(Material { layers: Some(layers), ..finished })
    }
}

/// Distance to a line, and how high it is at the nearest place.
fn near(line: &[Vec3], p: Vec2) -> Vec2 {
    let mut best = vec2(f32::INFINITY, 0.0);
    for ends in line.windows(2) {
        let (a, along) = (ends[0], ends[1] - ends[0]);
        let flat = along.truncate();
        let t = ((p - a.truncate()).dot(flat) / flat.length_squared().max(1e-9)).clamp(0.0, 1.0);
        let on_line = a + along * t;
        let distance = on_line.truncate().distance_squared(p);
        if distance < best.x {
            best = vec2(distance, on_line.z);
        }
    }
    vec2(best.x.sqrt(), best.y)
}

/// Brings a picture to another size.
fn stretch(picture: &[f32], width: usize, count: [usize; 2]) -> Vec<f32> {
    let size = [width, picture.len() / width];
    let step = [0, 1].map(|axis| (size[axis] - 1) as f32 / (count[axis] - 1) as f32);
    let at = |i: usize| vec2((i % count[0]) as f32 * step[0], (i / count[0]) as f32 * step[1]);
    (0..count[0] * count[1]).map(|i| between(picture, size, at(i))).collect()
}

/// The value between four points of a grid. Outside, its edge goes on.
fn between(map: &[f32], count: [usize; 2], at: Vec2) -> f32 {
    let last = vec2((count[0] - 1) as f32, (count[1] - 1) as f32);
    let at = at.clamp(Vec2::ZERO, last);
    let (x, y) = ((at.x as usize).min(count[0].max(2) - 2), (at.y as usize).min(count[1].max(2) - 2));
    let f = at - vec2(x as f32, y as f32);
    let value = |dx: usize, dy: usize| map[(y + dy).min(count[1] - 1) * count[0] + (x + dx).min(count[0] - 1)];
    let top = value(0, 0) + (value(1, 0) - value(0, 0)) * f.x;
    let bottom = value(0, 1) + (value(1, 1) - value(0, 1)) * f.x;
    top + (bottom - top) * f.y
}

fn normal(height: &[f32], count: [usize; 2], spacing: f32, i: usize) -> Vec3 {
    let (x, y) = (i % count[0], i / count[0]);
    let (left, right) = (x.saturating_sub(1), (x + 1).min(count[0] - 1));
    let (back, front) = (y.saturating_sub(1), (y + 1).min(count[1] - 1));
    let at = |x: usize, y: usize| height[y * count[0] + x];
    let along_x = (at(right, y) - at(left, y)) / ((right - left) as f32 * spacing);
    let along_y = (at(x, front) - at(x, back)) / ((front - back) as f32 * spacing);
    vec3(-along_x, -along_y, 1.0).normalize()
}

/// The average of a square around every point.
fn blur(map: &[f32], count: [usize; 2], radius: usize) -> Vec<f32> {
    let [nx, ny] = count;
    // Sums of everything to the left and above.
    let mut sums = vec![0.0_f64; (nx + 1) * (ny + 1)];
    for y in 0..ny {
        let mut row = 0.0;
        for x in 0..nx {
            row += f64::from(map[y * nx + x]);
            sums[(y + 1) * (nx + 1) + x + 1] = sums[y * (nx + 1) + x + 1] + row;
        }
    }
    let average = |i: usize| {
        let (x, y) = (i % nx, i / nx);
        let (x0, x1) = (x.saturating_sub(radius), (x + radius + 1).min(nx));
        let (y0, y1) = (y.saturating_sub(radius), (y + radius + 1).min(ny));
        let sum = |x: usize, y: usize| sums[y * (nx + 1) + x];
        ((sum(x1, y1) - sum(x0, y1) - sum(x1, y0) + sum(x0, y0)) / ((x1 - x0) * (y1 - y0)) as f64) as f32
    };
    (0..map.len()).into_par_iter().map(average).collect()
}

impl Terrain {
    /// What there is most of at a place, given in cm from the middle.
    pub fn surface_at(&self, x: f32, y: f32) -> Option<String> {
        let layers = self.tiles.first()?.materials.first()?.layers.as_ref()?;
        let share = vec2(x, y) / 100.0 / self.ground.size() + 0.5;
        let weight = |layer: usize| {
            let picture = layers.weights[layer / 4].as_ref()?;
            let [column, row] =
                [(share.x, picture.width), (share.y, picture.height)].map(|(at, size)| (at * size as f32) as usize);
            let at = (row.min(picture.height as usize - 1) * picture.width as usize
                + column.min(picture.width as usize - 1))
                * 4;
            Some(picture.levels[0][at + layer % 4])
        };
        let most = (0..layers.materials.len()).max_by_key(|layer| weight(*layer))?;
        Some(layers.materials[most].surface.clone())
    }
}

impl Ground {
    /// Heights of all points in metres, row by row along x.
    pub fn heights(&self) -> &[f32] {
        &self.maps[0].1
    }

    /// Adds height around a place, in centimetres from the middle of the ground,
    /// with a soft falloff so the edge of the brush blends into the ground.
    pub fn paint(&mut self, centre: Vec2, radius: f32, amount: f32) {
        let half = self.size() * 0.5;
        let spacing = self.spacing;
        let last = [self.count[0] - 1, self.count[1] - 1];
        let c = (centre / 100.0 + half) / spacing;
        let r = radius / 100.0 / spacing;
        let amount = amount / 100.0;
        let x0 = ((c.x - r).floor().max(0.0)) as usize;
        let x1 = ((c.x + r).ceil().min(last[0] as f32)) as usize;
        let y0 = ((c.y - r).floor().max(0.0)) as usize;
        let y1 = ((c.y + r).ceil().min(last[1] as f32)) as usize;
        let heights = &mut self.maps[0].1;
        for j in y0..=y1 {
            for i in x0..=x1 {
                let dx = i as f32 - c.x;
                let dy = j as f32 - c.y;
                let d = (dx * dx + dy * dy).sqrt();
                if d <= r {
                    heights[j * self.count[0] + i] += amount * (1.0 - d / r);
                }
            }
        }
    }

    /// Metres along x and y.
    pub fn size(&self) -> Vec2 {
        vec2((self.count[0] - 1) as f32, (self.count[1] - 1) as f32) * self.spacing
    }

    /// From steps between points to metres from the middle.
    fn place(&self, at: Vec2) -> Vec2 {
        at * self.spacing - self.size() * 0.5
    }

    fn point(&self, i: usize) -> Vec2 {
        self.place(vec2((i % self.count[0]) as f32, (i / self.count[0]) as f32))
    }

    fn check(&self, names: &[&str], file: &str) -> Result<(), String> {
        if let Some(name) = names.iter().find(|name| !self.formulas.defines(name)) {
            let known: Vec<&str> = self.formulas.names().collect();
            return Err(format!("{file} has no line {name}; there are {}", known.join(", ")));
        }
        Ok(())
    }

    fn run(&self, formulas: &Formulas, points: &[Vec2]) -> Result<Values, String> {
        let mut inputs = vec![
            ("x", Array::new(points.iter().map(|p| p.x).collect())),
            ("y", Array::new(points.iter().map(|p| p.y).collect())),
        ];
        let half = self.size() * 0.5;
        for (name, map) in self.maps.iter().filter(|(name, _)| formulas.uses(name)) {
            let value = |p: &Vec2| between(map, self.count, (*p + half) / self.spacing);
            inputs.push((name, Array::new(points.iter().map(value).collect())));
        }
        formulas.run(Domain { inputs: &inputs, len: points.len(), rate: 1.0 })
    }

    fn ask(&self, formulas: &Formulas, name: &str, points: &[Vec2]) -> Result<Vec<f32>, String> {
        // One place is enough to find mistakes.
        self.run(formulas, &points[..1])?;
        let parts =
            points.par_chunks(4096).map(|part| Ok(self.run(formulas, part)?[name].channel(0).to_vec(part.len())));
        Ok(parts.collect::<Result<Vec<_>, String>>()?.concat())
    }

    /// The result of one line at every point.
    fn map_of(&self, formulas: &Formulas, name: &str) -> Result<Vec<f32>, String> {
        let points: Vec<Vec2> = (0..self.count[0] * self.count[1]).map(|i| self.point(i)).collect();
        let map = self.ask(formulas, name, &points)?;
        match map.iter().position(|h| !h.is_finite()) {
            Some(i) => Err(format!("{name} is not a number at x = {}, y = {}", points[i].x, points[i].y)),
            None => Ok(map),
        }
    }

    /// Height in cm and direction of the ground at a place given in cm.
    /// Nothing outside and in holes.
    pub fn surface(&self, x: f32, y: f32) -> Option<(f32, Vec3)> {
        let at = (vec2(x, y) / 100.0 + self.size() * 0.5) / self.spacing;
        let last = vec2((self.count[0] - 1) as f32, (self.count[1] - 1) as f32);
        if !(at.cmpge(Vec2::ZERO).all() && at.cmple(last).all()) {
            return None;
        }
        let square = at.min(last - 1.0).floor();
        let (i, j) = (square.x as usize, square.y as usize);
        if self.holes.get(j * (self.count[0] - 1) + i) == Some(&true) {
            return None;
        }
        let height = |dx: usize, dy: usize| self.heights()[(j + dy) * self.count[0] + i + dx];
        let f = at - square;
        // Two triangles that meet between the second and the third corner.
        let (corner, along_x, along_y, from) = if f.x + f.y <= 1.0 {
            (height(0, 0), height(1, 0) - height(0, 0), height(0, 1) - height(0, 0), f)
        } else {
            (height(1, 1), height(1, 1) - height(0, 1), height(1, 1) - height(1, 0), f - 1.0)
        };
        let normal = vec3(-along_x, -along_y, self.spacing).normalize();
        Some(((corner + along_x * from.x + along_y * from.y) * 100.0, normal))
    }

    /// Which way the ground faces, and how open it is to the sky.
    fn shape(&self, name: &str) -> Texture {
        let heights = self.heights();
        let hollows = [4.0, 24.0].map(|radius| {
            let around = blur(heights, self.count, (radius / self.spacing).round().max(1.0) as usize);
            (radius, around)
        });
        let pixel = |i: usize| {
            let n = normal(heights, self.count, self.spacing, i);
            let hidden = hollows.iter().map(|(radius, around)| ((around[i] - heights[i]) / radius).max(0.0));
            let open = 1.0 / (1.0 + hidden.sum::<f32>() * 2.5);
            let byte = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
            [byte(n.x * 0.5 + 0.5), byte(n.y * 0.5 + 0.5), byte(open), 255]
        };
        let pixels = (0..heights.len()).into_par_iter().map(pixel).collect::<Vec<_>>().concat();
        Texture::new(format!("{name}, shape"), false, self.count[0] as u32, self.count[1] as u32, pixels)
    }
}

fn tiles(name: &str, ground: &Ground, material: &Arc<Material>) -> Vec<Arc<Mesh>> {
    let [nx, ny] = ground.count;
    let across = (nx - 1).div_ceil(TILE);
    let down = (ny - 1).div_ceil(TILE);
    let whole = vec2(nx as f32, ny as f32);
    let build = |tile: usize| {
        let (left, top) = (tile % across * TILE, tile / across * TILE);
        let (right, bottom) = ((left + TILE).min(nx - 1), (top + TILE).min(ny - 1));
        let mut part = Geometry::default();
        for y in top..=bottom {
            for x in left..=right {
                let i = y * nx + x;
                let normal = normal(ground.heights(), ground.count, ground.spacing, i);
                let along = (Vec3::X - normal * normal.x).normalize();
                part.points.push(Point {
                    position: (ground.point(i) * 100.0).extend(ground.heights()[i] * 100.0),
                    normal,
                    // Points are in the middle of pixels.
                    uv: (vec2(x as f32, y as f32) + 0.5) / whole,
                    tangent: along.extend(1.0),
                    ..Default::default()
                });
            }
        }
        let row = (right - left + 1) as u32;
        for y in top..bottom {
            for x in left..right {
                if ground.holes.get(y * (nx - 1) + x) == Some(&true) {
                    continue;
                }
                let i = (y - top) as u32 * row + (x - left) as u32;
                part.indices.extend([i, i + 1, i + row, i + 1, i + row + 1, i + row]);
            }
        }
        let options = BuildOptions { proxy_triangles: TILE_PROXY, fixed_edges: true };
        let label = format!("{name}, tile {}", tile + 1);
        let built = !part.indices.is_empty();
        built.then(|| Arc::new(Mesh::build_with(label, vec![part], vec![material.clone()], None, options)))
    };
    (0..across * down).into_par_iter().filter_map(build).collect()
}

/// Everything needed to find out where plants are.
struct Growth {
    ground: Arc<Ground>,
    formulas: Formulas,
    text: PlantText,
    /// Places along each side of a square.
    places: i32,
    seed: u32,
}

impl PlantText {
    fn build(&self, number: u32, ground: &Arc<Ground>, load: &Loaders) -> Result<Plant, String> {
        if self.spacing.is_nan() || self.spacing <= 0.05 {
            return Err(format!("spacing is in metres and must be above 0.05, not {}", self.spacing));
        }
        let places: Vec<&str> = self.place.as_deref().into_iter().collect();
        ground.check(&places, "the file with formulas")?;
        let formulas = ground.formulas.needed_for(&places, &GIVEN);
        ground.run(&formulas, &[Vec2::ZERO])?;
        let mesh = (load.mesh)(&self.model)?;

        let wanted = self.reach.map_or(64.0, |reach| (reach / 4.0).clamp(4.0, 64.0));
        let places = (wanted / self.spacing).round().max(1.0);
        let square = places * self.spacing;
        let half = ground.size() * 0.5 / square;
        let squares = [(-half).floor().as_ivec2(), half.ceil().as_ivec2()];
        let growth = Growth {
            ground: ground.clone(),
            formulas,
            text: self.clone(),
            places: places as i32,
            seed: self.seed.wrapping_mul(977).wrapping_add(number * 31),
        };
        let mut field = Field::new(mesh, square * 100.0, squares, move |square| growth.square(square));
        field.reach = self.reach.map_or(f32::INFINITY, |reach| reach * 100.0);
        field.cast_shadow = self.shadow;
        field.reflected = self.reflected.unwrap_or(self.reach.is_none_or(|reach| reach > 100.0));
        Ok(Plant { field: Arc::new(field), trunk: self.trunk })
    }
}

impl Growth {
    fn square(&self, square: IVec2) -> Vec<Placed> {
        let (text, first) = (&self.text, square * self.places);
        let random = |place: IVec2, k: u32| unit(hash(place.x, place.y, self.seed.wrapping_mul(16).wrapping_add(k)));
        let half = self.ground.size() * 0.5;
        let places = (0..self.places).flat_map(|y| (0..self.places).map(move |x| first + ivec2(x, y)));
        let (places, points): (Vec<IVec2>, Vec<Vec2>) = places
            .map(|place| {
                (place, (place.as_vec2() + 0.05 + 0.9 * vec2(random(place, 0), random(place, 1))) * text.spacing)
            })
            .filter(|(_, p)| p.abs().cmple(half).all())
            .unzip();
        if points.is_empty() {
            return Vec::new();
        }
        let values = text.place.as_ref().and_then(|name| self.ground.run(&self.formulas, &points).ok()?.remove(name));
        let grown = places.iter().zip(&points).enumerate().filter_map(|(i, (&place, &p))| {
            let chance = values.as_ref().map_or(1.0, |values| values.channel(0).at(i));
            if random(place, 2) >= chance {
                return None;
            }
            let (height, normal) = self.ground.surface(p.x * 100.0, p.y * 100.0)?;
            let up = normal.lerp(Vec3::Z, text.upright).normalize();
            let turn = Quat::from_rotation_z(random(place, 3) * std::f32::consts::TAU);
            let scale = text.scale.0 + (text.scale.1 - text.scale.0) * random(place, 4);
            let (light, warm) = (random(place, 5) * 2.0 - 1.0, random(place, 6) * 2.0 - 1.0);
            let tint = Vec3::ONE + text.vary * (light + vec3(warm, 0.0, -warm) * 0.5);
            Some(Placed {
                place: Transform {
                    translation: (p * 100.0).extend(height) - up * text.sink * scale,
                    rotation: Quat::from_rotation_arc(Vec3::Z, up) * turn,
                    scale: Vec3::splat(scale),
                },
                tint: tint.max(Vec3::ZERO),
            })
        });
        grown.collect()
    }
}

impl Plant {
    /// Where to stand still: the middle, radius and half height of everything
    /// that can be bumped into.
    pub fn trunks(&self) -> Vec<(Vec3, f32, f32)> {
        let Some((radius, height)) = self.trunk else { return Vec::new() };
        let squares: Vec<IVec2> = self.field.all_squares().collect();
        let trunks = squares.par_iter().flat_map_iter(|square| self.field.copies(*square)).map(|copy| {
            let (place, scale) = (copy.place, copy.place.scale.z);
            (place.translation + place.rotation * Vec3::Z * height * 0.5 * scale, radius * scale, height * 0.5 * scale)
        });
        trunks.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMULAS: &str = "
        height = mix(road_z, 0.3 * x + 4 * noise_at(x / 12, y / 12), smoothstep(2, 8, road))
        steep = slope > 25
        trees = road > 6 and x < 20
        hole = length(x - 20, y + 20) < 3
        path = smoothstep(3, 2, road)";

    const VALLEY: &str = r#"(
        size: (100, 60),
        spacing: 0.5,
        formulas: "valley.txt",
        paths: {"road": [(-50, 0, 5), (0, 10, 2), (50, 0, 8)]},
        layers: [(material: "grass.ron"), (material: "rock.ron", where: "steep"), (material: "gravel.ron", where: "path")],
        plants: [
            (model: "Cube", spacing: 4, where: "trees", trunk: (20, 300)),
            (model: "Cube", spacing: 0.5, reach: 30, upright: 0, sink: 5),
        ],
    )"#;

    fn load_assets(files: &[(&str, &str)]) -> crate::Assets {
        let mut all = vec![
            ("valley.ron", VALLEY),
            ("valley.txt", FORMULAS),
            ("grass.ron", r#"(mapping: World(size: 200), surface: "grass")"#),
            ("rock.ron", r#"(mapping: World(size: 300), surface: "stone")"#),
            ("gravel.ron", r#"(mapping: World(size: 100), surface: "gravel")"#),
        ];
        all.retain(|(name, _)| !files.iter().any(|(other, _)| other == name));
        all.extend(files);
        crate::Assets::from_texts(&all)
    }

    fn load(files: &[(&str, &str)]) -> Result<Arc<Terrain>, String> {
        load_assets(files).terrain("valley.ron")
    }

    #[test]
    fn formulas_shape_the_ground_and_roads_cross_it() {
        let terrain = load(&[]).unwrap();
        let ground = &terrain.ground;
        assert_eq!((ground.count, ground.size()), ([201, 121], vec2(100.0, 60.0)));
        let height = |x: f32, y: f32| ground.surface(x * 100.0, y * 100.0).unwrap().0 / 100.0;
        assert!((height(0.0, 10.0) - 2.0).abs() < 0.1, "the road is where it was drawn: {}", height(0.0, 10.0));
        assert!((height(45.0, -29.0) - 13.5).abs() < 4.1, "far from it the hills begin");
        assert!(ground.surface(5001.0, 0.0).is_none(), "outside is nothing");
        let normal = ground.surface(4500.0, -2900.0).unwrap().1;
        assert!(normal.z > 0.5 && normal.is_normalized());
        assert_eq!(terrain.surface_at(0.0, 1000.0).as_deref(), Some("gravel"));
        assert_eq!(terrain.surface_at(4500.0, -2900.0).as_deref(), Some("grass"));

        // Meshes agree with what the ground says, and their edges meet.
        assert_eq!(terrain.tiles.len(), 2);
        let mut on_seam = Vec::new();
        for tile in &terrain.tiles {
            for vertex in &tile.vertices {
                let p = vertex.position;
                let known = ground.surface(p.x.clamp(-4999.9, 4999.9), p.y.clamp(-2999.9, 2999.9));
                // Points around the hole have no ground on one side.
                assert!(known.is_none_or(|(height, _)| (height - p.z).abs() < 1.0), "{p}");
            }
            let seam = tile.vertices.iter().filter(|v| v.position.x == -5000.0 + 128.0 * 50.0);
            let mut points: Vec<[u32; 3]> = seam.map(|v| v.position.to_array().map(f32::to_bits)).collect();
            points.sort_unstable();
            on_seam.push(points);
        }
        assert!(on_seam[0].len() == 121 && on_seam[0] == on_seam[1]);
    }

    #[test]
    fn paint_raises_the_ground_under_the_brush() {
        let assets = load_assets(&[]);
        let plain = assets.terrain("valley.ron").unwrap();
        let before = plain.ground.surface(0.0, 0.0).unwrap().0;
        let painted = assets.terrain_painted("valley.ron", &[(vec2(0.0, 0.0), 500.0, 100.0)]).unwrap();
        let after = painted.ground.surface(0.0, 0.0).unwrap().0;
        assert!(after > before + 50.0, "the brush lifted the middle: {before} -> {after}");
        let far = painted.ground.surface(4500.0, -2900.0).unwrap().0;
        let plain_far = plain.ground.surface(4500.0, -2900.0).unwrap().0;
        assert!((far - plain_far).abs() < 0.01, "far away the ground is untouched: {far} vs {plain_far}");
    }

    #[test]
    fn holes_are_open_and_layers_cover_each_other() {
        let terrain = load(&[]).unwrap();
        assert!(terrain.ground.surface(2000.0, -2000.0).is_none());
        let missing = terrain.ground.holes.iter().filter(|hole| **hole).count();
        assert!((90..140).contains(&missing), "a circle of 3 m has 113 squares of half a metre: {missing}");
        let layers = terrain.tiles[0].materials[0].layers.as_ref().unwrap();
        let weights = layers.weights[0].as_ref().unwrap();
        assert_eq!((weights.width, weights.height, layers.materials.len()), (402, 242, 3));
        let pixel = |x: f32, y: f32| {
            let (px, py) = (((x + 50.0) * 4.0) as usize + 1, ((y + 30.0) * 4.0) as usize + 1);
            let at = (py * 402 + px) * 4;
            [0, 1, 2].map(|i| weights.levels[0][at + i])
        };
        assert_eq!(pixel(0.0, 10.0), [0, 0, 255], "gravel on the road");
        for (x, y) in [(-20.0, -20.0), (30.0, 25.0), (10.0, -15.0)] {
            let sum: u32 = pixel(x, y).iter().map(|w| u32::from(*w)).sum();
            assert!((254..=256).contains(&sum), "every place is covered once: {:?}", pixel(x, y));
        }
    }

    #[test]
    fn plants_grow_where_they_may() {
        let terrain = load(&[]).unwrap();
        let [trees, grass] = &terrain.plants[..] else { panic!("two kinds of plants") };
        let all = |plant: &Plant| -> Vec<Placed> {
            plant.field.all_squares().flat_map(|square| plant.field.copies(square)).collect()
        };
        let places = all(trees);
        // One in every 16 square metres, except beside the road and on the right.
        assert!((150..260).contains(&places.len()), "{}", places.len());
        assert_eq!(places, all(trees), "always the same");
        for Placed { place, tint } in &places {
            let p = place.translation / 100.0;
            let road = between(&terrain.ground.maps.iter().find(|(name, _)| name == "road").unwrap().1, [201, 121], {
                (p.truncate() + vec2(50.0, 30.0)) / 0.5
            });
            assert!(p.x < 20.0 && road > 5.9, "{p} is {road} from the road");
            let ground = terrain.ground.surface(place.translation.x, place.translation.y).unwrap().0;
            assert!((ground - place.translation.z).abs() < 0.5 && (0.8..=1.2).contains(&place.scale.x));
            assert!(place.rotation.mul_vec3(Vec3::Z).z > 0.999, "trees grow upwards");
            assert!(tint.max_element() < 1.2 && tint.min_element() > 0.8);
        }
        let trunks = trees.trunks();
        assert_eq!(trunks.len(), places.len());
        assert!((trunks[0].1 / trunks[0].2 - 20.0 / 150.0).abs() < 1e-4);

        let blades = all(grass);
        assert!((20_000..24_000).contains(&blades.len()), "{}", blades.len());
        assert!(blades.iter().any(|b| b.place.rotation.mul_vec3(Vec3::Z).z < 0.97), "grass follows the slope");
        assert!(grass.field.reach == 3000.0 && !grass.field.reflected && trees.field.reflected);
        assert!(grass.trunks().is_empty());
    }

    #[test]
    fn mistakes_name_the_place() {
        let error = |files: &[(&str, &str)]| load(files).err().unwrap();
        for (files, expected) in [
            (("valley.txt", "hills = 3"), "valley.txt: a line that starts with height is missing"),
            (
                ("valley.txt", "height = hill"),
                "valley.txt: line 1, height: there is no hill above this line; there are",
            ),
            (("valley.txt", "height = 1"), "valley.txt has no line steep; there are height"),
            (
                ("valley.ron", "(size: (1, 1), spacing: 0, formulas: \"valley.txt\")"),
                "each side is cut into 1 to 16384 steps, not inf by inf",
            ),
            (("rock.ron", "()"), "rock.ron needs `mapping: World(size: ...)`"),
        ] {
            let error = error(&[files]);
            assert!(error.starts_with("valley.ron: ") && error.contains(expected), "{error}");
        }
    }

    #[test]
    fn rain_carves_valleys_and_fills_plains() {
        let height = "height = 60 * smoothstep(60, 0, length(x, y)) + 3 * fbm_at(x / 20, y / 20, 4)\nwet = flow";
        let text = |erosion: &str| format!("(size: (200, 200), formulas: \"valley.txt\", {erosion})");
        let ground = |erosion: &str| {
            load(&[("valley.txt", height), ("valley.ron", &text(erosion))]).map(|t| t.ground.clone()).unwrap()
        };
        let dry = load(&[("valley.txt", "height = 0"), ("valley.ron", &text(""))]).unwrap();
        assert!(dry.ground.heights().iter().all(|h| *h == 0.0) && dry.plants.is_empty());
        let (wet, again) = (ground("erosion: (rain: 1)"), ground("erosion: (rain: 1)"));
        assert_eq!(wet.heights(), again.heights(), "the same rain every time");
        let settled = &wet.maps.iter().find(|(name, _)| name == "settled").unwrap().1;
        let sum: f32 = settled.iter().sum();
        let moved: f32 = settled.iter().map(|s| s.abs()).sum();
        assert!(moved > 2000.0 && sum.abs() < moved * 0.3, "earth moves but does not appear: {sum} of {moved}");
        let flow = wet.ask(&wet.formulas.needed_for(&["wet"], &GIVEN), "wet", &[vec2(0.0, 0.0), vec2(35.0, 0.0)]);
        assert!(flow.unwrap()[0] < 0.5, "little water comes by at the top");
        let steepest = wet.maps.iter().find(|(name, _)| name == "slope").unwrap().1.iter().copied().fold(0.0, f32::max);
        assert!(steepest < 80.0, "no holes were dug: {steepest}");
    }
}
