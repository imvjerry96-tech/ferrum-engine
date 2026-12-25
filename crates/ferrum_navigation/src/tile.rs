//! A square of a few metres, and where in it one can stand.

use ferrum_core::{IVec2, Vec2, Vec3, ivec2};
use ferrum_physics::{Figure, Floor, Landing, PhysicsScene, Room, Surroundings};
use rayon::prelude::*;

use crate::Walker;

/// Fields along each side of a tile.
pub const SIDE: i32 = 32;
/// Feet are never closer than this to anything, in cm.
const GAP: f32 = 2.0;
/// So far from its middle a spot beside a wall can be passed, in parts of the
/// size of a field, if there is still room then.
const LEEWAY: f32 = 0.36;
/// So many fields around a tile are looked at from above as well, to know what
/// is beside a field.
const BORDER: i32 = 2;
/// While a tile is made, it is known whether one can stand in the fields right
/// around it.
const WIDE: i32 = SIDE + 2;
/// All fields beside one: straight on first, then slanting.
pub const AROUND: [IVec2; 8] =
    [ivec2(1, 0), ivec2(0, 1), ivec2(-1, 0), ivec2(0, -1), ivec2(1, 1), ivec2(-1, 1), ivec2(-1, -1), ivec2(1, -1)];

/// A place to stand.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    /// Of the feet.
    pub height: f32,
    /// Of what they touch. On the edge of a step that is above them.
    top: f32,
    /// Counted row by row.
    pub field: u16,
    /// How far it is from the middle of the field, in 256ths of its size.
    aside: [i8; 2],
    /// Something that can be pushed away is there.
    pub is_loose: bool,
    pub is_slanted: bool,
    /// There is no way out in one of the eight directions.
    pub is_tight: bool,
    /// There is hardly more room than it takes.
    is_squeezed: bool,
}

impl Spot {
    /// Whether somebody can walk from here to a spot in the next field. This is
    /// measured the way a character does it.
    pub fn leads_to(&self, other: &Self, walker: &Walker, way: f32) -> bool {
        let climb = (other.top - self.height).max(self.height - other.height);
        let slope = walker.slope.to_radians();
        let is_slope = self.is_slanted && other.is_slanted;
        climb <= walker.step_height
            || (is_slope && climb <= slope.tan() * way * 1.1 + walker.radius * (1.0 - slope.cos()))
    }

    /// How far beside its middle one can pass it without touching anything, in
    /// parts of the size of a field.
    pub fn leeway(&self) -> f32 {
        if self.is_squeezed { 0.07 } else { LEEWAY }
    }

    pub fn offset(&self, size: f32) -> Vec2 {
        Vec2::new(f32::from(self.aside[0]), f32::from(self.aside[1])) * (size / 256.0)
    }
}

pub struct Tile {
    pub spots: Vec<Spot>,
    /// Where the spots of each field begin, and where the last ones end.
    starts: Vec<u16>,
    /// What it shows is how things were at this moment.
    pub moment: u64,
}

impl Tile {
    pub fn spots_of(&self, field: IVec2) -> std::ops::Range<usize> {
        let index = (field.y * SIDE + field.x) as usize;
        usize::from(self.starts[index])..usize::from(self.starts[index + 1])
    }

    pub fn look(scene: &PhysicsScene, moment: u64, walker: &Walker, size: f32, tile: IVec2) -> Self {
        let corner = (tile * SIDE).as_vec2() * size;
        let far = corner + SIDE as f32 * size;
        let margin = Vec2::splat(walker.radius + size * (BORDER + 1) as f32);
        let (low, high) = column(corner - margin, far + margin);
        let around = scene.surroundings(low, high);
        let mut tile = Self { spots: Vec::new(), starts: vec![0; (SIDE * SIDE + 1) as usize], moment };
        if around.is_empty() {
            return tile;
        }
        let scout = Scout {
            relief: Relief::new(&around, corner, size),
            figure: Figure::new(walker.radius, walker.half_height),
            wider: Figure::new(walker.radius + size * LEEWAY, walker.half_height),
            core: Figure::new((walker.radius - size * 0.71).max(1.0), walker.half_height),
            walker: *walker,
            level: walker.slope.to_radians().cos(),
        };

        // First the middle of every field. A game may be waiting, so many
        // threads share the work.
        let row = |y: i32| {
            let row = scout.near(&around, ivec2(-1, y), ivec2(SIDE, y));
            let look = |field: IVec2| scout.look(&scout.near(&row, field, field), field);
            (-1..=SIDE).map(|x| look(ivec2(x, y))).collect::<Vec<_>>()
        };
        let mut fields: Vec<Field> = (-1..=SIDE).into_par_iter().flat_map_iter(row).collect();
        let index = |field: IVec2| ((field.y + 1) * WIDE + field.x + 1) as usize;
        let all = || (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| ivec2(x, y)));

