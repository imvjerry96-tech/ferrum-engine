//! Turns letters, icons and images into small pictures, each only once.

use std::{collections::HashMap, sync::Arc};

use cosmic_text::{CacheKey, Placement, SwashCache, SwashContent};
use ferrum_asset::{AssetId, Texture};
use zeno::{Mask, Stroke};

use crate::{
    draw::{Atlas, Entry, LAYER},
    fonts::Fonts,
};

/// Beyond this, the atlas is emptied.
const MOST_LAYERS: usize = 4;
/// Empty pixels around each picture, so that neighbours do not shine through.
const MARGIN: u32 = 1;

/// What is done to a letter or an icon. Lengths in quarters of a pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Effect {
    #[default]
    Plain,
    /// A line along its edge, reaching this far to both sides.
    Outline(u32),
    /// Out of focus.
    Blur(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Glyph(CacheKey, Effect),
    /// Path, size in quarters of a pixel, and width of the line in 64ths of
    /// the area it is drawn in.
    Icon(Arc<str>, u32, u32, Option<u32>, Effect),
    Image(AssetId, u32, u32),
}

/// Where a picture is in the atlas, and where it belongs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// From the origin to its upper left corner.
    pub left: i32,
    pub top: i32,
    /// Has colours of its own, like an emoji.
    pub is_colored: bool,
}

/// One row of pictures.
struct Shelf {
    y: u32,
    height: u32,
    used: u32,
}

#[derive(Default)]
pub struct Pictures {
    pub atlas: Arc<Atlas>,
    layers: Vec<Vec<Shelf>>,
    spots: HashMap<Key, Option<Spot>>,
    scaler: Option<SwashCache>,
}

/// A picture that has no place yet.
struct Drawing {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    /// One byte per pixel.
    mask: Vec<u8>,
}

impl Pictures {
    /// Starts over if there is no more space. Everything drawn before has to be
    /// drawn again.
    pub fn is_full(&self) -> bool {
        self.layers.len() > MOST_LAYERS
    }

    pub fn clear(&mut self) {
        self.atlas = Arc::default();
        self.layers.clear();
        self.spots.clear();
    }

    pub fn glyph(&mut self, fonts: &mut Fonts, key: CacheKey, effect: Effect) -> Option<Spot> {
        let name = Key::Glyph(key, effect);
        if let Some(spot) = self.spots.get(&name) {
            return *spot;
        }
        let spot = self.draw_glyph(fonts, key, effect);
        self.spots.insert(name, spot);
        spot
    }

    fn draw_glyph(&mut self, fonts: &mut Fonts, key: CacheKey, effect: Effect) -> Option<Spot> {
        let scaler = self.scaler.get_or_insert_with(SwashCache::new);
        if let Effect::Outline(width) = effect {
            let commands = scaler.get_outline_commands_uncached(&mut fonts.system, key)?;
            let drawing = draw_path(&*commands, 1.0, key.x_bin.as_float(), Some(width as f32 / 2.0), true);
            return self.place_mask(drawing, effect);
        }
        let image = scaler.get_image_uncached(&mut fonts.system, key)?;
        let Placement { left, top, width, height } = image.placement;
        if image.content == SwashContent::Color {
            return self.place(width, height, left, -top, true, image.data);
        }
        self.place_mask(Drawing { left, top: -top, width, height, mask: image.data }, effect)
    }

    /// An icon, `size` pixels wide and high.
    pub fn icon(&mut self, path: &Arc<str>, view: f32, size: f32, stroke: Option<f32>, effect: Effect) -> Option<Spot> {
        let quarters = |x: f32| (x * 4.0).round() as u32;
        let key = Key::Icon(
            path.clone(),
            view.to_bits(),
            quarters(size),
            stroke.map(|width| (width * 64.0).round() as u32),
            effect,
        );
        if let Some(spot) = self.spots.get(&key) {
            return *spot;
        }
        let scale = quarters(size) as f32 / 4.0 / view.max(0.01);
        let line = match effect {
            Effect::Outline(width) => Some(width as f32 / 2.0 + stroke.unwrap_or(0.0) * scale),
            _ => stroke.map(|width| width * scale),
        };
        let drawing = draw_path(&**path, scale, 0.0, line, false);
        let spot = self.place_mask(drawing, effect);
        self.spots.insert(key, spot);
        spot
    }

