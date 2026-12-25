//! A small language of formulas for textures, terrain and sounds.
//!
//! ```text
//! // Red bricks with grey joints.
//! brick = bricks(4, 8, 0.05)
//! grain = fbm(16, 4)
//! height = brick * (0.8 + 0.2 * grain)
//! color = mix(#8d8a84, mix(#7a3322, #a5533a, brick_id(4, 8)), brick) * (0.8 + 0.4 * grain)
//! ```
//!
//! Every line gives a name to a formula, and later lines can use it. Conditions
//! compare with `<`, `>`, `<=`, `>=`, `==` or `!=`, give 1 or 0 and can be
//! joined with `and`, `or` and `not`. Formulas
//! are worked out for thousands of places at once, which makes them fast.

use std::{
    collections::{HashMap, HashSet},
    ops::RangeInclusive,
    sync::Arc,
};

use ferrum_core::{Vec2, vec2};

/// Every function with the number of arguments it takes. Coordinates `u` and
/// `v` run from 0 to 1 over a texture, `t` counts the seconds of a sound.
pub const FUNCTIONS: &[(&str, RangeInclusive<usize>, &str)] = &[
    ("abs", 1..=1, "abs(x)"),
    ("atan2", 2..=2, "atan2(y, x), counted in turns from 0 to 1"),
    ("ceil", 1..=1, "ceil(x)"),
    ("clamp", 3..=3, "clamp(x, low, high)"),
    ("cos", 1..=1, "cos(turns)"),
    ("exp", 1..=1, "exp(x)"),
    ("floor", 1..=1, "floor(x)"),
    ("fract", 1..=1, "fract(x)"),
    ("length", 2..=3, "length(x, y)"),
    ("log", 1..=1, "log(x)"),
    ("max", 2..=2, "max(a, b)"),
    ("min", 2..=2, "min(a, b)"),
    ("mix", 3..=3, "mix(a, b, t): a where t is 0, b where it is 1"),
    ("mod", 2..=2, "mod(x, n), never negative"),
    ("pow", 2..=2, "pow(x, n)"),
    ("saturate", 1..=1, "saturate(x): x between 0 and 1"),
    ("select", 3..=3, "select(condition, yes, no)"),
    ("sign", 1..=1, "sign(x)"),
    ("sin", 1..=1, "sin(turns)"),
    ("smoothstep", 3..=3, "smoothstep(low, high, x)"),
    ("sqrt", 1..=1, "sqrt(x)"),
    ("random", 1..=2, "random(x, seed): a number from 0 to 1 that depends on x"),
    // Colours.
    ("rgb", 3..=3, "rgb(r, g, b), linear"),
    ("hsv", 3..=3, "hsv(hue, saturation, value)"),
    ("gray", 1..=1, "gray(color): its brightness"),
    // Patterns that repeat seamlessly over a texture.
    ("noise", 1..=2, "noise(scale, seed): soft blobs from 0 to 1"),
    ("fbm", 1..=3, "fbm(scale, octaves, seed): cloudy noise from 0 to 1"),
    ("ridged", 1..=3, "ridged(scale, octaves, seed): noise with sharp crests"),
    ("cells", 1..=2, "cells(scale, seed): distance to the nearest of many points"),
    ("cell_edge", 1..=2, "cell_edge(scale, seed): 0 on the borders between cells"),
    ("cell_id", 1..=2, "cell_id(scale, seed): a random number for every cell"),
    ("bricks", 3..=4, "bricks(columns, rows, joint, shift): 1 on bricks, 0 in the joints"),
    ("brick_id", 2..=3, "brick_id(columns, rows, shift): a random number for every brick"),
    ("line", 2..=3, "line(x, width, softness): 1 where x is close to a whole number"),
    // The same for any place, without repeating.
    ("noise_at", 2..=3, "noise_at(x, y, seed)"),
    ("fbm_at", 2..=4, "fbm_at(x, y, octaves, seed)"),
    ("ridged_at", 2..=4, "ridged_at(x, y, octaves, seed)"),
    ("cells_at", 2..=3, "cells_at(x, y, seed)"),
    // Sounds.
    ("sine", 1..=1, "sine(hertz), where the pitch may change over time"),
    ("triangle", 1..=1, "triangle(hertz)"),
    ("saw", 1..=1, "saw(hertz)"),
    ("square", 1..=2, "square(hertz, width)"),
    ("white", 0..=1, "white(seed): hiss"),
    ("lowpass", 2..=3, "lowpass(sound, hertz, resonance)"),
    ("highpass", 2..=3, "highpass(sound, hertz, resonance)"),
    ("bandpass", 2..=3, "bandpass(sound, hertz, resonance)"),
    ("decay", 1..=2, "decay(seconds, start): 1 at the start, then fading"),
    ("envelope", 3..=4, "envelope(attack, hold, release, start)"),
    ("echo", 3..=3, "echo(sound, seconds, feedback)"),
    ("drive", 2..=2, "drive(sound, amount): soft distortion"),
];

/// One number for every place, or the same everywhere.
#[derive(Clone, Debug)]
pub enum Array {
    Same(f32),
    Each(Arc<Vec<f32>>),
}

#[derive(Clone, Debug)]
pub enum Value {
    Number(Array),
    Color([Array; 3]),
}

