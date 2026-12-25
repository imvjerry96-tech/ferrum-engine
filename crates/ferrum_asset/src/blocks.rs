//! Pictures the way graphics cards read them directly: blocks of 4×4 pixels in
//! 8 or 16 bytes, a quarter of the memory. The formats are BC4, BC5 and BC7 as
//! the "Khronos Data Format Specification" describes them.

use ferrum_core::Vec4;
use rayon::prelude::*;

/// How the pixels of a picture are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// Four bytes for every pixel.
    Plain,
    /// Only the first number of every pixel: BC4.
    One,
    /// The first two numbers of every pixel: BC5.
    Two,
    /// All four numbers of every pixel: BC7.
    Four,
}

impl Encoding {
    pub(crate) const ALL: [Self; 4] = [Self::Plain, Self::One, Self::Two, Self::Four];

    /// How many bytes a picture needs.
    pub fn size(self, width: u32, height: u32) -> usize {
        let blocks = (width.div_ceil(4) * height.div_ceil(4)) as usize;
        match self {
            Self::Plain => (width * height * 4) as usize,
            Self::One => blocks * 8,
            Self::Two | Self::Four => blocks * 16,
        }
    }
}

pub(crate) fn encode(encoding: Encoding, pixels: &[u8], width: u32, height: u32) -> Vec<u8> {
    if encoding == Encoding::Plain {
        return pixels.to_vec();
    }
    let across = width.div_ceil(4);
    let mut out = vec![0; encoding.size(width, height)];
    let row = out.len() / height.div_ceil(4) as usize;
    out.par_chunks_mut(row).enumerate().for_each(|(y, row)| {
        for (x, out) in row.chunks_mut(row.len() / across as usize).enumerate() {
            // Blocks that stick out repeat the last pixel.
            let block: [Vec4; 16] = std::array::from_fn(|i| {
                let px = (x * 4 + i % 4).min(width as usize - 1);
                let py = (y * 4 + i / 4).min(height as usize - 1);
                let pixel = &pixels[(py * width as usize + px) * 4..][..4];
                Vec4::from_array([0, 1, 2, 3].map(|i| f32::from(pixel[i])))
            });
            match encoding {
                Encoding::Plain => unreachable!(),
                Encoding::One => out.copy_from_slice(&one(block.map(|p| p.x)).to_le_bytes()),
                Encoding::Two => {
                    out[..8].copy_from_slice(&one(block.map(|p| p.x)).to_le_bytes());
                    out[8..].copy_from_slice(&one(block.map(|p| p.y)).to_le_bytes());
                }
                Encoding::Four => out.copy_from_slice(&four(&block).to_le_bytes()),
            }
        }
    });
    out
}

/// Back to four bytes per pixel. Numbers that are not stored become 0, 0, 0 and
/// 255, the way shaders see them.
pub(crate) fn decode(encoding: Encoding, data: &[u8], width: u32, height: u32) -> Vec<u8> {
    if encoding == Encoding::Plain {
        return data.to_vec();
    }
    let (width, height) = (width as usize, height as usize);
    let (across, size) = (width.div_ceil(4), if encoding == Encoding::One { 8 } else { 16 });
    let mut out = vec![0; width * height * 4];
    out.par_chunks_mut(width * 16).zip(data.par_chunks(across * size)).for_each(|(rows, blocks)| {
        for (x, block) in blocks.chunks(size).enumerate() {
            let number = |at: usize| u64::from_le_bytes(block[at..at + 8].try_into().expect("eight bytes"));
            let pixels: [[u8; 4]; 16] = match encoding {
                Encoding::Plain | Encoding::One => read_one(number(0)).map(|r| [r, 0, 0, 255]),
                Encoding::Two => {
                    let (r, g) = (read_one(number(0)), read_one(number(8)));
                    std::array::from_fn(|i| [r[i], g[i], 0, 255])
                }
                Encoding::Four => read_four(u128::from(number(0)) | u128::from(number(8)) << 64),
            };
            for (y, row) in rows.chunks_mut(width * 4).enumerate() {
                for i in 0..4.min(width - x * 4) {
                    row[(x * 4 + i) * 4..][..4].copy_from_slice(&pixels[y * 4 + i]);
                }
            }
        }
    });
    out
}

