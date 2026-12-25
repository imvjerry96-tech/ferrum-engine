//! Turns boxes with looks into rectangles for the graphics card.

use cosmic_text::Color;
use ferrum_asset::{
    Texture,
    widget::{Align, Content, Fitting},
};
use ferrum_core::{Vec2, Vec4, vec2, vec4};

use crate::{
    draw::{BOX, PICTURE, Quad, SHADOW},
    fonts::Fonts,
    input::Hand,
    layout::Rect,
    look::{Drawn, Soft},
    pictures::{Effect, Pictures, Spot},
    ui::{Item, Open},
};

/// From units to pixels: moves, turns and scales at once.
#[derive(Clone, Copy, Debug)]
struct Frame {
    /// The first axis on the screen. The second one stands upright on it.
    axis: Vec2,
    origin: Vec2,
    opacity: f32,
    color: Vec4,
    clip: Rect,
    clip_radius: f32,
}

impl Frame {
    fn screen(scale: f32, size: Vec2) -> Self {
        Self {
            axis: vec2(scale, 0.0),
            origin: Vec2::ZERO,
            opacity: 1.0,
            color: Vec4::ONE,
            clip: Rect { min: Vec2::ZERO, max: size },
            clip_radius: 0.0,
        }
    }

    fn direction(&self, v: Vec2) -> Vec2 {
        self.axis.rotate(v)
    }

    fn point(&self, p: Vec2) -> Vec2 {
        self.origin + self.direction(p)
    }

    fn scale(&self) -> f32 {
        self.axis.length()
    }

    /// The corners of a box, put back into an upright rectangle.
    fn around(&self, rect: Rect) -> Rect {
        let corners = [rect.min, vec2(rect.max.x, rect.min.y), rect.max, vec2(rect.min.x, rect.max.y)];
        let corners = corners.map(|corner| self.point(corner));
        let (first, rest) = (corners[0], &corners[1..]);
        Rect {
            min: rest.iter().fold(first, |min, corner| min.min(*corner)),
            max: rest.iter().fold(first, |max, corner| max.max(*corner)),
        }
    }

    /// For everything that belongs to a box.
    fn within(&self, look: &Drawn, rect: Rect) -> Self {
        let center = rect.center();
        let turn = Vec2::from_angle(look.turn.to_radians()) * look.scale;
        let axis = self.axis.rotate(turn);
        let middle = self.point(center + look.offset);
        Self {
            axis,
            origin: middle - axis.rotate(center),
            opacity: self.opacity * look.opacity,
            color: look.color.unwrap_or(self.color),
            ..*self
        }
    }
}

pub(crate) struct Painter<'a> {
    open: &'a mut Open,
    scale: f32,
    size: Vec2,
    fonts: &'a mut Fonts,
    pictures: &'a mut Pictures,
    hand: &'a Hand,
    quads: &'a mut Vec<Quad>,
}

impl<'a> Painter<'a> {
    pub fn new(
        open: &'a mut Open,
        scale: f32,
        size: Vec2,
        fonts: &'a mut Fonts,
        pictures: &'a mut Pictures,
        hand: &'a Hand,
        quads: &'a mut Vec<Quad>,
    ) -> Self {
        Self { open, scale, size, fonts, pictures, hand, quads }
    }

    /// Works out where all boxes are on the screen, for the mouse.
    pub fn find_places(open: &mut Open, scale: f32) {
        // Those around a box come before it.
        let everything = Vec2::splat(f32::MAX);
        let mut frames: Vec<Frame> = Vec::with_capacity(open.items.len());
        for i in 0..open.items.len() {
            let outer = match open.items[i].parent {
                Some(parent) => frames[parent],
                None => Frame { clip: Rect { min: -everything, max: everything }, ..Frame::screen(scale, everything) },
            };
            let (item, slab) = (&mut open.items[i], &open.slabs[i]);
            // Not with its own look: something that jumps away when it is
            // touched could never be touched.
            item.hit = outer.around(slab.rect).both(&outer.clip);
            let mut inner = outer.within(&item.look, slab.rect);
            if slab.scrolls {
                inner.clip = inner.around(slab.rect).both(&outer.clip);
            }
            frames.push(inner);
        }
    }