#[derive(Clone, Debug)]
enum Expr {
    Number(f32),
    Color([f32; 3]),
    Name(String),
    Call(&'static str, Vec<Expr>),
    Binary(char, Box<(Expr, Expr)>),
    Negative(Box<Expr>),
}

#[derive(Clone, Debug)]
struct Line {
    number: usize,
    name: String,
    formula: Expr,
}

/// A list of named formulas.
#[derive(Clone, Debug)]
pub struct Formulas {
    lines: Vec<Line>,
}

/// A single formula about named numbers, such as `speed > 10 and not falling`.
#[derive(Clone, Debug)]
pub struct Question(Expr);

impl Question {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut parser = Parser::new(text)?;
        let formula = parser.formula()?;
        if *parser.peek() != Token::End {
            return parser.error("the formula has ended before this");
        }
        Ok(Self(formula))
    }

    pub fn ask(&self, values: &Values) -> Result<f32, String> {
        let domain = Domain { inputs: &[], len: 1, rate: 1.0 };
        let answer = Runner { values, domain }.value(&self.0);
        answer.map(|value| value.channel(0).at(0)).map_err(|e| e.replace(" above this line", ""))
    }
}

/// The results, by name.
pub type Values = HashMap<String, Value>;

/// What the formulas are worked out for.
#[derive(Clone, Copy, Debug)]
pub struct Domain<'a> {
    pub inputs: &'a [(&'a str, Array)],
    pub len: usize,
    /// For sounds: samples in a second.
    pub rate: f32,
}

impl Formulas {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut parser = Parser::new(text)?;
        let mut lines = Vec::new();
        while let Some(line) = parser.line()? {
            lines.push(line);
        }
        Ok(Self { lines })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.lines.iter().map(|line| line.name.as_str())
    }

    pub fn defines(&self, name: &str) -> bool {
        self.lines.iter().any(|line| line.name == name)
    }

    /// All lines up to the first that defines a name, including that one.
    pub fn until(&self, name: &str) -> Option<Self> {
        let last = self.lines.iter().position(|line| line.name == name)?;
        Some(Self { lines: self.lines[..=last].to_vec() })
    }

    /// Only the lines that some names depend on, except for those that define
    /// a name in `given`.
    pub fn needed_for(&self, names: &[&str], given: &[&str]) -> Self {
        let mut needed: HashSet<&str> = names.iter().copied().collect();
        let mut lines = Vec::new();
        for line in self.lines.iter().rev() {
            if !given.contains(&line.name.as_str()) && needed.remove(line.name.as_str()) {
                line.formula.names(&mut needed);
                lines.push(line.clone());
            }
        }
        lines.reverse();
        Self { lines }
    }

    /// Whether some line reads a name.
    pub fn uses(&self, name: &str) -> bool {
        let mut names = HashSet::new();
        self.lines.iter().for_each(|line| line.formula.names(&mut names));
        names.contains(name)
    }

    /// Works out all formulas. Calling this for a single place first finds
    /// every mistake quickly.
    pub fn run(&self, domain: Domain) -> Result<Values, String> {
        let mut values: Values =
            domain.inputs.iter().map(|(name, array)| ((*name).to_owned(), Value::Number(array.clone()))).collect();
        for line in &self.lines {
            let value = Runner { values: &values, domain }
                .value(&line.formula)
                .map_err(|e| format!("line {}, {}: {e}", line.number, line.name))?;
            values.insert(line.name.clone(), value);
        }
        Ok(values)
    }

    /// A setting: a formula that is the same everywhere.
    pub fn constant(&self, name: &str) -> Result<Option<f32>, String> {
        let Some(line) = self.lines.iter().rfind(|line| line.name == name) else { return Ok(None) };
        let alone = Self { lines: vec![line.clone()] };
        let values = alone.run(Domain { inputs: &[], len: 1, rate: 1.0 }).unwrap_or_default();
        match values.get(name) {
            Some(Value::Number(Array::Same(x))) => Ok(Some(*x)),
            _ => Err(format!("{name} must be a plain number")),
        }
    }
}

impl Expr {
    /// Collects all names it reads.
    fn names<'a>(&'a self, found: &mut HashSet<&'a str>) {
        match self {
            Self::Number(_) | Self::Color(_) => {}
            Self::Name(name) => {
                found.insert(name);
            }
            Self::Call(_, arguments) => arguments.iter().for_each(|a| a.names(found)),
            Self::Binary(_, sides) => {
                sides.0.names(found);
                sides.1.names(found);
            }
            Self::Negative(inner) => inner.names(found),
        }
    }
}

impl Array {
    pub fn new(values: Vec<f32>) -> Self {
        Self::Each(Arc::new(values))
    }

    pub fn at(&self, i: usize) -> f32 {
        match self {
            Self::Same(x) => *x,
            Self::Each(values) => values[i],
        }
    }

    pub fn to_vec(&self, len: usize) -> Vec<f32> {
        match self {
            Self::Same(x) => vec![*x; len],
            Self::Each(values) => values.to_vec(),
        }
    }

    fn map(&self, f: impl Fn(f32) -> f32) -> Self {
        match self {
            Self::Same(x) => Self::Same(f(*x)),
            Self::Each(values) => Self::new(values.iter().map(|x| f(*x)).collect()),
        }
    }

    fn zip(&self, other: &Self, f: impl Fn(f32, f32) -> f32) -> Self {
        match (self, other) {
            (Self::Same(a), Self::Same(b)) => Self::Same(f(*a, *b)),
            (Self::Same(a), Self::Each(b)) => Self::new(b.iter().map(|b| f(*a, *b)).collect()),
            (Self::Each(a), Self::Same(b)) => Self::new(a.iter().map(|a| f(*a, *b)).collect()),
            (Self::Each(a), Self::Each(b)) => Self::new(a.iter().zip(b.iter()).map(|(a, b)| f(*a, *b)).collect()),
        }
    }
}

