//! The symbols and the icon, drawn here. On Windows they come from a system font, which doesn't exist on Linux.
//!
//! Each symbol is a line of text on a 16 by 16 sheet. The letters are those of an SVG path, with three more: `C x y r` is a circle, `A x y r from to` a piece of one, in degrees, and `D x y r` a solid dot. An `F` at the end fills the shape.

use super::canvas::{Area, Canvas};
use snout::design::{CHECK, DOT, DOWN, NEXT, SEARCH, STAR, STAR_FULL, UP, sign::*};

const SIDE: f32 = 16.0;
/// The thickness of the stroke, on the same sheet.
const INK: f32 = 1.1;

/// The symbol of a file that isn't of any known type. Windows has no number for it.
pub const FILE: u16 = 1;
/// The buttons of our frame.
pub const MOST: u16 = 2;
pub const LESS: u16 = 3;
pub const LEAST: u16 = 4;
/// A folder left out. On Windows it doesn't show in any menu.
pub const WITHOUT: u16 = 5;
/// The user's home folder, in the tree.
pub const HOME: u16 = 6;
/// A globe, for search through the browser.
pub const WEB: u16 = 7;

fn drawing(symbol: u16) -> &'static str {
    match symbol {
        SEARCH => "C 6.5 6.5 4.5 M 10 10 L 14 14",
        HOME => {
            "M 1.5 8.2 L 8 2.2 L 14.5 8.2 M 3.5 6.5 V 13.5 H 12.5 V 6.5 M 6.5 13.5 V 9.5 H 9.5 V 13.5"
        }
        WEB => "C 8 8 6.3 M 1.7 8 H 14.3 A 2 8 8.7 -46.4 46.4 A 14 8 8.7 133.6 226.4",
        STAR => {
            "M 8 1.9 L 9.7 6.05 L 14.2 6.4 L 10.8 9.3 L 11.8 13.7 L 8 11.3 L 4.2 13.7 L 5.2 9.3 L 1.8 6.4 L 6.3 6.05 Z"
        }
        STAR_FULL => {
            "M 8 1.9 L 9.7 6.05 L 14.2 6.4 L 10.8 9.3 L 11.8 13.7 L 8 11.3 L 4.2 13.7 L 5.2 9.3 L 1.8 6.4 L 6.3 6.05 Z F"
        }
        STAR_OFF => {
            "M 8 1.9 L 9.7 6.05 L 14.2 6.4 L 10.8 9.3 M 11.6 12.6 L 11.8 13.7 L 8 11.3 L 4.2 13.7 L 5.2 9.3 L 1.8 6.4 L 5 6.2 M 2 2 L 14 14"
        }
        DOWN => "M 2 5 L 8 11 L 14 5",
        UP => "M 2 11 L 8 5 L 14 11",
        NEXT => "M 5 2 L 11 8 L 5 14",
        CHECK => "M 2.5 8.5 L 6.3 12.2 L 13.5 4.2",
        DOT => "D 8 8 3",
        WITHOUT => "M 1.5 13 V 3 H 6.2 L 7.7 5 H 14.5 V 13 Z M 5.2 9.2 H 10.8",
        FILE => "M 3 1.5 H 9.5 L 13 5 V 14.5 H 3 Z M 9.5 1.5 V 5 H 13",

        OPEN => {
            "M 7 14.5 H 3 V 1.5 H 9 L 12.5 5 V 7.5 M 9 1.5 V 5 H 12.5 M 8.5 11.5 H 14.5 M 12 9 L 14.5 11.5 L 12 14"
        }
        OPEN_WITH => {
            "M 2 2.5 H 5 V 5.5 H 2 Z M 7.5 4 H 14 M 2 9.5 H 5 V 12.5 H 2 Z M 7.5 11 H 14.5 M 12 8.5 L 14.5 11 L 12 13.5"
        }
        REVEAL => "M 1.5 13 V 3.5 H 6 L 7.5 5.5 H 13.5 V 7.5 M 1.5 13 L 4 7.5 H 15 L 12.5 13 Z",
        TERMINAL => "M 1.5 2.5 H 14.5 V 13.5 H 1.5 Z M 4 5.5 L 6.5 8 L 4 10.5 M 8.5 10.5 H 12",
        LINK => {
            "A 4.9 8 3.4 90 270 M 4.9 4.6 H 7 M 4.9 11.4 H 7 M 5.5 8 H 10.5 M 9 4.6 H 11.1 M 9 11.4 H 11.1 A 11.1 8 3.4 -90 90"
        }
        RENAME => {
            "M 9 3.5 H 1.5 V 12.5 H 9 M 13 3.5 H 14.5 V 12.5 H 13 M 11 1.5 V 14.5 M 9.5 1.5 H 12.5 M 9.5 14.5 H 12.5 M 3.7 10.3 L 5.7 5.5 L 7.7 10.3 M 4.5 8.8 H 6.9"
        }
        DELETE => {
            "M 2 4 H 14 M 6 4 V 1.8 H 10 V 4 M 3.5 4 L 4.2 14.2 H 11.8 L 12.5 4 M 6.5 7 V 11.5 M 9.5 7 V 11.5"
        }
        ERASE => "M 9.5 2 L 14 6.5 L 7 13.5 H 5 L 2 10.5 Z M 5.7 5.8 L 10.2 10.3 M 7 13.5 H 14",
        PROPERTIES => {
            "M 2 4.5 H 8.7 M 12.3 4.5 H 14 C 10.5 4.5 1.8 M 2 11.5 H 3.7 M 7.3 11.5 H 14 C 5.5 11.5 1.8"
        }
        CUT => "C 4 12.2 2 C 12 12.2 2 M 5.1 10.5 L 11.5 1.8 M 10.9 10.5 L 4.5 1.8",
        COPY => "M 5.5 4.5 H 13.5 V 14.5 H 5.5 Z M 3 11.5 H 2.5 V 1.5 H 10.5 V 2",
        COPY_TO => {
            "M 5.5 7 V 4.5 H 13.5 V 14.5 H 5.5 V 13.5 M 3 11.5 H 2.5 V 1.5 H 10.5 V 2 M 3.5 10.3 H 10.5 M 8.3 8.1 L 10.5 10.3 L 8.3 12.5"
        }
        MOVE_TO => {
            "M 1.5 7 V 3 H 6.2 L 7.7 5 H 14.5 V 13 H 1.5 V 12 M 1.5 9.5 H 9.5 M 7 7 L 9.5 9.5 L 7 12"
        }
        STOP => "M 3.5 3.5 H 12.5 V 12.5 H 3.5 Z",
        PASTE => "M 5.5 2.5 H 3 V 14.5 H 13 V 2.5 H 10.5 M 5.5 1.5 H 10.5 V 4.2 H 5.5 Z",
        UNDO => "M 5.5 2.3 L 2.3 5.5 L 5.5 8.7 M 2.3 5.5 H 9.7 A 9.7 9.3 3.8 -90 90 M 9.7 13.1 H 6",
        COPY_NAME => "M 2 8.5 V 2 H 8.5 L 14.3 7.8 L 7.8 14.3 Z D 5 5 0.9",
        COPY_PATH => {
            "M 1.5 2.5 H 14.5 V 13.5 H 1.5 Z M 1.5 5.5 H 14.5 M 5 11.5 L 7 7.5 M 9 11.5 L 11 7.5"
        }
        COPY_MORE => {
            "M 5.5 2.5 H 3 V 14.5 H 13 V 2.5 H 10.5 M 5.5 1.5 H 10.5 V 4.2 H 5.5 Z M 5.5 7 H 10.5 M 5.5 9.5 H 10.5 M 5.5 12 H 8.5"
        }
        SELECT_ALL => {
            "M 2.5 4.5 V 2.5 H 4.5 M 7 2.5 H 9 M 11.5 2.5 H 13.5 V 4.5 M 13.5 7 V 9 M 13.5 11.5 V 13.5 H 11.5 M 9 13.5 H 7 M 4.5 13.5 H 2.5 V 11.5 M 2.5 9 V 7 M 5.3 8 L 7.2 10 L 10.8 6"
        }
        INVERT => {
            "M 2.5 2.5 H 13.5 V 13.5 H 2.5 Z M 2.5 13.5 L 13.5 2.5 M 6.5 13.5 L 13.5 6.5 M 10.5 13.5 L 13.5 10.5"
        }
        EXIT => "M 9 2.5 H 2.5 V 13.5 H 9 M 6.5 8 H 14.5 M 11.5 5 L 14.5 8 L 11.5 11",
        HELP => "C 8 8 6.5 A 8 6.3 1.9 180 395 M 9.6 7.4 L 8 8.7 V 9.5 D 8 11.6 0.8",
        ABOUT => "C 8 8 6.5 M 8 7.5 V 11.5 D 8 4.9 0.8",
        UPDATE => "M 8 2 V 10.8 M 4.2 7 L 8 10.8 L 11.8 7 M 3 13.8 H 13",
        MORE => "D 3.5 8 1 D 8 8 1 D 12.5 8 1",
        EXPORT => "M 8 1.5 V 10 M 4.8 6.8 L 8 10 L 11.2 6.8 M 2.5 10.5 V 13.5 H 13.5 V 10.5",
        ORGANIZE => "M 2.5 13.5 L 3.4 10 L 11 2.4 L 13.6 5 L 6 12.6 Z M 9.2 4.2 L 11.8 6.8",
        OPTIONS => {
            "C 8 8 2.1 C 8 8 4.9 M 8 1 V 3 M 8 13 V 15 M 1 8 H 3 M 13 8 H 15 M 3 3 L 4.5 4.5 M 11.5 11.5 L 13 13 M 3 13 L 4.5 11.5 M 11.5 4.5 L 13 3"
        }
        SAVED => {
            "M 2 2.5 H 5 V 13.5 H 2 Z M 5 2.5 H 8 V 13.5 H 5 M 9.3 3.4 L 12.1 2.7 L 14.4 13 L 11.6 13.7 Z"
        }
        DRIVES => "M 1.5 8.5 L 4 3 H 12 L 14.5 8.5 V 13 H 1.5 Z M 1.5 8.5 H 14.5 D 12 10.8 0.8",
        OUTSIDE => "M 7 3 H 2.5 V 13.5 H 13 V 9 M 9.5 2.5 H 13.5 V 6.5 M 13.5 2.5 L 7 9",
        WARNING => "M 8 1.8 L 14.8 13.8 H 1.2 Z M 8 6 V 9.8 D 8 11.8 0.8",

        FILTER => "M 1.8 2.8 H 14.2 L 9.5 8.3 V 13.7 L 6.5 12 V 8.3 Z",
        SORT => {
            "M 4.8 2.5 V 13.5 M 2 5.3 L 4.8 2.5 L 7.6 5.3 M 11.2 2.5 V 13.5 M 8.4 10.7 L 11.2 13.5 L 14 10.7"
        }
        COLUMNS => "M 1.5 2.5 H 14.5 V 13.5 H 1.5 Z M 6 2.5 V 13.5 M 10 2.5 V 13.5",
        THEME => "C 8 8 6.3 M 8 1.7 V 14.3 M 9.8 2 V 14 M 11.6 2.9 V 13.1 M 13.3 4.9 V 11.1",
        COMPARING => {
            "M 1.2 12.5 L 4.6 3.5 L 8 12.5 M 2.4 9.5 H 6.8 C 11.7 10 2.4 M 14.1 7.3 V 12.6"
        }
        VIEW => "A 8 12 7.6 -148 -32 A 8 4 7.6 32 148 C 8 8 2.2",
        DETAILS => {
            "M 2 3.5 H 3.6 M 6.2 3.5 H 14 M 2 8 H 3.6 M 6.2 8 H 14 M 2 12.5 H 3.6 M 6.2 12.5 H 14"
        }
        MEDIUM => {
            "M 1.8 1.8 H 4.8 V 4.8 H 1.8 Z M 6.5 1.8 H 9.5 V 4.8 H 6.5 Z M 11.2 1.8 H 14.2 V 4.8 H 11.2 Z M 1.8 6.5 H 4.8 V 9.5 H 1.8 Z M 6.5 6.5 H 9.5 V 9.5 H 6.5 Z M 11.2 6.5 H 14.2 V 9.5 H 11.2 Z M 1.8 11.2 H 4.8 V 14.2 H 1.8 Z M 6.5 11.2 H 9.5 V 14.2 H 6.5 Z M 11.2 11.2 H 14.2 V 14.2 H 11.2 Z"
        }
        LARGE => {
            "M 1.5 2.5 H 7 V 7 H 1.5 Z M 9 2.5 H 14.5 V 7 H 9 Z M 1.5 9 H 7 V 13.5 H 1.5 Z M 9 9 H 14.5 V 13.5 H 9 Z"
        }
        HUGE => "M 1.5 1.5 H 14.5 V 11.5 H 1.5 Z M 4.5 14.5 H 11.5",
        PANE => {
            "M 1.5 2.5 H 14.5 V 13.5 H 1.5 Z M 9.5 2.5 V 13.5 M 11.3 5.5 H 12.7 M 11.3 8 H 12.7"
        }
        NEW_WINDOW => "M 1.5 5 H 11 V 13.5 H 1.5 Z M 4.5 5 V 2.5 H 14.5 V 10.5 H 11",
        FRAME => "M 1.5 2.5 H 14.5 V 13.5 H 1.5 Z M 1.5 5.7 H 14.5",
        LIST => {
            "M 1.5 4 L 2.8 5.3 L 5 2.8 M 7.5 4 H 14.3 M 1.5 11.5 L 2.8 12.8 L 5 10.3 M 7.5 11.5 H 14.3"
        }
        PIN => "M 5.5 1.8 H 10.5 M 6.3 1.8 V 7 L 3.8 9.7 H 12.2 L 9.7 7 V 1.8 M 8 9.7 V 14.5",
        TREE => {
            "M 1.5 2 H 6.5 V 5 H 1.5 Z M 4 5 V 12.5 H 8.5 M 4 8 H 8.5 M 8.5 6.5 H 14.5 V 9.5 H 8.5 Z M 8.5 11 H 14.5 V 14 H 8.5 Z"
        }
        TABS => "M 1.5 13.5 V 3 H 7 V 6 H 14.5 V 13.5 Z M 7 3 H 11.5 V 6",
        NEW_TAB => "M 7.5 2 V 13 M 2 7.5 H 13",
        FORTH => "M 2 7.5 H 13.5 M 8.5 2.5 L 13.5 7.5 L 8.5 12.5",
        BACK => "M 14 7.5 H 2.5 M 7.5 2.5 L 2.5 7.5 L 7.5 12.5",
        KEYBOARD => {
            "M 1 4 H 15 V 12.5 H 1 Z D 4 6.8 0.6 D 6.7 6.8 0.6 D 9.3 6.8 0.6 D 12 6.8 0.6 M 5 10 H 11"
        }
        FULL_SCREEN => {
            "M 2 6 V 2 H 6 M 10 2 H 14 V 6 M 14 10 V 14 H 10 M 6 14 H 2 V 10 M 2.5 2.5 L 6 6 M 13.5 2.5 L 10 6 M 13.5 13.5 L 10 10 M 2.5 13.5 L 6 10"
        }
        TEXT_SIZE => {
            "M 1.5 13 L 5.7 3 L 9.9 13 M 3 9.7 H 8.4 M 10 13 L 12.3 7.5 L 14.6 13 M 10.8 11.3 H 13.8"
        }
        TEXT_UP => "M 1.5 13 L 5.7 3 L 9.9 13 M 3 9.7 H 8.4 M 11 5.5 L 12.8 3.5 L 14.6 5.5",
        TEXT_DOWN => "M 1.5 13 L 5.7 3 L 9.9 13 M 3 9.7 H 8.4 M 11 3.5 L 12.8 5.5 L 14.6 3.5",
        MOST => "M 2.5 2.5 H 13.5 V 13.5 H 2.5 Z",
        LESS => "M 2.5 5 H 11 V 13.5 H 2.5 Z M 5 5 V 2.5 H 13.5 V 11 H 11",
        LEAST => "M 2.5 8.5 H 13.5",
        CLOSE => "M 3.5 3.5 L 12.5 12.5 M 12.5 3.5 L 3.5 12.5",

        EVERYTHING => {
            "M 2 2 H 6.5 V 6.5 H 2 Z M 9.5 2 H 14 V 6.5 H 9.5 Z M 2 9.5 H 6.5 V 14 H 2 Z M 9.5 9.5 H 14 V 14 H 9.5 Z"
        }
        FOLDER => "M 1.5 13 V 3 H 6.2 L 7.7 5 H 14.5 V 13 Z",
        DOCUMENT => {
            "M 3 1.5 H 9.5 L 13 5 V 14.5 H 3 Z M 9.5 1.5 V 5 H 13 M 5.5 8 H 10.5 M 5.5 11 H 10.5"
        }
        PICTURE => {
            "M 1.5 2.5 H 14.5 V 13.5 H 1.5 Z C 5 5.8 1.2 M 1.5 11.5 L 5.5 8.5 L 8.5 11 L 11.3 8 L 14.5 11"
        }
        VIDEO => "M 1.5 3 H 14.5 V 13 H 1.5 Z M 6.5 5.6 V 10.4 L 10.6 8 Z",
        AUDIO => "C 4.3 12.2 2 C 11.7 10.7 2 M 6.3 12.2 V 3.5 L 13.7 2 V 10.7",
        ARCHIVE => "M 1.5 2.5 H 14.5 V 5.8 H 1.5 Z M 2.5 5.8 V 13.5 H 13.5 V 5.8 M 6.3 8.7 H 9.7",
        PROGRAM => {
            "M 1.5 2.5 H 14.5 V 13.5 H 1.5 Z M 1.5 5.5 H 14.5 D 3.6 4 0.5 D 5.4 4 0.5 M 6 7.5 V 11.5 L 9.7 9.5 Z"
        }
        CODE => "M 4.8 4 L 1.3 8 L 4.8 12 M 11.2 4 L 14.7 8 L 11.2 12 M 9.3 2.8 L 6.7 13.2",

        SIZE => {
            "M 1.5 5.2 H 14.5 V 10.8 H 1.5 Z M 4.5 5.2 V 8 M 7 5.2 V 7 M 9.5 5.2 V 8 M 12 5.2 V 7"
        }
        DATES => {
            "M 7 14 H 2 V 3 H 14 V 6.5 M 2 6.3 H 9 M 5 1.5 V 4.3 M 11 1.5 V 4.3 C 11.2 11.2 3.4 M 11.2 9.3 V 11.4 L 12.6 12.2"
        }
        DATE => "M 2 3 H 14 V 14 H 2 Z M 2 6.3 H 14 M 5 1.5 V 4.3 M 11 1.5 V 4.3",
        REPEATED => {
            "M 8 1.5 L 14.5 5 L 8 8.5 L 1.5 5 Z M 1.5 8 L 8 11.5 L 14.5 8 M 1.5 11 L 8 14.5 L 14.5 11"
        }
        INSIDE => {
            "M 7 14.5 H 3 V 1.5 H 9 L 12.5 5 V 6.5 M 9 1.5 V 5 H 12.5 C 10.5 10.7 2.4 M 12.3 12.5 L 14.5 14.7"
        }
        HISTORY => "A 8.5 8 5.7 -155 155 M 3.2 2.6 V 5.7 H 6.3 M 8.5 4.8 V 8.3 L 11 9.7",
        LATEST => "C 8 8 6.3 M 8 4 V 8.3 L 11 10",
        _ => "",
    }
}