    pub fn run(mut self) {
        if !self.open.items.is_empty() {
            self.paint(0, Frame::screen(self.scale, self.size));
        }
    }

    fn paint(&mut self, i: usize, outer: Frame) {
        let (item, slab) = (self.open.items[i].clone(), &self.open.slabs[i]);
        let (rect, padding, children) = (slab.rect, slab.padding, slab.children.clone());
        let (scrolls, scroll, content, align) = (slab.scrolls, slab.scroll, slab.content, slab.align);
        let look = item.look;
        let mut frame = outer.within(&look, rect);
        if frame.opacity < 0.002 || frame.scale() < 1e-3 {
            return;
        }
        self.background(&look, rect, &frame);
        let inner = rect.inside(padding);
        match &item.content {
            Content::None => {}
            Content::Text(_) => self.text(&item, inner, align, &frame),
            Content::Icon { path, view, stroke } => {
                let pixels = item.size * self.scale;
                let corner = inner.center() - Vec2::splat(item.size * 0.5);
                for (effect, color, offset) in self.passes(&look, &frame) {
                    let Some(spot) = self.pictures.icon(path, *view, pixels, *stroke, effect) else { continue };
                    let color = color.unwrap_or(frame.color * frame.opacity);
                    self.spot(&spot, corner + offset, Vec2::ZERO, color, &frame);
                }
            }
            Content::Image(texture, fitting) => self.image(texture, *fitting, inner, &look, &frame),
        }
        let node = self.open.widget.as_ref().map(|widget| &widget.nodes[item.node]);
        if node.is_some_and(|node| node.clip) {
            let edge = frame.around(rect);
            frame.clip = edge.both(&frame.clip);
            // Round corners only count where nothing else has been cut off.
            frame.clip_radius = if frame.clip == edge { look.radius.max_element() * frame.scale() } else { 0.0 };
        }
        for child in children {
            self.paint(child, frame);
        }
        if scrolls && content > inner.size().y + 0.5 {
            let share = inner.size().y / content;
            let height = (inner.size().y * share).max(24.0);
            let at = inner.min.y + (inner.size().y - height) * scroll / (content - inner.size().y);
            let bar = Rect::new(vec2(rect.max.x - 8.0, at), vec2(4.0, height));
            let color = frame.color * 0.35;
            self.background(&Drawn { background: [color; 2], radius: Vec4::splat(2.0), ..look.plain() }, bar, &frame);
        }
    }

    fn quad(&mut self, frame: &Frame, quad: Quad) {
        let clip = frame.clip;
        self.quads.push(Quad {
            clip: [clip.min.x, clip.min.y, clip.max.x, clip.max.y],
            clip_radius: frame.clip_radius,
            ..quad
        });
    }

    fn background(&mut self, look: &Drawn, rect: Rect, frame: &Frame) {
        let scale = frame.scale();
        let turn = frame.axis / scale;
        let half = rect.size() * 0.5 * scale;
        let radius = (look.radius * scale).min(Vec4::splat(half.min_element()));
        let center = frame.point(rect.center());
        let Soft { blur, color, offset, spread } = look.shadow;
        if color.w > 0.0 {
            self.quad(
                frame,
                Quad {
                    center: (center + frame.direction(offset)).to_array(),
                    extent: (half + spread * scale).max(Vec2::ZERO).to_array(),
                    turn: turn.to_array(),
                    radius: (radius + spread * scale).max(Vec4::ZERO).to_array(),
                    color: (color * frame.opacity).to_array(),
                    hole: [-offset.x * scale, -offset.y * scale, half.x, half.y],
                    blur: (blur * scale).max(0.5),
                    kind: SHADOW,
                    ..Quad::default()
                },
            );
        }
        let [from, to] = look.background;
        let border = if look.border_color.w > 0.0 { look.border * scale } else { 0.0 };
        if from.w > 0.0 || to.w > 0.0 || border > 0.0 || look.blur > 0.0 {
            let direction = Vec2::from_angle(look.angle.to_radians());
            let reach = (direction.abs() * half).element_sum().max(1e-3);
            self.quad(
                frame,
                Quad {
                    center: center.to_array(),
                    extent: half.to_array(),
                    turn: turn.to_array(),
                    slope: (direction / reach).to_array(),
                    radius: radius.to_array(),
                    color: (from * frame.opacity).to_array(),
                    color_end: (to * frame.opacity).to_array(),
                    border_color: (look.border_color * frame.opacity).to_array(),
                    border,
                    backdrop: look.blur * frame.opacity,
                    kind: BOX,
                    ..Quad::default()
                },
            );
        }
    }

