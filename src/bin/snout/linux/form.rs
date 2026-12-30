//! What there is on a screen where something is typed, checked or chosen: the destination folder, the new names, the dates. `panel.rs` draws it, and what each one does is in `window/forms.rs`.

use super::desk::Errand;
use super::field::Field;
use super::menu::Command;
use super::panel::Answer;
use super::programs::Program;
use super::window::{Board, Chooser, Disks, Shown, Site};
use snout::changes::News;
use snout::protocol::Row;
use std::ops::Range;

pub struct Input {
    pub title: &'static str,
    pub field: Field,
    /// A button beside the field.
    pub side: Option<(&'static str, Answer)>,
    /// Its width, if not that of the screen.
    pub wide: Option<i32>,
}

impl Input {
    pub fn new(title: &'static str, text: String) -> Self {
        let end = text.len();
        Self {
            title,
            field: Field::with(text, 0..end),
            side: None,
            wide: None,
        }
    }
}

pub struct Check {
    pub label: String,
    pub is_on: bool,
    /// Whether it depends on something else that is missing, and so does not change now.
    pub is_off: bool,
}

impl Check {
    pub fn new(label: &str, is_on: bool) -> Self {
        Self {
            label: label.to_owned(),
            is_on,
            is_off: false,
        }
    }
}

/// What the second half of a line is to the first.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    /// An explanation.
    #[default]
    About,
    /// The name it will have.
    Next,
    /// The same name.
    Same,
    /// A name that is not valid, and why.
    Wrong(String),
}

