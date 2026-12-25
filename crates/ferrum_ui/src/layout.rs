//! Gives every box its size and place.
//!
//! First every box is asked how much space it would like to have, from the
//! inside out. Then every box shares out the space that it got, from the
//! outside in.

use ferrum_asset::widget::{Align, Justify, Layout, Sides};
use ferrum_core::{Vec2, vec2};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub min: Vec2,
    pub max: Vec2,
}

impl Rect {
    pub fn new(min: Vec2, size: Vec2) -> Self {
        Self { min, max: min + size }
    }

    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }

    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    pub fn contains(&self, point: Vec2) -> bool {
        point.cmpge(self.min).all() && point.cmplt(self.max).all()
    }

    pub fn inside(&self, sides: Sides) -> Self {
        let min = self.min + vec2(sides.left, sides.top);
        Self { min, max: (self.max - vec2(sides.right, sides.bottom)).max(min) }
    }

    pub fn both(&self, other: &Self) -> Self {
        let min = self.min.max(other.min);
        Self { min, max: self.max.min(other.max).max(min) }
    }
}

/// An extent with its formula worked out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Length {
    #[default]
    Fit,
    Fill(f32),
    Units(f32),
    Part(f32),
}

/// What counts for the layout.
#[derive(Clone, Debug, Default)]
pub struct Slab {
    pub layout: Layout,
    pub lengths: [Length; 2],
    pub limits: [(f32, f32); 2],
    pub padding: Sides,
    pub gap: f32,
    pub align: Align,
    pub justify: Justify,
    pub at: Vec2,
    /// How far the player has moved through it.
    pub scroll: f32,
    pub scrolls: bool,
    pub children: Vec<usize>,
    pub rect: Rect,
    /// Height of everything inside.
    pub content: f32,
}

/// Everything that is laid out together. The first contains the others.
pub struct Tree<'a> {
    pub slabs: &'a mut [Slab],
    /// How much space the content of a box needs if it may be so wide.
    pub measure: &'a mut dyn FnMut(usize, f32) -> Vec2,
}