impl Value {
    pub fn channel(&self, i: usize) -> &Array {
        match self {
            Self::Number(array) => array,
            Self::Color(channels) => &channels[i],
        }
    }

    fn map(&self, f: impl Fn(f32) -> f32) -> Self {
        match self {
            Self::Number(array) => Self::Number(array.map(f)),
            Self::Color(channels) => Self::Color(channels.each_ref().map(|c| c.map(&f))),
        }
    }

    /// Numbers count for all three channels when the other side is a colour.
    fn zip(&self, other: &Self, f: impl Fn(f32, f32) -> f32) -> Self {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => Self::Number(a.zip(b, f)),
            _ => Self::Color([0, 1, 2].map(|i| self.channel(i).zip(other.channel(i), &f))),
        }
    }
}

struct Runner<'a> {
    values: &'a Values,
    domain: Domain<'a>,
}

impl Runner<'_> {
    fn value(&self, expr: &Expr) -> Result<Value, String> {
        Ok(match expr {
            Expr::Number(x) => Value::Number(Array::Same(*x)),
            Expr::Color(color) => Value::Color(color.map(Array::Same)),
            Expr::Name(name) => self.values.get(name).cloned().ok_or_else(|| {
                let mut known: Vec<&str> = self.values.keys().map(String::as_str).collect();
                known.sort_unstable();
                format!("there is no {name} above this line; there are {}", known.join(", "))
            })?,
            Expr::Negative(inner) => self.value(inner)?.map(|x| -x),
            Expr::Binary(operator, sides) => {
                let (a, b) = (self.value(&sides.0)?, self.value(&sides.1)?);
                match operator {
                    '+' => a.zip(&b, |a, b| a + b),
                    '-' => a.zip(&b, |a, b| a - b),
                    '*' => a.zip(&b, |a, b| a * b),
                    '/' => a.zip(&b, |a, b| if b == 0.0 { 0.0 } else { a / b }),
                    '^' => a.zip(&b, |a, b| a.max(0.0).powf(b)),
                    '<' => a.zip(&b, |a, b| f32::from(a < b)),
                    '≤' => a.zip(&b, |a, b| f32::from(a <= b)),
                    '≥' => a.zip(&b, |a, b| f32::from(a >= b)),
                    '≡' => a.zip(&b, |a, b| f32::from(a == b)),
                    '≠' => a.zip(&b, |a, b| f32::from(a != b)),
                    '&' => a.zip(&b, |a, b| f32::from(a > 0.5 && b > 0.5)),
                    '|' => a.zip(&b, |a, b| f32::from(a > 0.5 || b > 0.5)),
                    '!' => a.map(|a| f32::from(a <= 0.5)),
                    _ => a.zip(&b, |a, b| f32::from(a > b)),
                }
            }
            Expr::Call(name, arguments) => {
                let arguments = arguments.iter().map(|a| self.value(a)).collect::<Result<Vec<_>, _>>()?;
                self.call(name, &arguments).map_err(|e| format!("{name}: {e}"))?
            }
        })
    }

    fn call(&self, name: &str, arguments: &[Value]) -> Result<Value, String> {
        let number = |i: usize, default: f32| match arguments.get(i) {
            None => Ok(Array::Same(default)),
            Some(Value::Number(array)) => Ok(array.clone()),
            Some(Value::Color(_)) => Err(format!("argument {} must be a number, not a colour", i + 1)),
        };
        let constant = |i: usize, default: f32| match number(i, default)? {
            Array::Same(x) => Ok(x),
            Array::Each(_) => Err(format!("argument {} must be the same everywhere", i + 1)),
        };
        let seed = |i: usize| constant(i, 0.0).map(|s| s as i64 as u32);
        let a = arguments.first();
        let x = |i: usize| &arguments[i];

        // Plain functions work on numbers and colours alike.
        let simple = match name {
            "abs" => Some(x(0).map(f32::abs)),
            "ceil" => Some(x(0).map(f32::ceil)),
            "floor" => Some(x(0).map(f32::floor)),
            "fract" => Some(x(0).map(|x| x - x.floor())),
            "sqrt" => Some(x(0).map(|x| x.max(0.0).sqrt())),
            "exp" => Some(x(0).map(f32::exp)),
            "log" => Some(x(0).map(|x| x.max(1e-12).ln())),
            "sign" => Some(x(0).map(|x| if x == 0.0 { 0.0 } else { x.signum() })),
            "sin" => Some(x(0).map(|x| (x.fract() * std::f32::consts::TAU).sin())),
            "cos" => Some(x(0).map(|x| (x.fract() * std::f32::consts::TAU).cos())),
            "saturate" => Some(x(0).map(|x| x.clamp(0.0, 1.0))),
            "min" => Some(x(0).zip(x(1), f32::min)),
            "max" => Some(x(0).zip(x(1), f32::max)),
            "pow" => Some(x(0).zip(x(1), |a, b| a.max(0.0).powf(b))),
            "mod" => Some(x(0).zip(x(1), |a, b| if b == 0.0 { 0.0 } else { a.rem_euclid(b) })),
            "clamp" => Some(x(0).zip(x(1), f32::max).zip(x(2), f32::min)),
            "mix" => {
                let rest = x(2).map(|t| 1.0 - t);
                Some(x(0).zip(&rest, |a, t| a * t).zip(&x(1).zip(x(2), |b, t| b * t), |a, b| a + b))
            }
            "select" => {
                let yes = x(0).map(|c| f32::from(c > 0.5));
                let no = yes.map(|c| 1.0 - c);
                Some(x(1).zip(&yes, |a, c| a * c).zip(&x(2).zip(&no, |b, c| b * c), |a, b| a + b))
            }
            "smoothstep" => {
                let (low, high) = (number(0, 0.0)?, number(1, 1.0)?);
                let width = high.zip(&low, |h, l| h - l);
                let t = x(2).zip(&Value::Number(low), |x, l| x - l).zip(&Value::Number(width), |x, w| {
                    if w == 0.0 { f32::from(x >= 0.0) } else { (x / w).clamp(0.0, 1.0) }
                });
                Some(t.map(|t| t * t * (3.0 - 2.0 * t)))
            }
            _ => None,
        };
        if let Some(value) = simple {
            return Ok(value);
        }

        let len = self.domain.len;
        let input = |name: &str| match self.domain.inputs.iter().find(|(input, _)| *input == name) {
            Some((_, array)) => Ok(array),
            None => Err(match name {
                "t" => "only sounds have time".to_owned(),
                _ => "only textures repeat; use the version that ends in _at".to_owned(),
            }),
        };
        // Works out a pattern for every place on the texture.
        let tiled = |scale: Vec2, f: &dyn Fn(Vec2) -> f32| -> Result<Value, String> {
            let (u, v) = (input("u")?, input("v")?);
            let each = (0..len).map(|i| f(vec2(u.at(i), v.at(i)) * scale)).collect();
            Ok(Value::Number(Array::new(each)))
        };
        let whole = |i: usize| -> Result<f32, String> {
            let scale = constant(i, 1.0)?.round();
            if scale < 1.0 { Err(format!("argument {} must be 1 or more", i + 1)) } else { Ok(scale) }
        };
        let placed = |f: &dyn Fn(Vec2) -> f32| -> Result<Value, String> {
            let (px, py) = (number(0, 0.0)?, number(1, 0.0)?);
            Ok(Value::Number(match (&px, &py) {
                (Array::Same(px), Array::Same(py)) => Array::Same(f(vec2(*px, *py))),
                _ => Array::new((0..len).map(|i| f(vec2(px.at(i), py.at(i)))).collect()),
            }))
        };
        let rate = self.domain.rate;

        Ok(match name {
            "length" => {
                let (a, b, c) = (number(0, 0.0)?, number(1, 0.0)?, number(2, 0.0)?);
                let flat = a.zip(&b, |a, b| a * a + b * b);
                Value::Number(flat.zip(&c, |ab, c| (ab + c * c).sqrt()))
            }
            "atan2" => {
                let turns = |y: f32, x: f32| (y.atan2(x) / std::f32::consts::TAU).rem_euclid(1.0);
                Value::Number(number(0, 0.0)?.zip(&number(1, 0.0)?, turns))
            }
            "random" => {
                let seed = seed(1)?;
                Value::Number(number(0, 0.0)?.map(|x| unit(hash((x * 1024.0).round() as i32, 7, seed))))
            }
            "rgb" => Value::Color([number(0, 0.0)?, number(1, 0.0)?, number(2, 0.0)?]),
            "hsv" => {
                let (h, s, v) = (number(0, 0.0)?, number(1, 0.0)?, number(2, 0.0)?);
                let channel = |shift: f32| {
                    let k = h.map(|h| ((h + shift).rem_euclid(1.0) * 6.0 - 3.0).abs() - 1.0);
                    k.zip(&s, |k, s| 1.0 - s + s * k.clamp(0.0, 1.0)).zip(&v, |a, b| a * b)
                };
                Value::Color([channel(0.0), channel(2.0 / 3.0), channel(1.0 / 3.0)])
            }
            "gray" => {
                let a = a.expect("arguments were counted");
                let red_green = a.channel(0).zip(a.channel(1), |r, g| r * 0.2126 + g * 0.7152);
                Value::Number(red_green.zip(a.channel(2), |rg, b| rg + b * 0.0722))
            }

            "noise" => {
                let (scale, seed) = (whole(0)?, seed(1)?);
                tiled(Vec2::splat(scale), &|p| noise(p, scale as i32, seed) * 0.5 + 0.5)?
            }
            "fbm" | "ridged" => {
                let (scale, octaves, seed) = (whole(0)?, constant(1, 4.0)? as u32, seed(2)?);
                let ridged = name == "ridged";
                tiled(Vec2::splat(scale), &|p| fractal(p, scale as i32, octaves, seed, ridged))?
            }
            "cells" | "cell_edge" | "cell_id" => {
                let (scale, seed) = (whole(0)?, seed(1)?);
                let pick = |(nearest, second, id): (f32, f32, f32)| match name {
                    "cells" => nearest,
                    "cell_edge" => second - nearest,
                    _ => id,
                };
                tiled(Vec2::splat(scale), &|p| pick(cells(p, scale as i32, seed)))?
            }
            "bricks" | "brick_id" => {
                let (columns, rows) = (whole(0)?, whole(1)?);
                let joint = if name == "bricks" { constant(2, 0.05)? } else { 0.0 };
                let shift = constant(if name == "bricks" { 3 } else { 2 }, 0.5)?;
                tiled(vec2(columns, rows), &|p| {
                    let row = p.y.floor();
                    let x = p.x + row * shift;
                    if name == "brick_id" {
                        let column = (x.floor() as i32).rem_euclid(columns as i32);
                        return unit(hash(column, row as i32, 77));
                    }
                    // Joints are equally wide on all sides, whatever the shape of the brick.
                    let to_edge = |f: f32, cells: f32| (0.5 - (f - f.floor() - 0.5).abs()) / cells;
                    let distance = to_edge(x, columns).min(to_edge(p.y, rows)) * rows;
                    let t = ((distance / joint.max(1e-4)) * 2.0 - 1.0).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                })?
            }
            "line" => {
                let (width, soft) = (constant(1, 0.1)?, constant(2, 0.02)?.max(1e-4));
                Value::Number(number(0, 0.0)?.map(|x| {
                    let distance = (x - x.round()).abs();
                    1.0 - ((distance - width * 0.5) / soft + 0.5).clamp(0.0, 1.0)
                }))
            }

            "noise_at" => {
                let seed = seed(2)?;
                placed(&|p| noise(p, 0, seed) * 0.5 + 0.5)?
            }
            "fbm_at" | "ridged_at" => {
                let (octaves, seed) = (constant(2, 4.0)? as u32, seed(3)?);
                placed(&|p| fractal(p, 0, octaves, seed, name == "ridged_at"))?
            }
            "cells_at" => {
                let seed = seed(2)?;
                placed(&|p| cells(p, 0, seed).0)?
            }

            "sine" | "triangle" | "saw" | "square" => {
                input("t")?;
                let (pitch, width) = (number(0, 440.0)?, constant(1, 0.5)?);
                let mut phase = 0.0_f64;
                let mut wave = Vec::with_capacity(len);
                for i in 0..len {
                    let p = phase as f32;
                    wave.push(match name {
                        "sine" => (p * std::f32::consts::TAU).sin(),
                        "triangle" => 1.0 - 4.0 * ((p + 0.25).fract() - 0.5).abs(),
                        "saw" => 2.0 * p - 1.0,
                        _ => f32::from(p < width) * 2.0 - 1.0,
                    });
                    phase = (phase + f64::from(pitch.at(i) / rate)).rem_euclid(1.0);
                }
                Value::Number(Array::new(wave))
            }
            "white" => {
                input("t")?;
                let seed = seed(0)?;
                let hiss = (0..len).map(|i| unit(hash(i as i32, 0, seed)) * 2.0 - 1.0).collect();
                Value::Number(Array::new(hiss))
            }
            "lowpass" | "highpass" | "bandpass" => {
                let (sound, cutoff, resonance) = (number(0, 0.0)?, number(1, 1000.0)?, constant(2, 0.7)?);
                // The state variable filter as derived by Andrew Simper.
                let (mut one, mut two) = (0.0_f32, 0.0_f32);
                let k = 1.0 / resonance.max(0.05);
                let filtered = (0..len).map(|i| {
                    let g = (std::f32::consts::PI * (cutoff.at(i) / rate).clamp(1e-5, 0.49)).tan();
                    let a1 = 1.0 / (1.0 + g * (g + k));
                    let v3 = sound.at(i) - two;
                    let v1 = a1 * one + a1 * g * v3;
                    let v2 = two + a1 * g * one + a1 * g * g * v3;
                    one = 2.0 * v1 - one;
                    two = 2.0 * v2 - two;
                    match name {
                        "lowpass" => v2,
                        "bandpass" => v1 * k,
                        _ => sound.at(i) - k * v1 - v2,
                    }
                });
                Value::Number(Array::new(filtered.collect()))
            }
            "decay" => {
                let (length, start) = (number(0, 1.0)?, number(1, 0.0)?);
                let t = input("t")?.zip(&start, |t, start| t - start);
                // Down to a thousandth after the given time.
                Value::Number(t.zip(&length, |t, l| if t < 0.0 { 0.0 } else { (-6.9 * t / l.max(1e-4)).exp() }))
            }
            "envelope" => {
                let (attack, hold, release) = (constant(0, 0.01)?, constant(1, 0.1)?, constant(2, 0.1)?);
                let start = constant(3, 0.0)?;
                Value::Number(input("t")?.map(|t| {
                    let t = t - start;
                    if t < 0.0 {
                        0.0
                    } else if t < attack {
                        t / attack
                    } else {
                        (1.0 - (t - attack - hold).max(0.0) / release.max(1e-4)).max(0.0)
                    }
                }))
            }
            "echo" => {
                let (sound, delay, feedback) = (number(0, 0.0)?, constant(1, 0.2)?, constant(2, 0.4)?);
                let steps = ((delay * rate) as usize).max(1);
                let mut out = sound.to_vec(len);
                for i in steps..len {
                    out[i] += out[i - steps] * feedback.clamp(-0.98, 0.98);
                }
                Value::Number(Array::new(out))
            }
            "drive" => {
                let amount = constant(1, 1.0)?.max(0.01);
                Value::Number(number(0, 0.0)?.map(|x| (x * amount).tanh() / amount.tanh()))
            }
            _ => return Err("this function has no meaning yet".to_owned()),
        })
    }
}

