//! Pictures for the graphics card, from PNG and JPEG files or from formulas.

use std::{
    borrow::Cow,
    fmt,
    sync::{Arc, LazyLock},
};

use ferrum_core::{Vec3, Vec4, vec3};
use rayon::prelude::*;

pub use crate::blocks::Encoding;
use crate::{
    AssetId, Formulas, blocks,
    derived::{self, Origin, Reader, Writer},
    formula::{Array, Domain, Value, Values, linear_to_srgb, srgb_to_linear},
};

/// A picture with all its smaller versions.
pub struct Texture {
    pub id: AssetId,
    pub name: String,
    /// Colours are stored the way screens show them, other data as plain numbers.
    pub srgb: bool,
    pub width: u32,
    pub height: u32,
    pub encoding: Encoding,
    /// The picture, and versions of it that are half as wide and high each.
    pub levels: Vec<Vec<u8>>,
    /// The average, in linear light. Stands in where pictures cannot be used.
    pub average: Vec4,
}

impl fmt::Debug for Texture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Texture({}, {}x{})", self.name, self.width, self.height)
    }
}

impl Texture {
    pub fn new(name: impl Into<String>, srgb: bool, width: u32, height: u32, pixels: Vec<u8>) -> Self {
        assert_eq!(pixels.len(), (width * height * 4) as usize, "four bytes per pixel");
        let mut levels = vec![pixels];
        let (mut w, mut h) = (width, height);
        while w > 1 || h > 1 {
            levels.push(half(levels.last().unwrap(), w, h, srgb));
            (w, h) = ((w / 2).max(1), (h / 2).max(1));
        }
        let smallest = levels.last().unwrap();
        let average = Vec4::from_array([0, 1, 2, 3].map(|i| to_linear(smallest[i], srgb && i < 3)));
        let encoding = Encoding::Plain;
        Self { id: AssetId::new(), name: name.into(), srgb, width, height, encoding, levels, average }
    }

    /// Width and height of one of the levels.
    pub fn size(&self, level: usize) -> (u32, u32) {
        ((self.width >> level).max(1), (self.height >> level).max(1))
    }