#[cfg(test)]
pub fn has(symbol: u16) -> bool {
    !drawing(symbol).is_empty()
}

enum Stroke {
    Line((f32, f32), (f32, f32)),
    Ring((f32, f32), f32),
    Arc((f32, f32), f32, f32, f32),
    Dot((f32, f32), f32),
}

impl Stroke {
    /// The distance to the middle of the stroke, which is `ink` thick. That of a solid dot takes off half of it, so the dot doesn't grow along with it.
    fn distance(&self, x: f32, y: f32, ink: f32) -> f32 {
        match *self {
            Self::Line(from, to) => {
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let (px, py) = (x - from.0, y - from.1);
                let len = (dx * dx + dy * dy).max(1e-6);
                let along = ((px * dx + py * dy) / len).clamp(0.0, 1.0);
                (px - dx * along).hypot(py - dy * along)
            }
            Self::Ring(center, r) => ((x - center.0).hypot(y - center.1) - r).abs(),
            Self::Arc(center, r, from, to) => {
                let (dx, dy) = (x - center.0, y - center.1);
                let turn = (dy.atan2(dx).to_degrees() - from).rem_euclid(360.0);
                if turn <= to - from {
                    return (dx.hypot(dy) - r).abs();
                }
                let end = |angle: f32| {
                    let (sin, cos) = angle.to_radians().sin_cos();
                    (dx - r * cos).hypot(dy - r * sin)
                };
                end(from).min(end(to))
            }
            Self::Dot(center, r) => {
                ((x - center.0).hypot(y - center.1) - r).max(0.0) + ink / 2.0 - 0.5
            }
        }
    }
}