/// A line of the list: what it is and, in the other half, what is known about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub name: String,
    pub more: String,
    pub state: State,
    /// At the ends of the line, in the list of what changed last: what happened and when.
    pub edges: Option<(&'static str, String)>,
    /// The file system of a disk and how it is doing, at the right end.
    pub ends: Option<(String, &'static str)>,
    /// Whether it is dimmed, like a disk that left the search.
    pub is_faint: bool,
    /// The shortcut of a command, at the right end, and whether the user was the one who chose it.
    pub key: Option<String>,
    pub is_own: bool,
    /// Whether it is checked, in the lists where each line is a checkbox.
    pub check: Option<bool>,
    /// The symbol in front, and whether the line belongs to one above it.
    pub sign: u16,
    pub is_inside: bool,
    /// What a screen reader says, where the name alone is not enough.
    pub spoken: Option<String>,
}

#[derive(Default)]
pub struct List {
    pub items: Vec<Item>,
    /// The chosen one, on the screens where one is chosen.
    pub at: Option<usize>,
    pub can_choose: bool,
    /// The buttons beside it, from top to bottom.
    pub beside: Vec<(&'static str, Answer)>,
    /// What appears in its place when it is empty.
    pub empty: &'static str,
    /// The first one shown and how many fit.
    pub top: usize,
    pub room: usize,
}

impl List {
    pub fn roll(&mut self, by: isize) {
        let last = self.items.len().saturating_sub(self.room);
        self.top = self.top.saturating_add_signed(by).min(last);
    }

    /// Points at another line, without leaving the list, and scrolls until it shows.
    pub fn point(&mut self, to: usize) {
        let Some(last) = self.items.len().checked_sub(1) else {
            return self.at = None;
        };
        let to = to.min(last);
        self.at = self.can_choose.then_some(to);
        // Before the screen is laid out it is not yet known how many fit.
        self.top = self
            .top
            .clamp((to + 1).saturating_sub(self.room.max(1)), to);
    }

    pub fn step(&mut self, by: isize) {
        if self.can_choose {
            let to = self.at.map_or(0, |at| at.saturating_add_signed(by));
            self.point(to);
        } else {
            self.roll(by);
        }
    }

    /// Replaces what is in it, with the same line pointed at if it still exists.
    pub fn fill(&mut self, items: Vec<Item>) {
        self.items = items;
        self.roll(0);
        match self.at {
            Some(at) => self.point(at),
            None => self.at = (self.can_choose && !self.items.is_empty()).then_some(0),
        }
    }
}

/// What comes after the title, from top to bottom.
pub enum Part {
    Line(String),
    /// The same, in the background.
    Note(String),
    Input(usize),
    /// Two fields, side by side.
    Pair(usize, usize),
    /// Two checkboxes, side by side if they fit.
    Checks(usize, usize),
    Check(usize),
    List,
    /// The field that receives a shortcut, with the name of whose it is.
    Catch,
    News,
}

/// The Options: one page per part, and only one shown.
#[derive(Default)]
pub struct Sheets {
    pub at: usize,
    pub all: Vec<Sheet>,
    /// The command of each checkbox and radio button, in the order of `Form::checks`.
    pub commands: Vec<Command>,
}

pub struct Sheet {
    pub name: &'static str,
    pub blocks: Vec<Block>,
}

/// A piece of a page, with its title and which checkboxes are its own.
pub enum Block {
    Boxes(String, Range<usize>),
    /// A choice among several.
    Choice(String, Range<usize>),
    /// What has a screen of its own.
    Another {
        title: String,
        line: String,
        button: &'static str,
        command: Command,
    },
}

impl Block {
    pub fn title(&self) -> &str {
        match self {
            Self::Boxes(title, _) | Self::Choice(title, _) | Self::Another { title, .. } => title,
        }
    }
}

/// What the screen is for.
pub enum Purpose {
    /// A folder, typed by hand where the system has nobody to ask for it.
    Into(Errand),
    /// A program to open a file with, among those on the computer.
    With {
        path: Vec<u8>,
        all: Vec<Program>,
    },
    /// The dates, with what was written when the screen opened.
    Dates {
        rows: Vec<Row>,
        before: [String; 2],
    },
    /// The names of several items. `is_read` says whether what is written could be understood.
    Many {
        rows: Vec<Row>,
        is_read: bool,
    },
    /// The folders left out of the search, with the full path of each one.
    Without(Vec<String>),
    /// What changed last, and the words of the last question asked of the service.
    Latest {
        news: Vec<News>,
        words: String,
    },
    /// The shortcuts of the commands.
    Shortcuts(Board),
    /// The columns with what each file says about itself.
    Columns(Chooser),
    /// The favorites, with the name, order and folder of each one.
    Organize(Shown),
    /// The disks of the index.
    Drives(Disks),
    /// Search through the browser.
    Web(Site),
    Options(Sheets),
}

pub struct Form {
    pub purpose: Purpose,
    pub title: String,
    pub wide: i32,
    pub parts: Vec<Part>,
    pub inputs: Vec<Input>,
    pub checks: Vec<Check>,
    pub list: List,
    /// What there is to say about what is written, and whether it is a problem.
    pub news: (String, bool),
    /// Whether the main button can be pressed yet.
    pub can: bool,
    /// From right to left, starting with the main one.
    pub buttons: Vec<(String, Answer)>,
}

impl Form {
    pub fn is_off(&self, answer: &Answer) -> bool {
        match answer {
            Answer::Give => !self.can,
            _ => match &self.purpose {
                Purpose::Drives(disks) => disks.is_off(self.list.at, answer),
                Purpose::Web(site) => site.is_off(answer),
                _ if *answer == Answer::Drop => self.list.at.is_none(),
                Purpose::Shortcuts(board) => board.is_off(answer),
                Purpose::Organize(shown) => shown.is_off(answer),
                _ => false,
            },
        }
    }

    pub fn text(&self, at: usize) -> &str {
        self.inputs.get(at).map_or("", |input| &input.field.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_scrolls_to_the_pointed_line() {
        let mut list = List {
            can_choose: true,
            room: 4,
            ..List::default()
        };
        list.step(1);
        assert_eq!(list.at, None);
        list.fill(vec![Item::default(); 10]);
        assert_eq!((list.at, list.top), (Some(0), 0));
        for _ in 0..5 {
            list.step(1);
        }
        assert_eq!((list.at, list.top), (Some(5), 2));
        list.step(100);
        assert_eq!((list.at, list.top), (Some(9), 6));
        list.step(-8);
        assert_eq!((list.at, list.top), (Some(1), 1));
        list.fill(vec![Item::default(); 3]);
        assert_eq!((list.at, list.top), (Some(1), 0));
        list.fill(Vec::new());
        assert_eq!((list.at, list.top), (None, 0));
        // Where nothing is chosen, the arrows only scroll.
        list.can_choose = false;
        list.fill(vec![Item::default(); 10]);
        list.step(3);
        assert_eq!((list.at, list.top), (None, 3));
        list.roll(100);
        assert_eq!(list.top, 6);
    }
}
