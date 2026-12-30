//! The selection of items in the list.
//!
//! The Windows control is what takes care of the mouse and the keyboard. Here are what is selected, in ranges of positions, and the change of those positions when the disk changes and the list is another. No row is kept besides the one selected alone: the whole items are asked from the service at the time of use.

use super::{App, PATIENCE, send};
use crate::actions::{Action, by_folder, outermost};
use crate::format::Local;
use snout::chosen::{Chosen, MAX_RANGES, Selection};
use snout::client::{Status, View};
use snout::panel::{Choice, Page, Panel};
use snout::protocol::Row;
use snout::text::{plain, text};
use std::ops::Range;
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// More items than this at once is no job for a search window, and their names would fill the memory.
const MOST: u32 = 50_000;
/// Up to how many programs and folders are opened without asking.
const OPEN_FREELY: usize = 15;
const REVEAL_FREELY: usize = 10;
/// Up to how many shortcuts go to the desktop without asking.
const LINK_FREELY: usize = 15;
/// How many names show in the question before deleting.
const NAMES: usize = 5;
/// How long to wait for the selected items.
const WAIT: Duration = Duration::from_secs(5);

/// Why what is selected cannot be used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trouble {
    TooMany,
    Gone,
}

/// A change in the selection, as the control tells it.
struct Change {
    range: Range<u32>,
    new: u32,
    old: u32,
}

/// # Safety
/// `l` must be the address that came in a WM_NOTIFY of the list.
unsafe fn told(list: HWND, l: LPARAM) -> Option<Change> {
    // SAFETY: the code of the notice says what the whole structure is.
    unsafe {
        match (*(l as *const NMHDR)).code {
            LVN_ITEMCHANGED => {
                let change = &*(l as *const NMLISTVIEW);
                let range = match u32::try_from(change.iItem) {
                    Ok(at) => at..at + 1,
                    // Minus one means all.
                    Err(_) => 0..count(list, LVM_GETITEMCOUNT),
                };
                Some(Change {
                    range,
                    new: change.uNewState,
                    old: change.uOldState,
                })
            }
            LVN_ODSTATECHANGED => {
                let change = &*(l as *const NMLVODSTATECHANGE);
                Some(Change {
                    range: change.iFrom.max(0) as u32..change.iTo.max(-1) as u32 + 1,
                    new: change.uNewState,
                    old: change.uOldState,
                })
            }
            _ => None,
        }
    }
}

fn count(list: HWND, message: u32) -> u32 {
    send(list, message, 0, 0).max(0) as u32
}

fn next(list: HWND, after: Option<u32>, what: u32) -> Option<u32> {
    let after = after.map_or(usize::MAX, |at| at as usize);
    u32::try_from(send(list, LVM_GETNEXTITEM, after, what as isize)).ok()
}

/// What is selected in the control. `known` is what its notices told, and it is only checked by the amount: asking item by item with the whole list selected would take long.
fn read(list: HWND, known: &Chosen) -> Selection {
    let (many, total) = (
        count(list, LVM_GETSELECTEDCOUNT),
        count(list, LVM_GETITEMCOUNT),
    );
    let items = if many == 0 {
        return Selection::default();
    } else if many == total {
        Chosen::from(0..total)
    } else if known.len() == many {
        known.clone()
    } else {
        let mut items = Chosen::default();
        let mut at = None;
        while let Some(found) = next(list, at, LVNI_SELECTED) {
            items.push(found);
            at = Some(found);
        }
        items
    };
    Selection {
        items,
        focus: next(list, None, LVNI_FOCUSED),
        anchor: u32::try_from(send(list, LVM_GETSELECTIONMARK, 0, 0)).ok(),
    }
}

fn set_state(list: HWND, at: usize, state: u32, mask: u32) {
    let item = LVITEMW {
        state,
        stateMask: mask,
        ..Default::default()
    };
    send(list, LVM_SETITEMSTATE, at, (&raw const item) as isize);
}