/// The strokes and, if the shape is filled, its lines.
fn read(drawing: &str) -> (Vec<Stroke>, bool) {
    let mut words = drawing.split_ascii_whitespace();
    let (mut out, mut is_full) = (Vec::new(), false);
    let (mut pen, mut start) = ((0.0, 0.0), (0.0, 0.0));
    while let Some(word) = words.next() {
        let mut n = || words.next().and_then(|w| w.parse().ok()).unwrap_or(0.0);
        let from = pen;
        match word {
            "M" => {
                pen = (n(), n());
                start = pen;
                continue;
            }
            "L" => pen = (n(), n()),
            "H" => pen.0 = n(),
            "V" => pen.1 = n(),
            "Z" => pen = start,
            "F" => {
                is_full = true;
                continue;
            }
            "C" => {
                out.push(Stroke::Ring((n(), n()), n()));
                continue;
            }
            "A" => {
                out.push(Stroke::Arc((n(), n()), n(), n(), n()));
                continue;
            }
            _ => {
                out.push(Stroke::Dot((n(), n()), n()));
                continue;
            }
        }
        out.push(Stroke::Line(from, pen));
    }
    (out, is_full)
}

/// Draws a symbol in the middle of `area`, `side` on a side.
pub fn sign(canvas: &mut Canvas, area: Area, side: i32, symbol: u16, color: u32) {
    // A stroke thinner than a screen pixel would look faded.
    let thick = (INK * side as f32 / SIDE).max(1.0);
    trace(canvas, area, side, symbol, color, (INK, thick));
}

