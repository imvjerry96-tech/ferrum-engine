//! Small pictures, drawn with lines so that they are sharp at any size.
//!
//! Each is a few strokes on a square of 16 by 16: `M x y` begins a line, `L x
//! y` goes on, `Z` closes it and `F` fills it, `O x y r` is a circle and `D x
//! y r` a disc.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2};

pub type Icon = &'static str;

pub const SAVE: Icon = "M3 3 L11 3 L13 5 L13 13 L3 13 Z M5.5 3 L5.5 6.5 L10 6.5 L10 3 M5 13 L5 9.5 L11 9.5 L11 13";
pub const UNDO: Icon = "M6 3 L3 6 L6 9 M3 6 L9.5 6 L12 7.2 L13 9.5 L12 11.8 L9.5 13 L6 13";
pub const REDO: Icon = "M10 3 L13 6 L10 9 M13 6 L6.5 6 L4 7.2 L3 9.5 L4 11.8 L6.5 13 L10 13";
pub const SELECT: Icon = "M4 2.5 L12.5 9 L8 9.4 Z F M4 2.5 L8 9.4 L4 13 Z F M8 9.4 L10 13.6";
pub const MOVE: Icon = "M8 2 L8 14 M2 8 L14 8 M6.2 3.8 L8 2 L9.8 3.8 M6.2 12.2 L8 14 L9.8 12.2 M3.8 6.2 L2 8 L3.8 9.8 M12.2 6.2 L14 8 L12.2 9.8";
pub const TURN: Icon = "M13 5 L13 2 M13 5 L10 5 M12.8 4.8 L10.6 3 L7.8 2.6 L5 3.6 L3.2 6 L2.9 8.9 L4.2 11.6 L6.6 13.2 L9.4 13.2 L11.9 11.9 L13.2 9.6";
pub const SCALE: Icon = "M3 9 L3 13 L7 13 L7 9 Z F M9 3 L13 3 L13 7 M13 3 L8 8 M10 10 L13 10 L13 13 L10 13";
pub const WORLD: Icon = "O 8 8 5.6 M2.4 8 L13.6 8 M8 2.4 L5.8 5 L5.8 11 L8 13.6 L10.2 11 L10.2 5 Z";
pub const LOCAL: Icon = "M8 2.5 L13 5.2 L13 10.8 L8 13.5 L3 10.8 L3 5.2 Z M3 5.2 L8 8 L13 5.2 M8 8 L8 13.5";
pub const ANGLE: Icon = "M3 13 L13 13 M3 13 L11 4 M9.6 13 L9 10 L7.2 8.3";
pub const GRID: Icon = "M3 3 L13 3 L13 13 L3 13 Z M6.3 3 L6.3 13 M9.7 3 L9.7 13 M3 6.3 L13 6.3 M3 9.7 L13 9.7";
pub const PLAY: Icon = "M4.5 2.8 L13 8 L4.5 13.2 Z F";
pub const STOP: Icon = "M4 4 L12 4 L12 12 L4 12 Z F";
pub const FOLDER: Icon = "M2.5 4 L6.5 4 L8 5.5 L13.5 5.5 L13.5 12.5 L2.5 12.5 Z";
pub const LEVEL: Icon = "M2.5 12.5 L6.2 5 L9 10 L10.6 7.4 L13.5 12.5 Z O 11.5 4.3 1.3";
pub const PREFAB: Icon = "M8 2.5 L12 4.6 L12 8.8 L8 11 L4 8.8 L4 4.6 Z M4 4.6 L8 6.8 L12 4.6 M8 6.8 L8 11 M2.5 11 L2.5 13.5 L13.5 13.5 L13.5 11";
pub const MODEL: Icon = LOCAL;
pub const MATERIAL: Icon = "O 8 8 5.4 D 6.3 6.2 1.5";
pub const EFFECT: Icon =
    "M8 2.2 L9.2 6.8 L13.8 8 L9.2 9.2 L8 13.8 L6.8 9.2 L2.2 8 L6.8 6.8 Z M12.5 2.5 L12.5 4.5 M11.5 3.5 L13.5 3.5";
