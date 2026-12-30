//! The tree of disks and folders to the left of the list. Choosing a folder writes its path in the search field, and editing the field takes the tree to the folder written there.
//!
//! It is the Windows control, created only while the pane is open, with our own drawing. It keeps the name of each folder, and the path is put together by going up through them. A level is read when it is opened and forgotten when it is closed, so opening it again always shows what is on disk.

use super::branches::{self, Root};
use super::menu::Command;
use super::{App, client_area, is_inside, repaint, send, unpacked};
use crate::branches::{Branch, aside, share};
use crate::format::Local;
use crate::network;
use crate::reader::fit;
use crate::tastes::Taste;
use crate::within;
use snout::design::*;
use snout::fold::to_utf16;
use snout::hotkey::HotKey;
use snout::how::Manner;
use snout::memory::give_back;
use snout::paint::{self, Ink};
use snout::pipe::wide;
use snout::prefs;
use snout::setup::SETTINGS;
use snout::text::text;
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// A read finished.
pub const GROWN: u32 = WM_APP + 31;
/// A level has just closed, and what was in it can go.
pub const FOLDED: u32 = WM_APP + 32;

/// The number of the control in the Windows notifications, after the tab strip.
const TREE: usize = 122;
const STYLE: u32 = TVS_HASBUTTONS
    | TVS_LINESATROOT
    | TVS_SHOWSELALWAYS
    | TVS_FULLROWSELECT
    | TVS_TRACKSELECT
    | TVS_NONEVENHEIGHT
    | TVS_DISABLEDRAGDROP;
/// The width the user gave the pane, on a screen at 100%.
const WIDTH: &str = "FolderWidth";
/// The longest name a disk accepts has 255 characters.
const LONGEST: usize = 300;

/// What each row is, kept in the control itself.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    /// The first row, which frees the search.
    Everything,
    Disk,
    Far,
    Folder,
    /// The one that says how many folders didn't fit in the level.
    Rest,
}

impl Part {
    const ALL: [Self; 5] = [
        Self::Everything,
        Self::Disk,
        Self::Far,
        Self::Folder,
        Self::Rest,
    ];

    fn symbol(self) -> Option<u16> {
        match self {
            Self::Everything => Some(sign::EVERYTHING),
            Self::Disk => Some(sign::DISK),
            Self::Far => Some(sign::SERVER),
            Self::Folder => Some(sign::FOLDER),
            Self::Rest => None,
        }
    }
}

enum Arrival {
    Roots(Vec<Root>),
    /// The number of the request, the folders of the level and how many were left out.
    Level(u64, Vec<Branch>, usize),
}

#[derive(Default)]
pub struct Tree {
    window: Cell<HWND>,
    /// The width on a screen at 100%.
    width: Cell<i32>,
    /// The distance between the mouse and the edge, while the user drags it.
    pull: Cell<Option<i32>>,
    /// The row and the path of each disk and each network folder.
    roots: RefCell<Vec<(HTREEITEM, String)>>,
    /// The folder written in the field, and whether the tree is still opening the levels down to it.
    goal: RefCell<Option<String>>,
    is_going: Cell<bool>,
    /// The rows whose folders are being read, with the number of each request.
    reading: RefCell<Vec<(HTREEITEM, u64)>>,
    asked: Cell<u64>,
    arrivals: Arc<Mutex<Vec<Arrival>>>,
    /// The row that is closing.
    folded: Cell<HTREEITEM>,
    /// The blank image that holds the place of the symbol, so the control knows where the name starts.
    blank: Cell<HIMAGELIST>,
    /// How much of a row comes before the name: the arrow and the symbol.
    lead: Cell<i32>,
}

impl Tree {
    pub fn window(&self) -> Option<HWND> {
        Some(self.window.get()).filter(|window| !window.is_null())
    }

    /// The control, if it is showing.
    pub fn stop(&self) -> Option<HWND> {
        // SAFETY: the call only queries.
        self.window()
            .filter(|window| unsafe { IsWindowVisible(*window) } != 0)
    }

    pub fn is_pulling(&self) -> bool {
        self.pull.get().is_some()
    }

    fn send(&self, message: u32, w: usize, l: isize) -> isize {
        send(self.window.get(), message, w, l)
    }

    fn next(&self, how: u32, item: HTREEITEM) -> Option<HTREEITEM> {
        let next = self.send(TVM_GETNEXTITEM, how as usize, item) as HTREEITEM;
        Some(next).filter(|item| *item != NONE)
    }