/// Two ends, and for every pixel one of eight steps between them.
fn one(values: [f32; 16]) -> u64 {
    let low = values.iter().copied().fold(255.0, f32::min);
    let high = values.iter().copied().fold(0.0, f32::max);
    let (mut best, mut error) = (low as u64 | (low as u64) << 8, f32::INFINITY);
    let mut ends = [high, low];
    for _ in 0..4 {
        let [a, b] = ends.map(|end| end.round().clamp(0.0, 255.0));
        // The other order would mean something else.
        if a <= b {
            break;
        }
        let steps = values.map(|v| ((a - v) / (a - b) * 7.0).round().clamp(0.0, 7.0));
        let off: f32 = values.iter().zip(steps).map(|(v, step)| (a + (b - a) * step / 7.0 - v).powi(2)).sum();
        if off >= error {
            break;
        }
        error = off;
        best = a as u64 | (b as u64) << 8;
        for (i, step) in steps.into_iter().enumerate() {
            let code = match step as u64 {
                0 => 0,
                7 => 1,
                step => step + 1,
            };
            best |= code << (16 + i * 3);
        }
        let Some(better) = nearest_ends(values.iter().zip(steps).map(|(v, step)| (Vec4::splat(*v), step / 7.0))) else {
            break;
        };
        ends = better.map(|end| end.x);
    }
    best
}

fn read_one(block: u64) -> [u8; 16] {
    let (a, b) = ((block & 255) as u32, (block >> 8 & 255) as u32);
    std::array::from_fn(|i| {
        let value = match ((block >> (16 + i * 3) & 7) as u32, a > b) {
            (0, _) => a,
            (1, _) => b,
            (code, true) => ((8 - code) * a + (code - 1) * b + 3) / 7,
            (6, false) => 0,
            (7, false) => 255,
            (code, false) => ((6 - code) * a + (code - 1) * b + 2) / 5,
        };
        value as u8
    })
}

/// The ends of a line for which points at known shares of the way are as near
/// as possible to where they should be.
fn nearest_ends(points: impl Iterator<Item = (Vec4, f32)>) -> Option<[Vec4; 2]> {
    let (mut aa, mut ab, mut bb) = (0.0, 0.0, 0.0);
    let (mut a, mut b) = (Vec4::ZERO, Vec4::ZERO);
    for (point, share) in points {
        let rest = 1.0 - share;
        aa += rest * rest;
        ab += rest * share;
        bb += share * share;
        a += point * rest;
        b += point * share;
    }
    let determinant = aa * bb - ab * ab;
    (determinant > 1e-4).then(|| [(a * bb - b * ab) / determinant, (b * aa - a * ab) / determinant])
}

/// Of 64, for the second end of a line.
const WEIGHTS: [&[u32]; 3] =
    [&[0, 21, 43, 64], &[0, 9, 18, 27, 37, 46, 55, 64], &[0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64]];

/// Who has the lowest bit of the numbers of a line's ends.
#[derive(Clone, Copy, PartialEq)]
enum LowBit {
    /// All numbers have their own.
    Own,
    /// All numbers of an end have the same one.
    OnePerEnd,
    /// Both ends have the same one, too.
    OnePerLine,
}

/// How a line is stored.
#[derive(Clone, Copy)]
struct Precision {
    /// Of every number, without a lowest bit that is shared.
    bits: u32,
    low_bit: LowBit,
    weights: &'static [u32],
}

impl Precision {
    /// All bits of a number, with the lowest ones given if they are shared.
    fn total(&self) -> u32 {
        self.bits + u32::from(self.low_bit != LowBit::Own)
    }

    /// The numbers that come nearest to a colour, and what they really mean.
    fn store(&self, color: Vec4, low: u32) -> ([u32; 4], Vec4) {
        let (total, most) = (self.total(), (1 << self.bits) - 1);
        let mut stored = [0; 4];
        let real = color.to_array().map(|value| value.clamp(0.0, 255.0) / 255.0 * ((1 << total) - 1) as f32);
        for (stored, value) in stored.iter_mut().zip(real) {
            *stored = match self.low_bit {
                LowBit::Own => value.round() as u32,
                _ => ((value - low as f32) * 0.5).round().max(0.0) as u32,
            }
            .min(most);
        }
        (stored, Vec4::from_array(stored.map(|s| self.read(s, low) as f32)))
    }

