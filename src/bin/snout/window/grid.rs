//! The thumbnail grid.
//!
//! It is the same list, in another mode of the Windows control, so the keyboard, the selection, the scrolling and the screen readers still work. The control thinks each item is an empty image the size of the cell, and the drawing on top is ours.

use super::{App, LISTED, client_area, in_units, repaint, send};
use crate::cells::{BETWEEN, Cells, INSIDE, Look, Sides};
use crate::explorer;
use crate::format::Local;
use crate::icons;
use crate::image::Image;
use snout::design::{BAR, MARGIN, TIP};
use snout::fold::to_utf16;
use snout::kind::extension;
use snout::paint::{self, Ink};
use snout::protocol::Row;
use std::collections::HashMap;
use std::ops::Range;
use windows_sys::Win32::Foundation::{HWND, LRESULT, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// New thumbnails arrived.
pub const PICTURED: u32 = WM_APP + 4;

/// What the control adds to the image, besides one line of text, to give the height of an item.
const EXTRA: i32 = 7;
/// How many type icons are kept.
const ICONS: usize = 64;

/// The height of the empty image that makes the area of an item in the control equal to that of the drawing. Without it the areas overlap, and Shift with the arrows takes one row too many.
fn blank(cells: &Cells) -> i32 {
    cells.body - cells.line - EXTRA
}

/// The large icons, one per type. They only live while the grid is open.
#[derive(Default)]
pub struct Icons(HashMap<Vec<u8>, Option<Image>>);

impl Icons {
    fn get(&mut self, row: &Row, side: i32) -> Option<&Image> {
        let key = if row.is_dir {
            b"\\".to_vec()
        } else {
            extension(&row.name).to_ascii_lowercase()
        };
        if self.0.len() >= ICONS && !self.0.contains_key(&key) {
            self.0.clear();
        }
        let icon = |key: &Vec<u8>| icons::of_type(key, row.is_dir, side);
        self.0.entry(key).or_insert_with_key(icon).as_ref()
    }
}
/// What the tooltip tells about an item: in the grid only the name shows, and sometimes cut off.
fn tip(row: &Row) -> Vec<u16> {
    let local = Local::current();
    let mut out = to_utf16(&row.name);
    if !row.folder.is_empty() {
        out.push(b'\n' as u16);
        out.extend(to_utf16(&row.folder));
    }
    let about = [local.size(row.size), local.date(row.modified)];
    let about: Vec<&str> = about
        .iter()
        .map(String::as_str)
        .filter(|a| !a.is_empty())
        .collect();
    out.extend(format!("\n{}", about.join(" · ")).encode_utf16());
    out
}

impl App {
    pub fn set_look(&self, look: Look) {
        if self.look.get() == look {
            return;
        }
        if !self.look.get().is_grid() {
            self.keep_widths();
        }
        let first = self.first_shown();
        self.look.set(look);
        self.drop_pictures();
        self.apply_look();
        self.scroll_to(first);
        if let Some(at) = self.current() {
            send(self.list, LVM_ENSUREVISIBLE, at as usize, 0);
        }
        repaint(self.list);
    }

    /// Puts the control in the current mode. It also serves for starting out in the grid.
    pub fn apply_look(&self) {
        let is_grid = self.look.get().is_grid();
        let view = if is_grid {
            LV_VIEW_ICON
        } else {
            LV_VIEW_DETAILS
        };
        send(self.list, LVM_SETVIEW, view as usize, 0);
        let tips = LVS_EX_INFOTIP;
        let set = if is_grid { tips as isize } else { 0 };
        send(self.list, LVM_SETEXTENDEDLISTVIEWSTYLE, tips as usize, set);
        // Only with a maximum width does the tooltip accept more than one line. In details it sits on top of the name, and wrapping it would move it out of place.
        let wide = if is_grid {
            self.scale(TIP) as isize
        } else {
            -1
        };
        let tips = send(self.list, LVM_GETTOOLTIPS, 0, 0) as HWND;
        send(tips, TTM_SETMAXTIPWIDTH, 0, wide);
        self.lay_out();
        if !is_grid {
            self.insert_columns();
            self.fit_columns();
        }
    }

    /// Sets the measures of the grid for the current width and scale.
    pub fn lay_out(&self) {
        let look = self.look.get();
        if !look.is_grid() {
            return;
        }
        // SAFETY: the calls only query the window and the system.
        let bar = unsafe {
            if GetWindowLongW(self.list, GWL_STYLE) as u32 & WS_VSCROLL != 0 {
                0
            } else {
                GetSystemMetricsForDpi(SM_CXVSCROLL, self.dpi.get())
            }
        };
        let mut line = 0;
        self.with_dc(self.list, |dc| {
            self.with_font(dc, LISTED, || line = paint::height(dc));
        });
        let room = client_area(self.list).right - bar;
        let cells = Cells::new(self.sides(), room, line, |n| self.scale(n));
        if self.cells.get() == cells {
            return;
        }
        let first = self.first_shown();
        self.cells.set(cells);
        // SAFETY: the old image is only deleted after being replaced.
        unsafe {
            // A single color, because it is never drawn.
            let blank = ImageList_Create(cells.picture, blank(&cells), ILC_COLOR, 1, 0);
            let kind = LVSIL_NORMAL as usize;
            send(self.list, LVM_SETIMAGELIST, kind, blank);
            let old = self.blank.replace(blank);
            if old != 0 {
                ImageList_Destroy(old);
            }
        }
        let step = (cells.tall as isize) << 16 | cells.wide as isize;
        send(self.list, LVM_SETICONSPACING, 0, step);
        self.scroll_to(first);
        repaint(self.list);
    }

    fn sides(&self) -> Sides {
        let sides = self.look.get().sides();
        Sides {
            picture: self.scale(sides.picture),
            icon: self.scale(sides.icon),
        }
    }

    /// How far the grid is scrolled.
    fn top(&self) -> i32 {
        let mut origin = POINT::default();
        send(self.list, LVM_GETORIGIN, 0, (&raw mut origin) as isize);
        origin.y
    }

    fn visible(&self) -> Range<u32> {
        let tall = client_area(self.list).bottom;
        let total = self.view.borrow().total;
        self.cells.get().visible(self.top(), tall, total)
    }

    /// The first item on screen, so that it stays on it when the size or the mode changes.
    pub fn first_shown(&self) -> u32 {
        if !self.look.get().is_grid() {
            return send(self.list, LVM_GETTOPINDEX, 0, 0).max(0) as u32;
        }
        // Before the first measure there is no row at all.
        if self.cells.get().tall == 0 {
            return 0;
        }
        self.visible().start
    }

    pub fn scroll_to(&self, at: u32) {
        let by = if self.look.get().is_grid() {
            let cells = self.cells.get();
            let row = (at / cells.columns.max(1)) as i32;
            row.saturating_mul(cells.tall) - self.top()
        } else {
            let mut area = RECT {
                left: LVIR_BOUNDS as i32,
                ..Default::default()
            };
            send(self.list, LVM_GETITEMRECT, 0, (&raw mut area) as isize);
            let top = send(self.list, LVM_GETTOPINDEX, 0, 0) as i32;
            (at as i32 - top).saturating_mul(area.bottom - area.top)
        };
        if by != 0 {
            send(self.list, LVM_SCROLL, 0, by as isize);
        }
    }

    /// Lets go of the thumbnails, the large icons and the threads that fetch them.
    pub fn drop_pictures(&self) {
        self.icons_large.take();
        self.cells.set(Cells::default());
        if self.thumbs.replace(None).is_some() {
            snout::memory::give_back();
        }
    }

    /// Asks for the thumbnails of what is on screen.
    pub fn want_pictures(&self) {
        let shown = self.visible();
        let mut thumbs = self.thumbs.borrow_mut();
        let thumbs = thumbs.get_or_insert_with(|| {
            let target = self.window as isize;
            explorer::start(self.sides(), move || {
                // SAFETY: if the window has already closed, the message just does not arrive.
                unsafe { PostMessageW(target as HWND, PICTURED, 0, 0) };
            })
        });
        let view = self.view.borrow();
        thumbs.show(shown.filter_map(|at| view.row(at)));
    }

    pub fn pictured(&self) {
        let has_new = self
            .thumbs
            .borrow_mut()
            .as_mut()
            .is_some_and(|t| t.collect());
        if has_new {
            repaint(self.list);
        }
    }

    /// Where the name sits inside the cell.
    pub fn name_area(&self, cell: &RECT) -> RECT {
        let (cells, inside) = (self.cells.get(), self.scale(INSIDE));
        let top = cell.top + inside * 2 + cells.picture;
        RECT {
            left: cell.left + self.scale(BETWEEN) + inside / 2,
            top,
            right: cell.right - self.scale(BETWEEN) - inside / 2,
            bottom: top + cells.line * 2,
        }
    }

    pub fn draw_cell(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        match draw.dwDrawStage {
            CDDS_PREPAINT => return (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as LRESULT,
            CDDS_POSTPAINT => {
                if self.view.borrow().total == 0 {
                    self.draw_rest(draw.hdc);
                }
                self.want_pictures();
                return 0;
            }
            CDDS_ITEMPREPAINT => {}
            _ => return CDRF_DODEFAULT as LRESULT,
        }
        let (dc, at) = (draw.hdc, draw.dwItemSpec);
        let mut cell = RECT {
            left: LVIR_BOUNDS as i32,
            ..Default::default()
        };
        send(self.list, LVM_GETITEMRECT, at, (&raw mut cell) as isize);
        let p = self.palette.get();
        let mask = LVIS_SELECTED | LVIS_FOCUSED;
        let state = send(self.list, LVM_GETITEMSTATE, at, mask as isize) as u32;
        let is_chosen = state & LVIS_SELECTED != 0;
        let is_hot = draw.uItemState & CDIS_HOT != 0;
        let (back, front) = if is_chosen {
            (p.chosen, p.on_chosen)
        } else if is_hot {
            (p.hover, p.text)
        } else {
            (p.back, p.text)
        };
        paint::fill(dc, &cell, p.back);
        let body = RECT {
            left: cell.left + self.scale(BETWEEN),
            right: cell.right - self.scale(BETWEEN),
            ..cell
        };
        // SAFETY: the call only queries.
        let has_focus = state & LVIS_FOCUSED != 0
            && unsafe { GetFocus() } == self.list
            && self.selection.borrow().items.only() != Some(at as u32);
        self.brush().body(dc, &body, back, has_focus, is_hot);
        // In high contrast the mark would be the color of the cell and would cover the outline.
        if is_chosen && !p.is_system {
            let aside = (body.right - body.left) / 3;
            let bar = RECT {
                left: body.left + aside,
                right: body.right - aside,
                top: body.bottom - self.scale(BAR),
                ..body
            };
            paint::fill(dc, &bar, p.accent);
        }
        if self.view.borrow().row(at as u32).is_none() {
            self.need(at as i32, at as i32);
        }
        let view = self.view.borrow();
        let Some(row) = view.row(at as u32) else {
            self.has_blank.set(true);
            return CDRF_SKIPDEFAULT as LRESULT;
        };
        let top = cell.top + self.scale(INSIDE);
        let place = RECT {
            top,
            bottom: top + self.cells.get().picture,
            ..body
        };
        self.draw_picture(dc, &place, row);
        let ink = Ink {
            text: front,
            back,
            mark: p.mark,
            on_mark: p.on_mark,
        };
        let [_, marks] = self.query.borrow().marks(&row.folder, &row.name);
        let (units, marks) = (to_utf16(&row.name), in_units(&row.name, &marks));
        let area = self.name_area(&cell);
        self.with_font(dc, LISTED, || paint::name(dc, &area, &units, &marks, ink));
        CDRF_SKIPDEFAULT as LRESULT
    }

    fn draw_picture(&self, dc: HDC, place: &RECT, row: &Row) {
        let thumbs = self.thumbs.borrow();
        if let Some(picture) = thumbs.as_ref().and_then(|t| t.get(row)) {
            return picture.draw(dc, place);
        }
        let side = self.sides().icon;
        if let Some(icon) = self.icons_large.borrow_mut().get(row, side) {
            icon.draw(dc, place);
        }
    }

    /// The tooltip text of a grid item.
    pub fn fill_tip(&self, about: &mut NMLVGETINFOTIPW) {
        let view = self.view.borrow();
        let row = u32::try_from(about.iItem).ok().and_then(|at| view.row(at));
        if let Some(row) = row
            && about.cchTextMax > 0
            && !about.pszText.is_null()
        {
            // SAFETY: the control gives the address and the size of its buffer.
            let out =
                unsafe { std::slice::from_raw_parts_mut(about.pszText, about.cchTextMax as usize) };
            super::copy_units(&tip(row), out);
        }
    }

    /// Margin of the text when the list is empty, in any mode.
    pub fn empty_top(&self) -> i32 {
        if self.look.get().is_grid() {
            return self.scale(MARGIN);
        }
        let header = send(self.list, LVM_GETHEADER, 0, 0) as HWND;
        client_area(header).bottom
    }
}

#[cfg(test)]
mod tests {
    use super::super::choice::tests::{hold, list, shown};
    use super::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_HOME, VK_RIGHT};

    fn rect(list: HWND, at: usize) -> RECT {
        let mut area = RECT {
            left: LVIR_BOUNDS as i32,
            ..Default::default()
        };
        send(list, LVM_GETITEMRECT, at, (&raw mut area) as isize);
        area
    }

    /// Puts the test's list in grid mode, with the math the program does.
    fn as_grid(list: HWND, look: Look) -> Cells {
        send(list, LVM_SETVIEW, LV_VIEW_ICON as usize, 0);
        let mut line = 0;
        // SAFETY: the device context is released right here, with the previous font.
        unsafe {
            use windows_sys::Win32::Graphics::Gdi::{GetDC, ReleaseDC, SelectObject};
            let dc = GetDC(list);
            let font = send(list, WM_GETFONT, 0, 0);
            let old = SelectObject(dc, font as _);
            line += paint::height(dc);
            SelectObject(dc, old);
            ReleaseDC(list, dc);
        }
        let cells = Cells::new(look.sides(), client_area(list).right, line, |n| n);
        // SAFETY: the list keeps the image until the end of the test.
        let blank = unsafe { ImageList_Create(cells.picture, blank(&cells), ILC_COLOR, 1, 0) };
        send(list, LVM_SETIMAGELIST, LVSIL_NORMAL as usize, blank);
        let step = (cells.tall as isize) << 16 | cells.wide as isize;
        send(list, LVM_SETICONSPACING, 0, step);
        cells
    }

    /// The math here and the control's must be the same, otherwise the thumbnails asked for are not the ones on screen.
    #[test]
    fn grid_math_matches_the_control() {
        for look in [Look::Medium, Look::Large, Look::Huge] {
            let list = list();
            send(list, LVM_SETITEMCOUNT, 740_000, 0);
            let cells = as_grid(list, look);
            let tall = client_area(list).bottom;
            for target in [0, 1, 4_321, 370_000, 739_999] {
                send(list, LVM_ENSUREVISIBLE, target, 0);
                let mut origin = POINT::default();
                send(list, LVM_GETORIGIN, 0, (&raw mut origin) as isize);
                let seen = cells.visible(origin.y, tall, 740_000);
                assert!(
                    seen.contains(&(target as u32)),
                    "{look:?} {target} {seen:?}"
                );
                for at in seen.clone() {
                    let area = rect(list, at as usize);
                    assert_eq!(area.bottom - area.top, cells.body, "{look:?} {at}");
                    assert_eq!(area.right - area.left, cells.wide, "{look:?} {at}");
                    assert_eq!(area.left, (at % cells.columns) as i32 * cells.wide);
                    assert!(area.top < tall && area.bottom + cells.tall > 0, "{at}");
                }
                if seen.start > 0 {
                    let above = rect(list, seen.start as usize - 1);
                    assert!(above.bottom <= 0, "{look:?} {target}: one missing above");
                }
                if seen.end < 740_000 {
                    let below = rect(list, seen.end as usize);
                    assert!(below.top >= tall, "{look:?} {target}: one missing below");
                }
            }
        }
    }

    #[test]
    fn shift_in_the_grid_selects_only_up_to_the_target_item() {
        let list = list();
        let cells = as_grid(list, Look::Medium);
        assert_eq!(cells.columns, 3);
        send(list, WM_KEYDOWN, VK_HOME as usize, 0);
        assert_eq!(shown(list), [0]);
        hold(false, true);
        for (key, last) in [(VK_DOWN, 3), (VK_RIGHT, 4), (VK_DOWN, 7)] {
            send(list, WM_KEYDOWN, key as usize, 0);
            assert_eq!(shown(list), (0..=last).collect::<Vec<_>>());
        }
        hold(false, false);
    }

    #[test]
    fn empty_image_fits_the_thumbnail() {
        for look in [Look::Medium, Look::Large, Look::Huge] {
            let cells = Cells::new(look.sides(), 1084, 15, |n| n);
            assert!(blank(&cells) > look.sides().picture, "{look:?}");
        }
    }

    #[test]
    fn tooltip_brings_what_the_grid_does_not_show() {
        let row = Row {
            name: "praia.jpg".into(),
            folder: "C:\\Fotos".into(),
            size: 2048,
            ..Default::default()
        };
        let read = |row: &Row| String::from_utf16(&tip(row)).unwrap();
        assert!(read(&row).starts_with("praia.jpg\nC:\\Fotos\n2"));
        assert!(!read(&row).ends_with(" · "));
        let disk = Row {
            name: "C:".into(),
            folder: Vec::new(),
            ..row
        };
        assert!(read(&disk).starts_with("C:\n2"));
    }
}
