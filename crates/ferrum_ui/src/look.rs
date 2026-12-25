//! Looks as plain numbers, which can be mixed.

use ferrum_asset::widget::{Fill, Look, Paint, Shadow, Travel};
use ferrum_core::{Vec2, Vec4, vec2, vec4};

/// How a box looks right now. Colours are multiplied with their opacity, so
/// that mixing with nothing does not make them darker.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drawn {
    pub background: [Vec4; 2],
    pub angle: f32,
    pub border: f32,
    pub border_color: Vec4,
    pub radius: Vec4,
    pub shadow: Soft,
    pub blur: f32,
    /// None to take over that of the box around it.
    pub color: Option<Vec4>,
    pub outline: f32,
    pub outline_color: Vec4,
    pub glow: Soft,
    pub opacity: f32,
    pub scale: f32,
    pub turn: f32,
    pub offset: Vec2,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Soft {
    pub blur: f32,
    pub color: Vec4,
    pub offset: Vec2,
    pub spread: f32,
}

pub fn premultiplied(paint: Paint) -> Vec4 {
    let [r, g, b, a] = paint.0;
    vec4(r * a, g * a, b * a, a)
}

impl From<Shadow> for Soft {
    fn from(shadow: Shadow) -> Self {
        let Shadow { blur, color, offset, spread } = shadow;
        Self { blur, color: premultiplied(color), offset: vec2(offset.0, offset.1), spread }
    }
}

impl Soft {
    fn mix(self, other: Self, t: f32) -> Self {
        // Something without colour takes on the shape of the other at once.
        let (a, b) = (if self.color.w == 0.0 { other } else { self }, if other.color.w == 0.0 { self } else { other });
        Self {
            blur: mix(a.blur, b.blur, t),
            color: self.color.lerp(other.color, t),
            offset: a.offset.lerp(b.offset, t),
            spread: mix(a.spread, b.spread, t),
        }
    }
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Drawn {
    /// `amount` works out formulas.
    pub fn new(look: &Look, amount: &mut impl FnMut(&ferrum_asset::widget::Amount) -> f32) -> Self {
        let Fill { from, to, angle } = look.background.unwrap_or_default();
        let (border, border_color) = look.border.unwrap_or_default();
        let (outline, outline_color) = look.outline.unwrap_or_default();
        let mut number = |x: &Option<_>, default: f32| x.as_ref().map_or(default, &mut *amount);
        let (opacity, scale, turn) = (number(&look.opacity, 1.0), number(&look.scale, 1.0), number(&look.turn, 0.0));
        let offset = look.offset.as_ref().map_or(Vec2::ZERO, |(x, y)| vec2(amount(x), amount(y)));
        Self {
            background: [premultiplied(from), premultiplied(to)],
            angle,
            border,
            border_color: premultiplied(border_color),
            radius: Vec4::from_array(look.radius.unwrap_or_default().0),
            shadow: look.shadow.map(Soft::from).unwrap_or_default(),
            blur: look.blur.unwrap_or(0.0),
            color: look.color.map(premultiplied),
            outline,
            outline_color: premultiplied(outline_color),
            glow: look.glow.map(Soft::from).unwrap_or_default(),
            opacity: opacity.clamp(0.0, 1.0),
            scale,
            turn,
            offset,
        }
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
        Self {
            background: [0, 1].map(|i| self.background[i].lerp(other.background[i], t)),
            angle: mix(self.angle, other.angle, t),
            border: mix(self.border, other.border, t),
            border_color: self.border_color.lerp(other.border_color, t),
            radius: self.radius.lerp(other.radius, t),
            shadow: self.shadow.mix(other.shadow, t),
            blur: mix(self.blur, other.blur, t),
            color: match (self.color, other.color) {
                (Some(a), Some(b)) => Some(a.lerp(b, t)),
                (_, color) => color,
            },
            outline: mix(self.outline, other.outline, t),
            outline_color: self.outline_color.lerp(other.outline_color, t),
            glow: self.glow.mix(other.glow, t),
            opacity: mix(self.opacity, other.opacity, t),
            scale: mix(self.scale, other.scale, t),
            turn: mix(self.turn, other.turn, t),
            offset: self.offset.lerp(other.offset, t),
        }
    }

    /// On its way in or out. `there` is 1 once it has arrived.
    pub fn travelling(mut self, travel: &Travel, there: f32) -> Self {
        let left = 1.0 - travel.curve.at(there);
        // A curve that goes too far must not make anything more than opaque.
        self.opacity *= mix(1.0, travel.opacity, left.clamp(0.0, 1.0));
        self.scale *= mix(1.0, travel.scale, left);
        self.turn += travel.turn * left;
        self.offset += vec2(travel.offset.0, travel.offset.1) * left;
        self
    }
}

#[cfg(test)]
mod tests {
    use ferrum_asset::widget::Curve;

    use super::*;

    #[test]
    fn colours_fade_in_without_getting_dark() {
        let look = |background: Option<Fill>| {
            Drawn::new(&Look { background, ..Look::default() }, &mut |_| unreachable!("there are no formulas"))
        };
        let gold = Paint([1.0, 0.8, 0.2, 0.5]);
        let half = look(None).mix(look(Some(Fill { from: gold, to: gold, angle: 90.0 })), 0.5).background[0];
        assert!((half / half.w - vec4(1.0, 0.8, 0.2, 1.0)).length() < 1e-5 && half.w == 0.25, "{half}");
    }

    #[test]
    fn boxes_travel_from_where_they_start_to_their_place() {
        let travel = Travel { offset: (0.0, 40.0), scale: 0.5, curve: Curve::Linear, ..Travel::default() };
        let look = Drawn { opacity: 0.8, scale: 1.0, ..Drawn::default() };
        let start = look.travelling(&travel, 0.0);
        assert_eq!((start.opacity, start.scale, start.offset), (0.0, 0.5, vec2(0.0, 40.0)));
        let half = look.travelling(&travel, 0.5);
        assert_eq!((half.opacity, half.scale, half.offset), (0.4, 0.75, vec2(0.0, 20.0)));
        assert_eq!(look.travelling(&travel, 1.0), look);
    }
}