    /// What a stored number means, from 0 to 255.
    fn read(&self, stored: u32, low: u32) -> u32 {
        let all = if self.low_bit == LowBit::Own { stored } else { stored << 1 | low };
        let total = self.total();
        all << (8 - total) | all >> (2 * total - 8)
    }

    /// The numbers for both ends, their lowest bits, and what they mean.
    fn store_ends(&self, ends: [Vec4; 2]) -> ([[u32; 4]; 2], [u32; 2], [Vec4; 2]) {
        let off = |end: Vec4, low: u32| (self.store(end, low).1 - end).length_squared();
        let better = |ends: &[Vec4]| {
            let [zero, one] = [0, 1].map(|low| ends.iter().map(|end| off(*end, low)).sum::<f32>());
            u32::from(one < zero)
        };
        let low = match self.low_bit {
            LowBit::Own => [0; 2],
            LowBit::OnePerEnd => ends.map(|end| better(&[end])),
            LowBit::OnePerLine => [better(&ends); 2],
        };
        let [a, b] = [0, 1].map(|i| self.store(ends[i], low[i]));
        ([a.0, b.0], low, [a.1, b.1])
    }
}

const MODE_1: Precision = Precision { bits: 6, low_bit: LowBit::OnePerLine, weights: WEIGHTS[1] };
const MODE_5_COLOR: Precision = Precision { bits: 7, low_bit: LowBit::Own, weights: WEIGHTS[0] };
const MODE_5_ALPHA: Precision = Precision { bits: 8, low_bit: LowBit::Own, weights: WEIGHTS[0] };
const MODE_6: Precision = Precision { bits: 7, low_bit: LowBit::OnePerEnd, weights: WEIGHTS[2] };

/// Colours along a line that come near to some pixels.
struct Line {
    ends: [[u32; 4]; 2],
    low: [u32; 2],
    /// One for every pixel.
    codes: [u8; 16],
    error: f32,
}

impl Line {
    fn through(pixels: &[Vec4], precision: Precision) -> Self {
        let mean = pixels.iter().sum::<Vec4>() / pixels.len() as f32;
        let axis = main_axis(pixels.iter().map(|p| *p - mean));
        let along = |p: &Vec4| (*p - mean).dot(axis);
        let (low, high) = pixels.iter().map(along).fold((0.0_f32, 0.0_f32), |(low, high), t| (low.min(t), high.max(t)));
        let mut ends = [mean + axis * low, mean + axis * high];
        let mut best = Self { ends: [[0; 4]; 2], low: [0; 2], codes: [0; 16], error: f32::INFINITY };
        let last = (precision.weights.len() - 1) as f32;
        for _ in 0..3 {
            let (stored, low, [from, to]) = precision.store_ends(ends);
            let way = to - from;
            let scale = last / way.length_squared().max(1e-6);
            let (mut codes, mut error) = ([0; 16], 0.0);
            for (code, pixel) in codes.iter_mut().zip(pixels) {
                *code = ((*pixel - from).dot(way) * scale + 0.5).clamp(0.0, last) as u8;
                let weight = precision.weights[usize::from(*code)] as f32 / 64.0;
                error += (from + way * weight - *pixel).length_squared();
            }
            if error >= best.error {
                break;
            }
            best = Self { ends: stored, low, codes, error };
            let share = |code: u8| precision.weights[usize::from(code)] as f32 / 64.0;
            match nearest_ends(pixels.iter().zip(codes).map(|(pixel, code)| (*pixel, share(code)))) {
                Some(better) => ends = better,
                None => break,
            }
        }
        best
    }

    /// The highest bit of one of the codes is not stored, so it must be 0. If it
    /// is not, the line is turned around.
    fn turn(mut self, anchor: usize, count: usize, precision: Precision) -> Self {
        let last = precision.weights.len() as u8 - 1;
        if self.codes[anchor] > last / 2 {
            self.ends.swap(0, 1);
            self.low.swap(0, 1);
            self.codes[..count].iter_mut().for_each(|code| *code = last - *code);
        }
        self
    }
}