/// The same symbol with a stroke of `thick` pixels. As big as a thumbnail, the usual one would look painted with a brush.
pub fn fine(canvas: &mut Canvas, area: Area, side: i32, symbol: u16, thick: i32, color: u32) {
    let ink = thick as f32 * SIDE / side as f32;
    trace(canvas, area, side, symbol, color, (ink, thick as f32));
}

/// `ink` is the thickness of the stroke on the 16 by 16 sheet, and `thick` on the screen.
fn trace(
    canvas: &mut Canvas,
    area: Area,
    side: i32,
    symbol: u16,
    color: u32,
    (ink, thick): (f32, f32),
) {
    let (strokes, is_full) = read(drawing(symbol));
    let unit = side as f32 / SIDE;
    let corner = (area.x + (area.w - side) / 2, area.y + (area.h - side) / 2);
    let (left, top) = (corner.0 as f32, corner.1 as f32);
    if is_full {
        let place = |p: (f32, f32)| (left + p.0 * unit, top + p.1 * unit);
        let lines: Vec<_> = strokes
            .iter()
            .filter_map(|stroke| match stroke {
                Stroke::Line(from, to) => Some([place(*from), place(*to)]),
                _ => None,
            })
            .collect();
        canvas.figure(&lines, color);
    }
    let sheet = Area::new(corner.0, corner.1, side, side).inset(-1);
    canvas.shape(sheet, color, |x, y| {
        let (x, y) = ((x - left) / unit, (y - top) / unit);
        let near = strokes.iter().map(|stroke| stroke.distance(x, y, ink));
        near.fold(f32::MAX, f32::min) * unit - thick / 2.0
    });
}