/// Leaves the `wanted` selection in the control, touching only what differs from `now`.
fn mark(list: HWND, now: &Chosen, wanted: &Selection) {
    let total = count(list, LVM_GETITEMCOUNT);
    let mut now = now.clone();
    now.set(total..u32::MAX, false);
    let each = |items: &Chosen, state| {
        for at in items.ranges().iter().flat_map(|r| r.clone()) {
            set_state(list, at as usize, state, LVIS_SELECTED);
        }
    };
    let from_nothing = || {
        // Position -1 applies to all items.
        set_state(list, usize::MAX, 0, LVIS_SELECTED);
        each(&wanted.items, LVIS_SELECTED);
    };
    let (off, on) = (now.without(&wanted.items), wanted.items.without(&now));
    let missing = Chosen::from(0..total).without(&wanted.items);
    if missing.len() < on.len() {
        // Inverting with one item selected leaves almost all of them, and marking them one by one would freeze the window.
        set_state(list, usize::MAX, LVIS_SELECTED, LVIS_SELECTED);
        each(&missing, 0);
    } else if off == now {
        from_nothing();
    } else {
        each(&off, 0);
        each(&on, LVIS_SELECTED);
    }
    if count(list, LVM_GETSELECTEDCOUNT) != wanted.items.len() {
        from_nothing();
    }
    let first = wanted.items.ranges().first().map(|r| r.start);
    let focus = wanted.focus.or(first);
    match focus {
        Some(at) => set_state(list, at as usize, LVIS_FOCUSED, LVIS_FOCUSED),
        None => set_state(list, usize::MAX, 0, LVIS_FOCUSED),
    }
    let anchor = wanted.anchor.or(focus).map_or(-1, |at| at as isize);
    send(list, LVM_SETSELECTIONMARK, 0, anchor);
}

/// What to ask before touching a lot of things at once: title, explanation and button.
fn doubt(action: Action, rows: &[Row]) -> Option<(String, String, String)> {
    let (t, local) = (text(), Local::current());
    let title = |title: &str, many: usize| title.replace('*', &local.count(many as u64));
    match action {
        Action::Open if rows.len() > OPEN_FREELY => Some((
            title(t.open_many, rows.len()),
            t.open_many_body.to_owned(),
            plain(t.open),
        )),
        Action::Reveal => {
            let folders = by_folder(rows).len();
            (folders > REVEAL_FREELY).then(|| {
                let body = t.reveal_many_body.to_owned();
                (title(t.reveal_many, folders), body, plain(t.open))
            })
        }
        Action::Link if rows.len() > LINK_FREELY => Some((
            title(t.link_many, rows.len()),
            t.link_many_body.to_owned(),
            t.link_go.to_owned(),
        )),
        // A single one goes straight through, as in Explorer. With several, some of them may not even be on screen.
        Action::Delete if rows.len() > 1 => {
            let mut names: Vec<String> = rows.iter().take(NAMES).map(short_name).collect();
            if rows.len() > NAMES {
                names.push(title(t.and_more, rows.len() - NAMES));
            }
            let space = outermost(rows).iter().map(|r| r.size).sum();
            let body = t
                .delete_many_body
                .replace('*', &local.size(space))
                .replace('#', &names.join("\n"));
            Some((title(t.delete_many, rows.len()), body, plain(t.delete)))
        }
        _ => None,
    }
}

fn short_name(row: &Row) -> String {
    const LONG: usize = 48;
    let name = String::from_utf8_lossy(&row.name);
    if name.chars().count() <= LONG {
        return name.into_owned();
    }
    let start: String = name.chars().take(LONG - 1).collect();
    format!("{start}…")
}