/// The direction in which points around the origin differ most.
fn main_axis(points: impl Iterator<Item = Vec4>) -> Vec4 {
    let mut matrix = [Vec4::ZERO; 4];
    for p in points {
        for (column, value) in matrix.iter_mut().zip(p.to_array()) {
            *column += p * value;
        }
    }
    let widest = (0..4).max_by(|a, b| matrix[*a][*a].total_cmp(&matrix[*b][*b])).unwrap_or(0);
    let mut axis = matrix[widest];
    for _ in 0..4 {
        let scale = axis.abs().max_element();
        if scale < 1e-6 {
            return Vec4::ZERO;
        }
        axis /= scale;
        axis = matrix[0] * axis.x + matrix[1] * axis.y + matrix[2] * axis.z + matrix[3] * axis.w;
    }
    axis.normalize_or_zero()
}

#[derive(Default)]
struct Bits {
    data: u128,
    at: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        self.data |= u128::from(value) << self.at;
        self.at += count;
    }

    fn take(&mut self, count: u32) -> u32 {
        let value = (self.data >> self.at) as u32 & ((1 << count) - 1);
        self.at += count;
        value
    }
}

/// Off by less than one in most numbers: nobody can see that.
const GOOD: f32 = 16.0 * 1.5;

/// Tries one line through all colours. Where that is not good enough, tries
/// one number on its own, and two groups of pixels with a line for each.
fn four(pixels: &[Vec4; 16]) -> u128 {
    let line = Line::through(pixels, MODE_6);
    let mut error = line.error;
    let mut best = write_6(line);
    if error > GOOD {
        for rotation in 0..4 {
            let turned = pixels.map(|p| rotate(p, rotation));
            let colors = Line::through(&turned.map(|p| p.with_w(0.0)), MODE_5_COLOR);
            if colors.error >= error {
                continue;
            }
            let alphas = Line::through(&turned.map(|p| Vec4::new(p.w, 0.0, 0.0, 0.0)), MODE_5_ALPHA);
            if colors.error + alphas.error < error {
                error = colors.error + alphas.error;
                best = write_5(rotation, colors, alphas);
            }
        }
    }
    if error > GOOD && pixels.iter().all(|p| p.w == 255.0) {
        for shape in best_shapes(pixels) {
            let groups = split(pixels, shape);
            let lines = [0, 1].map(|group: usize| {
                let (list, count) = &groups[group];
                Line::through(&list[..*count], MODE_1)
            });
            if lines[0].error + lines[1].error < error {
                error = lines[0].error + lines[1].error;
                best = write_1(shape, lines);
            }
        }
    }
    best
}

/// The four numbers with the last one in another's place.
fn rotate(p: Vec4, rotation: u32) -> Vec4 {
    match rotation {
        1 => Vec4::new(p.w, p.y, p.z, p.x),
        2 => Vec4::new(p.x, p.w, p.z, p.y),
        3 => Vec4::new(p.x, p.y, p.w, p.z),
        _ => p,
    }
}

fn split(pixels: &[Vec4; 16], shape: usize) -> [([Vec4; 16], usize); 2] {
    let mut groups = [([Vec4::ZERO; 16], 0); 2];
    for (i, pixel) in pixels.iter().enumerate() {
        let (list, count) = &mut groups[usize::from(SHAPES[shape] >> i & 1)];
        // Alpha is not stored: all of it is 255.
        list[*count] = pixel.with_w(0.0);
        *count += 1;
    }
    groups
}

/// The two ways of splitting pixels into groups that leave least to do for a
/// line through each group.
fn best_shapes(pixels: &[Vec4; 16]) -> [usize; 2] {
    // Of a group: the sum of its colours and their number, of their squares,
    // and of their products. What is left of a sum belongs to the other group.
    let terms = pixels.map(|p| {
        let p = p / 255.0;
        [p.with_w(1.0), (p * p).with_w(0.0), Vec4::new(p.x * p.y, p.y * p.z, p.z * p.x, 0.0)]
    });
    let add = |a: [Vec4; 3], b: &[Vec4; 3]| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
    let all = terms.iter().fold([Vec4::ZERO; 3], add);
    let mut best = [(f32::INFINITY, 0); 2];
    for (shape, mask) in SHAPES.iter().enumerate() {
        let mut second = [Vec4::ZERO; 3];
        let mut rest = *mask;
        while rest != 0 {
            second = add(second, &terms[rest.trailing_zeros() as usize]);
            rest &= rest - 1;
        }
        let first = [all[0] - second[0], all[1] - second[1], all[2] - second[2]];
        let left = beside_line(first) + beside_line(second);
        if left < best[0].0 {
            best = [(left, shape), best[0]];
        } else if left < best[1].0 {
            best[1] = (left, shape);
        }
    }
    best.map(|(_, shape)| shape)
}