/// A well mixed number for a place on a grid.
pub fn hash(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h = (h ^ seed.wrapping_mul(0xC2B2_AE3D)).wrapping_add(0x1656_67B1);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}

/// Turns a hash into a number from 0 to 1.
pub fn unit(hash: u32) -> f32 {
    (hash >> 8) as f32 / 16_777_216.0
}

fn wrap(i: i32, period: i32) -> i32 {
    if period > 0 { i.rem_euclid(period) } else { i }
}

/// Gradient noise from about -1 to 1. A period above zero makes it repeat.
pub fn noise(p: Vec2, period: i32, seed: u32) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let (cx, cy) = (cell.x as i32, cell.y as i32);
    let corner = |dx: i32, dy: i32| {
        let angle = unit(hash(wrap(cx + dx, period), wrap(cy + dy, period), seed)) * std::f32::consts::TAU;
        let (sin, cos) = angle.sin_cos();
        (f.x - dx as f32) * cos + (f.y - dy as f32) * sin
    };
    let ease = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (tx, ty) = (ease(f.x), ease(f.y));
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * tx;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * tx;
    ((top + (bottom - top) * ty) * 1.5).clamp(-1.0, 1.0)
}

/// Noise on top of finer noise, from 0 to 1.
fn fractal(mut p: Vec2, mut period: i32, octaves: u32, seed: u32, ridged: bool) -> f32 {
    let (mut sum, mut total, mut weight, mut detail) = (0.0, 0.0, 0.5, 1.0);
    for octave in 0..octaves.clamp(1, 12) {
        let n = noise(p, period, seed.wrapping_add(octave * 101));
        if ridged {
            let crest = (1.0 - n.abs()).powi(2);
            // Valleys stay smooth, crests get more detail.
            sum += crest * weight * detail;
            detail = crest.clamp(0.0, 1.0);
        } else {
            sum += (n * 0.5 + 0.5) * weight;
        }
        total += weight;
        weight *= 0.5;
        // Turning the grid hides its directions, but would break repeating.
        p = if period > 0 { p * 2.0 } else { vec2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) };
        period *= 2;
    }
    sum / total
}