    /// Letters and icons are drawn up to three times: glow, outline and
    /// themselves. A pass has a colour of its own unless it is the last.
    fn passes(&self, look: &Drawn, frame: &Frame) -> Vec<(Effect, Option<Vec4>, Vec2)> {
        let quarters = |units: f32| (units * self.scale * 4.0).round().max(1.0) as u32;
        let mut passes = Vec::new();
        if look.glow.color.w > 0.0 {
            let effect = Effect::Blur(quarters(look.glow.blur));
            passes.push((effect, Some(look.glow.color * frame.opacity), look.glow.offset));
        }
        if look.outline > 0.0 && look.outline_color.w > 0.0 {
            // Half of the line is hidden behind the letter.
            let effect = Effect::Outline(quarters(look.outline));
            passes.push((effect, Some(look.outline_color * frame.opacity), Vec2::ZERO));
        }
        passes.push((Effect::Plain, None, Vec2::ZERO));
        passes
    }

    /// Draws something from the atlas. `corner` is its origin in units, `shift`
    /// is the way from there in pixels, before the box is scaled.
    fn spot(&mut self, spot: &Spot, corner: Vec2, shift: Vec2, color: Vec4, frame: &Frame) {
        let size = vec2(spot.width as f32, spot.height as f32);
        let from = shift + vec2(spot.left as f32, spot.top as f32);
        let (scale, turn) = (frame.scale(), frame.axis / frame.scale());
        let center = frame.point(corner + (from + size * 0.5) / self.scale);
        let half = size * 0.5 * scale / self.scale;
        let min = center - half;
        // On whole pixels, small pictures are as sharp as they can be.
        let center = if self.is_plain(frame) { min.round() + half } else { center };
        self.picture(spot, center, half, turn, [0.0, 0.0, size.x, size.y], Vec4::ZERO, color, frame);
    }

    fn is_plain(&self, frame: &Frame) -> bool {
        (frame.axis - vec2(self.scale, 0.0)).abs().max_element() < 1e-3
    }

    #[allow(clippy::too_many_arguments)]
    fn picture(
        &mut self,
        spot: &Spot,
        center: Vec2,
        half: Vec2,
        turn: Vec2,
        part: [f32; 4],
        radius: Vec4,
        color: Vec4,
        frame: &Frame,
    ) {
        let (x, y) = (spot.x as f32, spot.y as f32);
        self.quad(
            frame,
            Quad {
                center: center.to_array(),
                extent: half.to_array(),
                turn: turn.to_array(),
                radius: radius.to_array(),
                color: (if spot.is_colored { Vec4::splat(color.w) } else { color }).to_array(),
                source: [x + part[0], y + part[1], x + part[2], y + part[3]],
                kind: PICTURE,
                layer: spot.layer,
                ..Quad::default()
            },
        );
    }