    /// One of the levels with four bytes for every pixel.
    pub fn pixels(&self, level: usize) -> Cow<'_, [u8]> {
        let (width, height) = self.size(level);
        match self.encoding {
            Encoding::Plain => Cow::Borrowed(&self.levels[level]),
            encoding => Cow::Owned(blocks::decode(encoding, &self.levels[level], width, height)),
        }
    }

    /// Stores it in fewer bytes. Graphics cards need whole blocks of 4×4 pixels
    /// for that, so pictures with other sides stay as they are.
    pub fn packed(mut self, encoding: Encoding) -> Self {
        if self.width.is_multiple_of(4) && self.height.is_multiple_of(4) {
            for level in 0..self.levels.len() {
                let (width, height) = self.size(level);
                self.levels[level] = blocks::encode(encoding, &self.levels[level], width, height);
            }
            self.encoding = encoding;
        }
        self
    }

    /// Changes all pixels of all levels.
    fn changed(self, change: impl Fn([u8; 4]) -> [u8; 4] + Sync) -> Self {
        let mut levels = self.levels;
        for level in &mut levels {
            level.as_chunks_mut::<4>().0.par_iter_mut().for_each(|pixel| *pixel = change(*pixel));
        }
        Self { id: AssetId::new(), levels, ..self }
    }

    fn write(&self, out: &mut Writer) {
        let encoding = Encoding::ALL.iter().position(|e| *e == self.encoding).unwrap_or(0);
        out.put(&[self.width, self.height, u32::from(self.srgb), encoding as u32, self.levels.len() as u32]);
        out.put(&[self.average]);
        self.levels.iter().for_each(|level| out.put(level));
    }

    fn read(name: &str, from: &mut Reader) -> Option<Self> {
        let [width, height, srgb, encoding, levels] = from.take::<u32>()?[..] else { return None };
        let [average] = from.take::<Vec4>()?[..] else { return None };
        let encoding = *Encoding::ALL.get(encoding as usize)?;
        let levels: Vec<Vec<u8>> = (0..levels).map(|_| from.take()).collect::<Option<_>>()?;
        let picture = Self {
            id: AssetId::new(),
            name: name.to_owned(),
            srgb: srgb > 0,
            width,
            height,
            encoding,
            levels,
            average,
        };
        let is_whole = |(i, level): (usize, &Vec<u8>)| {
            let (width, height) = picture.size(i);
            level.len() == encoding.size(width, height)
        };
        picture.levels.iter().enumerate().all(is_whole).then_some(picture)
    }

    /// The colours in an image file, ready for the graphics card.
    pub(crate) fn colors(name: &str, file: &[u8]) -> Result<Self, String> {
        Self::kept(name, "colors", &[Some(file)], || Ok(Self::decode(name, true, file)?.packed(Encoding::Four)))
    }

    /// The directions in an image file, ready for the graphics card.
    pub(crate) fn normals(name: &str, file: &[u8]) -> Result<Self, String> {
        Self::kept(name, "normals", &[Some(file)], || {
            Ok(directions(Self::decode(name, false, file)?).packed(Encoding::Two))
        })
    }

    /// Everything else about a surface from up to three image files: `shade`
    /// has the occlusion in its red channel, `rough` the roughness in the green
    /// one and the metalness in the blue one.
    pub(crate) fn surface(
        name: &str,
        shade: Option<&[u8]>,
        rough: Option<&[u8]>,
        normal: Option<&[u8]>,
    ) -> Result<Self, String> {
        Self::kept(name, "surface", &[shade, rough, normal], || {
            let decode = |file: Option<&[u8]>| file.map(|file| Self::decode(name, false, file)).transpose();
            let (shade, rough, normal) = (decode(shade)?, decode(rough)?, decode(normal)?);
            let Some((width, height)) = rough.as_ref().or(shade.as_ref()).or(normal.as_ref()).map(|t| t.size(0)) else {
                return Err("there is no file for the surface".to_owned());
            };
            let at = |t: &Option<Self>, x: u32, y: u32, channel: usize| {
                let t = t.as_ref()?;
                let (x, y) = (x * t.width / width, y * t.height / height);
                Some(t.levels[0][((y * t.width + x) * 4) as usize + channel])
            };
            let pixel = |i: u32| {
                let value = |t, channel| at(t, i % width, i / width, channel).unwrap_or(255);
                [value(&shade, 0), value(&rough, 1), value(&rough, 2), 255]
            };
            let pixels: Vec<u8> = (0..width * height).into_par_iter().flat_map_iter(pixel).collect();
            let surface = Self::new(name, false, width, height, pixels);
            Ok(match &normal {
                Some(normal) => with_evenness(surface, normal),
                None => surface,
            }
            .packed(Encoding::Four))
        })
    }

    /// Makes something from files, unless that was done before.
    fn kept(
        name: &str,
        kind: &str,
        files: &[Option<&[u8]>],
        make: impl FnOnce() -> Result<Self, String>,
    ) -> Result<Self, String> {
        let origin = || files.iter().fold(Origin::new(kind), |all, file| all.with(file.unwrap_or_default()));
        derived::try_remember(origin, |from| Self::read(name, from), |picture, out| picture.write(out), make)
    }

    /// Reads a PNG or JPEG file.
    pub fn decode(name: impl Into<String>, srgb: bool, file: &[u8]) -> Result<Self, String> {
        let picture = image::load_from_memory(file).map_err(|e| e.to_string())?.to_rgba8();
        let (width, height) = picture.dimensions();
        Ok(Self::new(name, srgb, width, height, picture.into_raw()))
    }

    pub fn encode_png(&self) -> Vec<u8> {
        let mut file = std::io::Cursor::new(Vec::new());
        let color = image::ExtendedColorType::Rgba8;
        image::write_buffer_with_format(
            &mut file,
            &self.pixels(0),
            self.width,
            self.height,
            color,
            image::ImageFormat::Png,
        )
        .expect("writing to memory cannot fail");
        file.into_inner()
    }
}

/// Reads an image as heights from 0 to 1, row by row, and returns its width.
/// Files with 16 bits have no visible steps.
pub(crate) fn decode_heights(file: &[u8]) -> Result<(Vec<f32>, usize), String> {
    let picture = image::load_from_memory(file).map_err(|e| e.to_string())?.to_luma16();
    let width = picture.width() as usize;
    if width < 2 || picture.height() < 2 {
        return Err("heights need two pixels or more along each side".to_owned());
    }
    Ok((picture.into_raw().into_iter().map(|h| f32::from(h) / 65535.0).collect(), width))
}

fn to_linear(byte: u8, srgb: bool) -> f32 {
    static TABLE: LazyLock<[f32; 256]> = LazyLock::new(|| std::array::from_fn(|i| srgb_to_linear(i as f32)));
    if srgb { TABLE[byte as usize] } else { f32::from(byte) / 255.0 }
}