impl App {
    /// A notice from the list about what is selected.
    ///
    /// # Safety
    /// `l` must be the address that came in a WM_NOTIFY of the list.
    pub unsafe fn choice_changed(&self, l: LPARAM) {
        if self.applying.get() {
            return;
        }
        // SAFETY: the guarantee comes from the caller.
        let Some(change) = (unsafe { told(self.list, l) }) else {
            return;
        };
        let changed = change.new ^ change.old;
        if changed & LVIS_SELECTED != 0 {
            let is_on = change.new & LVIS_SELECTED != 0;
            self.selection.borrow_mut().items.set(change.range, is_on);
        }
        // A click with Shift arrives in several notices, and the service only needs to know the result.
        if changed & (LVIS_SELECTED | LVIS_FOCUSED) != 0 && !self.unsettled.replace(true) {
            // SAFETY: the window is ours.
            unsafe { PostMessageW(self.window, super::SETTLE, 0, 0) };
        }
    }

    /// Closes the count of what the user has just selected and tells the service.
    pub fn settle(&self) {
        if !self.unsettled.replace(false) {
            return;
        }
        self.renamed.set(false);
        self.stop_saying();
        let selection = read(self.list, &self.selection.borrow().items);
        if selection.items.ranges().len() > MAX_RANGES {
            super::warn_if(true);
            return self.select(None);
        }
        self.only.replace(self.only_in(&selection));
        self.follow_pane();
        let view = self.view.borrow().clone();
        self.selection.replace(selection.clone());
        if !selection.items.is_empty() {
            self.picked.set(true);
        } else if self.revision.get() == 0 {
            return;
        }
        self.revision
            .set(self.client.choose(view.serial, view.list, selection));
    }

    /// The selected item, if there is only one, even if it is far from the piece of the list the screen shows.
    fn only_in(&self, selection: &Selection) -> Option<(u32, Row)> {
        let at = selection.items.only()?;
        if self.view.borrow().row(at).is_none() {
            self.need(at as i32, at as i32);
        }
        Some((at, self.view.borrow().row(at)?.clone()))
    }

    fn mark(&self, wanted: &Selection) {
        self.applying.set(true);
        mark(self.list, &self.selection.borrow().items, wanted);
        self.applying.set(false);
        self.selection.replace(wanted.clone());
    }

    /// Selects one item, or none.
    pub fn select(&self, at: Option<u32>) {
        self.mark(&Selection {
            items: at.map_or(Chosen::default(), |at| Chosen::from(at..at + 1)),
            focus: at,
            anchor: at,
        });
        self.unsettled.set(true);
        self.settle();
    }

    /// Puts back a selection that still applies to this list.
    pub fn choose(&self, wanted: &Selection) {
        self.mark(wanted);
        self.unsettled.set(true);
        self.settle();
    }

    pub fn select_all(&self) {
        self.reselect(|all, _| all);
    }

    pub fn invert_choice(&self) {
        self.reselect(|all, now| all.without(now));
    }

    /// Replaces the selection with the one `pick` takes from the whole list and from what is selected now.
    fn reselect(&self, pick: impl FnOnce(Chosen, &Chosen) -> Chosen) {
        self.settle();
        let total = self.view.borrow().total;
        // With a search on its way, what is on screen still belongs to the previous one.
        if total == 0 || self.view.borrow().serial != self.serial.get() {
            return;
        }
        let items = pick(Chosen::from(0..total), &self.selection.borrow().items);
        let focus = next(self.list, None, LVNI_FOCUSED).or(Some(0));
        self.mark(&Selection {
            items,
            focus,
            anchor: focus,
        });
        self.unsettled.set(true);
        self.settle();
    }

    /// Another search starts with nothing selected.
    pub fn forget_choice(&self) {
        self.mark(&Selection::default());
        self.only.replace(None);
        self.revision.set(0);
        self.unsettled.set(false);
        self.picked.set(false);
    }

    /// Whether the new list arrived before the service knew about the last selection. Switching now would lose what the user marked, and the right answer is already on its way.
    pub fn is_early(&self, view: &View) -> bool {
        view.status == Status::Ready
            && view.list != self.view.borrow().list
            && view.revision != self.revision.get()
            && !self.selection.borrow().items.is_empty()
    }

