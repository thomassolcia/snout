//! The scrolling math: which items show and where each one is, one below the other or in rows.

use super::canvas::Area;
use snout::chosen::Chosen;
use std::ops::Range;

/// How the items are arranged in the list. In details there is one per row.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flow {
    pub columns: u32,
    /// From one item to the next, in the row and from one row to the other.
    pub wide: i32,
    pub high: i32,
}

impl Flow {
    /// The height of the whole list.
    pub fn whole(&self, total: u32) -> f64 {
        f64::from(total.div_ceil(self.columns.max(1))) * f64::from(self.high)
    }

    /// The items that show with the list scrolled by `top` pixels, counting those cut at the ends.
    pub fn visible(&self, top: f64, high: i32) -> Range<u32> {
        let row = f64::from(self.high.max(1));
        let (first, end) = (
            (top / row) as u32,
            ((top + f64::from(high)) / row).ceil() as u32,
        );
        first.saturating_mul(self.columns)..end.saturating_mul(self.columns)
    }

    /// Where item `at` starts, from the corner of the list. The scrolling is rounded first, so two rows are never closer to each other.
    pub fn place(&self, at: u32, top: f64) -> (i32, i32) {
        let columns = self.columns.max(1);
        let y = f64::from(at / columns) * f64::from(self.high) - top.round();
        ((at % columns) as i32 * self.wide, y as i32)
    }

    /// The item at this pixel of the list, even if it does not have that many.
    pub fn hit(&self, x: f64, y: f64) -> Option<u32> {
        let column = (x / f64::from(self.wide.max(1))) as u32;
        let row = (y / f64::from(self.high.max(1))) as u32;
        (column < self.columns).then(|| row.saturating_mul(self.columns).saturating_add(column))
    }

    /// The items a rectangle touches. `item` is what is seen of the first of them, which in the grid is smaller than the place it takes.
    pub fn inside(&self, from: (f64, f64), to: (f64, f64), item: Area, total: u32) -> Chosen {
        // The first that has not yet ended before the start, and the last that has already started before the end.
        let touched = |from: f64, to: f64, step: i32, gap: i32, size: i32| {
            let (step, gap) = (f64::from(step.max(1)), f64::from(gap));
            let first = ((from - gap - f64::from(size)) / step).floor() + 1.0;
            let end = ((to - gap) / step).ceil();
            (first.max(0.0) as u32, end.max(0.0) as u32)
        };
        let columns = self.columns.max(1);
        let (left, right) = touched(from.0, to.0, self.wide, item.x, item.w);
        let (top, below) = touched(from.1, to.1, self.high, item.y, item.h);
        let (right, below) = (right.min(columns), below.min(total.div_ceil(columns)));
        if left >= right || top >= below {
            return Chosen::default();
        }
        if right - left == columns {
            return Chosen::from(top * columns..(below * columns).min(total));
        }
        let rows = (top..below).map(|row| {
            let start = row * columns;
            start + left..(start + right).min(total)
        });
        Chosen::new(rows.filter(|row| !row.is_empty()).collect()).unwrap_or_default()
    }

    /// Where someone moving `by` rows goes. On the first and the last there is nowhere to go, and jumping to the end would change column.
    pub fn step(&self, now: Option<u32>, by: i64, total: u32) -> Option<u32> {
        let last = total.checked_sub(1)?;
        let Some(now) = now else { return Some(0) };
        let columns = self.columns.max(1);
        let rows = i64::from(last / columns);
        let row = i64::from(now / columns);
        let to = (row + by).clamp(0, rows);
        if to == row {
            return Some(now.min(last));
        }
        Some((to as u32 * columns + now % columns).min(last))
    }