fn to_byte(value: f32, srgb: bool) -> u8 {
    (if srgb { linear_to_srgb(value) } else { value * 255.0 }).round() as u8
}

/// Halves a picture, averaging light rather than stored numbers. Transparent
/// pixels do not add their colour. In pictures of other data, all four numbers
/// are on their own.
fn half(pixels: &[u8], width: u32, height: u32, srgb: bool) -> Vec<u8> {
    let (w, h) = ((width / 2).max(1) as usize, (height / 2).max(1) as usize);
    let (step_x, step_y) = (usize::from(width > 1), usize::from(height > 1));
    let mut out = vec![0; w * h * 4];
    out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (mut sum, mut plain, mut alpha, mut share) = ([0.0; 3], [0.0; 3], 0.0, 0.0);
            for (dx, dy) in [(0, 0), (step_x, 0), (0, step_y), (step_x, step_y)] {
                let (sx, sy) = (x * (1 + step_x) + dx, y * (1 + step_y) + dy);
                let source = &pixels[(sy * width as usize + sx) * 4..][..4];
                let stored = f32::from(source[3]) / 255.0;
                let a = if srgb { stored } else { 1.0 };
                for i in 0..3 {
                    let value = to_linear(source[i], srgb);
                    sum[i] += value * a;
                    plain[i] += value;
                }
                alpha += stored;
                share += a;
            }
            for i in 0..3 {
                pixel[i] = to_byte(if share > 0.0 { sum[i] / share } else { plain[i] / 4.0 }, srgb);
            }
            pixel[3] = to_byte(alpha / 4.0, false);
        }
    });
    out
}

fn to_normal(pixel: [u8; 4]) -> Vec3 {
    Vec3::from_array([0, 1, 2].map(|i| f32::from(pixel[i]) / 127.5 - 1.0))
}

/// Keeps two numbers of every direction. The third follows from them, because
/// directions have a length of 1.
fn directions(normals: Texture) -> Texture {
    normals.changed(|pixel| {
        let n = to_normal(pixel).normalize_or(Vec3::Z);
        [to_byte(n.x * 0.5 + 0.5, false), to_byte(n.y * 0.5 + 0.5, false), 0, 255]
    })
}

/// Puts into the fourth number of a surface how much the directions agree that
/// were averaged for a pixel: the length of the average, before [`directions`]
/// throws it away. What is uneven looks rougher from far away.
fn with_evenness(mut surface: Texture, normals: &Texture) -> Texture {
    for level in 1..surface.levels.len() {
        let (width, height) = surface.size(level);
        // The version of the other picture that has about as many pixels.
        let source = (0..normals.levels.len()).find(|i| normals.size(*i).0 <= width).unwrap_or(0);
        if source == 0 {
            continue;
        }
        let (from_width, from_height) = normals.size(source);
        surface.levels[level].as_chunks_mut::<4>().0.par_iter_mut().enumerate().for_each(|(i, pixel)| {
            let (x, y) = (i as u32 % width * from_width / width, i as u32 / width * from_height / height);
            let at = (y * from_width + x) as usize;
            let length = to_normal(normals.levels[source].as_chunks::<4>().0[at]).length();
            pixel[3] = to_byte(length.min(1.0), false);
        });
    }
    surface.average.w = f32::from(surface.levels.last().map_or(255, |level| level[3])) / 255.0;
    surface
}

/// The pictures that together describe a surface.
#[derive(Clone, Default)]
pub struct TextureSet {
    pub color: Option<Arc<Texture>>,
    /// Directions, of which only the first two numbers are stored.
    pub normal: Option<Arc<Texture>>,
    /// Occlusion, roughness, metalness, and how even the surface is within a
    /// pixel. There whenever `normal` is.
    pub surface: Option<Arc<Texture>>,
    pub emissive: Option<Arc<Texture>>,
    /// How much places stand out, from 0 to 1.
    pub height: Option<Arc<Texture>>,
    /// How far a height of 1 is above 0, compared to the width of the pictures.
    /// 0 when nobody knows.
    pub relief: f32,
}

/// Formulas that mean something for a texture.
const OUTPUTS: [&str; 7] = ["color", "opacity", "height", "roughness", "metallic", "occlusion", "emissive"];

/// What the pictures of a set are called.
const KINDS: [&str; 5] = ["colour", "normals", "surface", "glow", "height"];

