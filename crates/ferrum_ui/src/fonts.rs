//! Fonts, and texts that are laid out in lines.

use std::{collections::HashMap, sync::Arc};

use cosmic_text::{Align, Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, Style, Weight, Wrap, fontdb};
use ferrum_asset::{
    AssetId, Assets,
    widget::{Letters, Span, TextAlign},
};
use ferrum_core::{Vec2, vec2};

/// Adwaita Sans, which is Inter with a few other letters, under the SIL Open
/// Font License. See fonts/LICENSE.
/// The font of the engine: Adwaita Sans, which can be as bold as one likes.
pub const DEFAULT: &[u8] = include_bytes!("../fonts/AdwaitaSans.ttf");

pub struct Fonts {
    pub system: FontSystem,
    faces: HashMap<String, Face>,
    default: Face,
}

#[derive(Clone)]
struct Face {
    file: Option<AssetId>,
    family: String,
    weight: u16,
    is_italic: bool,
}

/// A part of a text with one look.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub text: String,
    pub span: Option<Span>,
}

/// What a block of text was made from.
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub parts: Vec<Part>,
    pub letters: Letters,
    /// Height of the letters in pixels.
    pub pixels: f32,
}

/// A text in lines, measured in pixels.
pub struct Block {
    pub words: Words,
    pub buffer: Buffer,
    /// What came out for a width.
    sizes: Vec<(u32, Vec2)>,
    width: Option<f32>,
}

impl Default for Fonts {
    fn default() -> Self {
        let mut db = fontdb::Database::new();
        let default = add(&mut db, Arc::new(DEFAULT), None).expect("the font of the engine is fine");
        let system = FontSystem::new_with_locale_and_db("en".to_owned(), db);
        Self { system, faces: HashMap::new(), default }
    }
}

fn add(
    db: &mut fontdb::Database,
    data: Arc<dyn AsRef<[u8]> + Send + Sync>,
    file: Option<AssetId>,
) -> Result<Face, String> {
    let ids = db.load_font_source(fontdb::Source::Binary(data));
    let id = ids.first().ok_or("this font is damaged")?;
    let info = db.face(*id).ok_or("this font is damaged")?;
    let family = info.families.first().map(|(name, _)| name.clone()).ok_or("this font has no name")?;
    Ok(Face { file, family, weight: info.weight.0, is_italic: info.style != fontdb::Style::Normal })
}

impl Fonts {
    /// The font from a file. Loads it if it is new or has changed.
    fn face(&mut self, assets: &Assets, name: &str) -> Face {
        if name.is_empty() {
            return self.default.clone();
        }
        // Mistakes were reported when the widget was loaded.
        let Ok(font) = assets.font(name) else { return self.default.clone() };
        if let Some(face) = self.faces.get(name).filter(|face| face.file == Some(font.id)) {
            return face.clone();
        }
        let face = add(self.system.db_mut(), font.data.clone(), Some(font.id)).unwrap_or_else(|error| {
            ferrum_core::warn!("{name}: {error}");
            Face { file: Some(font.id), ..self.default.clone() }
        });
        self.faces.insert(name.to_owned(), face.clone());
        face
    }

    pub fn block(&mut self, assets: &Assets, words: Words) -> Block {
        let letters = &words.letters;
        let metrics = Metrics::new(words.pixels.max(1.0), (words.pixels * letters.line_height).max(1.0));
        let mut buffer = Buffer::new_empty(metrics);
        buffer.set_wrap(if letters.wrap { Wrap::WordOrGlyph } else { Wrap::None });
        let faces: Vec<Face> = words
            .parts
            .iter()
            .map(|part| {
                let other = part.span.as_ref().and_then(|span| span.font.as_deref());
                self.face(assets, other.unwrap_or(&letters.font))
            })
            .collect();
        let look = |face: &'_ Face, span: &Option<Span>| -> (Weight, Style, Option<Color>) {
            let empty = Span::default();
            let span = span.as_ref().unwrap_or(&empty);
            let weight = span.weight.or(letters.weight).unwrap_or(face.weight);
            let is_italic = span.italic.unwrap_or(letters.italic) || face.is_italic;
            let color = span.color.map(|paint| {
                let [r, g, b, a] = paint.0.map(|x| (x * 255.0).round() as u8);
                Color::rgba(r, g, b, a)
            });
            (Weight(weight), if is_italic { Style::Italic } else { Style::Normal }, color)
        };
        let spans: Vec<(&str, Attrs)> = words
            .parts
            .iter()
            .zip(&faces)
            .map(|(part, face)| {
                let (weight, style, color) = look(face, &part.span);
                let mut attrs = Attrs::new()
                    .family(Family::Name(&face.family))
                    .weight(weight)
                    .style(style)
                    .letter_spacing(letters.spacing);
                attrs.color_opt = color;
                (part.text.as_str(), attrs)
            })
            .collect();
        let align = match letters.align {
            TextAlign::Left => Align::Left,
            TextAlign::Center => Align::Center,
            TextAlign::Right => Align::Right,
        };
        buffer.set_rich_text(spans, &Attrs::new(), Shaping::Advanced, Some(align));
        Block { words, buffer, sizes: Vec::new(), width: None }
    }
}