/// Distances to the nearest and second nearest of points scattered one per
/// square, and a random number that belongs to the nearest one.
fn cells(p: Vec2, period: i32, seed: u32) -> (f32, f32, f32) {
    let cell = p.floor();
    let (mut nearest, mut second, mut id) = (9.0, 9.0, 0.0);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (x, y) = (cell.x as i32 + dx, cell.y as i32 + dy);
            let h = hash(wrap(x, period), wrap(y, period), seed);
            let point = vec2(x as f32 + unit(h), y as f32 + unit(h.wrapping_mul(0x9E37_79B1) ^ (h >> 13)));
            let distance = p.distance(point);
            if distance < nearest {
                (second, nearest, id) = (nearest, distance, unit(h.wrapping_mul(0x85EB_CA77)));
            } else if distance < second {
                second = distance;
            }
        }
    }
    (nearest, second, id)
}

/// A colour as written on the web, turned into linear light.
pub fn hex_color(text: &str) -> Option<[f32; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.is_ascii() {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&digits[i * 2..i * 2 + 2], 16).ok().map(|x| srgb_to_linear(x.into()));
    Some([channel(0)?, channel(1)?, channel(2)?])
}

/// From 0..255 as stored in pictures to linear light from 0 to 1.
pub fn srgb_to_linear(value: f32) -> f32 {
    let x = value / 255.0;
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

/// The opposite of [`srgb_to_linear`].
pub fn linear_to_srgb(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    (if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }) * 255.0
}

