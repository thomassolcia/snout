//! The tabs: several searches in the same window, one at a time.
//!
//! Only the front one has a list, in the service and on screen. The others are what is in `Tab`, a few hundred bytes, and the search is run again when the user goes back to one of them. That takes milliseconds, and what changed on the disk in the meantime already shows up right.

use crate::extras;
use snout::chosen::Selection;
use snout::how::Manners;
use snout::kind::Kind;
use snout::protocol::Row;
use snout::search::Order;
use snout::text::{plain, text};
use std::hash::{DefaultHasher, Hash, Hasher};

/// More than this in one window and the names can no longer be read. Whoever needs more opens another window.
const MOST: usize = 20;
/// How many closed ones can be brought back.
const MOST_CLOSED: usize = 10;
/// Up to how many selected items a tab remembers. To know whether they are still the same ones, all of them have to be asked from the service.
pub const MOST_KEPT: u32 = 1000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tabbing {
    New,
    Close,
    Reopen,
    Next,
    Previous,
}

/// What was selected in a tab that left the front.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Kept {
    #[default]
    Nothing,
    /// A single item is recognized even if it has moved a little.
    One(u32, Row),
    All,
    /// The positions, and a mark of who was in them. If the list changed, they are other files, and the selection does not come back.
    Many(Selection, u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub text: String,
    pub kind: Option<Kind>,
    /// The ways of comparing turned on in the menu. They belong to the tab, like the filter: two tabs can look at the same text in different ways.
    pub manners: Manners,
    pub order: (Order, bool),
    /// The property that sorted it, if it was sorted by one.
    pub by: extras::Order,
    /// The first item that showed on screen.
    pub top: u32,
    pub kept: Kept,
}

impl Tab {
    /// A new tab, which carries on like the front one in whatever was not asked for.
    pub fn new(
        text: String,
        kind: Option<Kind>,
        manners: Manners,
        order: (Order, bool),
        by: extras::Order,
    ) -> Self {
        Self {
            manners: manners.before(&text),
            text,
            kind,
            order,
            by,
            top: 0,
            kept: Kept::Nothing,
        }
    }
}

/// The name of a tab: the search or, without one, the filter.
pub fn name(search: &str, kind: Option<Kind>) -> String {
    match search.trim() {
        "" => plain(text().filters[kind.map_or(0, |kind| kind as usize + 1)]),
        search => search.to_owned(),
    }
}

/// The width of each tab so that all of them fit.
pub fn share(room: i32, count: usize, most: i32) -> i32 {
    (room / count.max(1) as i32).min(most).max(1)
}

/// The tabs that are not in front, in the order of the strip. The front one is not kept here, because its state is that of the window itself.
#[derive(Default)]
pub struct Shelf {
    others: Vec<Tab>,
    /// The place of the one in front.
    pub at: usize,
    /// From the one closed longest ago to the last one, with the place each one had.
    closed: Vec<(usize, Tab)>,
    /// What to put back when the list of the search with this number arrives.
    back: Option<(u64, u32, Kept)>,
}

impl Shelf {
    pub fn count(&self) -> usize {
        self.others.len() + 1
    }

    pub fn can(&self, how: Tabbing) -> bool {
        match how {
            Tabbing::New => self.count() < MOST,
            Tabbing::Close => true,
            Tabbing::Reopen => !self.closed.is_empty() && self.count() < MOST,
            Tabbing::Next | Tabbing::Previous => self.count() > 1,
        }
    }

    /// The tab at this place. `None` is the front one.
    pub fn get(&self, at: usize) -> Option<&Tab> {
        match at.cmp(&self.at) {
            std::cmp::Ordering::Less => self.others.get(at),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => self.others.get(at - 1),
        }
    }

    /// Stores the front one so that a new one takes its place, at the end of the strip.
    pub fn open(&mut self, now: Tab) {
        self.others.insert(self.at, now);
        self.at = self.others.len();
    }

    /// Stores the front one and returns the one that takes its place.
    pub fn go(&mut self, to: usize, now: Tab) -> Option<Tab> {
        if to == self.at || to >= self.count() {
            return None;
        }
        self.others.insert(self.at, now);
        self.at = to;
        Some(self.others.remove(to))
    }

    /// Closes the front one and returns the one that takes its place: the next or, without one, the previous.
    pub fn close(&mut self, now: Tab) -> Option<Tab> {
        let last = self.others.len().checked_sub(1)?;
        self.remember(self.at, now);
        self.at = self.at.min(last);
        Some(self.others.remove(self.at))
    }