        // A narrow passage may lie between the middles. It is found by asking
        // where there is room beside a wall.
        let is_open = |fields: &[Field], (field, floor): &(IVec2, Floor)| {
            let has_spot = |field: IVec2| {
                let spots = &fields[index(field)].spots;
                spots.iter().any(|spot| (spot.height - floor.height).abs() <= walker.step_height)
            };
            [IVec2::X, IVec2::Y].into_iter().all(|step| has_spot(*field - step) || has_spot(*field + step))
        };
        let mut lost: Vec<_> =
            all().flat_map(|field| fields[index(field)].lost.iter().map(move |floor| (field, *floor))).collect();
        lost.retain(|place| !is_open(&fields, place));
        let aside =
            |(field, floor): &(IVec2, Floor)| scout.look_aside(&scout.near(&around, *field, *field), *field, floor);
        let found: Vec<_> = lost.par_iter().map(aside).collect();
        for (place, spot) in lost.iter().zip(found) {
            // One of those before may have opened the passage already.
            if let Some(spot) = spot.filter(|_| !is_open(&fields, place)) {
                fields[index(place.0)].add(spot, walker);
            }
        }

        for (number, field) in all().enumerate() {
            let at = scout.relief.middle(field);
            for spot in &fields[index(field)].spots {
                let leads_out = |step: &IVec2| {
                    let beside = &fields[index(field + *step)].spots;
                    beside.iter().any(|other| spot.leads_to(other, walker, size * 1.5))
                };
                let is_tight = spot.aside != [0, 0] || !AROUND.iter().all(leads_out);
                let is_squeezed = is_tight && scout.is_squeezed(&around, at + spot.offset(size), spot);
                tile.spots.push(Spot { field: number as u16, is_tight, is_squeezed, ..*spot });
            }
            tile.starts[number + 1] = tile.spots.len().min(usize::from(u16::MAX)) as u16;
        }
        tile.spots.truncate(usize::from(u16::MAX));
        tile
    }
}

/// As high and as deep as anything can be.
fn column(low: Vec2, high: Vec2) -> (Vec3, Vec3) {
    (low.extend(-1.0e7), high.extend(1.0e7))
}

/// The floors in the middle of all fields of a tile, and of those around it.
struct Relief {
    /// Of the first field of the tile itself.
    corner: Vec2,
    size: f32,
    floors: Vec<Floor>,
    starts: Vec<u32>,
}

impl Relief {
    fn new(around: &Surroundings, corner: Vec2, size: f32) -> Self {
        let mut relief = Self { corner, size, floors: Vec::new(), starts: vec![0] };
        let mut found = Vec::new();
        for y in -BORDER..SIDE + BORDER {
            let (low, high) = column(relief.middle(ivec2(-BORDER, y)), relief.middle(ivec2(SIDE + BORDER, y)));
            let row = around.within(low, high);
            for x in -BORDER..SIDE + BORDER {
                row.floors(relief.middle(ivec2(x, y)), &mut found);
                relief.floors.append(&mut found);
                relief.starts.push(relief.floors.len() as u32);
            }
        }
        relief
    }

    fn middle(&self, field: IVec2) -> Vec2 {
        self.corner + (field.as_vec2() + 0.5) * self.size
    }

    /// The highest one first.
    fn floors(&self, field: IVec2) -> &[Floor] {
        let place = field + BORDER;
        let index = (place.y * (SIDE + BORDER * 2) + place.x) as usize;
        &self.floors[self.starts[index] as usize..self.starts[index + 1] as usize]
    }
}

#[derive(Default)]
struct Field {
    /// The highest one first.
    spots: Vec<Spot>,
    /// Level floors on which there is no room.
    lost: Vec<Floor>,
}

impl Field {
    fn add(&mut self, spot: Spot, walker: &Walker) {
        // Nobody can stand twice in the same place.
        if self.spots.iter().all(|other| (other.height - spot.height).abs() > walker.half_height) {
            self.spots.push(spot);
            self.spots.sort_by(|a, b| b.height.total_cmp(&a.height));
        }
    }
}

/// What carries the feet somewhere.
#[derive(Clone, Copy)]
struct Support {
    height: f32,
    top: f32,
    is_level: bool,
}

/// Tries out places.
struct Scout {
    relief: Relief,
    figure: Figure,
    /// Fits only where there is room to spare.
    wider: Figure,
    /// If not even this fits in, no other place in the field is any better.
    core: Figure,
    walker: Walker,
    /// How level a floor has to be.
    level: f32,
}

