//! The math of the thumbnail grid, the same on Windows and Linux.

use snout::design::{SMALL, TIGHT};
#[cfg(windows)]
use std::ops::Range;

/// Padding around what is in the cell, and between one cell and another.
pub const INSIDE: i32 = SMALL;
pub const BETWEEN: i32 = TIGHT;

/// How the list shows the items.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Look {
    #[default]
    Details,
    Medium,
    Large,
    Huge,
}

/// The side of the thumbnail and that of the icon for items without one, in this monitor's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sides {
    pub picture: i32,
    pub icon: i32,
}

impl Look {
    pub const ALL: [Self; 4] = [Self::Details, Self::Medium, Self::Large, Self::Huge];

    pub fn is_grid(self) -> bool {
        self != Self::Details
    }

    /// The side of the thumbnail and of the icon, at 100%.
    pub fn sides(self) -> Sides {
        let (picture, icon) = match self {
            Self::Details | Self::Medium => (96, 64),
            Self::Large => (160, 96),
            Self::Huge => (256, 128),
        };
        Sides { picture, icon }
    }

    /// The neighboring size, for the mouse wheel.
    pub fn next(self, is_larger: bool) -> Self {
        let at = self as usize;
        let to = if is_larger {
            at + 1
        } else {
            at.saturating_sub(1)
        };
        Self::ALL[to.min(Self::ALL.len() - 1)]
    }
}

/// The measures of the grid, in this monitor's pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cells {
    pub columns: u32,
    /// From one item to the next, in the row and in the column.
    pub wide: i32,
    pub tall: i32,
    /// The height of what is seen of an item. The rest up to `tall` is spacing.
    pub body: i32,
    pub picture: i32,
    pub line: i32,
}

impl Cells {
    /// `room` is the width of the list, and `line` the height of a line of text. The columns share what is left over on the sides.
    pub fn new(sides: Sides, room: i32, line: i32, scale: impl Fn(i32) -> i32) -> Self {
        let least = sides.picture + scale(INSIDE + BETWEEN) * 2;
        let columns = (room / least).max(1);
        let body = sides.picture + scale(INSIDE) * 3 + line * 2;
        Self {
            columns: columns as u32,
            wide: (room / columns).max(least),
            tall: body + scale(BETWEEN) * 2,
            body,
            picture: sides.picture,
            line,
        }
    }

    /// The items that show with the list scrolled to `top`. On Linux the scrolling goes past what fits in an `i32`, and `linux/roll.rs` is what does this math and the one below.
    #[cfg(windows)]
    pub fn visible(&self, top: i32, tall: i32, total: u32) -> Range<u32> {
        let row = |y: i32| (y.max(0) / self.tall) as u32;
        let end = (row(top + tall.max(1) - 1) + 1).saturating_mul(self.columns);
        row(top).saturating_mul(self.columns).min(total)..end.min(total)
    }

    /// How many items go by in one page, without losing sight of the row.
    #[cfg(windows)]
    pub fn page(&self, tall: i32) -> u32 {
        (tall / self.tall).max(1) as u32 * self.columns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_share_the_width_and_never_disappear() {
        let sides = Look::Medium.sides();
        for room in [0, 50, 120, 383, 1084, 2543] {
            let cells = Cells::new(sides, room, 15, |n| n);
            assert!(cells.columns >= 1);
            let used = cells.columns as i32 * cells.wide;
            assert!(used <= room.max(cells.wide), "{room}: {used}");
            // The Windows control redoes this division, and has to reach the same number of columns.
            assert_eq!((room / cells.wide).max(1), cells.columns as i32, "{room}");
        }
    }

    #[test]
    fn mouse_wheel_stops_at_the_ends() {
        assert_eq!(Look::Details.next(false), Look::Details);
        assert_eq!(Look::Details.next(true), Look::Medium);
        assert_eq!(Look::Large.next(true), Look::Huge);
        assert_eq!(Look::Huge.next(true), Look::Huge);
        assert_eq!(Look::Medium.next(false), Look::Details);
    }
}