pub const SOUND: Icon =
    "M2.5 6 L5 6 L8.5 3 L8.5 13 L5 10 L2.5 10 Z M10.6 5.8 L11.5 8 L10.6 10.2 M12.4 4.2 L13.8 8 L12.4 11.8";
pub const MUSIC: Icon = "D 4.8 11.6 1.9 D 11.2 10.4 1.9 M6.4 11.6 L6.4 4.2 L12.8 2.8 L12.8 10.4 M6.4 6.2 L12.8 4.8";
pub const SCRIPT: Icon = "M5.5 4.5 L2.5 8 L5.5 11.5 M10.5 4.5 L13.5 8 L10.5 11.5 M9 3 L7 13";
pub const PICTURE: Icon =
    "M2.5 3.5 L13.5 3.5 L13.5 12.5 L2.5 12.5 Z O 5.6 6.4 1.1 M2.5 11 L6 8.3 L8.4 10.4 L10.6 8 L13.5 10.6";
pub const WIDGET: Icon = "M2.5 3 L13.5 3 L13.5 13 L2.5 13 Z M2.5 6 L13.5 6 M5 8.5 L11 8.5 L11 10.8 L5 10.8 Z";
pub const MOTION: Icon = "O 9.6 3.4 1.4 M8.6 5.6 L6.8 8.8 L9 10.4 L8.4 13.8 M6.8 8.8 L5.6 11.4 L2.8 12 M8.6 5.6 L5.6 6 L4.4 8.2 M8.6 5.6 L10.4 7.6 L12.8 7.4";
pub const TERRAIN: Icon = "M2 11.5 L5 8 L7 9.4 L10.4 4.6 L14 10 M2 13.5 L14 13.5";
pub const FONT: Icon = "M3.5 13 L8 3 L12.5 13 M5.3 9.4 L10.7 9.4";
pub const TEXT: Icon = "M3 4 L13 4 M3 7 L13 7 M3 10 L13 10 M3 13 L9 13";
pub const PLUS: Icon = "M8 3 L8 13 M3 8 L13 8";
pub const SEARCH: Icon = "O 7 7 4 M10 10 L13.5 13.5";
pub const EYE: Icon = "M2 8 L4.6 5.2 L8 4 L11.4 5.2 L14 8 L11.4 10.8 L8 12 L4.6 10.8 Z O 8 8 1.8";
pub const WARNING: Icon = "M8 2.5 L14 13 L2 13 Z M8 6.4 L8 9.4 D 8 11.2 0.8";
pub const TRASH: Icon =
    "M3 4.5 L13 4.5 M6 4.5 L6 3 L10 3 L10 4.5 M4.4 4.5 L5 13.5 L11 13.5 L11.6 4.5 M7 7 L7 11 M9 7 L9 11";
pub const SUN: Icon = "O 8 8 2.8 M8 1.8 L8 3.4 M8 12.6 L8 14.2 M1.8 8 L3.4 8 M12.6 8 L14.2 8 M3.6 3.6 L4.8 4.8 M11.2 11.2 L12.4 12.4 M3.6 12.4 L4.8 11.2 M11.2 4.8 L12.4 3.6";
pub const BULB: Icon =
    "M6 11 L5.8 9.8 L4.4 8.2 L4.2 5.8 L5.6 3.6 L8 2.8 L10.4 3.6 L11.8 5.8 L11.6 8.2 L10.2 9.8 L10 11 Z M6.2 13 L9.8 13";