    /// The list is another one: puts the selection in the new positions.
    pub fn follow_choice(&self, view: &View) {
        let is_ready = view.status == Status::Ready;
        let is_told = is_ready && view.revision == self.revision.get();
        let wanted = if is_told {
            view.selection.clone()
        } else {
            Selection::default()
        };
        if is_ready && wanted.items.is_empty() {
            // The service restarted, or the file was replaced by another with the same name, as an editor does when saving.
            let lost = self.only.borrow().clone();
            if let Some(now) = lost.and_then(|(at, row)| view.find(at, &row)) {
                return self.select(Some(now));
            }
        }
        self.mark(&wanted);
        if is_ready {
            let only = self.only_in(&wanted);
            let old = self.only.replace(only.clone());
            if let (Some((_, old)), Some((at, now))) = (old, only)
                && self.renamed.get()
                && old.name != now.name
            {
                // In name order, the new name may have taken the item far from the screen.
                self.renamed.set(false);
                send(self.list, LVM_ENSUREVISIBLE, at as usize, 0);
            }
            self.client.moved(view.list, wanted);
        }
    }

    /// The selected items, whole. The ones that vanished from the disk are left out.
    pub fn chosen_rows(&self) -> Result<Vec<Row>, Trouble> {
        let items = self.selection.borrow().items.clone();
        if let Some((at, row)) = &*self.only.borrow()
            && items.only() == Some(*at)
        {
            return Ok(vec![row.clone()]);
        }
        if items.len() > MOST {
            return Err(Trouble::TooMany);
        }
        let list = self.view.borrow().list;
        // The answer almost always comes before there is time to see the cursor change.
        if let Some(rows) = self.client.take(list, &items, PATIENCE) {
            return if rows.is_empty() {
                Err(Trouble::Gone)
            } else {
                Ok(rows)
            };
        }
        // SAFETY: the calls only change the cursor.
        let rows = unsafe {
            let arrow = SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_WAIT));
            let rows = self.client.take(list, &items, WAIT);
            SetCursor(arrow);
            rows
        };
        rows.filter(|r| !r.is_empty()).ok_or(Trouble::Gone)
    }

    pub fn explain(&self, trouble: Trouble) {
        match trouble {
            Trouble::Gone => super::warn_if(true),
            Trouble::TooMany => {
                let most = Local::current().count(MOST as u64);
                self.tell(text().too_many, &text().too_many_body.replace('*', &most));
            }
        }
    }

    /// Asks first, if it is a lot. Returns whether to go on.
    pub fn is_sure(&self, action: Action, rows: &[Row]) -> bool {
        let Some((title, body, go)) = doubt(action, rows) else {
            return true;
        };
        let page = Page {
            title: &title,
            body: &body,
            primary: &go,
            secondary: text().cancel,
        };
        let panel = Panel::open_over(self.window);
        panel.is_ok_and(|panel| panel.ask(&page) == Choice::Primary)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::RefCell;
    use windows_sys::Win32::Foundation::{LRESULT, WPARAM};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::core::w;

    const TOTAL: u32 = 60;

    thread_local! {
        static TOLD: RefCell<Chosen> = RefCell::default();
    }

    unsafe extern "system" fn parent(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: the notices come from the list created by the test.
        unsafe {
            if message == WM_NOTIFY
                && let Some(change) = told((*(l as *const NMHDR)).hwndFrom, l)
                && (change.new ^ change.old) & LVIS_SELECTED != 0
            {
                let is_on = change.new & LVIS_SELECTED != 0;
                TOLD.with_borrow_mut(|items| items.set(change.range, is_on));
            }
            DefWindowProcW(window, message, w, l)
        }
    }

    /// A real list, in a window no one sees.
    pub fn list() -> HWND {
        // SAFETY: ordinary calls of the Windows interface, all on the test's thread.
        unsafe {
            let controls = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_LISTVIEW_CLASSES,
            };
            InitCommonControlsEx(&controls);
            let class = WNDCLASSW {
                lpfnWndProc: Some(parent),
                lpszClassName: w!("SnoutTesteDaEscolha"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let none = std::ptr::null_mut();
            let make = |class, style, over| {
                let (wide, tall) = (400, 300);
                let name = std::ptr::null();
                let instance = std::ptr::null_mut();
                CreateWindowExW(
                    0,
                    class,
                    name,
                    style,
                    0,
                    0,
                    wide,
                    tall,
                    over,
                    none,
                    instance,
                    std::ptr::null(),
                )
            };
            let over = make(class.lpszClassName, WS_OVERLAPPED, none);
            let style = WS_CHILD | WS_VISIBLE | LVS_REPORT | LVS_OWNERDATA | LVS_SHOWSELALWAYS;
            let list = make(WC_LISTVIEWW, style, over);
            assert!(!list.is_null());
            let full = LVS_EX_FULLROWSELECT as usize;
            send(list, LVM_SETEXTENDEDLISTVIEWSTYLE, full, full as isize);
            let column = LVCOLUMNW {
                mask: LVCF_WIDTH,
                cx: 300,
                ..Default::default()
            };
            send(list, LVM_INSERTCOLUMNW, 0, (&raw const column) as isize);
            send(list, LVM_SETITEMCOUNT, TOTAL as usize, 0);
            list
        }
    }

    pub fn shown(list: HWND) -> Vec<u32> {
        let is_on = |at: &u32| {
            send(list, LVM_GETITEMSTATE, *at as usize, LVIS_SELECTED as isize) as u32
                & LVIS_SELECTED
                != 0
        };
        (0..count(list, LVM_GETITEMCOUNT)).filter(is_on).collect()
    }

    fn flat(items: &Chosen) -> Vec<u32> {
        items.ranges().iter().flat_map(|r| r.clone()).collect()
    }

    fn dice(mut seed: u64) -> impl FnMut(u32) -> u32 {
        move |limit| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            ((seed >> 33) % limit as u64) as u32
        }
    }

    pub fn hold(ctrl: bool, shift: bool) {
        let mut keys = [0; 256];
        for (key, is_held) in [(VK_CONTROL, ctrl), (VK_SHIFT, shift)] {
            keys[key as usize] = if is_held { 0x80 } else { 0 };
        }
        // SAFETY: the table has the 256 slots, and only applies to the test's thread.
        unsafe { SetKeyboardState(keys.as_ptr()) };
    }

    /// Everything depends on the control's notices telling the whole story, so here it is used with real keys and clicks.
    #[test]
    fn list_notices_say_what_is_selected() {
        use_at_random(list());
    }

    #[test]
    fn grid_notices_say_what_is_selected() {
        let list = list();
        send(list, LVM_SETVIEW, LV_VIEW_ICON as usize, 0);
        // SAFETY: the list keeps the image until the end of the test.
        let blank = unsafe { ImageList_Create(60, 60, ILC_COLOR, 1, 0) };
        send(list, LVM_SETIMAGELIST, LVSIL_NORMAL as usize, blank);
        send(list, LVM_SETICONSPACING, 0, 90 << 16 | 76);
        use_at_random(list);
    }

    fn use_at_random(list: HWND) {
        let mut random = dice(5);
        let mut most = 0;
        for turn in 0..4000 {
            let (ctrl, shift) = (random(2) == 0, random(2) == 0);
            hold(ctrl, shift);
            let what = random(7);
            match what {
                0..4 => {
                    let keys = [
                        VK_DOWN, VK_UP, VK_NEXT, VK_PRIOR, VK_HOME, VK_END, VK_SPACE, VK_LEFT,
                        VK_RIGHT,
                    ];
                    let key = keys[random(9) as usize];
                    send(list, WM_KEYDOWN, key as usize, 0);
                }
                4..6 => {
                    let place = (30 + random(240) as isize) << 16 | (20 + random(300) as isize);
                    let held = if ctrl { 8 } else { 0 } | if shift { 4 } else { 0 };
                    // The control waits for the button to come up before returning the call.
                    // SAFETY: the window belongs to the test.
                    unsafe { PostMessageW(list, WM_LBUTTONUP, held, place) };
                    send(list, WM_LBUTTONDOWN, held | 1, place);
                }
                _ => set_state(list, usize::MAX, random(2) * LVIS_SELECTED, LVIS_SELECTED),
            }
            // SAFETY: the message is only filled in and used here.
            unsafe {
                let mut message = MSG::default();
                while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&message);
                }
            }
            let context = format!("step {turn}, kind {what}, ctrl {ctrl}, shift {shift}");
            let real = shown(list);
            most = most.max(if real.len() < TOTAL as usize {
                real.len()
            } else {
                0
            });
            TOLD.with_borrow(|told| assert_eq!(flat(told), real, "{context}"));
            assert_eq!(
                flat(&read(list, &Chosen::default()).items),
                real,
                "{context}"
            );
        }
        assert!(most > 10, "the test only got to select {most} items");
        hold(false, false);
    }

    #[test]
    fn selection_reaches_the_control_as_requested() {
        let list = list();
        let mut random = dice(9);
        let mut now = Chosen::default();
        for _ in 0..300 {
            let total = 1 + random(TOTAL);
            send(list, LVM_SETITEMCOUNT, total as usize, 0);
            let mut items = Chosen::default();
            for _ in 0..random(5) {
                let start = random(total);
                items.set(start..(start + random(20)).min(total), true);
            }
            if random(3) == 0 {
                items = Chosen::from(0..total).without(&items);
            }
            let wanted = Selection {
                focus: (!items.is_empty()).then(|| random(total)),
                anchor: (!items.is_empty()).then(|| random(total)),
                items,
            };
            mark(list, &now, &wanted);
            assert_eq!(shown(list), flat(&wanted.items));
            assert_eq!(read(list, &wanted.items), wanted);
            now = wanted.items;
        }
    }

    fn file(folder: &str, name: &str, size: u64) -> Row {
        Row {
            name: name.into(),
            folder: folder.into(),
            size,
            ..Default::default()
        }
    }

    #[test]
    fn only_asks_when_it_is_a_lot() {
        let few: Vec<Row> = (0..3)
            .map(|i| file(r"C:\a", &format!("{i}.txt"), 512))
            .collect();
        let many: Vec<Row> = (0..16).map(|i| file(&format!(r"C:\{i}"), "x", 1)).collect();
        assert_eq!(doubt(Action::Open, &few), None);
        assert_eq!(doubt(Action::Reveal, &few), None);
        assert_eq!(doubt(Action::Copy, &many), None);
        // Whoever deletes for good already hears Explorer's question.
        assert_eq!(doubt(Action::Erase, &many), None);
        assert_eq!(doubt(Action::Delete, &few[..1]), None);
        assert!(doubt(Action::Open, &many).unwrap().0.contains("16"));
        assert!(doubt(Action::Reveal, &many).unwrap().0.contains("16"));
        assert_eq!(doubt(Action::Link, &many[..15]), None);
        assert!(doubt(Action::Link, &many).unwrap().0.contains("16"));

        let (title, body, _) = doubt(Action::Delete, &few).unwrap();
        assert!(title.contains('3'), "{title}");
        assert!(body.contains("0.txt\n1.txt\n2.txt"), "{body}");
        assert!(body.contains(&Local::current().size(1536)), "{body}");
        let (_, body, _) = doubt(Action::Delete, &many).unwrap();
        assert!(body.contains(&text().and_more.replace('*', "11")), "{body}");
        assert!(!body.contains(['*', '#']), "{body}");
    }

    #[test]
    fn long_name_is_cut_in_the_question() {
        assert_eq!(short_name(&file("", "ação.txt", 0)), "ação.txt");
        let long = short_name(&file("", &"é".repeat(100), 0));
        assert_eq!(long.chars().count(), 48);
        assert!(long.ends_with('…'));
    }
}