    fn children(&self, item: HTREEITEM) -> impl Iterator<Item = HTREEITEM> {
        std::iter::successors(self.next(TVGN_CHILD, item), |item| {
            self.next(TVGN_NEXT, *item)
        })
    }

    /// What the control knows about a row.
    fn about(&self, item: HTREEITEM) -> (Part, String, TVITEMW) {
        let mut name = [0u16; LONGEST];
        let mut about = TVITEMW {
            mask: TVIF_HANDLE | TVIF_TEXT | TVIF_PARAM | TVIF_STATE | TVIF_CHILDREN,
            hItem: item,
            stateMask: TVIS_EXPANDED,
            pszText: name.as_mut_ptr(),
            cchTextMax: name.len() as i32,
            ..Default::default()
        };
        self.send(TVM_GETITEMW, 0, (&raw mut about) as isize);
        let len = name.iter().position(|unit| *unit == 0);
        let name = String::from_utf16_lossy(&name[..len.unwrap_or(0)]);
        let part = Part::ALL.get(about.lParam as usize);
        (*part.unwrap_or(&Part::Rest), name, about)
    }

    fn insert(
        &self,
        parent: HTREEITEM,
        after: HTREEITEM,
        part: Part,
        name: &str,
        opens: bool,
    ) -> HTREEITEM {
        let mut name = wide(name);
        let new = TVINSERTSTRUCTW {
            hParent: parent,
            hInsertAfter: after,
            Anonymous: TVINSERTSTRUCTW_0 {
                item: TVITEMW {
                    mask: TVIF_TEXT | TVIF_PARAM | TVIF_CHILDREN,
                    pszText: name.as_mut_ptr(),
                    cChildren: opens as i32,
                    lParam: part as isize,
                    ..Default::default()
                },
            },
        };
        self.send(TVM_INSERTITEMW, 0, (&raw const new) as isize) as HTREEITEM
    }

    /// Tells the control whether the row has anything to open.
    fn set_opens(&self, item: HTREEITEM, opens: bool) {
        let about = TVITEMW {
            mask: TVIF_HANDLE | TVIF_CHILDREN,
            hItem: item,
            cChildren: opens as i32,
            ..Default::default()
        };
        self.send(TVM_SETITEMW, 0, (&raw const about) as isize);
    }

    /// The folder path of a row. `None` on the first one, which stands for all.
    fn path(&self, item: HTREEITEM) -> Option<String> {
        let (mut names, mut item) = (Vec::new(), item);
        loop {
            let roots = self.roots.borrow();
            if let Some((_, root)) = roots.iter().find(|(root, _)| *root == item) {
                let names = names.iter().rev().map(|name| format!("{name}\\"));
                return Some(format!("{root}{}", names.collect::<String>()));
            }
            drop(roots);
            names.push(self.about(item).1);
            item = self.next(TVGN_PARENT, item)?;
        }
    }

    fn select(&self, item: HTREEITEM) {
        self.send(TVM_SELECTITEM, TVGN_CARET as usize, item);
        self.bring(item);
    }

    /// Where the name of a row is. `None` if it is not in the visible part.
    fn name_area(&self, item: HTREEITEM) -> Option<RECT> {
        let mut area = RECT::default();
        // The control reads from here which row is meant, and writes the area of the name over it.
        // SAFETY: the rectangle is larger than the row number, and the write does not depend on alignment.
        unsafe { (&raw mut area).cast::<HTREEITEM>().write_unaligned(item) };
        let found = self.send(TVM_GETITEMRECT, 1, (&raw mut area) as isize);
        (found != 0).then_some(area)
    }

    /// Scrolls sideways until the name of the row shows. The control only does this up and down, and a deep folder would be selected with nobody seeing which it is.
    fn bring(&self, item: HTREEITEM) {
        let window = self.window.get();
        let Some(name) = self.name_area(item) else {
            return;
        };
        // SAFETY: the call only queries.
        let now = unsafe { GetScrollPos(window, SB_HORZ) };
        let start = name.left - self.lead.get();
        let to = now + aside(start, name.right, client_area(window).right);
        if to != now {
            let how = (to as usize) << 16 | SB_THUMBPOSITION as usize;
            self.send(WM_HSCROLL, how, 0);
        }
    }

    /// Reads off this thread, and tells the window when it is done.
    fn read(&self, window: HWND, job: impl FnOnce() -> Arrival + Send + 'static) {
        let (arrivals, window) = (Arc::clone(&self.arrivals), window as isize);
        std::thread::spawn(move || {
            let arrival = job();
            arrivals.lock().unwrap().push(arrival);
            // SAFETY: the message carries no address, and a window that has already closed just refuses it.
            unsafe { PostMessageW(window as HWND, GROWN, 0, 0) };
        });
    }