    fn text(&mut self, item: &Item, inner: Rect, align: Align, frame: &Frame) {
        let Some(mut block) = self.open.states.get_mut(&item.key).and_then(|state| state.block.take()) else { return };
        let height = block.measure(self.fonts, inner.size().x * self.scale).y / self.scale;
        block.arrange(self.fonts, inner.size().x * self.scale);
        let inner = Rect { min: inner.min + vec2(0.0, above(align, inner.size().y - height)), ..inner };
        let origin = frame.point(inner.min);
        let is_plain = self.is_plain(frame);
        for (effect, color, offset) in self.passes(&item.look, frame) {
            for run in block.buffer.layout_runs() {
                for glyph in run.glyphs {
                    let color = color.unwrap_or_else(|| {
                        let own = glyph.color_opt.map_or(frame.color, premultiplied);
                        own * frame.opacity * if item.is_hint { 0.45 } else { 1.0 }
                    });
                    if is_plain {
                        // Letters are drawn for the exact place between pixels.
                        let place = origin + offset * self.scale + vec2(0.0, run.line_y);
                        let glyph = glyph.physical((place.x, place.y.round()), 1.0);
                        let Some(spot) = self.pictures.glyph(self.fonts, glyph.cache_key, effect) else { continue };
                        let half = vec2(spot.width as f32, spot.height as f32) * 0.5;
                        let min = vec2((glyph.x + spot.left) as f32, (glyph.y + spot.top) as f32);
                        let part = [0.0, 0.0, half.x * 2.0, half.y * 2.0];
                        self.picture(&spot, min + half, half, Vec2::X, part, Vec4::ZERO, color, frame);
                    } else {
                        let glyph = glyph.physical((0.0, run.line_y.round()), 1.0);
                        let Some(spot) = self.pictures.glyph(self.fonts, glyph.cache_key, effect) else { continue };
                        let shift = vec2(glyph.x as f32, glyph.y as f32);
                        self.spot(&spot, inner.min + offset, shift, color, frame);
                    }
                }
            }
        }
        if item.input.is_some() && self.hand.typing == item.input.map(|input| (self.open.id, input)) {
            let text = if item.is_hint { String::new() } else { block.text() };
            let end = self.hand.caret_in(&text);
            let (from, _) = block.caret(end - self.hand.marked.len().min(end));
            let (to, height) = block.caret(end);
            let plain = Drawn { background: [frame.color; 2], ..item.look.plain() };
            let mut lines = Vec::new();
            if self.hand.time.fract() < 0.5 {
                lines.push((to, vec2(2.0, height / self.scale)));
            }
            if to.x > from.x {
                // What is not finished yet has a line below it.
                lines.push((from + vec2(0.0, height * 0.95), vec2((to.x - from.x) / self.scale, 1.5)));
            }
            for (place, size) in lines {
                let place = if item.is_hint { Vec2::ZERO } else { place / self.scale };
                self.background(&plain, Rect::new(inner.min + place, size), frame);
            }
        }
        if let Some(state) = self.open.states.get_mut(&item.key) {
            state.block = Some(block);
        }
    }

    fn image(&mut self, texture: &Texture, fitting: Fitting, inner: Rect, look: &Drawn, frame: &Frame) {
        let natural = vec2(texture.width as f32, texture.height as f32);
        let space = inner.size();
        let shares = space / natural;
        let size = match fitting {
            Fitting::Contain => natural * shares.min_element(),
            Fitting::Cover => natural * shares.max_element(),
            Fitting::Stretch => space,
        };
        let pixels = (size * self.scale).round().max(Vec2::ONE);
        let Some(spot) = self.pictures.image(texture, pixels.x as u32, pixels.y as u32) else { return };
        // What is larger than the box is left out on both sides.
        let shown = size.min(space);
        let full = vec2(spot.width as f32, spot.height as f32);
        let part = shown / size.max(Vec2::splat(1e-3)) * full;
        let from = (full - part) * 0.5;
        let half = shown * 0.5 * frame.scale();
        let radius = (look.radius * frame.scale()).min(Vec4::splat(half.min_element()));
        let part = [from.x, from.y, from.x + part.x, from.y + part.y];
        let turn = frame.axis / frame.scale();
        self.picture(&spot, frame.point(inner.center()), half, turn, part, radius, Vec4::splat(frame.opacity), frame);
    }
}

/// How much of the space that is left over goes above a text.
pub(crate) fn above(align: Align, left: f32) -> f32 {
    match align {
        Align::Start | Align::Stretch => 0.0,
        Align::Center => left * 0.5,
        Align::End => left,
    }
}

fn premultiplied(color: Color) -> Vec4 {
    let [r, g, b, a] = color.as_rgba().map(|x| f32::from(x) / 255.0);
    vec4(r * a, g * a, b * a, a)
}

impl Drawn {
    /// Nothing but where it is.
    fn plain(&self) -> Self {
        Self { opacity: 1.0, scale: 1.0, ..Self::default() }
    }
}