    /// The scrolling that keeps on screen what was on it when the items are arranged differently.
    pub fn moved(&self, top: f64, old: &Self) -> f64 {
        let row = top / f64::from(old.high.max(1));
        let row = if old.columns == self.columns {
            row
        } else {
            (row.floor() * f64::from(old.columns) / f64::from(self.columns.max(1))).floor()
        };
        row * f64::from(self.high)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(high: i32) -> Flow {
        Flow {
            columns: 1,
            wide: 900,
            high,
        }
    }

    const GRID: Flow = Flow {
        columns: 5,
        wide: 200,
        high: 170,
    };

    /// The same as looking item by item, in the list and in the grid, with an incomplete row at the end.
    #[test]
    fn rectangle_touches_the_items_inside_it() {
        for (flow, item) in [
            (rows(28), Area::new(0, 0, 900, 28)),
            (GRID, Area::new(6, 6, 188, 150)),
        ] {
            let total = 23;
            let ends = [
                -3.0f64, 0.0, 5.0, 6.5, 28.0, 156.0, 170.0, 199.0, 412.0, 987.0,
            ];
            for (x0, x1) in ends.iter().flat_map(|a| ends.map(|b| (a.min(b), a.max(b)))) {
                for (y0, y1) in ends.iter().flat_map(|a| ends.map(|b| (a.min(b), a.max(b)))) {
                    let inside = flow.inside((x0, y0), (x1, y1), item, total);
                    for at in 0..total + 2 {
                        let (x, y) = flow.place(at, 0.0);
                        let (x, y) = (f64::from(x + item.x), f64::from(y + item.y));
                        let (w, h) = (f64::from(item.w), f64::from(item.h));
                        let is_in = at < total && x < x1 && x + w > x0 && y < y1 && y + h > y0;
                        assert_eq!(inside.has(at), is_in, "{at} in {x0} {y0} {x1} {y1}");
                    }
                }
            }
        }
    }

    #[test]
    fn lines_stay_the_same_distance_apart() {
        for top in [0.0, 0.4, 13.5, 27.6, 15_086_190.37, 29_999_999.9] {
            for row in [28, 42] {
                let flow = rows(row);
                let seen = flow.visible(top, 486);
                let place = |at: u32| flow.place(at, top).1;
                assert!(place(seen.start) <= 0, "{top}");
                assert!(place(seen.end) >= 485, "{top}");
                for at in seen {
                    assert_eq!(place(at + 1) - place(at), row, "{top}");
                }
            }
        }
    }

    #[test]
    fn grid_shows_whole_rows_and_a_click_finds_the_item() {
        let seen = GRID.visible(180.0, 400);
        assert_eq!(seen, 5..20);
        for at in seen {
            let (x, y) = GRID.place(at, 180.0);
            let hit = GRID.hit(f64::from(x) + 3.0, f64::from(y) + 180.0 + 3.0);
            assert_eq!(hit, Some(at));
        }
        // What is left to the right of the last column belongs to nobody.
        assert_eq!(GRID.hit(1001.0, 3.0), None);
        assert_eq!((GRID.whole(10), GRID.whole(11)), (340.0, 510.0));
    }

    #[test]
    fn arrows_in_the_grid_do_not_change_column() {
        let step = |now, by| GRID.step(Some(now), by, 13).unwrap();
        assert_eq!([step(2, 1), step(2, -1), step(7, -1)], [7, 2, 2]);
        // The last row has three, and from above the other two columns it goes to the last item.
        assert_eq!([step(9, 1), step(12, 1), step(10, 5)], [12, 12, 10]);
        assert_eq!([step(1, 99), step(11, -99)], [11, 1]);
        assert_eq!(GRID.step(None, 1, 13), Some(0));
        assert_eq!(GRID.step(None, 1, 0), None);
        let step = |now, by| rows(28).step(Some(now), by, 13).unwrap();
        assert_eq!([step(3, 1), step(3, -9), step(3, 99)], [4, 0, 12]);
    }

    #[test]
    fn changing_the_view_keeps_on_screen_what_was_there() {
        let list = rows(28);
        for first in [0, 7, 1003] {
            let top = GRID.moved(f64::from(first * 28), &list);
            assert!(GRID.visible(top, 300).contains(&first), "{first}");
            let back = list.moved(top, &GRID);
            let seen = list.visible(back, 300);
            assert!(seen.contains(&(first / 5 * 5)), "{first}");
        }
        // With only another height, even the clipped piece stays clipped the same.
        assert_eq!(rows(56).moved(42.0, &list), 84.0);
    }
}