impl TextureSet {
    fn all(&self) -> [&Option<Arc<Texture>>; 5] {
        [&self.color, &self.normal, &self.surface, &self.emissive, &self.height]
    }

    pub fn pictures(&self) -> impl Iterator<Item = &Arc<Texture>> {
        self.all().into_iter().flatten()
    }

    fn write(&self, out: &mut Writer) {
        out.put(&[self.relief]);
        out.put(&self.all().map(|picture| u8::from(picture.is_some())));
        self.pictures().for_each(|picture| picture.write(out));
    }

    fn read(name: &str, from: &mut Reader) -> Option<Self> {
        let [relief] = from.take::<f32>()?[..] else { return None };
        let there: [u8; 5] = from.take()?.try_into().ok()?;
        let mut set = Self { relief, ..Self::default() };
        let all = [&mut set.color, &mut set.normal, &mut set.surface, &mut set.emissive, &mut set.height];
        for ((slot, there), kind) in all.into_iter().zip(there).zip(KINDS) {
            if there == 1 {
                *slot = Some(Arc::new(Texture::read(&format!("{name}, {kind}"), from)?));
            }
        }
        Some(set)
    }

    /// Paints pictures from formulas. Lines may set `size` (512 pixels unless
    /// said otherwise) and `relief`, the height of 1 compared to the width.
    pub fn paint(name: &str, text: &str) -> Result<Self, String> {
        derived::try_remember(
            || Origin::new("painting").with(text.as_bytes()),
            |from| Self::read(name, from),
            |set, out| set.write(out),
            || Self::painted(name, text),
        )
    }

    fn painted(name: &str, text: &str) -> Result<Self, String> {
        let formulas = Formulas::parse(text)?;
        if !OUTPUTS.iter().any(|output| formulas.defines(output)) {
            return Err(format!("nothing to paint: no line starts with {}", OUTPUTS.join(", ")));
        }
        let size = formulas.constant("size")?.unwrap_or(512.0) as usize;
        if !size.is_power_of_two() || !(4..=8192).contains(&size) {
            return Err(format!("size must be a power of two from 4 to 8192, not {size}"));
        }
        let relief = formulas.constant("relief")?.unwrap_or(0.02);
        let row = |y: usize, len: usize| -> Result<Values, String> {
            let u = Array::new((0..len).map(|x| (x as f32 + 0.5) / size as f32).collect());
            let inputs = [("u", u), ("v", Array::Same((y as f32 + 0.5) / size as f32))];
            formulas.run(Domain { inputs: &inputs, len, rate: 1.0 })
        };
        // One pixel is enough to find mistakes.
        row(0, 1)?;
        let rows: Vec<Values> = (0..size).into_par_iter().map(|y| row(y, size)).collect::<Result<_, _>>()?;

        let channel = |output: &str, i: usize, default: f32| -> Vec<f32> {
            let value = |values: &Values| values.get(output).map(|v: &Value| v.channel(i).to_vec(size));
            rows.par_iter().flat_map_iter(|values| value(values).unwrap_or_else(|| vec![default; size])).collect()
        };
        let picture = |kind: &str, srgb: bool, channels: [Vec<f32>; 4]| {
            let mut pixels = vec![0; size * size * 4];
            pixels.par_chunks_mut(4).enumerate().for_each(|(p, pixel)| {
                for i in 0..4 {
                    pixel[i] = to_byte(channels[i][p].clamp(0.0, 1.0), srgb && i < 3);
                }
            });
            Texture::new(format!("{name}, {kind}"), srgb, size as u32, size as u32, pixels)
        };
        let done = |picture: Texture, encoding: Encoding| Some(Arc::new(picture.packed(encoding)));
        let defines = |outputs: &[&str]| outputs.iter().any(|output| formulas.defines(output));

        let mut set = Self::default();
        if defines(&["color", "opacity"]) {
            let [r, g, b] = [0, 1, 2].map(|i| channel("color", i, 1.0));
            set.color = done(picture(KINDS[0], true, [r, g, b, channel("opacity", 0, 1.0)]), Encoding::Four);
        }
        if defines(&["emissive"]) {
            let [r, g, b] = [0, 1, 2].map(|i| channel("emissive", i, 0.0));
            set.emissive = done(picture(KINDS[3], true, [r, g, b, vec![1.0; size * size]]), Encoding::Four);
        }
        let (mut hollows, mut normals) = (None, None);
        if defines(&["height"]) {
            let height = channel("height", 0, 0.0);
            let slope = relief * size as f32 * 0.5;
            let at = |x: usize, y: usize| height[(y % size) * size + x % size];
            let slopes: Vec<Vec3> = (0..size * size)
                .into_par_iter()
                .map(|p| {
                    let (x, y) = (p % size, p / size);
                    let along_u = at(x + 1, y) - at(x + size - 1, y);
                    let along_v = at(x, y + 1) - at(x, y + size - 1);
                    vec3(-along_u * slope, -along_v * slope, 1.0).normalize() * 0.5 + 0.5
                })
                .collect();
            let axis = |i: usize| slopes.par_iter().map(|n| n[i]).collect();
            normals = Some(picture(KINDS[1], false, [axis(0), axis(1), axis(2), vec![1.0; size * size]]));
            let rest = || vec![0.0; size * size];
            let heights = picture(KINDS[4], false, [height.clone(), rest(), rest(), vec![1.0; size * size]]);
            set.height = done(heights, Encoding::One);
            set.relief = relief;
            if !defines(&["occlusion"]) {
                hollows = Some(occlusion(&height, size, relief));
            }
        }
        if defines(&["roughness", "metallic", "occlusion", "height"]) {
            let occlusion = hollows.unwrap_or_else(|| channel("occlusion", 0, 1.0));
            let (roughness, metallic) = (channel("roughness", 0, 0.7), channel("metallic", 0, 0.0));
            let mut surface = picture(KINDS[2], false, [occlusion, roughness, metallic, vec![1.0; size * size]]);
            if let Some(normals) = &normals {
                surface = with_evenness(surface, normals);
            }
            set.surface = done(surface, Encoding::Four);
        }
        set.normal = normals.and_then(|normals| done(directions(normals), Encoding::Two));
        Ok(set)
    }
}

