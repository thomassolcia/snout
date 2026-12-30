//! What the window remembers from one time to the next: size, columns, order and what is turned on in the menus.
//!
//! They are `Name=value` lines in a file of the user's. The filter by type is left out: opening Snout with half of the files hidden would look like a bug.

use super::line::{COLUMNS, FIRST_SHOWN, ORDERS, WIDTHS};
use crate::cells::Look;
use snout::design::{
    COLUMN_LEAST, FIRST_SIZE, LEAST_SIZE, MOST_WIDE, NAME_LEAST, PANE, PANE_LEAST, TREE_LEAST,
    TREE_WIDE,
};
use snout::how::Manners;
use snout::search::Order;
use snout::shelf;

const NAME: &str = "Window";

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub size: (i32, i32),
    pub is_wide: bool,
    /// Whether it stays in front of the others.
    pub is_on_top: bool,
    /// One bit for each column that shows.
    pub shown: u32,
    /// Widths in pixels of a screen at 100%.
    pub widths: [i32; COLUMNS],
    pub order: Order,
    pub is_descending: bool,
    pub has_filters: bool,
    /// Whether the searches made are saved.
    pub keeps_history: bool,
    /// What is turned on in the menu for comparing names.
    pub manners: Manners,
    pub look: Look,
    /// Whether the preview pane is open, and its width on a screen at 100%.
    pub has_pane: bool,
    pub pane: i32,
    /// The width of the folder tree. Whether it shows is a matter of taste, which holds for all windows.
    pub tree: i32,
    /// Whether the system was in the dark theme last time. The window already opens in it, instead of flickering while it asks again.
    pub is_dark: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            size: FIRST_SIZE,
            is_wide: false,
            is_on_top: false,
            shown: FIRST_SHOWN,
            widths: WIDTHS,
            order: Order::Name,
            is_descending: false,
            has_filters: true,
            keeps_history: true,
            manners: Manners::NONE,
            look: Look::Details,
            has_pane: false,
            pane: PANE,
            tree: TREE_WIDE,
            is_dark: true,
        }
    }
}

impl Settings {
    fn lines(&self) -> Vec<String> {
        let mut out = vec![
            format!("Wide={}", self.size.0),
            format!("High={}", self.size.1),
            format!("Maximized={}", u32::from(self.is_wide)),
            format!("Top={}", u32::from(self.is_on_top)),
            format!("Shown={}", self.shown),
            format!("Order={}", self.order as u32),
            format!("Descending={}", u32::from(self.is_descending)),
            format!("Filters={}", u32::from(self.has_filters)),
            format!("History={}", u32::from(self.keeps_history)),
            format!("Manners={}", self.manners.bits()),
            format!("Look={}", self.look as u32),
            format!("Pane={}", u32::from(self.has_pane)),
            format!("PaneWide={}", self.pane),
            format!("TreeWide={}", self.tree),
            format!("Dark={}", u32::from(self.is_dark)),
        ];
        let widths = self.widths.iter().enumerate();
        out.extend(widths.map(|(at, wide)| format!("Column{at}={wide}")));
        out
    }

    /// The file belongs to the user, and may have been edited or come from another version. What doesn't fit stays at the factory setting.
    fn read(lines: &[String]) -> Self {
        let mut out = Self::default();
        for line in lines {
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let Ok(value) = value.parse::<u32>() else {
                continue;
            };
            let number = value.min(MOST_WIDE * 4) as i32;
            match name {
                "Wide" => out.size.0 = number.max(LEAST_SIZE.0),
                "High" => out.size.1 = number.max(LEAST_SIZE.1),
                "Maximized" => out.is_wide = value != 0,
                "Top" => out.is_on_top = value != 0,
                // Without the name the list says nothing.
                "Shown" => out.shown = value & ((1 << COLUMNS) - 1) | 1,
                "Order" => {
                    let order = ORDERS.into_iter().chain([Order::Extension]);
                    let found = order.into_iter().find(|order| *order as u32 == value);
                    out.order = found.unwrap_or(out.order);
                }
                "Descending" => out.is_descending = value != 0,
                "Filters" => out.has_filters = value != 0,
                "History" => out.keeps_history = value != 0,
                "Manners" => {
                    let manners = u8::try_from(value).ok().and_then(Manners::new);
                    out.manners = manners.unwrap_or_default();
                }
                "Look" => {
                    let look = Look::ALL.into_iter().find(|look| *look as u32 == value);
                    out.look = look.unwrap_or_default();
                }
                "Pane" => out.has_pane = value != 0,
                "PaneWide" => out.pane = number.clamp(PANE_LEAST, MOST_WIDE as i32),
                "TreeWide" => out.tree = number.clamp(TREE_LEAST, MOST_WIDE as i32),
                "Dark" => out.is_dark = value != 0,
                _ => {
                    let column = name.strip_prefix("Column").and_then(|n| n.parse().ok());
                    let wide = column.and_then(|at: usize| out.widths.get_mut(at));
                    if let Some(wide) = wide {
                        *wide = number.clamp(NAME_LEAST, MOST_WIDE as i32);
                    }
                }
            }
        }
        out.widths[0] = out.widths[0].max(COLUMN_LEAST);
        out
    }

    pub fn load(key: &str) -> Self {
        Self::read(&shelf::load(key, NAME).unwrap_or_default())
    }

    /// Failing to save isn't worth a warning: the user is closing the window, and lost nothing of theirs.
    pub fn save(&self, key: &str) {
        _ = shelf::save(key, NAME, &self.lines());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_saved_comes_back_the_same() {
        let mut settings = Settings {
            size: (900, 700),
            is_wide: true,
            is_on_top: true,
            shown: 0b1_0000_0111,
            order: Order::Extension,
            is_descending: true,
            has_filters: false,
            keeps_history: false,
            manners: Manners::new(3).unwrap(),
            look: Look::Large,
            has_pane: true,
            pane: 444,
            tree: 333,
            is_dark: false,
            ..Settings::default()
        };
        settings.widths[4] = 222;
        assert_eq!(Settings::read(&settings.lines()), settings);
        let first = Settings::default();
        assert_eq!(Settings::read(&first.lines()), first);
    }

    #[test]
    fn edited_file_does_not_break_the_window() {
        let lines = [
            "Wide=1",
            "High=99999999",
            "Shown=0",
            "Order=77",
            "Manners=999",
            "Look=9",
            "PaneWide=1",
            "Column0=0",
            "Column4=9999999",
            "Column77=5",
            "Outra=1",
            "sem valor",
            "Wide=muito",
        ];
        let settings = Settings::read(&lines.map(str::to_owned));
        assert_eq!(settings.size.0, LEAST_SIZE.0);
        assert_eq!((settings.shown, settings.order), (1, Order::Name));
        assert_eq!(settings.manners, Manners::NONE);
        assert_eq!((settings.look, settings.pane), (Look::Details, PANE_LEAST));
        assert_eq!(settings.widths[0], COLUMN_LEAST);
        assert_eq!(settings.widths[4], MOST_WIDE as i32);
    }
}