/// How much colours differ in all directions but the main one.
fn beside_line([sum, squares, products]: [Vec4; 3]) -> f32 {
    let mean = sum / sum.w;
    let spread = squares - sum * mean;
    let mixed = products - Vec4::new(sum.x * mean.y, sum.y * mean.z, sum.z * mean.x, 0.0);
    let columns = [
        Vec4::new(spread.x, mixed.x, mixed.z, 0.0),
        Vec4::new(mixed.x, spread.y, mixed.y, 0.0),
        Vec4::new(mixed.z, mixed.y, spread.z, 0.0),
    ];
    let total = spread.x + spread.y + spread.z;
    if total < 1e-6 {
        return 0.0;
    }
    let widest = (0..3).max_by(|a, b| spread[*a].total_cmp(&spread[*b])).unwrap_or(0);
    let mut axis = columns[widest];
    let mut length = 0.0;
    for _ in 0..3 {
        axis = axis.normalize_or_zero();
        axis = columns[0] * axis.x + columns[1] * axis.y + columns[2] * axis.z;
        length = axis.length();
    }
    (total - length).max(0.0)
}

fn write_6(line: Line) -> u128 {
    let line = line.turn(0, 16, MODE_6);
    let mut out = Bits::default();
    out.put(1 << 6, 7);
    for i in 0..4 {
        line.ends.iter().for_each(|end| out.put(end[i], 7));
    }
    line.low.iter().for_each(|low| out.put(*low, 1));
    for (i, code) in line.codes.iter().enumerate() {
        out.put(u32::from(*code), if i == 0 { 3 } else { 4 });
    }
    out.data
}

fn write_5(rotation: u32, colors: Line, alphas: Line) -> u128 {
    let colors = colors.turn(0, 16, MODE_5_COLOR);
    let alphas = alphas.turn(0, 16, MODE_5_ALPHA);
    let mut out = Bits::default();
    out.put(1 << 5, 6);
    out.put(rotation, 2);
    for i in 0..3 {
        colors.ends.iter().for_each(|end| out.put(end[i], 7));
    }
    alphas.ends.iter().for_each(|end| out.put(end[0], 8));
    for line in [colors, alphas] {
        for (i, code) in line.codes.iter().enumerate() {
            out.put(u32::from(*code), if i == 0 { 1 } else { 2 });
        }
    }
    out.data
}

fn write_1(shape: usize, [first, second]: [Line; 2]) -> u128 {
    let mask = SHAPES[shape];
    let anchor = usize::from(ANCHORS[shape]);
    let place = |i: usize, group: u16| (0..i).filter(|k| mask >> k & 1 == group).count();
    let size = mask.count_ones() as usize;
    let first = first.turn(0, 16 - size, MODE_1);
    let second = second.turn(place(anchor, 1), size, MODE_1);
    let mut out = Bits::default();
    out.put(1 << 1, 2);
    out.put(shape as u32, 6);
    for i in 0..3 {
        [&first, &second].into_iter().flat_map(|line| line.ends).for_each(|end| out.put(end[i], 6));
    }
    out.put(first.low[0], 1);
    out.put(second.low[0], 1);
    for i in 0..16 {
        let group = mask >> i & 1;
        let line = if group == 1 { &second } else { &first };
        out.put(u32::from(line.codes[place(i, group)]), if i == 0 || i == anchor { 2 } else { 3 });
    }
    out.data
}