    /// A picture in a new size.
    pub fn image(&mut self, texture: &Texture, width: u32, height: u32) -> Option<Spot> {
        let (width, height) = (width.clamp(1, LAYER / 2), height.clamp(1, LAYER / 2));
        let key = Key::Image(texture.id, width, height);
        if let Some(spot) = self.spots.get(&key) {
            return *spot;
        }
        let spot = self.place(width, height, 0, 0, true, resize(texture, width, height));
        self.spots.insert(key, spot);
        spot
    }

    fn place_mask(&mut self, mut drawing: Drawing, effect: Effect) -> Option<Spot> {
        if let Effect::Blur(quarters) = effect {
            drawing = blurred(&drawing, quarters as f32 / 4.0);
        }
        let Drawing { left, top, width, height, mask } = drawing;
        let pixels = mask.iter().flat_map(|a| [255, 255, 255, *a]).collect();
        self.place(width, height, left, top, false, pixels)
    }

    /// Finds an empty place. Rows of pictures of about the same height leave
    /// little space unused.
    fn place(
        &mut self,
        width: u32,
        height: u32,
        left: i32,
        top: i32,
        is_colored: bool,
        mut pixels: Vec<u8>,
    ) -> Option<Spot> {
        let (w, h) = (width + 2 * MARGIN, height + 2 * MARGIN);
        if width == 0 || height == 0 || w > LAYER || h > LAYER {
            return None;
        }
        let (layer, x, y) = loop {
            let found = self.layers.iter_mut().enumerate().find_map(|(layer, shelves)| {
                let fits =
                    |shelf: &&mut Shelf| shelf.height >= h && shelf.height <= h + h / 3 + 4 && shelf.used + w <= LAYER;
                if let Some(shelf) = shelves.iter_mut().filter(fits).min_by_key(|shelf| shelf.height) {
                    shelf.used += w;
                    return Some((layer, shelf.used - w, shelf.y));
                }
                let y = shelves.last().map_or(0, |shelf| shelf.y + shelf.height);
                let height = h.next_multiple_of(4).min(LAYER - y.min(LAYER));
                (height >= h).then(|| {
                    shelves.push(Shelf { y, height, used: w });
                    (layer, 0, y)
                })
            });
            match found {
                Some(found) => break found,
                None => self.layers.push(Vec::new()),
            }
        };
        let (layer, x, y) = (layer as u32, x + MARGIN, y + MARGIN);
        for [r, g, b, a] in pixels.as_chunks_mut::<4>().0 {
            [r, g, b].into_iter().for_each(|x| *x = (u32::from(*x) * u32::from(*a) / 255) as u8);
        }
        self.atlas.add(Entry { layer, x, y, width, height, pixels });
        Some(Spot { layer, x, y, width, height, left, top, is_colored })
    }
}

/// Fills a path, or draws a line along it.
fn draw_path(path: impl zeno::PathData, scale: f32, offset: f32, line: Option<f32>, is_upwards: bool) -> Drawing {
    let mut mask = Mask::new(path);
    // Letters count upwards, icons downwards.
    mask.transform(Some(zeno::Transform::scale(scale, if is_upwards { -scale } else { scale })));
    mask.offset((offset, 0.0));
    if let Some(width) = line {
        let mut stroke = Stroke::new(width);
        stroke.join(zeno::Join::Round).cap(zeno::Cap::Round).scale(false);
        mask.style(stroke);
    }
    let (mask, place) = mask.render();
    Drawing { left: place.left, top: place.top, width: place.width, height: place.height, mask }
}

/// Three averages in a row come close to the soft curve of a lens.
fn blurred(drawing: &Drawing, radius: f32) -> Drawing {
    let step = (radius / 3.0).ceil().max(1.0) as usize;
    let margin = step * 3;
    let (w, h) = (drawing.width as usize, drawing.height as usize);
    let (width, height) = (w + 2 * margin, h + 2 * margin);
    let mut now = vec![0.0_f32; width * height];
    for y in 0..h {
        for x in 0..w {
            now[(y + margin) * width + x + margin] = f32::from(drawing.mask[y * w + x]);
        }
    }
    let mut average = |count: usize, stride: usize, lines: usize, next: usize| {
        let mut line = vec![0.0; count];
        for start in (0..lines).map(|i| i * next) {
            let at = |i: usize| start + i * stride;
            let mut sum: f32 = (0..step.min(count)).map(|i| now[at(i)]).sum();
            for (i, out) in line.iter_mut().enumerate() {
                sum += if i + step < count { now[at(i + step)] } else { 0.0 };
                *out = sum / (2 * step + 1) as f32;
                sum -= if i >= step { now[at(i - step)] } else { 0.0 };
            }
            (0..count).for_each(|i| now[at(i)] = line[i]);
        }
    };
    for _ in 0..3 {
        average(width, 1, height, width);
        average(height, width, width, 1);
    }
    Drawing {
        left: drawing.left - margin as i32,
        top: drawing.top - margin as i32,
        width: width as u32,
        height: height as u32,
        mask: now.iter().map(|x| x.round().clamp(0.0, 255.0) as u8).collect(),
    }
}