/// Signs that are written with two characters.
const PAIRS: [(&str, char); 4] = [("<=", '≤'), (">=", '≥'), ("==", '≡'), ("!=", '≠')];

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f32),
    Color([f32; 3]),
    Name(String),
    Symbol(char),
    End,
}

struct Parser {
    tokens: Vec<(usize, Token)>,
    next: usize,
}

impl Parser {
    fn new(text: &str) -> Result<Self, String> {
        let mut tokens = Vec::new();
        // Inside parentheses a formula may go on in the next line.
        let mut open = 0;
        for (index, line) in text.lines().enumerate() {
            let number = index + 1;
            let line = line.split("//").next().unwrap_or_default();
            let mut rest = line.trim_start();
            while let Some(first) = rest.chars().next() {
                let end = |f: &dyn Fn(char) -> bool| rest.find(|c| !f(c)).unwrap_or(rest.len());
                let (token, length) = if first.is_ascii_digit() || first == '.' {
                    let length = end(&|c| c.is_ascii_digit() || c == '.');
                    let value = rest[..length].parse();
                    (
                        Token::Number(value.map_err(|_| format!("line {number}: {} is no number", &rest[..length]))?),
                        length,
                    )
                } else if first == '#' {
                    let length = 1 + rest[1..].find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(rest.len() - 1);
                    let color = hex_color(&rest[..length])
                        .ok_or_else(|| format!("line {number}: colours look like #a0b0c0, not {}", &rest[..length]))?;
                    (Token::Color(color), length)
                } else if first.is_alphabetic() || first == '_' {
                    let length = end(&|c| c.is_alphanumeric() || c == '_' || c == '.');
                    (Token::Name(rest[..length].to_owned()), length)
                } else if let Some((_, sign)) = PAIRS.iter().find(|(pair, _)| rest.starts_with(pair)) {
                    (Token::Symbol(*sign), 2)
                } else if "+-*/^<>(),=".contains(first) {
                    open += i32::from(first == '(') - i32::from(first == ')');
                    (Token::Symbol(first), 1)
                } else {
                    return Err(format!("line {number}: {first} does not belong here"));
                };
                tokens.push((number, token));
                rest = rest[length..].trim_start();
            }
            if open <= 0 && tokens.last().is_some_and(|(_, last)| *last != Token::End) {
                tokens.push((number, Token::End));
            }
        }
        if open > 0 {
            return Err("a closing parenthesis is missing".to_owned());
        }
        Ok(Self { tokens, next: 0 })
    }

    fn peek(&self) -> &Token {
        self.tokens.get(self.next).map_or(&Token::End, |(_, token)| token)
    }

    fn take(&mut self) -> Token {
        let token = self.peek().clone();
        self.next += 1;
        token
    }

    fn accept(&mut self, symbols: &str) -> Option<char> {
        match self.peek() {
            Token::Symbol(c) if symbols.contains(*c) => {
                let c = *c;
                self.next += 1;
                Some(c)
            }
            _ => None,
        }
    }