/// Reads the three kinds of blocks that are written here. Others are black.
fn read_four(data: u128) -> [[u8; 4]; 16] {
    let mut bits = Bits { data, at: data.trailing_zeros() + 1 };
    let between = |a: u32, b: u32, weight: u32| ((64 - weight) * a + weight * b + 32) >> 6;
    match bits.at {
        2 => {
            let shape = bits.take(6) as usize;
            let mut ends = [[0; 3]; 4];
            for i in 0..3 {
                ends.iter_mut().for_each(|end| end[i] = bits.take(6));
            }
            let low = [bits.take(1), bits.take(1)];
            std::array::from_fn(|i| {
                let group = usize::from(SHAPES[shape] >> i & 1);
                let is_anchor = i == 0 || i == usize::from(ANCHORS[shape]);
                let weight = MODE_1.weights[bits.take(if is_anchor { 2 } else { 3 }) as usize];
                let read = |end: usize, k: usize| MODE_1.read(ends[group * 2 + end][k], low[group]);
                let [r, g, b] = [0, 1, 2].map(|k| between(read(0, k), read(1, k), weight) as u8);
                [r, g, b, 255]
            })
        }
        6 => {
            let rotation = bits.take(2);
            let mut ends = [[0; 4]; 2];
            for i in 0..3 {
                ends.iter_mut().for_each(|end| end[i] = MODE_5_COLOR.read(bits.take(7), 0));
            }
            ends.iter_mut().for_each(|end| end[3] = bits.take(8));
            let mut codes =
                || -> [usize; 16] { std::array::from_fn(|i| bits.take(if i == 0 { 1 } else { 2 }) as usize) };
            let (colors, alphas) = (codes(), codes());
            std::array::from_fn(|i| {
                let codes = [colors[i], colors[i], colors[i], alphas[i]];
                let mut pixel: [u8; 4] =
                    std::array::from_fn(|k| between(ends[0][k], ends[1][k], WEIGHTS[0][codes[k]]) as u8);
                if rotation > 0 {
                    pixel.swap(3, rotation as usize - 1);
                }
                pixel
            })
        }
        7 => {
            let mut ends = [[0; 4]; 2];
            for i in 0..4 {
                ends.iter_mut().for_each(|end| end[i] = bits.take(7));
            }
            let low = [bits.take(1), bits.take(1)];
            std::array::from_fn(|i| {
                let weight = MODE_6.weights[bits.take(if i == 0 { 3 } else { 4 }) as usize];
                let read = |end: usize, k: usize| MODE_6.read(ends[end][k], low[end]);
                std::array::from_fn(|k| between(read(0, k), read(1, k), weight) as u8)
            })
        }
        _ => [[0, 0, 0, 255]; 16],
    }
}

/// The 64 ways in which the format splits a block into two groups: a bit for
/// every pixel of the second one, row by row, starting with the lowest.
#[rustfmt::skip]
const SHAPES: [u16; 64] = [
    0xcccc, 0x8888, 0xeeee, 0xecc8, 0xc880, 0xfeec, 0xfec8, 0xec80,
    0xc800, 0xffec, 0xfe80, 0xe800, 0xffe8, 0xff00, 0xfff0, 0xf000,
    0xf710, 0x008e, 0x7100, 0x08ce, 0x008c, 0x7310, 0x3100, 0x8cce,
    0x088c, 0x3110, 0x6666, 0x366c, 0x17e8, 0x0ff0, 0x718e, 0x399c,
    0xaaaa, 0xf0f0, 0x5a5a, 0x33cc, 0x3c3c, 0x55aa, 0x9696, 0xa55a,
    0x73ce, 0x13c8, 0x324c, 0x3bdc, 0x6996, 0xc33c, 0x9966, 0x0660,
    0x0272, 0x04e4, 0x4e40, 0x2720, 0xc936, 0x936c, 0x39c6, 0x639c,
    0x9336, 0x9cc6, 0x817e, 0xe718, 0xccf0, 0x0fcc, 0x7744, 0xee22,
];

/// The pixel of the second group whose code is one bit shorter.
#[rustfmt::skip]
const ANCHORS: [u8; 64] = [
    15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15,
    15,  2,  8,  2,  2,  8,  8, 15,  2,  8,  2,  2,  8,  8,  2,  2,
    15, 15,  6,  8,  2,  8, 15, 15,  2,  8,  2,  2,  2, 15, 15,  6,
     6,  2,  6,  8, 15, 15,  2,  2, 15, 15, 15, 15, 15,  2,  2, 15,
];

#[cfg(test)]
mod tests {
    use super::*;

    /// How far off a picture is on average, as the square root of the mean square.
    fn off(encoding: Encoding, pixels: &[u8], width: u32, height: u32, channels: usize) -> f32 {
        let data = encode(encoding, pixels, width, height);
        assert_eq!(data.len(), encoding.size(width, height));
        let back = decode(encoding, &data, width, height);
        assert_eq!(back.len(), pixels.len());
        let squares = pixels
            .chunks(4)
            .zip(back.chunks(4))
            .flat_map(|(a, b)| (0..channels).map(|i| (f32::from(a[i]) - f32::from(b[i])).powi(2)).collect::<Vec<_>>());
        (squares.sum::<f32>() / (width as f32 * height as f32 * channels as f32)).sqrt()
    }