/// Places that lie lower than what surrounds them get less light.
fn occlusion(height: &[f32], size: usize, relief: f32) -> Vec<f32> {
    let radius = (size / 48).max(1);
    let blur = |source: &[f32], step: usize, line: usize| -> Vec<f32> {
        // A running sum along rows (step 1) or columns (step = size).
        let lines: Vec<Vec<f32>> = (0..size)
            .into_par_iter()
            .map(|i| {
                let at = |k: usize| source[i * line + (k % size) * step];
                let mut sum: f32 = (0..=2 * radius).map(|k| at(k + size - radius)).sum();
                (0..size)
                    .map(|k| {
                        let mean = sum / (2 * radius + 1) as f32;
                        sum += at(k + radius + 1) - at(k + size - radius);
                        mean
                    })
                    .collect()
            })
            .collect();
        (0..size * size)
            .map(|p| if step == 1 { lines[p / size][p % size] } else { lines[p % size][p / size] })
            .collect()
    };
    let around = blur(&blur(height, 1, size), size, 1);
    let depth = relief * size as f32 / radius as f32;
    around.iter().zip(height).map(|(a, h)| 1.0 / (1.0 + ((a - h) * depth * 1.5).max(0.0))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smaller_versions_average_light_not_numbers() {
        let checker: Vec<u8> =
            (0..16).flat_map(|i| [((i % 4 + i / 4) % 2 * 255) as u8; 3].into_iter().chain([255])).collect();
        let texture = Texture::new("checker", true, 4, 4, checker);
        assert_eq!(texture.levels.len(), 3);
        // Half the light of white is 188 in the scale of screens.
        assert_eq!(&texture.levels[1][..4], &[188, 188, 188, 255]);
        assert!((texture.average.x - 0.5).abs() < 0.01);
    }

    #[test]
    fn transparent_pixels_keep_their_colour_to_themselves() {
        let pixels = vec![255, 0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0];
        let texture = Texture::new("leaf", true, 2, 2, pixels);
        assert_eq!(texture.levels[1], [255, 0, 0, 64]);
    }

    #[test]
    fn pictures_survive_a_round_trip_through_a_file() {
        let pixels: Vec<u8> = (0..8 * 4 * 4).map(|i| (i * 7 % 256) as u8).collect();
        let texture = Texture::new("noise", true, 8, 4, pixels);
        let back = Texture::decode("back", true, &texture.encode_png()).unwrap();
        assert_eq!((back.width, back.height), (8, 4));
        assert_eq!(back.levels, texture.levels);
        assert!(Texture::decode("broken", true, b"not a picture").is_err());
    }

    #[test]
    fn formulas_paint_all_maps_of_a_surface() {
        let set = TextureSet::paint(
            "bricks",
            "size = 128\nbrick = bricks(2, 4, 0.1)\nheight = brick\ncolor = mix(#808080, #a04020, brick)\nroughness = 0.8",
        )
        .unwrap();
        let [color, normal, surface, height] = [&set.color, &set.normal, &set.surface, &set.height].map(|t| {
            let t = t.as_ref().unwrap();
            assert_ne!(t.encoding, Encoding::Plain);
            t.pixels(0).into_owned()
        });
        let at = |t: &[u8], x: usize, y: usize| {
            let p = &t[(y * 128 + x) * 4..][..4];
            [p[0], p[1], p[2]]
        };
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1);
        assert!(near(at(&color, 32, 16), [0xa0, 0x40, 0x20]), "the middle of a brick");
        assert!(near(at(&color, 32, 0), [0x80, 0x80, 0x80]), "a joint");
        assert_eq!(at(&normal, 32, 16)[..2], [128, 128], "bricks are flat");
        assert!(at(&height, 32, 16)[0] >= 254 && at(&height, 32, 0)[0] <= 1);
        assert!(at(&normal, 32, 2)[1] < 100, "the upper edge of a brick faces up in the picture");
        assert!(at(&surface, 32, 0)[0] + 30 < at(&surface, 32, 16)[0], "less light reaches the joints");
        assert_eq!(at(&surface, 32, 16)[1], 204);
        assert!(set.emissive.is_none());
    }

    #[test]
    fn rough_ground_looks_rougher_from_far_away() {
        let waves = "size = 64\nrelief = 0.1\nheight = 0.5 + 0.5 * sin(u * 16)";
        let surface = TextureSet::paint("waves", waves).unwrap().surface.unwrap();
        let evenness = |level: usize| surface.pixels(level)[3];
        assert_eq!(evenness(0), 255);
        assert!(evenness(4) < 240, "all of a wave is in one pixel: {}", evenness(4));
        let flat = TextureSet::paint("flat", "size = 64\nheight = 0.5").unwrap().surface.unwrap();
        assert!(flat.pixels(4)[3] > 252);
    }

    #[test]
    fn sets_of_pictures_can_be_kept() {
        let text = "size = 32\nheight = u\ncolor = mix(#102030, #f0e0d0, v)\nemissive = u > 0.5";
        let set = TextureSet::paint("a", text).unwrap();
        let mut writer = Writer::default();
        set.write(&mut writer);
        let data = writer.into_bytes();
        let back = TextureSet::read("a", &mut Reader::new(&data)).unwrap();
        assert_eq!(back.relief, set.relief);
        for (a, b) in set.all().into_iter().zip(back.all()) {
            let (a, b) = (a.as_ref().unwrap(), b.as_ref().unwrap());
            assert_eq!((&a.name, a.srgb, a.encoding, &a.levels), (&b.name, b.srgb, b.encoding, &b.levels));
        }
        assert!(TextureSet::read("a", &mut Reader::new(&data[..data.len() - 1])).is_none(), "something is missing");
    }

    #[test]
    fn image_files_become_pictures_of_a_surface() {
        let file = |pixel: [u8; 4]| Texture::new("", false, 8, 8, pixel.repeat(64)).encode_png();
        let (shade, rough) = (file([10, 20, 30, 255]), file([40, 50, 60, 255]));
        let surface = Texture::surface("all", Some(&shade), Some(&rough), None).unwrap();
        assert!(surface.pixels(0)[..4].iter().zip([10u8, 50, 60, 255]).all(|(a, b)| a.abs_diff(b) <= 1));
        let normal = file([255, 128, 128, 255]);
        let directions = Texture::normals("x", &normal).unwrap();
        assert_eq!((directions.encoding, directions.pixels(0)[0]), (Encoding::Two, 255));
        assert_eq!(Texture::surface("even", None, None, Some(&normal)).unwrap().pixels(0)[..3], [255; 3]);
        assert!(Texture::colors("broken", b"not a picture").is_err());
    }

    #[test]
    fn mistakes_in_a_texture_are_explained() {
        let error = |text: &str| TextureSet::paint("x", text).err().unwrap();
        assert!(error("colour = 1").starts_with("nothing to paint: no line starts with color, opacity"));
        assert_eq!(error("size = 100\ncolor = 1"), "size must be a power of two from 4 to 8192, not 100");
        assert!(error("color = brick").contains("there is no brick above this line"));
    }
}