    /// Asks for the folders inside a row, if they are not on the way already.
    fn open(&self, window: HWND, item: HTREEITEM) {
        let mut reading = self.reading.borrow_mut();
        if reading.iter().any(|(old, _)| *old == item) {
            return;
        }
        if let Some(path) = self.path(item) {
            let number = self.asked.get() + 1;
            self.asked.set(number);
            reading.push((item, number));
            self.read(window, move || {
                let (all, left) = branches::read(&path);
                Arrival::Level(number, all, left)
            });
        }
    }

    fn put_level(&self, item: HTREEITEM, all: &[Branch], left: usize) {
        self.set_opens(item, !all.is_empty());
        if all.is_empty() {
            return repaint(self.window.get());
        }
        self.send(WM_SETREDRAW, 0, 0);
        for branch in all {
            self.insert(item, TVI_LAST, Part::Folder, &branch.name, branch.opens);
        }
        if left > 0 {
            let line = text()
                .more_folders
                .replace('*', &Local::current().count(left as u64));
            self.insert(item, TVI_LAST, Part::Rest, &line, false);
        }
        self.send(TVM_EXPAND, TVE_EXPAND as usize, item);
        self.send(WM_SETREDRAW, 1, 0);
    }

    /// Updates the disks and network folders without closing those that are still there.
    fn put_roots(&self, new: Vec<Root>) {
        let mut old = self.roots.take();
        let mut after = self.next(TVGN_ROOT, NONE).unwrap_or(TVI_FIRST);
        let mut now = Vec::new();
        for root in new {
            let at = old.iter().position(|(_, path)| *path == root.path);
            let item = match at {
                Some(at) => old.swap_remove(at).0,
                None => {
                    let part = if root.is_far { Part::Far } else { Part::Disk };
                    self.insert(TVI_ROOT, after, part, &root.label, true)
                }
            };
            after = item;
            now.push((item, root.path));
        }
        self.roots.replace(now);
        for (gone, _) in old {
            self.send(TVM_DELETEITEM, 0, gone);
        }
    }

    /// The row of the folder that is in the field or, while the levels down to it have not arrived, that of the last one that already exists and needs to be opened.
    fn find(&self, goal: &str) -> Step {
        let folded = goal.to_lowercase();
        let roots = self.roots.borrow();
        // A network folder can be inside another, and the longest one is the closest.
        let root = roots
            .iter()
            .filter(|(_, path)| folded.starts_with(&path.to_lowercase()))
            .max_by_key(|(_, path)| path.len());
        let Some((item, path)) = root else {
            return Step::Nowhere;
        };
        let (mut item, path) = (*item, path.to_lowercase());
        for name in folded[path.len()..]
            .split('\\')
            .filter(|name| !name.is_empty())
        {
            if self.next(TVGN_CHILD, item).is_none() {
                return if self.about(item).2.cChildren == 0 {
                    Step::Nowhere
                } else {
                    Step::Open(item)
                };
            }
            let is_this = |item: &HTREEITEM| self.about(*item).1.to_lowercase() == name;
            let Some(next) = self.children(item).find(is_this) else {
                return Step::Nowhere;
            };
            item = next;
        }
        Step::Here(item)
    }
}

/// Where in the tree the folder being looked for is.
enum Step {
    Here(HTREEITEM),
    Open(HTREEITEM),
    Nowhere,
}

const NONE: HTREEITEM = 0 as HTREEITEM;

impl App {
    /// The widths of the tree and of the pane, already at the scale of the monitor. Zero is closed, or no room.
    pub fn flanks(&self) -> [i32; 2] {
        let leasts = [TREE_LEAST, PANE_LEAST, LIST_LEAST].map(|n| self.scale(n));
        let tree = self
            .tree
            .window()
            .map(|_| self.scale(self.tree.width.get()));
        let pane = self.pane.is_on().then(|| self.scale(self.pane.width()));
        share(client_area(self.window).right, tree, pane, leasts)
    }

    /// The area of the tree, with the margin of the edge that can be dragged. `None` if it is not showing.
    pub fn tree_area(&self) -> Option<RECT> {
        let [right, _] = self.flanks();
        (right > 0).then(|| RECT {
            left: 0,
            top: self.list_top(),
            right,
            bottom: client_area(self.window).bottom - self.foot_height(),
        })
    }