    fn error<T>(&self, what: impl std::fmt::Display) -> Result<T, String> {
        let line = self.tokens.get(self.next.min(self.tokens.len().max(1) - 1)).map_or(0, |(line, _)| *line);
        Err(format!("line {line}: {what}"))
    }

    fn line(&mut self) -> Result<Option<Line>, String> {
        let Some((number, _)) = self.tokens.get(self.next).cloned() else { return Ok(None) };
        let Token::Name(name) = self.take() else {
            self.next -= 1;
            return self.error("a line starts with a name, as in `height = noise(8)`");
        };
        if self.accept("=").is_none() {
            return self.error(format!("= is missing after {name}"));
        }
        let formula = self.formula()?;
        if self.take() != Token::End {
            self.next -= 1;
            return self.error("this line goes on after its formula has ended");
        }
        Ok(Some(Line { number, name, formula }))
    }

    /// Conditions count as true above one half, and give 1 or 0.
    fn formula(&mut self) -> Result<Expr, String> {
        let mut left = self.both()?;
        while self.accept_word("or") {
            left = Expr::Binary('|', Box::new((left, self.both()?)));
        }
        Ok(left)
    }

    fn both(&mut self) -> Result<Expr, String> {
        let mut left = self.opposite()?;
        while self.accept_word("and") {
            left = Expr::Binary('&', Box::new((left, self.opposite()?)));
        }
        Ok(left)
    }

    fn opposite(&mut self) -> Result<Expr, String> {
        if self.accept_word("not") {
            return Ok(Expr::Binary('!', Box::new((self.opposite()?, Expr::Number(0.0)))));
        }
        let left = self.chain("<>≤≥≡≠", Self::sum)?;
        match self.peek() {
            Token::Symbol('=') => self.error("whether two numbers are the same is written with =="),
            _ => Ok(left),
        }
    }

    fn accept_word(&mut self, word: &str) -> bool {
        let found = matches!(self.peek(), Token::Name(name) if name == word);
        self.next += usize::from(found);
        found
    }

    fn sum(&mut self) -> Result<Expr, String> {
        self.chain("+-", Self::product)
    }

    fn product(&mut self) -> Result<Expr, String> {
        self.chain("*/", Self::sign)
    }

    fn chain(&mut self, symbols: &str, part: fn(&mut Self) -> Result<Expr, String>) -> Result<Expr, String> {
        let mut left = part(self)?;
        while let Some(symbol) = self.accept(symbols) {
            left = Expr::Binary(symbol, Box::new((left, part(self)?)));
        }
        Ok(left)
    }

    fn sign(&mut self) -> Result<Expr, String> {
        if self.accept("-").is_some() {
            return Ok(Expr::Negative(Box::new(self.sign()?)));
        }
        let base = self.atom()?;
        match self.accept("^") {
            Some(symbol) => Ok(Expr::Binary(symbol, Box::new((base, self.sign()?)))),
            None => Ok(base),
        }
    }