impl Tree<'_> {
    /// Gives a box the size that it asks for, at its place in a larger one.
    pub fn place(&mut self, i: usize, space: Rect) {
        let size = self.size_in(i, space.size(), [true, true], [false, false]);
        let at = self.slabs[i].at;
        self.arrange(i, Rect::new(space.min + (space.size() - size) * at, size));
    }

    /// Puts a box at a point, which is where `at` says inside the box.
    pub fn pin(&mut self, i: usize, point: Vec2) {
        let size = self.size_in(i, Vec2::splat(4000.0), [false, false], [false, false]);
        let at = self.slabs[i].at;
        self.arrange(i, Rect::new(point - size * at, size));
    }

    pub fn arrange(&mut self, i: usize, rect: Rect) {
        self.slabs[i].rect = rect;
        let slab = &self.slabs[i];
        let mut inner = rect.inside(slab.padding);
        let (layout, gap, align, justify) = (slab.layout, slab.gap, slab.align, slab.justify);
        let children = std::mem::take(&mut self.slabs[i].children);
        if self.slabs[i].scrolls {
            // Its content may be as high as it likes.
            let height = self.inner_size(i, &children, vec2(inner.size().x, f32::INFINITY)).y;
            let slab = &mut self.slabs[i];
            slab.content = height;
            slab.scroll = slab.scroll.clamp(0.0, (height - inner.size().y).max(0.0));
            inner = Rect::new(inner.min - vec2(0.0, slab.scroll), vec2(inner.size().x, height.max(inner.size().y)));
        }
        let space = inner.size();
        match layout {
            Layout::Stack => {
                children.iter().for_each(|child| self.place(*child, inner));
            }
            Layout::Row | Layout::Column => {
                let along = usize::from(layout == Layout::Column);
                let stretch = [align == Align::Stretch && along == 1, align == Align::Stretch && along == 0];
                let sizes = self.shared_out(&children, along, space, gap, stretch);
                let used =
                    sizes.iter().map(|size| size[along]).sum::<f32>() + gap * children.len().saturating_sub(1) as f32;
                let left = space[along] - used;
                let (mut at, between) = match justify {
                    Justify::Start => (0.0, 0.0),
                    Justify::Center => (left * 0.5, 0.0),
                    Justify::End => (left, 0.0),
                    Justify::Between if children.len() > 1 => (0.0, left.max(0.0) / (children.len() - 1) as f32),
                    Justify::Between => (left * 0.5, 0.0),
                };
                for (&child, size) in children.iter().zip(sizes) {
                    let across = space[1 - along] - size[1 - along];
                    let mut place = Vec2::ZERO;
                    place[along] = at;
                    place[1 - along] = match align {
                        Align::Start | Align::Stretch => 0.0,
                        Align::Center => across * 0.5,
                        Align::End => across,
                    };
                    self.arrange(child, Rect::new(inner.min + place, size));
                    at += size[along] + gap + between;
                }
            }
            Layout::Grid(columns) => {
                let columns = columns.max(1) as usize;
                let width = (space.x - gap * (columns - 1) as f32) / columns as f32;
                let mut y = 0.0;
                for row in children.chunks(columns) {
                    let cell = vec2(width, space.y);
                    let sizes: Vec<Vec2> =
                        row.iter().map(|child| self.size_in(*child, cell, [true, false], [true, false])).collect();
                    let height = sizes.iter().map(|size| size.y).fold(0.0, f32::max);
                    for (k, (&child, size)) in row.iter().zip(&sizes).enumerate() {
                        let place = vec2((width + gap) * k as f32, y);
                        let fills = matches!(self.slabs[child].lengths[1], Length::Fill(_)) || align == Align::Stretch;
                        let size = if fills { vec2(size.x, height) } else { *size };
                        self.arrange(child, Rect::new(inner.min + place, size));
                    }
                    y += height + gap;
                }
            }
        }
        self.slabs[i].children = children;
    }

    /// Sizes of boxes in a row or column that has a size already.
    fn shared_out(&mut self, children: &[usize], along: usize, space: Vec2, gap: f32, stretch: [bool; 2]) -> Vec<Vec2> {
        let mut left = space[along] - gap * children.len().saturating_sub(1) as f32;
        let mut sizes = vec![Vec2::ZERO; children.len()];
        let weight = |slab: &Slab| if let Length::Fill(weight) = slab.lengths[along] { weight } else { 0.0 };
        let total: f32 = children.iter().map(|child| weight(&self.slabs[*child])).sum();
        // Those that fill get what the others leave over.
        for fills in [false, true] {
            let rest = left.max(0.0);
            for (size, &child) in sizes.iter_mut().zip(children) {
                let weight = weight(&self.slabs[child]);
                if (weight > 0.0) != fills {
                    continue;
                }
                let mut offer = space;
                offer[along] = if fills { rest * weight / total } else { rest };
                let mut must = stretch;
                must[along] = fills;
                *size = self.size_in(child, offer, [true, true], must);
                if !fills {
                    // A part is one of the whole, not of what is left.
                    if let Length::Part(share) = self.slabs[child].lengths[along] {
                        size[along] = self.limited(child, along, space[along] * share);
                    }
                    left -= size[along];
                }
            }
        }
        sizes
    }

    fn limited(&self, i: usize, axis: usize, length: f32) -> f32 {
        let (low, high) = self.slabs[i].limits[axis];
        length.min(high).max(low)
    }

    /// The size of a box inside another. `is_known` says for which directions
    /// `space` is the size of the other box and not just a limit, `must` where
    /// all of it has to be used.
    fn size_in(&mut self, i: usize, space: Vec2, is_known: [bool; 2], must: [bool; 2]) -> Vec2 {
        let lengths = self.slabs[i].lengths;
        let given = [0, 1].map(|axis| match lengths[axis] {
            Length::Units(units) => Some(self.limited(i, axis, units)),
            _ if must[axis] => Some(self.limited(i, axis, space[axis])),
            Length::Part(share) if is_known[axis] => Some(self.limited(i, axis, space[axis] * share)),
            Length::Fill(_) if is_known[axis] => Some(self.limited(i, axis, space[axis])),
            _ => None,
        });
        if let [Some(width), Some(height)] = given {
            return vec2(width, height);
        }
        let padding = self.slabs[i].padding;
        let padding = vec2(padding.left + padding.right, padding.top + padding.bottom);
        let highest = [0, 1].map(|axis| given[axis].unwrap_or(space[axis].min(self.slabs[i].limits[axis].1)));
        let inner = (Vec2::from_array(highest) - padding).max(Vec2::ZERO);
        let children = std::mem::take(&mut self.slabs[i].children);
        let size = self.inner_size(i, &children, inner) + padding;
        self.slabs[i].children = children;
        Vec2::from_array([0, 1].map(|axis| given[axis].unwrap_or_else(|| self.limited(i, axis, size[axis]))))
    }

    /// What the boxes inside need.
    fn inner_size(&mut self, i: usize, children: &[usize], space: Vec2) -> Vec2 {
        let own = (self.measure)(i, space.x);
        let gap = self.slabs[i].gap;
        let gaps = gap * children.len().saturating_sub(1) as f32;
        let limit = [false, false];
        let inside = match self.slabs[i].layout {
            Layout::Stack => {
                children.iter().fold(Vec2::ZERO, |size, child| size.max(self.size_in(*child, space, limit, limit)))
            }
            Layout::Row => {
                // Texts beside each other break their lines where they will.
                let is_known = space.x.is_finite()
                    && children.iter().any(|c| matches!(self.slabs[*c].lengths[0], Length::Fill(_)));
                let sizes = if is_known {
                    self.shared_out(children, 0, space, gap, limit)
                } else {
                    let mut left = space.x - gaps;
                    let mut size = |child: &usize| {
                        let size = self.size_in(*child, vec2(left.max(0.0), space.y), limit, limit);
                        left -= size.x;
                        size
                    };
                    children.iter().map(&mut size).collect()
                };
                let height = sizes.iter().map(|size| size.y).filter(|y| y.is_finite()).fold(0.0, f32::max);
                vec2(sizes.iter().map(|size| size.x).sum::<f32>() + gaps, height)
            }
            Layout::Column => children.iter().fold(vec2(0.0, gaps), |sum, child| {
                let size = self.size_in(*child, space, limit, limit);
                vec2(sum.x.max(size.x), sum.y + size.y)
            }),
            Layout::Grid(columns) => {
                let columns = columns.max(1) as usize;
                let across = gap * (columns - 1) as f32;
                let cell = vec2((space.x - across) / columns as f32, f32::INFINITY);
                let sizes: Vec<Vec2> = children.iter().map(|child| self.size_in(*child, cell, limit, limit)).collect();
                let widest = sizes.iter().map(|size| size.x).fold(0.0, f32::max);
                let rows = sizes.chunks(columns).map(|row| row.iter().map(|size| size.y).fold(0.0, f32::max));
                let count = sizes.len().div_ceil(columns);
                vec2(widest * columns as f32 + across, rows.sum::<f32>() + gap * count.saturating_sub(1) as f32)
            }
        };
        own.max(inside)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANY: [(f32, f32); 2] = [(0.0, f32::INFINITY); 2];

    fn slab(lengths: [Length; 2], children: &[usize]) -> Slab {
        Slab { lengths, limits: ANY, children: children.to_vec(), ..Slab::default() }
    }

    /// Boxes without boxes inside hold a text of 400 by 20, broken into lines.
    fn arrange(slabs: &mut [Slab], size: Vec2) -> Vec<[f32; 4]> {
        let leaves: Vec<bool> = slabs.iter().map(|slab| slab.children.is_empty()).collect();
        let mut measure = |i: usize, width: f32| {
            if !leaves[i] {
                return Vec2::ZERO;
            }
            let lines = (400.0 / width.max(1.0)).ceil().max(1.0);
            vec2(400.0_f32.min(width), 20.0 * lines)
        };
        Tree { slabs, measure: &mut measure }.arrange(0, Rect::new(Vec2::ZERO, size));
        slabs.iter().map(|slab| [slab.rect.min.x, slab.rect.min.y, slab.rect.size().x, slab.rect.size().y]).collect()
    }

    #[test]
    fn rows_give_what_is_left_to_those_that_fill() {
        use Length::*;
        let mut slabs = vec![
            Slab {
                layout: Layout::Row,
                gap: 10.0,
                padding: Sides { left: 5.0, top: 5.0, right: 5.0, bottom: 5.0 },
                align: Align::Center,
                ..slab([Units(500.0), Units(110.0)], &[1, 2, 3])
            },
            slab([Units(100.0), Units(50.0)], &[]),
            slab([Fill(1.0), Units(20.0)], &[]),
            slab([Fill(2.0), Part(0.5)], &[]),
        ];
        let rects = arrange(&mut slabs, vec2(500.0, 110.0));
        assert_eq!(rects[1], [5.0, 30.0, 100.0, 50.0]);
        // 490 without the padding, 370 without gaps and the first.
        let third = 370.0 / 3.0;
        assert!((rects[2][2] - third).abs() < 1e-3);
        assert_eq!([rects[2][0], rects[2][1], rects[2][3]], [115.0, 45.0, 20.0]);
        assert!((rects[3][0] - (125.0 + third)).abs() < 1e-3 && (rects[3][2] - 2.0 * third).abs() < 1e-3);
        assert_eq!((rects[3][1], rects[3][3]), (30.0, 50.0));
    }

    #[test]
    fn boxes_are_as_large_as_their_content() {
        use Length::*;
        let mut slabs = vec![
            slab([Fill(1.0), Fill(1.0)], &[1]),
            Slab {
                gap: 6.0,
                padding: Sides { left: 20.0, top: 10.0, right: 20.0, bottom: 10.0 },
                limits: [(0.0, 240.0), (0.0, f32::INFINITY)],
                align: Align::Stretch,
                at: vec2(0.5, 1.0),
                ..slab([Fit, Fit], &[2, 3])
            },
            slab([Fit, Fit], &[]),
            slab([Units(50.0), Units(30.0)], &[]),
        ];
        slabs[0].layout = Layout::Stack;
        let rects = arrange(&mut slabs, vec2(1000.0, 800.0));
        // The text gets 200 and needs two lines.
        assert_eq!(rects[1], [380.0, 704.0, 240.0, 96.0]);
        assert_eq!(rects[2], [400.0, 714.0, 200.0, 40.0]);
        assert_eq!(rects[3], [400.0, 760.0, 50.0, 30.0], "a size of its own is kept");
    }

    #[test]
    fn columns_spread_and_grids_line_up() {
        use Length::*;
        let mut column = vec![
            Slab { justify: Justify::Between, ..slab([Fit, Fit], &[1, 2, 3]) },
            slab([Units(10.0), Units(20.0)], &[]),
            slab([Units(10.0), Units(20.0)], &[]),
            slab([Units(10.0), Units(20.0)], &[]),
        ];
        let rects = arrange(&mut column, vec2(100.0, 200.0));
        assert_eq!([rects[1][1], rects[2][1], rects[3][1]], [0.0, 90.0, 180.0]);

        let mut grid = vec![Slab { layout: Layout::Grid(2), gap: 10.0, ..slab([Fit, Fit], &[1, 2, 3]) }];
        grid.extend([30.0, 50.0, 40.0].map(|height| slab([Fill(1.0), Units(height)], &[])));
        let rects = arrange(&mut grid, vec2(210.0, 500.0));
        assert_eq!(rects[1], [0.0, 0.0, 100.0, 30.0]);
        assert_eq!(rects[2], [110.0, 0.0, 100.0, 50.0]);
        assert_eq!(rects[3], [0.0, 60.0, 100.0, 40.0]);
    }

    #[test]
    fn long_lists_can_be_moved_through() {
        use Length::*;
        let mut slabs = vec![Slab { scrolls: true, scroll: 1e6, ..slab([Fit, Fit], &[1, 2, 3]) }];
        slabs.extend([(); 3].map(|()| slab([Fill(1.0), Units(80.0)], &[])));
        let rects = arrange(&mut slabs, vec2(100.0, 100.0));
        assert_eq!((slabs[0].content, slabs[0].scroll), (240.0, 140.0), "no further than the end");
        assert_eq!(rects[3], [0.0, 20.0, 100.0, 80.0]);
    }
}