    /// Closes one that is not in front.
    pub fn close_other(&mut self, at: usize) {
        let place = if at > self.at { at - 1 } else { at };
        let tab = self.others.remove(place);
        self.remember(at, tab);
        if at < self.at {
            self.at -= 1;
        }
    }

    fn remember(&mut self, at: usize, tab: Tab) {
        self.closed.push((at, tab));
        if self.closed.len() > MOST_CLOSED {
            self.closed.remove(0);
        }
    }

    /// Stores the front one and returns the last one closed, which goes back to where it was.
    pub fn reopen(&mut self, now: Tab) -> Option<Tab> {
        let (at, tab) = self.closed.pop()?;
        self.others.insert(self.at, now);
        self.at = at.min(self.others.len());
        Some(tab)
    }

    /// The place of the next or the previous one. After the last comes the first.
    pub fn beside(&self, is_next: bool) -> usize {
        let count = self.count();
        (self.at + if is_next { 1 } else { count - 1 }) % count
    }

    /// The tab that came to the front made the search with this number.
    pub fn expect(&mut self, serial: u64, top: u32, kept: Kept) {
        self.back = Some((serial, top, kept));
    }

    /// What to put back in the list on screen, if it belongs to a tab that came back. While the files are still being read it grows, and the old places do not exist yet.
    pub fn due(&mut self, serial: u64, is_growing: bool) -> Option<(u32, Kept)> {
        let back = self.back.take_if(|back| back.0 == serial && !is_growing);
        back.map(|(_, top, kept)| (top, kept))
    }

    /// What a tab was going to put back and has not yet, because its list did not arrive whole.
    pub fn pending(&mut self, serial: u64) -> Option<(u32, Kept)> {
        let back = self.back.take().filter(|back| back.0 == serial);
        back.map(|(_, top, kept)| (top, kept))
    }
}