    fn atom(&mut self) -> Result<Expr, String> {
        match self.take() {
            Token::Number(x) => Ok(Expr::Number(x)),
            Token::Color(color) => Ok(Expr::Color(color)),
            Token::Symbol('(') => {
                let inner = self.formula()?;
                match self.accept(")") {
                    Some(_) => Ok(inner),
                    None => self.error(") is missing"),
                }
            }
            Token::Name(name) if self.accept("(").is_some() => {
                let Some((name, count, usage)) = FUNCTIONS.iter().find(|(f, ..)| *f == name) else {
                    let known: Vec<&str> = FUNCTIONS.iter().map(|(f, ..)| *f).collect();
                    return self.error(format!("there is no function {name}; there are {}", known.join(", ")));
                };
                let mut arguments = Vec::new();
                while self.accept(")").is_none() {
                    if !arguments.is_empty() && self.accept(",").is_none() {
                        return self.error(format!("a comma or ) is missing in {name}(...)"));
                    }
                    arguments.push(self.formula()?);
                }
                if !count.contains(&arguments.len()) {
                    return self.error(format!("{} arguments are not right for {usage}", arguments.len()));
                }
                Ok(Expr::Call(name, arguments))
            }
            Token::Name(name) => Ok(Expr::Name(name)),
            _ => {
                self.next -= 1;
                self.error("a number, a name or ( is missing")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Result<Values, String> {
        let u: Vec<f32> = (0..64).map(|i| i as f32 / 64.0).collect();
        let inputs = [("u", Array::new(u)), ("v", Array::Same(0.3)), ("t", Array::Same(0.0))];
        Formulas::parse(text)?.run(Domain { inputs: &inputs, len: 64, rate: 1000.0 })
    }

    fn first(text: &str) -> f32 {
        run(&format!("a = {text}")).unwrap()["a"].channel(0).at(0)
    }

    #[test]
    fn questions_combine_conditions() {
        let values: Values = [("speed", 120.0), ("falling", 0.0)]
            .map(|(name, x)| (name.to_owned(), Value::Number(Array::Same(x))))
            .into();
        let ask = |text: &str| Question::parse(text).and_then(|q| q.ask(&values));
        assert_eq!(ask("speed > 100 and not falling"), Ok(1.0));
        assert_eq!(ask("speed > 200 or falling"), Ok(0.0));
        assert_eq!(ask("not (speed > 200 or falling) and speed / 2 > 59"), Ok(1.0));
        assert_eq!(ask("speed / 60"), Ok(2.0));
        assert_eq!(ask("sped > 1").unwrap_err(), "there is no sped; there are falling, speed");
        assert!(ask("speed > 1 speed").unwrap_err().contains("ended before"));
        assert_eq!(ask("speed >= 120 and speed <= 120 and speed == 120"), Ok(1.0));
        assert_eq!(ask("speed != 120 or speed < 120"), Ok(0.0));
        assert_eq!(ask("speed = 120").unwrap_err(), "line 1: whether two numbers are the same is written with ==");
    }

    #[test]
    fn arithmetic_follows_the_usual_order() {
        for (text, expected) in [
            ("1 + 2 * 3", 7.0),
            ("(1 + 2) * 3", 9.0),
            ("10 - 2 - 3", 5.0),
            ("-2 ^ 2", -4.0),
            ("2 ^ 3 ^ 2", 512.0),
            ("8 / 2 / 2", 2.0),
            ("1 + 1 > 1", 1.0),
            ("mix(10, 20, 0.25)", 12.5),
            ("clamp(5, 0, 1)", 1.0),
            ("mod(-1, 4)", 3.0),
            ("select(2 > 1, 5, 6)", 5.0),
            ("smoothstep(0, 1, 0.5)", 0.5),
            ("sin(0.25)", 1.0),
        ] {
            assert!((first(text) - expected).abs() < 1e-5, "{text} gave {}", first(text));
        }
    }

    #[test]
    fn colours_mix_with_numbers() {
        let values = run("a = mix(#000000, #ffffff, 0.5) * 2\nb = gray(a)").unwrap();
        assert!(matches!(values["a"], Value::Color(_)));
        assert!((values["b"].channel(0).at(3) - 1.0).abs() < 1e-5);
        assert!((first("hsv(0, 1, 1)") - 1.0).abs() < 1e-5, "hue 0 is red");
    }

    #[test]
    fn patterns_stay_in_range_and_repeat() {
        for pattern in
            ["noise(5)", "fbm(4, 6)", "ridged(3, 5)", "cells(6)", "cell_id(6)", "bricks(4, 8, 0.1)", "brick_id(4, 8)"]
        {
            let program = Formulas::parse(&format!("a = {pattern}")).unwrap();
            let at = |u: f32, v: f32| {
                let inputs = [("u", Array::new(vec![u])), ("v", Array::new(vec![v]))];
                program.run(Domain { inputs: &inputs, len: 1, rate: 1.0 }).unwrap()["a"].channel(0).at(0)
            };
            let mut seen = Vec::new();
            for i in 0..400 {
                let (u, v) = (i as f32 * 0.618 % 1.0, i as f32 * 0.414 % 1.0);
                let value = at(u, v);
                assert!((0.0..=1.5).contains(&value), "{pattern} gave {value}");
                assert!((value - at(u + 1.0, v)).abs() < 0.02, "{pattern} has a seam");
                assert!((value - at(u, v + 1.0)).abs() < 0.02 || pattern.starts_with("brick"), "{pattern} has a seam");
                seen.push(value);
            }
            let spread = seen.iter().fold(0.0_f32, |a, b| a.max(*b)) - seen.iter().fold(9.0_f32, |a, b| a.min(*b));
            assert!(spread > 0.4, "{pattern} hardly varies: {spread}");
        }
    }

    #[test]
    fn mistakes_name_the_line_and_what_would_work() {
        for (text, expected) in [
            ("a = 1\nb = c + 1", "line 2, b: there is no c above this line; there are a, t, u, v"),
            ("a = nois(4)", "line 1: there is no function nois; there are abs"),
            ("a = clamp(1)", "line 1: 1 arguments are not right for clamp(x, low, high)"),
            ("a = (1 + 2", "a closing parenthesis is missing"),
            ("5 = a", "line 1: a line starts with a name"),
            ("a = 1 2", "line 1: this line goes on after its formula has ended"),
            ("a = noise(rgb(1, 1, 1))", "line 1, a: noise: argument 1 must be a number, not a colour"),
        ] {
            let error = run(text).unwrap_err();
            assert!(error.starts_with(expected), "{text:?} gave {error:?}");
        }
    }

    #[test]
    fn formulas_may_span_lines_and_have_comments() {
        let values = run("// A comment\na = max(1, // the first\n   2)\n\nb = a * 2 // done\n").unwrap();
        assert_eq!(values["b"].channel(0).at(0), 4.0);
    }

    #[test]
    fn only_what_is_needed_is_worked_out() {
        let program = Formulas::parse("a = 1\nb = a + 1\na = 5\nc = a * b\nd = b").unwrap();
        let names = |f: Formulas| f.names().map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(names(program.needed_for(&["d"], &[])), ["a", "b", "d"]);
        assert_eq!(names(program.needed_for(&["c"], &["b"])), ["a", "c"]);
        assert_eq!(names(program.until("b").unwrap()), ["a", "b"]);
        assert!(program.until("e").is_none() && program.uses("b") && !program.uses("d"));
    }

    #[test]
    fn settings_can_be_read_without_running() {
        let program = Formulas::parse("size = 256 * 2\nheight = noise(4)").unwrap();
        assert_eq!(program.constant("size"), Ok(Some(512.0)));
        assert_eq!(program.constant("speed"), Ok(None));
        assert!(program.constant("height").is_err());
    }

    #[test]
    fn a_tone_has_the_pitch_it_was_given() {
        let t: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
        let program = Formulas::parse("out = sine(50)\nquiet = lowpass(sine(400), 20)").unwrap();
        let inputs = [("t", Array::new(t))];
        let values = program.run(Domain { inputs: &inputs, len: 1000, rate: 1000.0 }).unwrap();
        let wave = values["out"].channel(0).to_vec(1000);
        let crossings = wave.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((49..=50).contains(&crossings), "{crossings}");
        assert!(values["quiet"].channel(0).to_vec(1000)[500..].iter().all(|x| x.abs() < 0.1));
    }
}