pub const SPOT: Icon = "M6.2 2.4 L9.8 2.4 L11.4 6.6 L4.6 6.6 Z M3.6 9 L2.4 13.6 M8 9 L8 13.6 M12.4 9 L13.6 13.6";
pub const JOINT: Icon = "O 8 8 1.6 M8 6.4 L8 2.4 M4.4 2.4 L11.6 2.4 M9.2 9.1 L13 12.4 M11.2 14.4 L14.6 10.4";
pub const SKY: Icon =
    "M4.4 11.5 L2.8 10.2 L3 8.2 L4.8 7.2 L5.8 5 L8.2 4.2 L10.4 5.2 L11.2 7 L13 7.8 L13.4 9.8 L12 11.5 Z";
pub const PERSON: Icon = "O 8 4 1.8 M8 6 L8 10 M4.6 7.6 L11.4 7.6 M8 10 L5.6 13.8 M8 10 L10.4 13.8";
pub const LABEL: Icon = "M2.5 4 L13.5 4 L13.5 10.5 L8.5 10.5 L6 13 L6 10.5 L2.5 10.5 Z M5 7.2 L11 7.2";
pub const SLIDERS: Icon = "M3 4.5 L13 4.5 M3 8 L13 8 M3 11.5 L13 11.5 D 6 4.5 1.5 D 10.4 8 1.5 D 5 11.5 1.5";
pub const GEAR: Icon = "O 8 8 2.1 M8 2.2 L8 4.2 M8 11.8 L8 13.8 M2.2 8 L4.2 8 M11.8 8 L13.8 8 M3.9 3.9 L5.3 5.3 M10.7 10.7 L12.1 12.1 M3.9 12.1 L5.3 10.7 M10.7 5.3 L12.1 3.9 O 8 8 4.4";
pub const RESET: Icon = "M5.5 4 L3 6.5 L5.5 9 M3 6.5 L10 6.5 L12.4 8 L12.4 10.4 L10 12 L7 12";
pub const RIGHT: Icon = "M6 4 L10.5 8 L6 12";
pub const DOWN: Icon = "M4 6 L8 10.5 L12 6";
pub const LOCATE: Icon = "O 8 8 4.2 D 8 8 1.2 M8 1.8 L8 4 M8 12 L8 14.2 M1.8 8 L4 8 M12 8 L14.2 8";
pub const SPEED: Icon =
    "M3 11.5 L2.4 8.8 L3.4 5.8 L6 3.8 L9.4 3.6 L12.2 5.4 L13.6 8.4 L13 11.5 M8 9.5 L11 6.4 D 8 9.5 1.1";
pub const LAYERS: Icon = "M8 2.5 L14 5.8 L8 9 L2 5.8 Z M2.6 8.4 L8 11.4 L13.4 8.4 M2.6 10.9 L8 13.9 L13.4 10.9";

/// Draws an icon into the middle of a rectangle.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let size = rect.size().min_elem();
    let (corner, scale) = (rect.center() - egui::Vec2::splat(size * 0.5), size / 16.0);
    let stroke = Stroke::new((1.15 * scale).max(1.0), color);
    let words = icon.split(|c: char| c.is_whitespace() || c.is_ascii_alphabetic());
    let mut numbers = words.filter_map(|word| word.parse::<f32>().ok());
    let mut number = || numbers.next().unwrap_or_default() * scale;
    let (mut line, mut closed): (Vec<Pos2>, Vec<Pos2>) = Default::default();
    for letter in icon.chars().filter(char::is_ascii_alphabetic).chain(['.']) {
        if !matches!(letter, 'L' | 'Z') && line.len() > 1 {
            painter.add(Shape::line(std::mem::take(&mut line), stroke));
        }
        let mut point = || pos2(corner.x + number(), corner.y + number());
        match letter {
            'M' => line = vec![point()],
            'L' => line.push(point()),
            'Z' => {
                closed = std::mem::take(&mut line);
                painter.add(Shape::closed_line(closed.clone(), stroke));
            }
            'F' => drop(painter.add(Shape::convex_polygon(std::mem::take(&mut closed), color, Stroke::NONE))),
            'O' => drop(painter.circle_stroke(point(), number(), stroke)),
            'D' => drop(painter.circle_filled(point(), number(), color)),
            _ => {}
        }
    }
}