    /// Creates or destroys the pane, according to what the user chose.
    pub fn show_tree(&self) {
        // The folders are those of the disks, and those of a saved list may be from another computer.
        let is_on = self.shelf.is_none() && self.tastes.get().has(Taste::Folders);
        let tree = &self.tree;
        if is_on == tree.window().is_some() {
            return;
        }
        if is_on {
            if !self.make_tree() {
                return super::warn_if(true);
            }
            self.arrange();
            return self.follow_tree();
        }
        let window = tree.window.replace(std::ptr::null_mut());
        tree.roots.take();
        tree.reading.take();
        tree.goal.take();
        tree.folded.set(NONE);
        // SAFETY: the window is ours, and the image was only used by it.
        unsafe {
            DestroyWindow(window);
            ImageList_Destroy(tree.blank.replace(0));
        }
        self.arrange();
        give_back();
    }

    fn make_tree(&self) -> bool {
        // SAFETY: the texts end in zero and live through the calls.
        let window = unsafe {
            let controls = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_TREEVIEW_CLASSES,
            };
            InitCommonControlsEx(&controls);
            CreateWindowExW(
                0,
                WC_TREEVIEWW,
                wide(text().tree_title).as_ptr(),
                WS_CHILD | WS_TABSTOP | STYLE,
                0,
                0,
                0,
                0,
                self.window,
                TREE as _,
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        if window.is_null() {
            return false;
        }
        // SAFETY: the window is ours, and the `App` only leaves memory after it.
        unsafe {
            SetWindowSubclass(
                window,
                Some(procedure),
                1,
                std::ptr::from_ref(self) as usize,
            )
        };
        let tree = &self.tree;
        tree.window.set(window);
        let width =
            prefs::number(SETTINGS, WIDTH).map_or(TREE_WIDE, |wide| wide.min(MOST_WIDE) as i32);
        tree.width.set(width.max(TREE_LEAST));
        let double = TVS_EX_DOUBLEBUFFER;
        tree.send(TVM_SETEXTENDEDSTYLE, double as usize, double as isize);
        self.dress_tree();
        self.fit_tree();
        tree.insert(
            TVI_ROOT,
            TVI_LAST,
            Part::Everything,
            text().all_folders,
            false,
        );
        tree.is_going.set(true);
        self.reread_roots();
        true
    }

    pub fn dress_tree(&self) {
        let Some(window) = self.tree.window() else {
            return;
        };
        let p = self.palette.get();
        p.control(window);
        p.control(self.tree.send(TVM_GETTOOLTIPS, 0, 0) as HWND);
        self.tree.send(TVM_SETBKCOLOR, 0, p.back as isize);
        self.tree.send(TVM_SETTEXTCOLOR, 0, p.text as isize);
    }

    /// Sets the font and the sizes, which depend on the monitor.
    pub fn fit_tree(&self) {
        let tree = &self.tree;
        if tree.window().is_none() {
            return;
        }
        tree.send(WM_SETFONT, self.fonts.get()[0] as usize, 1);
        tree.send(TVM_SETITEMHEIGHT, self.scale(ROW) as usize, 0);
        tree.send(TVM_SETINDENT, self.scale(INDENT) as usize, 0);
        tree.lead.set(self.scale((SYMBOL + TIGHT) * 2));
        let side = self.scale(SYMBOL);
        // SAFETY: the old image only goes after being replaced, and the call refuses one that doesn't exist.
        unsafe {
            let blank = ImageList_Create(side + self.scale(TIGHT), side, ILC_COLOR, 0, 1);
            tree.send(TVM_SETIMAGELIST, TVSIL_NORMAL as usize, blank);
            ImageList_Destroy(tree.blank.replace(blank));
        }
    }

    pub fn place_tree(&self) {
        let Some(window) = self.tree.window() else {
            return;
        };
        let area = self.tree_area();
        // SAFETY: the window is ours. Whoever loses its place while holding the keyboard gives it back to the field.
        unsafe {
            if let Some(RECT {
                top, right, bottom, ..
            }) = area
            {
                let wide = right - self.scale(SMALL);
                MoveWindow(window, 0, top, wide, (bottom - top).max(0), 1);
            } else if GetFocus() == window {
                SetFocus(self.edit);
            }
            ShowWindow(window, if area.is_some() { SW_SHOWNA } else { SW_HIDE });
        }
    }

    /// Looks for the disks and network folders again, which may have arrived or left.
    pub fn reread_roots(&self) {
        if self.tree.window().is_some() {
            self.tree.read(self.window, || {
                Arrival::Roots(branches::roots(
                    &network::load(SETTINGS).unwrap_or_default(),
                ))
            });
        }
    }

    /// Puts in the tree what the reads brought.
    pub fn grown(&self) {
        let tree = &self.tree;
        let arrivals = std::mem::take(&mut *tree.arrivals.lock().unwrap());
        if tree.window().is_none() {
            return;
        }
        for arrival in arrivals {
            match arrival {
                Arrival::Roots(all) => tree.put_roots(all),
                Arrival::Level(number, all, left) => {
                    let mut reading = tree.reading.borrow_mut();
                    // A row that left the tree during the read is no longer in the waiting list.
                    let at = reading.iter().position(|(_, this)| *this == number);
                    let item = at.map(|at| reading.swap_remove(at).0);
                    drop(reading);
                    if let Some(item) = item {
                        tree.put_level(item, &all, left);
                    }
                }
            }
        }
        if tree.is_going.get() {
            self.reveal();
        }
    }

    /// Takes the tree to the folder the field says now.
    pub fn follow_tree(&self) {
        let tree = &self.tree;
        if tree.window().is_none() {
            return;
        }
        // With the whole field being a regular expression, a path there is only a piece of it.
        let is_regex = self.manners.get().has(Manner::Regex);
        let goal = within::folder(&self.asked.borrow()).filter(|_| !is_regex);
        let is_same = within::is_same(goal.as_deref(), tree.goal.borrow().as_deref());
        if !is_same || tree.is_going.get() {
            tree.goal.replace(goal);
            self.reveal();
        }
    }

    fn reveal(&self) {
        let tree = &self.tree;
        let goal = tree.goal.borrow().clone();
        let step = match &goal {
            None => Step::Here(tree.next(TVGN_ROOT, NONE).unwrap_or(NONE)),
            // The disks have not arrived yet.
            Some(_) if tree.roots.borrow().is_empty() => return tree.is_going.set(true),
            Some(goal) => tree.find(goal),
        };
        tree.is_going.set(matches!(step, Step::Open(_)));
        match step {
            Step::Here(item) => tree.select(item),
            // Selecting another folder would say that the search is limited to it.
            Step::Nowhere => tree.select(NONE),
            Step::Open(item) => tree.open(self.window, item),
        }
    }

    /// The user chose a folder: the old limit leaves the field and the new one goes in.
    fn pick_folder(&self, item: HTREEITEM) {
        let folder = self.tree.path(item);
        let now = within::held(&self.asked.borrow(), self.manners.get(), folder.as_deref());
        let (text, manners) = now;
        self.manners.set(manners);
        self.tree.goal.replace(folder);
        self.tree.is_going.set(false);
        self.tree.bring(item);
        self.rewrite(&text);
    }

    /// Removes from memory the level that was closed.
    pub fn folded(&self) {
        let tree = &self.tree;
        let item = tree.folded.replace(NONE);
        if item == NONE || tree.window().is_none() {
            return;
        }
        let is_open = tree.about(item).2.state & TVIS_EXPANDED != 0;
        if !is_open {
            tree.send(WM_SETREDRAW, 0, 0);
            while let Some(child) = tree.next(TVGN_CHILD, item) {
                tree.send(TVM_DELETEITEM, 0, child);
            }
            tree.set_opens(item, true);
            tree.send(WM_SETREDRAW, 1, 0);
        }
    }

    /// # Safety
    /// `l` must be the address that came in a WM_NOTIFY from the tree.
    pub unsafe fn tree_notice(&self, l: LPARAM) -> Option<LRESULT> {
        let tree = &self.tree;
        // SAFETY: the code of the notification says which the whole structure is.
        unsafe {
            let change = || &*(l as *const NMTREEVIEWW);
            match (*(l as *const NMHDR)).code {
                NM_CUSTOMDRAW => {
                    return Some(self.draw_branch(&*(l as *const NMTVCUSTOMDRAW)));
                }
                // With the row under the mouse lit, the control would also turn the arrow into a little hand.
                NM_SETCURSOR => {
                    SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_ARROW));
                    return Some(1);
                }
                TVN_ITEMEXPANDINGW => {
                    let (action, item) = (change().action, change().itemNew.hItem);
                    if action & TVE_COLLAPSE != 0 {
                        tree.folded.set(item);
                    } else if tree.next(TVGN_CHILD, item).is_none() {
                        tree.open(self.window, item);
                        return Some(1);
                    }
                }
                TVN_ITEMEXPANDEDW if change().action & TVE_COLLAPSE != 0 => {
                    // Removing rows from in here would change the control in the middle of its work.
                    PostMessageW(self.window, FOLDED, 0, 0);
                }
                TVN_DELETEITEMW => {
                    let gone = change().itemOld.hItem;
                    tree.reading.borrow_mut().retain(|(item, _)| *item != gone);
                }
                TVN_SELCHANGINGW => {
                    let is_rest = change().itemNew.lParam == Part::Rest as isize;
                    return Some((is_rest && change().itemNew.hItem != NONE) as LRESULT);
                }
                TVN_SELCHANGEDW => {
                    let is_hers = [TVC_BYMOUSE, TVC_BYKEYBOARD].contains(&change().action);
                    // Closing a level brings the selection from inside it to the row, and that is not choosing the row.
                    let item = change().itemNew.hItem;
                    if is_hers && item != NONE && item != tree.folded.get() {
                        self.pick_folder(item);
                    }
                }
                _ => return None,
            }
        }
        Some(0)
    }

    /// A click on the row that was already selected doesn't change the selection, but the search may be limited to somewhere else.
    fn click_branch(&self, l: LPARAM) {
        let tree = &self.tree;
        let mut hit = TVHITTESTINFO {
            pt: unpacked(l),
            ..Default::default()
        };
        tree.send(TVM_HITTEST, 0, (&raw mut hit) as isize);
        let is_row = hit.flags & (TVHT_ONITEM | TVHT_ONITEMRIGHT) != 0;
        if is_row && Some(hit.hItem) == tree.next(TVGN_CARET, NONE) {
            let path = tree.path(hit.hItem);
            if !within::is_same(path.as_deref(), tree.goal.borrow().as_deref()) {
                self.pick_folder(hit.hItem);
            }
        }
    }

    fn draw_branch(&self, draw: &NMTVCUSTOMDRAW) -> LRESULT {
        match draw.nmcd.dwDrawStage {
            CDDS_PREPAINT => return CDRF_NOTIFYITEMDRAW as LRESULT,
            CDDS_ITEMPREPAINT => {}
            _ => return CDRF_DODEFAULT as LRESULT,
        }
        let (tree, p, dc) = (&self.tree, self.palette.get(), draw.nmcd.hdc);
        let (item, row) = (draw.nmcd.dwItemSpec as HTREEITEM, draw.nmcd.rc);
        if row.bottom <= row.top {
            return CDRF_SKIPDEFAULT as LRESULT;
        }
        let (part, name, about) = tree.about(item);
        let is_chosen = tree.next(TVGN_CARET, NONE) == Some(item);
        let is_hot = draw.nmcd.uItemState & CDIS_HOT != 0 && part != Part::Rest;
        let (back, front, muted) = match (is_chosen, is_hot) {
            (true, _) => (p.chosen, p.on_chosen, p.muted_on_chosen),
            (false, true) => (p.hover, p.text, p.muted),
            (false, false) => (p.back, p.text, p.muted),
        };
        paint::fill(dc, &row, p.back);
        let body = RECT {
            left: self.scale(TIGHT),
            bottom: row.bottom - 1,
            ..row
        };
        let window = tree.window.get();
        // SAFETY: the call only queries.
        let has_focus = is_chosen && unsafe { GetFocus() } == window && paint::shows_focus(window);
        self.brush().body(dc, &body, back, has_focus, is_hot);
        if is_chosen {
            self.brush().bar(dc, &body);
        }
        // The name stays where the control thinks it is, or the tooltip for cut-off names would show up at the wrong time.
        let Some(place) = tree.name_area(item) else {
            return CDRF_SKIPDEFAULT as LRESULT;
        };
        let symbol_at = place.left - self.scale(SYMBOL + TIGHT);
        let side = |left: i32| RECT {
            left,
            right: left + self.scale(SYMBOL),
            ..body
        };
        if about.cChildren != 0 {
            let is_open = about.state & TVIS_EXPANDED != 0;
            let arrow = if is_open { DOWN } else { NEXT };
            self.with_font(dc, 3, || {
                paint::symbol(
                    dc,
                    &side(symbol_at - self.scale(SYMBOL + TIGHT)),
                    arrow,
                    muted,
                );
            });
        }
        if let Some(symbol) = part.symbol() {
            self.with_font(dc, 2, || {
                paint::symbol(dc, &side(symbol_at), symbol, muted);
            });
        }
        let area = RECT {
            left: place.left + self.scale(TIGHT),
            right: body.right - self.scale(SMALL),
            ..body
        };
        let ink = Ink {
            text: if part == Part::Rest { muted } else { front },
            ..Ink::default()
        };
        self.with_font(dc, 0, || {
            paint::text(dc, &area, &to_utf16(name.as_bytes()), &[], ink);
        });
        CDRF_SKIPDEFAULT as LRESULT
    }

    /// The arrows move through the folders, and the control takes care of them. The shortcuts work as in the rest of the window, except those that act on files: a Delete here would delete what is selected in the list.
    pub fn tree_key(&self, message: &MSG, pressed: HotKey) -> bool {
        if !pressed.ctrl && !pressed.alt {
            match pressed.key {
                VK_TAB => {
                    self.next_stop(message.hwnd, pressed.shift);
                    return true;
                }
                VK_RETURN | VK_ESCAPE => {
                    let to = if pressed.key == VK_RETURN {
                        self.list
                    } else {
                        self.edit
                    };
                    // SAFETY: the windows are ours.
                    unsafe { SetFocus(to) };
                    return true;
                }
                // The control would open and close levels with them, and the asterisk would read the whole disk. Here they are characters, which go to the field.
                VK_ADD | VK_SUBTRACT | VK_MULTIPLY => {
                    // SAFETY: the message is the one that has just arrived.
                    unsafe { TranslateMessage(message) };
                    return true;
                }
                _ => {}
            }
        }
        match self.command_of(pressed) {
            None => return false,
            Some(Command::Act(_)) => {}
            Some(command) => self.press(command),
        }
        true
    }

    /// Whether the pixel is on the edge that changes the width of the tree.
    pub fn is_on_tree_grip(&self, l: LPARAM) -> bool {
        self.tree_area().is_some_and(|area| {
            let grip = RECT {
                left: area.right - self.scale(SMALL),
                ..area
            };
            is_inside(&grip, l)
        })
    }

    pub fn start_tree_pull(&self, l: LPARAM) {
        if let Some(area) = self.tree_area() {
            self.tree.pull.set(Some(area.right - unpacked(l).x));
            // SAFETY: the window is ours, and the mouse is released along with the button.
            unsafe { SetCapture(self.window) };
        }
    }

    pub fn pull_tree(&self, l: LPARAM) {
        let Some(from) = self.tree.pull.get() else {
            return;
        };
        let POINT { x, .. } = unpacked(l);
        let [_, pane] = self.flanks();
        let room = client_area(self.window).right - pane;
        let wide = fit(
            x + from,
            room,
            self.scale(TREE_LEAST),
            self.scale(LIST_LEAST),
        );
        let dpi = self.dpi.get() as i32;
        let width = (wide * 96 + dpi / 2) / dpi;
        if self.tree.width.replace(width) != width {
            self.arrange();
        }
    }

    /// The mouse was released, by the user or by Windows.
    pub fn tree_pulled(&self) {
        if self.tree.pull.take().is_some() {
            let width = self.tree.width.get();
            let changed = (width != TREE_WIDE).then_some(width as u32);
            super::warn_if(prefs::keep(SETTINGS, WIDTH, changed).is_err());
        }
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    app: usize,
) -> LRESULT {
    // SAFETY: `app` is the address of an `App`, which only leaves memory after all of its windows.
    unsafe {
        let result = DefSubclassProc(window, message, w, l);
        let app = &*(app as *const App);
        match message {
            WM_NCPAINT => app.cover_corner(window),
            WM_LBUTTONDOWN => app.click_branch(l),
            _ => {}
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real tree, in a window that never shows up.
    fn paper(check: impl FnOnce(&Tree)) {
        // SAFETY: the window is created and destroyed here.
        unsafe {
            let controls = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_TREEVIEW_CLASSES,
            };
            InitCommonControlsEx(&controls);
            let none = std::ptr::null_mut();
            let size = [0, 0, 300, 400];
            let window = CreateWindowExW(
                0,
                WC_TREEVIEWW,
                std::ptr::null(),
                STYLE,
                size[0],
                size[1],
                size[2],
                size[3],
                none,
                none,
                none,
                std::ptr::null(),
            );
            assert!(!window.is_null());
            let tree = Tree::default();
            tree.window.set(window);
            check(&tree);
            DestroyWindow(window);
        }
    }

    fn root(path: &str) -> Root {
        Root {
            path: path.to_owned(),
            label: format!("Disco {path}"),
            is_far: path.starts_with(r"\\"),
        }
    }

    fn branch(name: &str, opens: bool) -> Branch {
        Branch {
            name: name.to_owned(),
            opens,
        }
    }

    fn here(tree: &Tree, goal: &str) -> Option<HTREEITEM> {
        match tree.find(goal) {
            Step::Here(item) => Some(item),
            _ => None,
        }
    }

    #[test]
    fn path_goes_up_the_rows_and_the_search_goes_down_it() {
        paper(|tree| {
            let all = tree.insert(TVI_ROOT, TVI_LAST, Part::Everything, "Tudo", false);
            tree.put_roots(vec![root(r"C:\"), root(r"\\nas\fotos\")]);
            assert_eq!(tree.path(all), None);
            let disk = here(tree, r"c:\").unwrap();
            assert_eq!(tree.path(disk).as_deref(), Some(r"C:\"));
            // The level has not been read yet.
            assert!(
                matches!(tree.find(r"C:\Meus arquivos\Fotos\"), Step::Open(item) if item == disk)
            );
            tree.put_level(
                disk,
                &[branch("Meus arquivos", true), branch("Vazia", false)],
                0,
            );
            let mine = here(tree, r"c:\MEUS arquivos\").unwrap();
            assert_eq!(tree.path(mine).as_deref(), Some(r"C:\Meus arquivos\"));
            assert!(
                matches!(tree.find(r"C:\Meus arquivos\Fotos\"), Step::Open(item) if item == mine)
            );
            tree.put_level(mine, &[branch("Fotos", false)], 0);
            let photos = here(tree, r"C:\Meus arquivos\Fotos\").unwrap();
            assert_eq!(
                tree.path(photos).as_deref(),
                Some(r"C:\Meus arquivos\Fotos\")
            );
            let far = here(tree, r"\\NAS\fotos\").unwrap();
            assert_eq!(tree.path(far).as_deref(), Some(r"\\nas\fotos\"));
            for goal in [r"C:\Vazia\a\", r"C:\Outra\", r"D:\", r"\\nas\outra\"] {
                assert!(matches!(tree.find(goal), Step::Nowhere), "{goal}");
            }
        });
    }

    #[test]
    fn arriving_disk_takes_its_place_and_open_ones_stay_open() {
        paper(|tree| {
            tree.insert(TVI_ROOT, TVI_LAST, Part::Everything, "Tudo", false);
            tree.put_roots(vec![root(r"C:\"), root(r"F:\")]);
            let disk = here(tree, r"C:\").unwrap();
            tree.put_level(disk, &[branch("Fotos", false)], 0);
            tree.put_roots(vec![root(r"C:\"), root(r"D:\"), root(r"\\nas\fotos\")]);
            assert_eq!(here(tree, r"C:\"), Some(disk));
            assert!(here(tree, r"C:\Fotos\").is_some());
            let first = tree.next(TVGN_ROOT, NONE);
            let rows = std::iter::successors(first, |item| tree.next(TVGN_NEXT, *item));
            let rows: Vec<(Part, String)> = rows
                .map(|item| (tree.about(item).0, tree.about(item).1))
                .collect();
            let shown = [
                (Part::Everything, "Tudo".to_owned()),
                (Part::Disk, r"Disco C:\".to_owned()),
                (Part::Disk, r"Disco D:\".to_owned()),
                (Part::Far, r"Disco \\nas\fotos\".to_owned()),
            ];
            assert_eq!(rows, shown);
        });
    }

    #[test]
    fn level_too_big_says_how_many_folders_are_missing() {
        paper(|tree| {
            tree.put_roots(vec![root(r"C:\")]);
            let disk = here(tree, r"C:\").unwrap();
            tree.put_level(disk, &[branch("Fotos", true)], 1200);
            let rows: Vec<Part> = tree.children(disk).map(|item| tree.about(item).0).collect();
            assert_eq!(rows, [Part::Folder, Part::Rest]);
            let last = tree.children(disk).last().unwrap();
            let line = tree.about(last).1;
            assert!(line.contains("200") && !line.contains('*'), "{line}");
            // A level that turned out empty loses the arrow.
            let photos = here(tree, r"C:\Fotos\").unwrap();
            tree.put_level(photos, &[], 0);
            assert_eq!(tree.about(photos).2.cChildren, 0);
        });
    }

    #[test]
    fn tree_symbols_exist_in_both_windows_fonts() {
        let signs: Vec<u16> = Part::ALL.into_iter().filter_map(Part::symbol).collect();
        for name in SYMBOLS {
            let missing = missing(name, &[&signs[..], &[NEXT, DOWN]].concat());
            assert!(missing.is_empty(), "{name}: {missing:X?}");
        }
    }
}