/// Reads the smaller version of a picture that is closest in size.
fn resize(texture: &Texture, width: u32, height: u32) -> Vec<u8> {
    let shrink = (texture.width as f32 / width as f32).min(texture.height as f32 / height as f32).max(1.0);
    let level = (shrink.log2().floor() as usize).min(texture.levels.len() - 1);
    let (w, h) = ((texture.width >> level).max(1), (texture.height >> level).max(1));
    let pixels = &texture.pixels(level)[..];
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let place = |i: u32, count: u32, size: u32| {
                let at = ((i as f32 + 0.5) * size as f32 / count as f32 - 0.5).clamp(0.0, size as f32 - 1.0);
                (at as u32, (at as u32 + 1).min(size - 1), at.fract())
            };
            let ((x0, x1, fx), (y0, y1, fy)) = (place(x, width, w), place(y, height, h));
            let at = |x: u32, y: u32| {
                let start = ((y * w + x) * 4) as usize;
                let a = f32::from(pixels[start + 3]);
                [0, 1, 2, 3].map(|i| if i < 3 { f32::from(pixels[start + i]) * a } else { a })
            };
            let corners = [(at(x0, y0), at(x1, y0)), (at(x0, y1), at(x1, y1))];
            let mixed = [0, 1, 2, 3].map(|i| {
                let [top, bottom] = corners.map(|(a, b)| a[i] + (b[i] - a[i]) * fx);
                top + (bottom - top) * fy
            });
            let a = mixed[3];
            let color = |i: usize| if a > 0.0 { (mixed[i] / a).round() as u8 } else { 0 };
            out.extend([color(0), color(1), color(2), a.round() as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_fill_the_area_they_are_made_for() {
        let mut pictures = Pictures::default();
        let square: Arc<str> = "M6 6 H18 V18 H6 Z".into();
        let spot = pictures.icon(&square, 24.0, 48.0, None, Effect::Plain).unwrap();
        assert_eq!((spot.left, spot.top, spot.width, spot.height), (12, 12, 24, 24));
        let entry = &pictures.atlas.after(0)[0];
        assert!(entry.pixels.iter().all(|x| *x == 255), "all of it is inside");
        // The same again costs nothing.
        assert_eq!(pictures.icon(&square, 24.0, 48.0, None, Effect::Plain), Some(spot));
        assert_eq!(pictures.atlas.after(0).len(), 1);
        let line = pictures.icon(&square, 24.0, 48.0, Some(2.0), Effect::Plain).unwrap();
        assert_eq!((line.left, line.width), (10, 28), "half of the line is outside");
    }

    #[test]
    fn soft_edges_keep_the_amount_of_light() {
        let mask = vec![200; 100];
        let sharp = Drawing { left: 0, top: 0, width: 10, height: 10, mask };
        let soft = blurred(&sharp, 6.0);
        assert_eq!((soft.left, soft.width), (-6, 22));
        let sum = |drawing: &Drawing| drawing.mask.iter().map(|x| u32::from(*x)).sum::<u32>() as f32;
        assert!((sum(&soft) / sum(&sharp) - 1.0).abs() < 0.03, "{}", sum(&soft) / sum(&sharp));
        let middle = soft.mask[11 * 22 + 11];
        assert!(middle < 200 && middle > soft.mask[11 * 22 + 2], "{middle}");
    }

    #[test]
    fn pictures_never_overlap() {
        let mut pictures = Pictures::default();
        for i in 0..400_u32 {
            let (width, height) = (5 + i * 37 % 190, 4 + i * 53 % 120);
            pictures.place(width, height, 0, 0, false, vec![0; (width * height * 4) as usize]).unwrap();
        }
        let entries = pictures.atlas.after(0);
        for (i, a) in entries.iter().enumerate() {
            assert!(a.x + a.width <= LAYER && a.y + a.height <= LAYER);
            for b in &entries[..i] {
                let apart = a.x + a.width < b.x || b.x + b.width < a.x || a.y + a.height < b.y || b.y + b.height < a.y;
                assert!(a.layer != b.layer || apart, "{a:?}\n{b:?}");
            }
        }
        assert!(pictures.layers.len() <= 2, "{} layers", pictures.layers.len());
    }
}