impl Block {
    pub fn text(&self) -> String {
        self.words.parts.iter().map(|part| part.text.as_str()).collect()
    }

    /// Where the letter at a byte of the text starts, and how high its line is.
    pub fn caret(&self, at: usize) -> (Vec2, f32) {
        let mut found = (Vec2::ZERO, self.buffer.metrics().line_height);
        for run in self.buffer.layout_runs() {
            let next = run.glyphs.iter().find(|glyph| glyph.start >= at);
            let end = run.glyphs.last().map_or(0.0, |glyph| glyph.x + glyph.w);
            found = (vec2(next.map_or(end, |glyph| glyph.x), run.line_top), run.line_height);
            if next.is_some() {
                break;
            }
        }
        found
    }

    /// How much space the text needs if it may be so wide, in pixels.
    pub fn measure(&mut self, fonts: &mut Fonts, width: f32) -> Vec2 {
        let key = width.max(0.0).ceil().min(1e6) as u32;
        if let Some((_, size)) = self.sizes.iter().find(|(known, _)| *known == key) {
            return *size;
        }
        self.arrange(fonts, key as f32);
        let mut size = Vec2::ZERO;
        for run in self.buffer.layout_runs() {
            size = vec2(size.x.max(run.line_w), run.line_top + run.line_height);
        }
        // An empty text is as high as one line.
        size.y = size.y.max(self.buffer.metrics().line_height);
        if self.sizes.len() > 8 {
            self.sizes.clear();
        }
        self.sizes.push((key, size));
        size
    }

    /// Breaks the lines for a width in pixels.
    pub fn arrange(&mut self, fonts: &mut Fonts, width: f32) {
        // Rounding must not push the last word into the next line.
        let width = Some(width.ceil() + 0.5);
        if self.width != width {
            self.width = width;
            self.buffer.set_size(width, None);
        }
        self.buffer.shape_until_scroll(&mut fonts.system, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letters() -> Letters {
        Letters {
            font: String::new(),
            weight: None,
            italic: false,
            align: TextAlign::Left,
            line_height: 1.25,
            spacing: 0.0,
            wrap: true,
        }
    }

    fn block(fonts: &mut Fonts, text: &str) -> Block {
        let words = Words { parts: vec![Part { text: text.to_owned(), span: None }], letters: letters(), pixels: 20.0 };
        fonts.block(&Assets::default(), words)
    }

    #[test]
    fn every_vietnamese_letter_has_a_picture() {
        let mut fonts = Fonts::default();
        let all = "aàảãáạăằẳẵắặâầẩẫấậbcdđeèẻẽéẹêềểễếệghiìỉĩíịklmnoòỏõóọôồổỗốộơờởỡớợpqrstuùủũúụưừửữứựvxyỳỷỹýỵ";
        let text = format!("{all}{}", all.to_uppercase());
        let mut block = block(&mut fonts, &text);
        block.measure(&mut fonts, 1e5);
        let glyphs: Vec<u16> =
            block.buffer.layout_runs().flat_map(|run| run.glyphs.iter().map(|glyph| glyph.glyph_id)).collect();
        assert_eq!(glyphs.len(), text.chars().count(), "one for each letter");
        assert!(glyphs.iter().all(|glyph| *glyph != 0), "0 stands for a missing letter");
    }

    #[test]
    fn letters_and_accents_that_come_apart_are_joined() {
        // Some keyboards send the accents on their own.
        let (mut fonts, joined, apart) = (Fonts::default(), "Tiếng Việt", "Tie\u{302}\u{301}ng Vie\u{323}\u{302}t");
        let mut width = |text: &str| block(&mut fonts, text).measure(&mut Fonts::default(), 1e5).x;
        assert!((width(joined) - width(apart)).abs() < 0.5);
    }

    #[test]
    fn long_texts_are_broken_into_lines() {
        let mut fonts = Fonts::default();
        let mut text = block(&mut fonts, "The lamplighter walks from lamp to lamp");
        let one = text.measure(&mut fonts, 1e5);
        assert_eq!(one.y, 25.0);
        let three = text.measure(&mut fonts, one.x * 0.45);
        assert_eq!(three.y, 75.0);
        assert!(three.x <= one.x * 0.45 + 1.0);
        assert_eq!(text.measure(&mut fonts, one.x), one, "just wide enough is enough");
        assert_eq!(block(&mut fonts, "").measure(&mut fonts, 100.0), vec2(0.0, 25.0));
    }
}