impl Scout {
    /// Everything that somebody could touch who stands in some fields.
    fn near<'a>(&self, around: &Surroundings<'a>, first: IVec2, last: IVec2) -> Surroundings<'a> {
        let margin = Vec2::splat(self.walker.radius + self.relief.size);
        let (low, high) = column(self.relief.middle(first) - margin, self.relief.middle(last) + margin);
        around.within(low, high)
    }

    fn look(&self, near: &Surroundings, field: IVec2) -> Field {
        let mut found = Field::default();
        let mut above = f32::INFINITY;
        for floor in self.relief.floors(field) {
            // Whatever is right above it goes through the body.
            let has_room = above - floor.height > self.walker.half_height * 2.0;
            above = floor.height;
            if !has_room || floor.level < self.level {
                continue;
            }
            let at = self.relief.middle(field);
            if let Some(spot) = self.stand(near, field, at, floor) {
                found.add(spot, &self.walker);
            } else if near.room(&self.core, at.extend(floor.height + self.walker.half_height + GAP)) != Room::Taken {
                found.lost.push(*floor);
            }
        }
        found
    }

    /// How high the feet are above a floor, judging by the floors around it.
    fn support(&self, field: IVec2, at: Vec2, floor: &Floor) -> Option<Support> {
        let Walker { radius, half_height, step_height, .. } = self.walker;
        // On a slope the round end touches the ground beside its middle.
        let height = floor.height + radius * (1.0 / floor.level - 1.0);
        let mut support = Support { height, top: height + radius * (1.0 - floor.level), is_level: true };
        for beside in AROUND.map(|step| field + step) {
            let distance = self.relief.middle(beside).distance(at);
            if distance >= radius {
                continue;
            }
            let round = radius - (radius * radius - distance * distance).sqrt();
            for other in self.relief.floors(beside) {
                let climb = other.height - round - floor.height;
                if climb > step_height {
                    if other.is_ground && climb < half_height * 2.0 {
                        return None;
                    }
                } else if other.height - round > support.height {
                    let is_level = other.level >= self.level;
                    support = Support { height: other.height - round, top: other.height, is_level };
                }
            }
        }
        Some(support)
    }

    /// Stands on a floor, and on whatever sticks out of it.
    fn stand(&self, near: &Surroundings, field: IVec2, at: Vec2, floor: &Floor) -> Option<Spot> {
        let Walker { radius, half_height, step_height, .. } = self.walker;
        let support = self.support(field, at, floor)?;
        let is_slanted = floor.level < 0.97;
        let spot = |Support { height, top, is_level }: Support, is_loose| {
            let (field, aside, is_tight, is_squeezed) = (0, [0, 0], false, false);
            is_level.then_some(Spot { height, top, field, aside, is_loose, is_slanted, is_tight, is_squeezed })
        };
        let bottom = at.extend(floor.height + 0.5);
        let side = Vec3::new(radius, radius, 0.0);
        let top = bottom + side + Vec3::Z * (step_height + half_height * 2.0 + GAP);
        let near = near.sticking_out(bottom - side, top, floor.height + step_height + GAP);
        if near.is_empty() {
            return spot(support, false);
        }
        let room = |figure, height: f32| near.room(figure, at.extend(height + half_height + GAP));
        match room(&self.figure, support.height) {
            Room::Free => return spot(support, false),
            Room::Loose => return spot(support, true),
            Room::Taken => {}
        }
        // Maybe one can stand on top of what is there.
        let from = support.height.max(floor.height + step_height);
        if room(&self.core, from) == Room::Taken {
            return None;
        }
        match near.land(&self.figure, at.extend(from + GAP + half_height), from - floor.height + GAP * 2.0) {
            Landing::Touches { height, point, level } => {
                // Of an edge only the face on top of it matters.
                let inward = (point.truncate() - at).normalize_or_zero() * 0.5;
                let is_level = level >= self.level || near.level_at(point + inward.extend(0.0)) >= self.level;
                let height = height - half_height;
                spot(Support { height, top: point.z, is_level }, room(&self.figure, height) == Room::Loose)
            }
            _ => None,
        }
    }

    fn is_squeezed(&self, around: &Surroundings, at: Vec2, spot: &Spot) -> bool {
        // What can be stepped on is not in the way.
        let raised = self.walker.step_height.min(self.walker.half_height * 0.5) + GAP;
        let body = at.extend(spot.height + self.walker.half_height + raised);
        let side = Vec3::splat(self.walker.radius + self.relief.size).with_z(self.walker.half_height);
        let near = around.sticking_out(body - side, body + side, body.z - side.z);
        near.room(&self.wider, body) == Room::Taken
    }

    /// Goes away from walls as far as the field allows.
    fn look_aside(&self, near: &Surroundings, field: IVec2, floor: &Floor) -> Option<Spot> {
        let (middle, size) = (self.relief.middle(field), self.relief.size);
        let mut at = middle;
        let mut floors = Vec::new();
        for _ in 0..3 {
            let height = self.support(field, at, floor)?.height;
            let body = at.extend(height + self.walker.half_height + GAP);
            at += near.way_out(&self.figure, body)?;
            let aside = (at - middle) * (256.0 / size);
            if aside.abs().max_element() > 127.0 {
                return None;
            }
            near.floors(at, &mut floors);
            let is_same = |other: &&Floor| {
                other.level >= self.level && (other.height - floor.height).abs() < self.walker.step_height
            };
            let Some(floor) = floors.iter().find(is_same) else { continue };
            if let Some(spot) = self.stand(near, field, at, floor) {
                return Some(Spot { aside: [aside.x as i8, aside.y as i8], ..spot });
            }
        }
        None
    }
}