    fn picture(width: u32, height: u32, pixel: impl Fn(f32, f32) -> [f32; 4]) -> Vec<u8> {
        let at = |i: u32| ((i % width) as f32 + 0.5, (i / width) as f32 + 0.5);
        (0..width * height).flat_map(|i| pixel(at(i).0, at(i).1).map(|v| v.round().clamp(0.0, 255.0) as u8)).collect()
    }

    #[test]
    fn smooth_pictures_stay_as_they_are() {
        let smooth = picture(64, 32, |x, y| {
            [128.0 + 90.0 * (x * 0.11).sin(), 60.0 + 40.0 * (y * 0.13).cos(), 40.0 + x * 2.0, 255.0]
        });
        let error = off(Encoding::Four, &smooth, 64, 32, 4);
        assert!(error < 1.0, "off by {error}");
        let error = off(Encoding::Two, &smooth, 64, 32, 2);
        assert!(error < 0.8, "off by {error}");
        let error = off(Encoding::One, &smooth, 64, 32, 1);
        assert!(error < 0.8, "off by {error}");
        let grey = vec![77; 16 * 16 * 4];
        assert_eq!(off(Encoding::Four, &grey, 16, 16, 4), 0.0);
        assert_eq!(off(Encoding::One, &grey, 16, 16, 1), 0.0);
    }

    #[test]
    fn every_way_of_splitting_a_block_works() {
        for (shape, mask) in SHAPES.iter().enumerate() {
            assert_eq!(mask & 1, 0, "the first pixel is in the first group");
            assert_eq!(mask >> ANCHORS[shape] & 1, 1, "the anchor is in the second group");
            // Two groups of colours on lines that have nothing in common.
            let pixels: [Vec4; 16] = std::array::from_fn(|i| {
                let t = (i * 5 % 16) as f32 / 15.0;
                if mask >> i & 1 == 1 {
                    Vec4::new(220.0 - 60.0 * t, 30.0, 40.0 + 50.0 * t, 255.0)
                } else {
                    Vec4::new(20.0, 90.0 + 80.0 * t, 200.0, 255.0)
                }
            });
            let found = four(&pixels);
            assert_eq!(found.trailing_zeros(), 1, "two groups are best for shape {shape}");
            let back = read_four(found);
            for (pixel, back) in pixels.iter().zip(back) {
                let back = Vec4::from_array(back.map(f32::from));
                assert!((*pixel - back).abs().max_element() < 7.0, "shape {shape}: {pixel} became {back}");
            }
        }
    }

    #[test]
    fn a_number_that_goes_its_own_way_is_kept_apart() {
        // One of the four numbers has nothing to do with the others.
        for own in 0..4 {
            let pixels = picture(16, 16, |x, y| {
                let mut pixel = [60.0 + x * 6.0; 4];
                pixel[own] = if (x + y * 3.0) as i32 % 2 == 0 { 230.0 } else { 20.0 };
                pixel
            });
            let error = off(Encoding::Four, &pixels, 16, 16, 4);
            assert!(error < 4.0, "number {own} is off by {error}");
        }
    }

    #[test]
    fn pictures_of_any_size_can_be_stored() {
        for (width, height) in [(1, 1), (2, 2), (4, 1), (5, 7), (12, 4)] {
            let pixels = picture(width, height, |x, y| [x * 9.0, y * 9.0, 20.0, 255.0]);
            for encoding in Encoding::ALL {
                assert!(off(encoding, &pixels, width, height, 1) < 2.5, "{encoding:?}, {width}x{height}");
            }
        }
    }

    #[test]
    fn noise_does_not_look_much_different() {
        let mut state = 7u32;
        let mut random = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as f32 / 255.0
        };
        let noise: Vec<f32> = (0..64 * 64).map(|_| random()).collect();
        // Like gravel: brightness jumps from pixel to pixel, the tint changes slowly.
        let gravel = picture(64, 64, |x, y| {
            let n = 60.0 + 120.0 * noise[y as usize * 64 + x as usize];
            [n, n * (0.8 + 0.1 * (x * 0.2).sin()), n * 0.7, 255.0]
        });
        let error = off(Encoding::Four, &gravel, 64, 64, 4);
        assert!(error < 2.6, "off by {error}");
    }
}
