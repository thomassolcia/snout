//! The tree of disks and folders to the left of the list. Picking a folder writes its path in the search field, and editing the field takes the tree to the folder written there.
//!
//! It only exists while the pane is open. The lines that show are in a single list, each with its depth, and the path is built by going up through them. A level is read when it is opened and forgotten when it is closed, so opening again always shows what is on disk.

use super::super::branches::{self, Root};
use super::super::brush::{Brush, Ink};
use super::super::letters::letter;
use super::super::signs;
use super::typing::sym;
use super::*;
use crate::branches::{Branch, aside};
use crate::reader::fit;
use crate::within;
use snout::memory::give_back;
use std::ops::Range;

/// What each line is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// The first line, which unpins the search.
    Everything,
    Home,
    Disk,
    Folder,
    /// The one that says how many folders didn't fit in the level.
    Rest,
}

impl Part {
    fn symbol(self) -> Option<u16> {
        match self {
            Self::Everything => Some(sign::EVERYTHING),
            Self::Home => Some(signs::HOME),
            Self::Disk => Some(sign::DISK),
            Self::Folder => Some(sign::FOLDER),
            Self::Rest => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Line {
    /// Stays the same as long as it exists, even if others come in before it.
    pub id: u32,
    pub part: Part,
    pub name: String,
    pub depth: u16,
    /// Whether there is something to open, and whether it is already open.
    pub opens: bool,
    pub is_open: bool,
}

/// What a read brought.
#[derive(Debug)]
pub enum Arrival {
    Roots(Vec<Root>),
    /// The line that was opened, the folders of the level and how many were left out.
    Level(u32, Vec<Branch>, usize),
}

/// Where the folder being looked for is in the tree.
#[derive(Debug, PartialEq)]
enum Step {
    Here(usize),
    /// The last one that already exists, and that has to be opened to go on.
    Open(usize),
    Nowhere,
}

#[derive(Debug, Default)]
pub struct Folders {
    pub lines: Vec<Line>,
    /// The path of each line where the tree starts.
    roots: Vec<(u32, String)>,
    born: u32,
    chosen: Option<u32>,
    /// How far it has scrolled, in pixels, down and sideways.
    top: f64,
    left: i32,
    /// The folder written in the field, and whether the tree is still opening the levels down to it.
    goal: Option<String>,
    is_going: bool,
    /// The lines whose folders are being read.
    reading: Vec<u32>,
}

impl Folders {
    fn new() -> Self {
        let mut this = Self {
            is_going: true,
            ..Self::default()
        };
        let first = this.line(Part::Everything, text().all_folders.to_owned(), 0, false);
        this.lines.push(first);
        this
    }

    fn line(&mut self, part: Part, name: String, depth: u16, opens: bool) -> Line {
        self.born += 1;
        Line {
            id: self.born,
            part,
            name,
            depth,
            opens,
            is_open: false,
        }
    }

    fn at(&self, id: u32) -> Option<usize> {
        self.lines.iter().position(|line| line.id == id)
    }

    pub fn chosen(&self) -> Option<usize> {
        self.at(self.chosen?)
    }

    /// The lines that are inside this one, at any depth.
    fn inside(&self, at: usize) -> Range<usize> {
        let (start, depth) = (at + 1, self.lines[at].depth);
        let len = self.lines[start..].iter().position(|l| l.depth <= depth);
        start..len.map_or(self.lines.len(), |len| start + len)
    }

    fn parent(&self, at: usize) -> Option<usize> {
        let depth = self.lines[at].depth;
        self.lines[..at].iter().rposition(|line| line.depth < depth)
    }

    /// The path of a line's folder. `None` on the first one, which stands for all.
    pub fn path(&self, at: usize) -> Option<String> {
        let (mut names, mut at) = (Vec::new(), at);
        loop {
            let line = &self.lines[at];
            if let Some((_, root)) = self.roots.iter().find(|(id, _)| *id == line.id) {
                let names = names.iter().rev().map(|name| format!("{name}/"));
                return Some(format!("{root}{}", names.collect::<String>()));
            }
            names.push(&line.name);
            at = self.parent(at)?;
        }
    }

    /// Removes the lines inside this one. The mark that was on one of them passes to this one.
    fn close(&mut self, at: usize) {
        let id = self.lines[at].id;
        let gone: Vec<Line> = self.lines.drain(self.inside(at)).collect();
        let is_gone = |id: &u32| gone.iter().any(|line| line.id == *id);
        self.reading.retain(|id| !is_gone(id));
        if self.chosen.as_ref().is_some_and(is_gone) {
            self.chosen = Some(id);
        }
        self.lines[at].is_open = false;
    }

    fn put_level(&mut self, id: u32, all: Vec<Branch>, left: usize) {
        // A line that left the tree during the read is no longer in the waiting list.
        let Some(place) = self.reading.iter().position(|now| *now == id) else {
            return;
        };
        self.reading.swap_remove(place);
        let Some(at) = self.at(id) else { return };
        let has_any = !all.is_empty();
        (self.lines[at].opens, self.lines[at].is_open) = (has_any, has_any);
        let depth = self.lines[at].depth + 1;
        let mut new = Vec::with_capacity(all.len() + 1);
        for Branch { name, opens } in all {
            new.push(self.line(Part::Folder, name, depth, opens));
        }
        if left > 0 {
            let line = text().more_folders.replace('*', &line::number(left as u64));
            new.push(self.line(Part::Rest, line, depth, false));
        }
        self.lines.splice(at + 1..at + 1, new);
    }

    /// Fixes up the starting points without closing those that are still there.
    fn put_roots(&mut self, new: Vec<Root>) {
        let old = std::mem::take(&mut self.roots);
        let mut now = vec![self.lines[0].clone()];
        for root in new {
            let same = old.iter().find(|(_, path)| *path == root.path);
            if let Some(at) = same.and_then(|(id, _)| self.at(*id)) {
                now.extend(self.lines[at..self.inside(at).end].iter().cloned());
                self.roots.push((self.lines[at].id, root.path));
                continue;
            }
            let part = if root.is_home { Part::Home } else { Part::Disk };
            let line = self.line(part, root.label, 0, true);
            self.roots.push((line.id, root.path));
            now.push(line);
        }
        self.lines = now;
        let lines = &self.lines;
        self.reading
            .retain(|id| lines.iter().any(|line| line.id == *id));
        self.chosen = self.chosen().and(self.chosen);
    }

    fn find(&self, goal: &str) -> Step {
        // The user's home folder is inside the root, and the longest starting point is the closest.
        let roots = self.roots.iter().filter(|(_, path)| goal.starts_with(path));
        let root = roots.max_by_key(|(_, path)| path.len());
        let Some((Some(mut at), path)) = root.map(|(id, path)| (self.at(*id), path)) else {
            return Step::Nowhere;
        };
        for name in goal[path.len()..].split('/').filter(|n| !n.is_empty()) {
            if !self.lines[at].is_open {
                return if self.lines[at].opens {
                    Step::Open(at)
                } else {
                    Step::Nowhere
                };
            }
            let depth = self.lines[at].depth + 1;
            let is_this =
                |line: &Line| line.depth == depth && line.part == Part::Folder && line.name == name;
            let inside = self.inside(at);
            let next = self.lines[inside.clone()].iter().position(is_this);
            match next {
                Some(next) => at = inside.start + next,
                None => return Step::Nowhere,
            }
        }
        Step::Here(at)
    }

    /// The line `by` away from this one, skipping the one that only says how many are missing.
    fn walk(&self, by: i64) -> Option<usize> {
        let last = self.lines.len() as i64 - 1;
        let Some(now) = self.chosen() else {
            return Some(0);
        };
        let mut to = (now as i64).saturating_add(by).clamp(0, last);
        while self.lines[to as usize].part == Part::Rest {
            to += if by < 0 { -1 } else { 1 };
            if to > last {
                return None;
            }
        }
        (to as usize != now).then_some(to as usize)
    }
}

impl Window {
    /// Opens or closes the pane, according to what the user chose.
    pub(super) fn show_folders(&mut self) {
        let is_on = self.tastes.has(Taste::Folders) && self.suits(Command::Taste(Taste::Folders));
        if is_on == self.folders.is_some() {
            return;
        }
        self.folders = is_on.then(Folders::new);
        self.is_dirty = true;
        self.place();
        if is_on {
            self.reread_roots();
            self.follow_folders();
        } else {
            give_back();
        }
    }

    fn read_folders(&self, job: impl FnOnce() -> Arrival + Send + 'static) {
        let post = self.post.clone();
        std::thread::spawn(move || post.send(News::Folders(job())));
    }

    /// Looks again for where the tree starts, because a USB stick may have arrived or left.
    pub(super) fn reread_roots(&self) {
        if self.folders.is_some() {
            self.read_folders(|| Arrival::Roots(branches::roots()));
        }
    }

    /// Puts in the tree what a read brought.
    pub(super) fn grown(&mut self, arrival: Arrival) {
        let Some(tree) = &mut self.folders else {
            return;
        };
        match arrival {
            Arrival::Roots(all) => tree.put_roots(all),
            Arrival::Level(id, all, left) => tree.put_level(id, all, left),
        }
        let is_going = tree.is_going;
        self.is_dirty = true;
        self.hold_folders();
        if is_going {
            self.reveal_folder();
        }
        if self.over == Some(0) {
            self.look();
        }
    }

    /// Takes the tree to the folder the field says now.
    pub(super) fn follow_folders(&mut self) {
        // With the whole field being a regular expression, a path there is only a piece of it.
        let is_regex = self.settings.manners.has(Manner::Regex);
        let Some(tree) = &mut self.folders else {
            return;
        };
        let goal = within::folder(&self.asked).filter(|_| !is_regex);
        if tree.is_going || !within::is_same(goal.as_deref(), tree.goal.as_deref()) {
            tree.goal = goal;
            self.reveal_folder();
        }
    }

    fn reveal_folder(&mut self) {
        let Some(tree) = &mut self.folders else {
            return;
        };
        let step = match &tree.goal {
            None => Step::Here(0),
            // The disks haven't arrived yet.
            Some(_) if tree.roots.is_empty() => return tree.is_going = true,
            Some(goal) => tree.find(goal),
        };
        tree.is_going = matches!(step, Step::Open(_));
        self.is_dirty = true;
        match step {
            Step::Here(at) => {
                tree.chosen = Some(tree.lines[at].id);
                self.bring_folder(at);
            }
            // Marking another folder would say the search is pinned to it.
            Step::Nowhere => tree.chosen = None,
            Step::Open(at) => self.open_folder(at),
        }
    }

    /// Asks for the folders inside a line, if they aren't on the way already.
    fn open_folder(&mut self, at: usize) {
        let Some(tree) = &mut self.folders else {
            return;
        };
        let Line {
            id, opens, is_open, ..
        } = tree.lines[at];
        if !opens || is_open || tree.reading.contains(&id) {
            return;
        }
        if let Some(path) = tree.path(at) {
            tree.reading.push(id);
            self.read_folders(move || {
                let (all, left) = branches::read(&path);
                Arrival::Level(id, all, left)
            });
        }
    }

    pub(super) fn toggle_folder(&mut self, at: usize) {
        let Some(tree) = &mut self.folders else {
            return;
        };
        if tree.lines[at].is_open {
            tree.close(at);
            // Closed halfway there, it can't open again on its own.
            tree.is_going = false;
            self.is_dirty = true;
            self.hold_folders();
        } else {
            self.open_folder(at);
        }
    }

    /// The user picked a folder: the old limit leaves the field and the new one goes in.
    pub(super) fn pick_folder(&mut self, at: usize) {
        let Some(tree) = &mut self.folders else {
            return;
        };
        if tree.lines[at].part == Part::Rest {
            return;
        }
        let folder = tree.path(at);
        let (search, manners) = within::held(&self.asked, self.settings.manners, folder.as_deref());
        tree.chosen = Some(tree.lines[at].id);
        (tree.goal, tree.is_going) = (folder, false);
        self.settings.manners = manners;
        self.bring_folder(at);
        self.field.write(&search);
        self.slide_field();
        self.search();
    }

    /// A click on the line that was already marked only searches again if the search is pinned somewhere else.
    pub(super) fn click_folder(&mut self, at: usize) {
        self.focus = Focus::Folders;
        let Some(tree) = &self.folders else { return };
        let is_same = within::is_same(tree.path(at).as_deref(), tree.goal.as_deref());
        if tree.chosen() != Some(at) || !is_same {
            self.pick_folder(at);
        }
    }

    /// A key with the keyboard on the tree. Returns whether it belonged here.
    pub(super) fn key_in_folders(&mut self, key: &Pressed) -> bool {
        let Some(tree) = &self.folders else {
            return false;
        };
        if self.focus != Focus::Folders || key.ctrl || key.alt {
            return false;
        }
        let page = i64::from((self.places.tree.h / self.px(ROW) - 1).max(1));
        let now = tree.chosen();
        let to = match key.sym {
            sym::UP => tree.walk(-1),
            sym::DOWN => tree.walk(1),
            sym::PAGE_UP => tree.walk(-page),
            sym::PAGE_DOWN => tree.walk(page),
            sym::HOME => tree.walk(i64::MIN / 2),
            sym::END => tree.walk(i64::MAX / 2),
            sym::LEFT => match now {
                Some(at) if tree.lines[at].is_open => {
                    self.toggle_folder(at);
                    return true;
                }
                Some(at) => tree.parent(at),
                None => Some(0),
            },
            sym::RIGHT => match now {
                Some(at) if tree.lines[at].is_open => tree.walk(1),
                Some(at) => {
                    self.open_folder(at);
                    return true;
                }
                None => Some(0),
            },
            sym::ENTER => {
                self.focus = Focus::List;
                return true;
            }
            sym::ESC => {
                self.focus = Focus::Field;
                return true;
            }
            _ => return false,
        };
        if let Some(to) = to {
            self.pick_folder(to);
        }
        true
    }

    // The place and the drawing.

    pub fn has_folders(&self) -> bool {
        self.folders.is_some()
    }

    /// Holds the scrolling inside the tree. With no room for it in the window, the keyboard goes back to the field.
    pub fn hold_folders(&mut self) {
        if self.places.tree.w == 0 && self.focus == Focus::Folders {
            self.focus = Focus::Field;
        }
        let (high, row) = (f64::from(self.places.tree.h), f64::from(self.px(ROW)));
        if let Some(tree) = &mut self.folders {
            let whole = tree.lines.len() as f64 * row;
            tree.top = tree.top.clamp(0.0, (whole - high).max(0.0));
        }
    }

    /// Scrolls until the line shows, sideways too: a deep folder would be marked without anyone seeing which one it is.
    fn bring_folder(&mut self, at: usize) {
        let row = f64::from(self.px(ROW));
        let (start, end) = self.folder_ends(at);
        let room = self.folder_room();
        let high = f64::from(self.places.tree.h);
        let Some(tree) = &mut self.folders else {
            return;
        };
        let y = at as f64 * row;
        tree.top = tree.top.clamp((y + row - high).max(0.0), y);
        tree.left += aside(start, end, room);
        self.hold_folders();
    }

    /// Where a line starts and ends, counting the arrow and the symbol, from the edge of the tree.
    fn folder_ends(&self, at: usize) -> (i32, i32) {
        let Some(tree) = &self.folders else {
            return (0, 0);
        };
        let line = &tree.lines[at];
        let size = letter(self.zoom, LIST_TEXT);
        let wide = self.letters.borrow_mut().measure(&line.name, size).wide();
        let start = self.px(TIGHT) + i32::from(line.depth) * self.px(INDENT) - tree.left;
        let lead = self.px(SYMBOL + TIGHT) * 2;
        (start, start + lead + wide.ceil() as i32)
    }

    /// The width in which the names show.
    fn folder_room(&self) -> i32 {
        self.folder_area(0).w - self.px(SMALL)
    }

    /// The body of a line.
    fn folder_area(&self, at: usize) -> Area {
        let (all, row) = (self.places.tree, self.px(ROW));
        let top = self.folders.as_ref().map_or(0.0, |tree| tree.top);
        let y = f64::from(all.y) + at as f64 * f64::from(row) - top;
        let tracks = if self.folders_thumb().is_some() { 2 } else { 1 };
        let tight = self.px(TIGHT);
        let wide = all.w - tight - self.px(SMALL) * tracks;
        Area::new(all.x + tight, y as i32, wide, row - self.px(HAIR))
    }

    /// Where the tree scrolls, beside the edge you drag.
    pub(super) fn folders_track(&self) -> Area {
        let (all, wide) = (self.places.tree, self.px(SMALL));
        Area::new(all.right() - wide * 2, all.y, wide, all.h)
    }

    pub(super) fn folders_thumb(&self) -> Option<Area> {
        let (tree, track) = (self.folders.as_ref()?, self.folders_track());
        let whole = tree.lines.len() as f64 * f64::from(self.px(ROW));
        let page = f64::from(track.h);
        if whole <= page || track.h == 0 {
            return None;
        }
        let high = (page * page / whole).max(f64::from(self.px(ROW))).min(page);
        let y = (page - high) * tree.top / (whole - page);
        let wide = self.px(SCROLL);
        let x = track.x + (track.w - wide) / 2;
        Some(Area::new(x, track.y + y as i32, wide, high as i32))
    }

    pub(super) fn drag_folders(&mut self) {
        let (Some(thumb), track) = (self.folders_thumb(), self.folders_track()) else {
            return;
        };
        let room = f64::from(track.h - thumb.h).max(1.0);
        let at = f64::from(self.mouse.1 - self.grab) - f64::from(track.y);
        let row = f64::from(self.px(ROW));
        if let Some(tree) = &mut self.folders {
            let whole = tree.lines.len() as f64 * row - f64::from(track.h);
            tree.top = (at / room).clamp(0.0, 1.0) * whole;
        }
        self.is_dirty = true;
    }

    /// The right edge, which changes the width of the tree.
    pub(super) fn drag_folders_grip(&mut self) {
        let room = self.dots().0 - self.places.pane.w;
        let wanted = (self.mouse.0 + self.grab) as i32;
        let wide = fit(wanted, room, self.px(TREE_LEAST), self.px(LIST_LEAST));
        let zoom = self.zoom as i32;
        self.settings.tree = (wide * 120 + zoom / 2) / zoom;
        self.is_dirty = true;
    }

    /// Whether the mouse is over the tree, which scrolls separately from the list.
    pub(super) fn is_on_folders(&self) -> bool {
        self.places.tree.has(self.mouse.0, self.mouse.1)
    }

    pub(super) fn roll_folders(&mut self, lines: f32) {
        let by = f64::from(lines) * f64::from(self.px(ROW));
        if let Some(tree) = &mut self.folders {
            tree.top += by;
        }
        self.hold_folders();
        self.is_dirty = true;
        self.look();
    }

    pub(super) fn slide_folders(&mut self, lines: f32) {
        let count = self.folders.as_ref().map_or(0, |tree| tree.lines.len());
        let widest = (0..count).map(|at| self.folder_ends(at).1).max();
        let (by, room) = ((lines * self.px(ROW) as f32) as i32, self.folder_room());
        if let Some(tree) = &mut self.folders {
            let most = widest.unwrap_or(0) + tree.left - room;
            tree.left = (tree.left + by).clamp(0, most.max(0));
        }
        self.is_dirty = true;
    }

    pub(super) fn folders_spot(&self, x: f32, y: f32) -> Option<Spot> {
        let (tree, all) = (self.folders.as_ref()?, self.places.tree);
        if !all.has(x, y) {
            return None;
        }
        if x >= (all.right() - self.px(SMALL)) as f32 {
            return Some(Spot::TreeGrip);
        }
        if self.folders_thumb().is_some() && self.folders_track().has(x, y) {
            return Some(Spot::TreeTrack);
        }
        let row = f64::from(self.px(ROW));
        let at = ((f64::from(y) - f64::from(all.y) + tree.top) / row) as usize;
        let Some(line) = tree.lines.get(at).filter(|line| line.part != Part::Rest) else {
            return Some(Spot::Ground);
        };
        let start = (all.x + self.folder_ends(at).0) as f32;
        let is_arrow = line.opens && (start..start + self.px(SYMBOL) as f32).contains(&x);
        Some(if is_arrow {
            Spot::Twig(at)
        } else {
            Spot::Branch(at)
        })
    }

    /// Whether the name on this line doesn't show whole, and so needs a tooltip.
    pub(super) fn is_folder_cut(&self, at: usize) -> bool {
        let (start, end) = self.folder_ends(at);
        start < 0 || end > self.folder_room()
    }

    pub(super) fn folder_tip(&self, at: usize) -> Vec<String> {
        let tree = self.folders.as_ref();
        let Some((tree, line)) = tree.and_then(|tree| Some((tree, tree.lines.get(at)?))) else {
            return Vec::new();
        };
        let path = tree.path(at);
        [line.name.clone()].into_iter().chain(path).collect()
    }

    /// The lines that show now.
    pub(super) fn seen_folders(&self) -> Range<usize> {
        let Some(tree) = &self.folders else {
            return 0..0;
        };
        let row = f64::from(self.px(ROW));
        let first = (tree.top / row) as usize;
        let last = (tree.top + f64::from(self.places.tree.h)) / row;
        first..(last.ceil() as usize).min(tree.lines.len())
    }

    /// Where on screen is what is told to a screen reader about a line.
    pub(super) fn folder_place(&self, at: usize) -> Area {
        self.real(self.folder_area(at))
    }

    pub fn draw_folders(&self, b: &mut Brush) {
        let (p, all) = (b.p, self.places.tree);
        let Some(tree) = self.folders.as_ref().filter(|_| all.w > 0) else {
            return;
        };
        let clip = std::mem::replace(&mut b.canvas.clip, all);
        b.canvas.fill(all, p.back);
        let chosen = tree.chosen();
        for at in self.seen_folders() {
            let line = &tree.lines[at];
            let body = self.folder_area(at);
            let is_chosen = chosen == Some(at);
            let is_hot = [Spot::Branch(at), Spot::Twig(at)].contains(&self.hover);
            let (front, muted) = match (is_chosen, line.part) {
                (true, _) => (p.on_chosen, p.muted_on_chosen),
                (false, Part::Rest) => (p.muted, p.muted),
                (false, _) => (p.text, p.muted),
            };
            if is_chosen || is_hot {
                b.round(body, ROUND, if is_chosen { p.chosen } else { p.hover });
            }
            if is_chosen {
                let inset = b.px(SMALL);
                let bar = Area::new(body.x, body.y + inset, b.px(BAR), body.h - inset * 2);
                b.round(bar, THICK, p.accent);
                if self.has_focus(Focus::Folders) {
                    b.outline(body, ROUND, HAIR, p.accent);
                }
            }
            b.canvas.clip = Area {
                y: all.y,
                h: all.h,
                ..body
            };
            let (side, step) = (b.px(SYMBOL), b.px(SYMBOL + TIGHT));
            let arrow = Area {
                x: all.x + b.px(TIGHT) + i32::from(line.depth) * b.px(INDENT) - tree.left,
                w: side,
                ..body
            };
            if line.opens {
                let symbol = if line.is_open { DOWN } else { NEXT };
                b.sign(arrow, SYMBOL_SMALL, symbol, muted);
            }
            let place = Area {
                x: arrow.x + step,
                ..arrow
            };
            if let Some(symbol) = line.part.symbol() {
                b.sign(place, SYMBOL, symbol, muted);
            }
            let x = place.x + step + b.px(TIGHT);
            let words = Area {
                x,
                w: body.right() - b.px(TIGHT) - x,
                ..body
            };
            if words.w > 0 {
                b.line(&line.name, words, Ink::new(LIST_TEXT, front));
            }
            b.canvas.clip = all;
        }
        let edge = [self.hover, self.pressed].contains(&Spot::TreeGrip);
        let edge = if edge { p.muted } else { p.line };
        let hair = b.hair();
        let line = Area::new(all.right() - hair, all.y, hair, all.h);
        b.canvas.fill(line, edge);
        if let Some(thumb) = self.folders_thumb() {
            let is_on = [self.hover, self.pressed].contains(&Spot::TreeTrack);
            b.round(thumb, SCROLL / 2, if is_on { p.muted } else { p.line });
        }
        b.canvas.clip = clip;
    }
}