/// Snout's icon is the same file its other sizes come from.
const ICON: &str = include_str!("../../../../assets/snout.svg");
const ICON_SIDE: f32 = 512.0;

/// The snout, `side` on a side. With a single color it loses the background, which is how it shows in an empty list.
pub fn icon(canvas: &mut Canvas, (left, top): (i32, i32), side: i32, only: Option<u32>) {
    let scale = side as f32 / ICON_SIDE;
    let parts = ICON.split("<path ").skip(1);
    for (at, part) in parts.enumerate() {
        let value = |name: &str| {
            let from = part.find(name)? + name.len();
            part[from..].split('"').next()
        };
        let (Some(path), Some(color)) = (value(" d=\""), value("fill=\"#")) else {
            continue;
        };
        let color = u32::from_str_radix(color, 16).unwrap_or(0);
        let color = match only {
            None => color,
            // The background and the cheeks are what give it color.
            Some(_) if at < 2 => continue,
            Some(color) => color,
        };
        let mut lines = outline(path, side);
        for (x, y) in lines.iter_mut().flatten() {
            (*x, *y) = (left as f32 + *x * scale, top as f32 + *y * scale);
        }
        canvas.figure(&lines, color);
    }
}

/// An SVG path with only `M`, `L`, `C` and `Z`, in straight lines short enough for the size at which it will show.
fn outline(path: &str, side: i32) -> Vec<[(f32, f32); 2]> {
    let mut text = String::new();
    for c in path.chars() {
        if c.is_ascii_alphabetic() {
            text.extend([' ', c, ' ']);
        } else {
            text.push(c);
        }
    }
    let words: Vec<&str> = text.split_ascii_whitespace().collect();
    let steps = (side / 16).clamp(4, 24);
    let mut lines = Vec::new();
    let (mut pen, mut start) = ((0.0f32, 0.0f32), (0.0, 0.0));
    let mut kind = "M";
    let mut at = 0;
    while at < words.len() {
        if words[at].starts_with(|c: char| c.is_ascii_alphabetic()) {
            kind = words[at];
            at += 1;
            if kind == "Z" {
                lines.push([pen, start]);
                pen = start;
            }
            continue;
        }
        let mut n = || {
            at += 1;
            words
                .get(at - 1)
                .and_then(|w| w.parse().ok())
                .unwrap_or(0.0f32)
        };
        match kind {
            "C" => {
                let (a, b, to) = ((n(), n()), (n(), n()), (n(), n()));
                let from = pen;
                for step in 1..=steps {
                    let t = step as f32 / steps as f32;
                    let u = 1.0 - t;
                    let mix = |p: [f32; 4]| {
                        u * u * u * p[0]
                            + 3.0 * u * u * t * p[1]
                            + 3.0 * u * t * t * p[2]
                            + t * t * t * p[3]
                    };
                    let next = (mix([from.0, a.0, b.0, to.0]), mix([from.1, a.1, b.1, to.1]));
                    lines.push([pen, next]);
                    pen = next;
                }
            }
            "L" => {
                let to = (n(), n());
                lines.push([pen, to]);
                pen = to;
            }
            _ => {
                pen = (n(), n());
                start = pen;
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACK: u32 = 0xFF00_0000;

    fn drawn(side: i32, draw: impl FnOnce(&mut Canvas)) -> Vec<u32> {
        let mut dots = vec![BACK; (side * side) as usize];
        draw(&mut Canvas::new(&mut dots, side, side));
        dots
    }

    /// The ones this part knows how to draw.
    pub fn known() -> impl Iterator<Item = u16> {
        (1..=u16::MAX).filter(|symbol| has(*symbol))
    }

    #[test]
    fn every_symbol_fits_the_sheet_and_shows() {
        assert!(known().count() > 40);
        for symbol in known() {
            for (side, margin) in [(16, 1), (24, 2), (32, 2)] {
                let whole = side + margin * 2;
                let area = Area::new(0, 0, whole, whole);
                let dots = drawn(whole, |canvas| sign(canvas, area, side, symbol, 0xFFFFFF));
                let ink = dots.iter().filter(|dot| *dot & 0xFF > 200).count();
                assert!(ink >= 4, "{symbol:#x} a {side}: {ink}");
                for (at, dot) in dots.iter().enumerate() {
                    let (x, y) = (at as i32 % whole, at as i32 / whole);
                    let is_edge = x == 0 || y == 0 || x == whole - 1 || y == whole - 1;
                    assert!(
                        !is_edge || *dot == BACK,
                        "{symbol:#x} goes past the sheet at {x} {y}"
                    );
                }
            }
        }
    }

    #[test]
    fn each_symbol_has_a_drawing_of_its_own() {
        let all: Vec<u16> = known().collect();
        for (at, symbol) in all.iter().enumerate() {
            let twin = all[at + 1..]
                .iter()
                .find(|other| drawing(**other) == drawing(*symbol));
            assert_eq!(twin, None, "{symbol:#x}");
        }
    }

    #[test]
    fn icon_comes_out_of_the_file_with_its_four_parts() {
        for side in [16, 32, 64] {
            let dots = drawn(side, |canvas| icon(canvas, (0, 0), side, None));
            let has = |color: u32| dots.contains(&(BACK | color));
            assert!(has(0xF2B33D) && has(0xFFF3DC) && has(0x1B1A18), "{side}");
            let alone = drawn(side, |canvas| icon(canvas, (0, 0), side, Some(0x808080)));
            assert_eq!(alone[(side + 1) as usize], BACK);
            assert!(alone.contains(&(BACK | 0x808080)));
        }
    }
}