/// A mark of which items these are, in the order they are in.
pub fn print(rows: &[Row]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for row in rows {
        (&row.folder, &row.name).hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::how::Manner;

    const BY_NAME: (Order, bool) = (Order::Name, false);

    fn tab(text: &str) -> Tab {
        Tab::new(text.to_owned(), None, Manners::NONE, BY_NAME, None)
    }

    /// The shelf and the text of the tab that is in the window.
    struct Window(Shelf, String);

    impl Window {
        fn with(texts: &[&str]) -> Self {
            let mut out = Self(Shelf::default(), texts[0].into());
            for text in &texts[1..] {
                out.0.open(tab(&out.1));
                out.1 = (*text).into();
            }
            out
        }

        fn swap(&mut self, pick: impl FnOnce(&mut Shelf, Tab) -> Option<Tab>) -> bool {
            let next = pick(&mut self.0, tab(&self.1));
            let is_some = next.is_some();
            if let Some(next) = next {
                self.1 = next.text;
            }
            is_some
        }

        /// The strip as the user sees it, with the front one in brackets.
        fn seen(&self) -> String {
            let name = |at| match self.0.get(at) {
                Some(tab) => tab.text.clone(),
                None => format!("[{}]", self.1),
            };
            (0..self.0.count()).map(name).collect::<Vec<_>>().join(" ")
        }
    }

    #[test]
    fn tabs_open_at_the_end_and_swap_places_with_the_front_one() {
        let mut window = Window::with(&["a"]);
        assert_eq!(window.seen(), "[a]");
        assert!(!window.swap(|shelf, now| shelf.go(0, now)));
        window = Window::with(&["a", "b", "c"]);
        assert_eq!(window.seen(), "a b [c]");
        assert!(window.swap(|shelf, now| shelf.go(0, now)));
        assert_eq!(window.seen(), "[a] b c");
        assert!(window.swap(|shelf, now| shelf.go(1, now)));
        assert_eq!(window.seen(), "a [b] c");
        // The place it is already in and one that does not exist change nothing.
        assert!(!window.swap(|shelf, now| shelf.go(1, now)));
        assert!(!window.swap(|shelf, now| shelf.go(3, now)));
        assert_eq!(window.seen(), "a [b] c");
    }

    #[test]
    fn next_and_previous_wrap_around() {
        let mut window = Window::with(&["a", "b", "c"]);
        assert_eq!(window.0.beside(true), 0);
        assert_eq!(window.0.beside(false), 1);
        window.swap(|shelf, now| shelf.go(0, now));
        assert_eq!(window.0.beside(false), 2);
        assert_eq!(Window::with(&["a"]).0.beside(true), 0);
    }

    #[test]
    fn closing_leaves_the_next_and_reopening_restores_the_place() {
        let mut window = Window::with(&["a", "b", "c", "d"]);
        window.swap(|shelf, now| shelf.go(1, now));
        assert!(window.swap(Shelf::close));
        assert_eq!(window.seen(), "a [c] d");
        window.0.close_other(0);
        assert_eq!(window.seen(), "[c] d");
        window.0.close_other(1);
        assert_eq!(window.seen(), "[c]");
        // The only one is not closed from here: the window is what gets closed.
        assert!(!window.swap(Shelf::close));
        for expected in ["c [d]", "[a] c d", "a [b] c d"] {
            assert!(window.swap(Shelf::reopen));
            assert_eq!(window.seen(), expected);
        }
        assert!(!window.swap(Shelf::reopen));
        // The last one in the strip leaves the previous one.
        window.swap(|shelf, now| shelf.go(3, now));
        assert!(window.swap(Shelf::close));
        assert_eq!(window.seen(), "a b [c]");
    }

    /// A way of comparing hides files, so it cannot move from one tab to another without the user asking, or get lost on the way.
    #[test]
    fn each_tab_keeps_its_own_way_of_comparing() {
        let on = |manner| Manners::NONE.toggled(manner);
        let (regex, case) = (on(Manner::Regex), on(Manner::Case));
        let mut shelf = Shelf::default();
        // The front one has expressions turned on. The new one starts the same, and the user changes it.
        let first = Tab::new(String::new(), None, regex, BY_NAME, None);
        assert_eq!(first.manners, regex);
        shelf.open(first);
        let second = Tab::new(String::new(), None, case, BY_NAME, None);
        let back = shelf.go(0, second).unwrap();
        assert_eq!(back.manners, regex);
        let back = shelf.go(1, back).unwrap();
        assert_eq!(back.manners, case);
        let left = shelf.close(back).unwrap();
        assert_eq!(left.manners, regex);
        assert_eq!(shelf.reopen(left).unwrap().manners, case);
    }

    #[test]
    fn only_the_last_closed_ones_come_back() {
        let mut window = Window::with(&["a", "b"]);
        for _ in 0..MOST_CLOSED + 5 {
            window.swap(Shelf::close);
            window.0.open(tab(&window.1));
            window.1 = "b".into();
        }
        assert_eq!(window.0.closed.len(), MOST_CLOSED);
    }

    #[test]
    fn tab_selection_waits_for_the_file_reading_to_finish() {
        let mut tabs = Shelf::default();
        tabs.expect(7, 40, Kept::All);
        // The list of another search and the one still growing do not use up what is stored.
        assert_eq!(tabs.due(6, false), None);
        assert_eq!(tabs.due(7, true), None);
        assert_eq!(tabs.due(7, false), Some((40, Kept::All)));
        assert_eq!(tabs.due(7, false), None);
        // Switching tabs in the middle of the reading does not lose it either.
        tabs.expect(8, 40, Kept::All);
        assert_eq!(tabs.due(8, true), None);
        assert_eq!(tabs.pending(8), Some((40, Kept::All)));
        tabs.expect(9, 40, Kept::All);
        assert_eq!(tabs.pending(10), None);
        assert_eq!(
            tabs.pending(9),
            None,
            "the one from another search is not kept"
        );
    }

    #[test]
    fn mark_changes_with_the_items_and_their_order() {
        let row = |folder: &str, name: &str| Row {
            folder: folder.into(),
            name: name.into(),
            ..Row::default()
        };
        let (a, b) = (row("C:\\x", "a"), row("C:\\x", "b"));
        let both = print(&[a.clone(), b.clone()]);
        assert_eq!(both, print(&[a.clone(), b.clone()]));
        assert_ne!(both, print(&[b, a.clone()]));
        assert_ne!(print(&[row("C:\\xa", "")]), print(&[a]));
    }
    #[test]
    fn tabs_shrink_to_fit() {
        assert_eq!(share(1000, 2, 200), 200);
        assert_eq!(share(1000, 5, 200), 200);
        assert_eq!(share(1000, 8, 200), 125);
        assert_eq!(share(0, 3, 200), 1);
        for count in 1..=MOST {
            assert!(share(500, count, 200) * count as i32 <= 500);
        }
    }

    #[test]
    fn tab_is_named_after_the_search_or_the_filter() {
        assert_eq!(name(" foto praia ", Some(Kind::Picture)), "foto praia");
        assert_eq!(name("", None), plain(text().filters[0]));
        let picture = plain(text().filters[Kind::Picture as usize + 1]);
        assert_eq!(name("  ", Some(Kind::Picture)), picture);
    }
}
