//! The drawing of the menus that open.
//!
//! The keyboard, the submenus and the screen readers stay with Windows: each line is an ordinary menu line, with the text inside, and only its painting is ours. In high contrast not even that, because there the user is the one who chooses the colors.

use snout::design::*;
use snout::paint::{self, Brush};
use snout::pipe::wide;
use snout::theme::Palette;
use std::cell::Cell;
use std::ops::RangeInclusive;
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    DRAW_TEXT_FORMAT, DT_CALCRECT, DT_HIDEPREFIX, DT_NOCLIP, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, DeleteObject, DrawTextW, ExcludeClipRect, GetDC, GetWindowDC, HBRUSH, HDC, HFONT,
    MapWindowPoints, OffsetRect, ReleaseDC, RestoreDC, SaveDC, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_CHECKED, ODS_DISABLED, ODS_GRAYED, ODS_NOACCEL,
    ODS_SELECTED,
};
use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// How a line shows that it is in effect.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mark {
    /// Does not show, because it only does something.
    #[default]
    Never,
    /// Turns on and off.
    Check,
    /// One among several.
    Dot,
}

/// A line on its way to a menu.
#[derive(Default)]
pub struct Piece<'a> {
    /// Empty for a separator.
    pub label: &'a str,
    pub id: u32,
    pub sub: Option<HMENU>,
    /// Zero for none.
    pub symbol: u16,
    pub mark: Mark,
    pub is_off: bool,
    /// Is already in effect. In the command menus the menu opening is what sets this.
    pub is_on: bool,
    /// Goes to the other end of the menu bar.
    pub is_apart: bool,
}

impl Piece<'_> {
    /// Puts the line at the end of the menu. With `is_ours`, we are the ones who will draw it.
    pub fn add(&self, menu: HMENU, is_ours: bool) {
        let mut label = wide(self.label);
        let mut item = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_ID,
            wID: self.id,
            ..Default::default()
        };
        if self.label.is_empty() {
            item.fType |= MFT_SEPARATOR;
        } else {
            item.fMask |= MIIM_STRING | MIIM_STATE;
            item.dwTypeData = label.as_mut_ptr();
            item.fState = if self.is_off { MFS_DISABLED } else { 0 }
                | if self.is_on { MFS_CHECKED } else { 0 };
        }
        if self.mark == Mark::Dot {
            item.fType |= MFT_RADIOCHECK;
        }
        if self.is_apart {
            item.fType |= MFT_RIGHTJUSTIFY;
        }
        if let Some(sub) = self.sub {
            item.fMask |= MIIM_SUBMENU;
            item.hSubMenu = sub;
        }
        // SAFETY: the menu is ours and the text lives during the call. The submenu now belongs to it.
        unsafe {
            if is_ours {
                let tag = Tag {
                    symbol: self.symbol,
                    mark: self.mark,
                    at: GetMenuItemCount(menu).max(0) as u8,
                };
                item.fMask |= MIIM_DATA;
                item.fType |= MFT_OWNERDRAW;
                item.dwItemData = tag.pack();
            }
            InsertMenuItemW(menu, u32::MAX, 1, &item);
        }
    }
}

/// What Windows keeps on each line for us. Explorer's lines also go through our window, and this is how to tell which ones are ours.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tag {
    symbol: u16,
    mark: Mark,
    /// The position in the menu. A separator and a submenu have no number, so the position is how the text is found.
    at: u8,
}

/// It goes in the upper half of the number. The lower one takes the rest.
const OURS: usize = 0x534E_4F54;

impl Tag {
    fn pack(self) -> usize {
        OURS << 32 | (self.symbol as usize) << 16 | (self.mark as usize) << 8 | self.at as usize
    }

    fn read(data: usize) -> Option<Self> {
        (data >> 32 == OURS).then(|| Self {
            symbol: (data >> 16) as u16,
            mark: [Mark::Never, Mark::Check, Mark::Dot][(data >> 8 & 0xFF).min(2)],
            at: data as u8,
        })
    }
}

/// A line that is already in a menu.
struct Line {
    label: Vec<u16>,
    /// The shortcut or, in the favorites, the filter.
    keys: Vec<u16>,
    is_rule: bool,
    is_default: bool,
    opens: bool,
}

/// The longest text one of our lines has, with room to spare: a favorite with the longest name and the filter beside it.
const LONGEST: usize = 256;

fn tag(menu: HMENU, at: u32) -> Option<Tag> {
    let mut item = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_DATA,
        ..Default::default()
    };
    // SAFETY: the call only fills in the structure.
    let found = unsafe { GetMenuItemInfoW(menu, at, 1, &mut item) } != 0;
    Tag::read(item.dwItemData).filter(|_| found)
}

impl Line {
    fn read(menu: HMENU, tag: Tag) -> Self {
        let mut units = [0; LONGEST];
        let mut item = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_STRING | MIIM_STATE | MIIM_SUBMENU | MIIM_FTYPE,
            dwTypeData: units.as_mut_ptr(),
            cch: units.len() as u32,
            ..Default::default()
        };
        // SAFETY: the buffer has the size given. If the line no longer exists, everything stays empty.
        unsafe { GetMenuItemInfoW(menu, tag.at as u32, 1, &mut item) };
        let text = &units[..(item.cch as usize).min(LONGEST)];
        let mut parts = text.splitn(2, |unit| *unit == b'\t' as u16);
        let mut part = || parts.next().unwrap_or_default().to_vec();
        Self {
            label: part(),
            keys: part(),
            is_rule: item.fType & MFT_SEPARATOR != 0,
            is_default: item.fState & MFS_DEFAULT != 0,
            opens: !item.hSubMenu.is_null(),
        }
    }
}

/// The columns to the left of the text. Each menu only has the ones it uses, and a line with nothing in them leaves the place empty so that the texts stay aligned.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sides {
    has_marks: bool,
    has_symbols: bool,
}

impl Sides {
    fn of(menu: HMENU) -> Self {
        // SAFETY: the call only queries.
        let count = unsafe { GetMenuItemCount(menu) }.max(0) as u32;
        Self::among((0..count).filter_map(|at| tag(menu, at)))
    }

    fn among(tags: impl Iterator<Item = Tag>) -> Self {
        tags.fold(Self::default(), |sides, tag| Self {
            has_marks: sides.has_marks || tag.mark != Mark::Never,
            has_symbols: sides.has_symbols || tag.symbol != 0,
        })
    }

    /// Where the mark, the symbol and the text start, counted from the edge of the menu.
    fn places(self) -> [i32; 3] {
        let step = |is_there: bool| if is_there { SYMBOL + SMALL } else { 0 };
        let symbol = MARGIN + step(self.has_marks);
        [MARGIN, symbol, symbol + step(self.has_symbols)]
    }
}

/// The colors of a line: the background, the text, the symbol, the mark and the shortcut.
fn colors(p: &Palette, state: u32) -> [COLORREF; 5] {
    if state & (ODS_DISABLED | ODS_GRAYED) != 0 {
        [p.back, p.muted, p.line, p.line, p.muted]
    } else if state & ODS_SELECTED != 0 {
        let front = p.on_chosen;
        [p.chosen, front, front, front, p.muted_on_chosen]
    } else {
        [p.back, p.text, p.muted, p.accent, p.muted]
    }
}

fn write(dc: HDC, area: &RECT, units: &[u16], color: COLORREF, how: DRAW_TEXT_FORMAT) {
    if units.is_empty() {
        return;
    }
    let mut area = *area;
    // The last letter of a bold text goes a little past the width Windows computes, and without this it would lose its edge.
    let how = how | DT_SINGLELINE | DT_VCENTER | DT_NOCLIP;
    // SAFETY: the text has the size given, and the area lives during the call.
    unsafe {
        SetTextColor(dc, color);
        DrawTextW(dc, units.as_ptr(), units.len() as i32, &mut area, how);
    }
}

fn wide_of(dc: HDC, units: &[u16], how: DRAW_TEXT_FORMAT) -> i32 {
    if units.is_empty() {
        return 0;
    }
    let mut area = RECT::default();
    let how = how | DT_SINGLELINE | DT_CALCRECT;
    // SAFETY: as above. It only measures, without drawing.
    unsafe { DrawTextW(dc, units.as_ptr(), units.len() as i32, &mut area, how) };
    area.right
}

thread_local! {
    /// The colors and the scale in use, for the frame, which does not go through our window. Without them, the Windows one stays.
    static FRAME: Cell<Option<Brush>> = const { Cell::new(None) };
}

/// Starts receiving the menu windows as soon as they are born. Windows has no other way of reaching the frame, which it makes light even in the dark theme when the lines are drawn by someone else.
pub fn follow_frames() {
    // SAFETY: the hook only applies to this thread, and the function exists as long as the program exists.
    unsafe {
        let thread = GetCurrentThreadId();
        SetWindowsHookExW(WH_CBT, Some(window_born), std::ptr::null_mut(), thread);
    }
}

pub fn dress_frames(brush: Brush) {
    FRAME.set(Some(brush).filter(|brush| !brush.palette.is_system));
}

/// The number a menu's window has in place of a name.
const MENU_CLASS: usize = 0x8000;
/// The messages with which a menu's window follows the mouse and the keyboard. Windows does not document them, and here they only serve to know when to draw the arrows again.
const MENU_MOVES: RangeInclusive<u32> = 0x1E5..=0x1EF;

unsafe extern "system" fn window_born(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: in this notice `w` is the window being born, and it belongs to this thread.
    unsafe {
        let window = w as HWND;
        if code == HCBT_CREATEWND as i32 && GetClassLongPtrW(window, GCW_ATOM) == MENU_CLASS {
            SetWindowSubclass(window, Some(frame_procedure), 1, 0);
        }
        CallNextHookEx(std::ptr::null_mut(), code, w, l)
    }
}

unsafe extern "system" fn frame_procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the window is the one of the message, and the device context is released here or is the one that came in it.
    unsafe {
        let result = DefSubclassProc(window, message, w, l);
        let Some(brush) = FRAME.get() else {
            return result;
        };
        match message {
            WM_CREATE => brush.palette.popup(window),
            WM_PRINT if l as u32 & PRF_NONCLIENT as u32 != 0 => {
                draw_frame(window, w as HDC, &brush);
            }
            WM_NCPAINT => with_window_dc(window, |dc| draw_frame(window, dc, &brush)),
            // When scrolling, Windows draws its arrows on top of ours.
            WM_TIMER | WM_KEYDOWN => redraw_arrows(window, &brush),
            _ if MENU_MOVES.contains(&message) => redraw_arrows(window, &brush),
            _ => {}
        }
        result
    }
}

fn with_window_dc(window: HWND, draw: impl FnOnce(HDC)) {
    // SAFETY: the device context is released in the same call.
    unsafe {
        let dc = GetWindowDC(window);
        draw(dc);
        ReleaseDC(window, dc);
    }
}

/// The menu a window is showing, if its lines are ours. Explorer's stays as Windows makes it.
fn menu_in(window: HWND) -> Option<HMENU> {
    // SAFETY: the message only queries, and carries no address.
    let menu = unsafe { SendMessageW(window, MN_GETHMENU, 0, 0) } as HMENU;
    tag(menu, 0).map(|_| menu)
}

/// The window and the part of it that has the lines, counted from the corner of the window, and where that corner is on the monitor.
fn areas(window: HWND) -> (RECT, RECT, POINT) {
    let (mut outer, mut inner) = (RECT::default(), super::client_area(window));
    // SAFETY: the structures are only filled in, and a RECT is the same as two POINTs.
    unsafe {
        GetWindowRect(window, &mut outer);
        let corners = (&raw mut inner).cast::<POINT>();
        MapWindowPoints(window, std::ptr::null_mut(), corners, 2);
        let corner = POINT {
            x: outer.left,
            y: outer.top,
        };
        OffsetRect(&mut inner, -corner.x, -corner.y);
        OffsetRect(&mut outer, -corner.x, -corner.y);
        (outer, inner, corner)
    }
}

/// The outline, the gap between it and the lines and, in a menu taller than the monitor, the arrows.
fn draw_frame(window: HWND, dc: HDC, brush: &Brush) {
    let Some(menu) = menu_in(window) else { return };
    let (outer, inner, corner) = areas(window);
    // SAFETY: the clipping of the device context goes back to what it was.
    unsafe {
        let saved = SaveDC(dc);
        ExcludeClipRect(dc, inner.left, inner.top, inner.right, inner.bottom);
        paint::fill(dc, &outer, brush.palette.line);
        paint::fill(dc, &paint::inset(&outer, HAIR), brush.palette.back);
        RestoreDC(dc, saved);
    }
    if let Some(strips) = strips(&outer, &inner) {
        draw_arrows(dc, brush, strips, hidden(menu, &inner, corner));
    }
}

fn redraw_arrows(window: HWND, brush: &Brush) {
    let (outer, inner, corner) = areas(window);
    if let Some(strips) = strips(&outer, &inner)
        && let Some(menu) = menu_in(window)
    {
        let hidden = hidden(menu, &inner, corner);
        with_window_dc(window, |dc| draw_arrows(dc, brush, strips, hidden));
    }
}

/// The place of the two arrows, above and below the lines. It only exists when the menu does not fit on the monitor.
fn strips(outer: &RECT, inner: &RECT) -> Option<[RECT; 2]> {
    let inside = paint::inset(outer, HAIR);
    let (above, below) = (
        RECT {
            bottom: inner.top,
            ..inside
        },
        RECT {
            top: inner.bottom,
            ..inside
        },
    );
    (above.bottom - above.top >= SYMBOL_SMALL).then_some([above, below])
}

/// Whether there are lines hidden above and below. The place Windows reports for each line does not count the scrolling, so the question is which one is at each end.
fn hidden(menu: HMENU, inner: &RECT, corner: POINT) -> [bool; 2] {
    let at = |y: i32| {
        let point = POINT {
            x: corner.x + (inner.left + inner.right) / 2,
            y: corner.y + y,
        };
        // SAFETY: the call only queries. Minus one means none.
        unsafe { MenuItemFromPoint(std::ptr::null_mut(), menu, point) }
    };
    // SAFETY: the call only queries.
    let last = unsafe { GetMenuItemCount(menu) } - 1;
    [at(inner.top) > 0, (0..last).contains(&at(inner.bottom - 1))]
}

fn draw_arrows(dc: HDC, brush: &Brush, strips: [RECT; 2], hidden: [bool; 2]) {
    let p = brush.palette;
    let font = symbols(brush.scale(SYMBOL_SMALL));
    // SAFETY: the font is deleted after the previous one goes back in place.
    unsafe {
        let old = SelectObject(dc, font);
        for ((strip, has_more), arrow) in strips.iter().zip(hidden).zip([UP, DOWN]) {
            paint::fill(dc, strip, p.back);
            paint::symbol(dc, strip, arrow, if has_more { p.text } else { p.line });
        }
        SelectObject(dc, old);
        DeleteObject(font);
    }
}

/// Puts a background behind the lines, which has to exist as long as the menu exists.
pub fn paper(menu: HMENU, back: HBRUSH) {
    let info = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32,
        fMask: MIM_BACKGROUND,
        hbrBack: back,
        ..Default::default()
    };
    // SAFETY: the structure lives during the call.
    unsafe { SetMenuInfo(menu, &info) };
}

/// What the lines are measured and drawn with. The window that receives the menu messages is the one that has it.
pub struct Sheet {
    pub window: HWND,
    pub brush: Brush,
    /// The text font, the one of the symbols and the one of the arrows.
    pub fonts: [HFONT; 3],
}

impl Sheet {
    fn scale(&self, n: i32) -> i32 {
        self.brush.scale(n)
    }

    fn with_font(&self, dc: HDC, which: usize, draw: impl FnOnce()) {
        // SAFETY: the font belongs to whoever made the sheet and exists as long as the menu exists. The previous one goes back in place.
        unsafe {
            let old = SelectObject(dc, self.fonts[which]);
            draw();
            SelectObject(dc, old);
        }
    }

    /// Tells Windows the size of one of our lines. The message does not say which menu it is from, but it only comes when one has just opened, and that is `menu`.
    pub fn measure(&self, menu: HMENU, item: &mut MEASUREITEMSTRUCT) -> bool {
        let Some(tag) = Tag::read(item.itemData) else {
            return false;
        };
        let line = Line::read(menu, tag);
        if line.is_rule {
            item.itemHeight = (self.scale(SMALL) + self.scale(HAIR).max(1)) as u32;
            return true;
        }
        let [_, _, text] = Sides::of(menu).places();
        let mut wide = self.scale(text + MARGIN);
        // SAFETY: the device context is released at the end.
        unsafe {
            let dc = GetDC(self.window);
            self.with_line_font(dc, line.is_default, || wide += wide_of(dc, &line.label, 0));
            if !line.keys.is_empty() {
                wide += self.scale(EDGE);
                self.with_font(dc, 0, || wide += wide_of(dc, &line.keys, DT_NOPREFIX));
            }
            ReleaseDC(self.window, dc);
        }
        if line.opens {
            wide += self.scale(EDGE + SYMBOL_SMALL);
        }
        // Windows adds on its own the place for its check mark, which we do not use.
        // SAFETY: the call only queries.
        let spare = unsafe { GetSystemMetricsForDpi(SM_CXMENUCHECK, self.brush.dpi) };
        item.itemWidth = (wide - spare).max(0) as u32;
        item.itemHeight = self.scale(ROW) as u32;
        true
    }

    pub fn draw(&self, item: &DRAWITEMSTRUCT) -> bool {
        let Some(tag) = Tag::read(item.itemData) else {
            return false;
        };
        let (brush, dc, menu) = (&self.brush, item.hDC, item.hwndItem as HMENU);
        let (p, area, state) = (brush.palette, item.rcItem, item.itemState);
        let line = Line::read(menu, tag);
        let tight = brush.scale(TIGHT);
        let body = RECT {
            left: area.left + tight,
            right: area.right - tight,
            ..area
        };
        paint::fill(dc, &area, p.back);
        if line.is_rule {
            let top = area.top + (area.bottom - area.top) / 2;
            let bottom = top + brush.scale(HAIR).max(1);
            paint::fill(
                dc,
                &RECT {
                    top,
                    bottom,
                    ..body
                },
                p.line,
            );
        } else {
            let [back, text, symbol, mark, keys] = colors(&p, state);
            // A grayed out line does not change color, and someone moving with the keyboard would get lost on it.
            let is_lost = back == p.back && state & ODS_SELECTED != 0 && state & ODS_NOACCEL == 0;
            brush.body(dc, &body, back, is_lost, false);
            let places = Sides::of(menu).places().map(|n| area.left + brush.scale(n));
            let right = area.right - brush.scale(MARGIN);
            let cell = |left: i32, side: i32| RECT {
                left,
                right: left + brush.scale(side),
                ..area
            };
            self.with_font(dc, 1, || {
                if state & ODS_CHECKED != 0 {
                    let sign = if tag.mark == Mark::Dot { DOT } else { CHECK };
                    paint::symbol(dc, &cell(places[0], SYMBOL), sign, mark);
                }
                if tag.symbol != 0 {
                    paint::symbol(dc, &cell(places[1], SYMBOL), tag.symbol, symbol);
                }
            });
            if line.opens {
                let arrow = cell(right - brush.scale(SYMBOL_SMALL), SYMBOL_SMALL);
                self.with_font(dc, 2, || paint::symbol(dc, &arrow, NEXT, symbol));
            }
            // The line under the letter only shows for someone who is using the keyboard.
            let hide = if state & ODS_NOACCEL != 0 {
                DT_HIDEPREFIX
            } else {
                0
            };
            let room = RECT {
                left: places[2],
                right,
                ..area
            };
            // SAFETY: the call only changes how the text is drawn.
            unsafe { SetBkMode(dc, TRANSPARENT as i32) };
            self.with_line_font(dc, line.is_default, || {
                write(dc, &room, &line.label, text, hide)
            });
            let how = DT_RIGHT | DT_NOPREFIX;
            self.with_font(dc, 0, || write(dc, &room, &line.keys, keys, how));
        }
        // Whatever comes afterwards is from Windows, which would draw its arrow on top of ours.
        // SAFETY: the call only shrinks where one can draw on this device context.
        unsafe { ExcludeClipRect(dc, area.left, area.top, area.right, area.bottom) };
        true
    }

    /// The font of the lines. That of the one that applies on double click is bolder.
    fn with_line_font(&self, dc: HDC, is_default: bool, draw: impl FnOnce()) {
        if !is_default {
            return self.with_font(dc, 0, draw);
        }
        let font = letter(self.brush.dpi, LIST_TEXT, true);
        // SAFETY: the font is created and deleted here, after the previous one goes back in place.
        unsafe {
            let old = SelectObject(dc, font);
            draw();
            SelectObject(dc, old);
            DeleteObject(font);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::theme::{DARK, LIGHT};
    use windows_sys::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC};

    fn with_menu(pieces: &[Piece], check: impl FnOnce(HMENU)) {
        // SAFETY: the menu is created and destroyed here.
        unsafe {
            let menu = CreatePopupMenu();
            for piece in pieces {
                piece.add(menu, true);
            }
            check(menu);
            DestroyMenu(menu);
        }
    }

    #[test]
    fn what_goes_on_the_line_comes_back_the_same() {
        for mark in [Mark::Never, Mark::Check, Mark::Dot] {
            for (symbol, at) in [(0, 0), (CHECK, 7), (0xFFFF, 255)] {
                let tag = Tag { symbol, mark, at };
                assert_eq!(Tag::read(tag.pack()), Some(tag));
            }
        }
        // What other programs put in Explorer's menu: nothing, a small number or an address.
        for other in [0, 1, 0x7FFF_1234_5678, usize::MAX] {
            assert_eq!(Tag::read(other), None);
        }
    }

    /// The text stays in the menu, which is where the keyboard and the screen readers take it from.
    #[test]
    fn line_drawn_by_us_keeps_the_text() {
        let pieces = [
            Piece {
                label: "&Copiar\tCtrl+C",
                id: 7,
                symbol: CHECK,
                ..Piece::default()
            },
            Piece::default(),
            Piece {
                label: "&Nenhum",
                is_off: true,
                ..Piece::default()
            },
        ];
        with_menu(&pieces, |menu| {
            let line = |at| Line::read(menu, tag(menu, at).unwrap());
            let text = |units: &[u16]| String::from_utf16(units).unwrap();
            let copy = line(0);
            assert_eq!(
                (text(&copy.label), text(&copy.keys)),
                ("&Copiar".into(), "Ctrl+C".into())
            );
            assert!(!copy.is_rule && !copy.opens);
            assert_eq!(tag(menu, 0).unwrap().symbol, CHECK);
            assert!(line(1).is_rule && line(1).label.is_empty());
            assert!(line(2).keys.is_empty());
            // SAFETY: the calls only query.
            unsafe {
                assert_eq!(GetMenuItemID(menu, 0), 7);
                let state = GetMenuState(menu, 2, MF_BYPOSITION);
                assert!(state & MF_OWNERDRAW != 0 && state & (MF_GRAYED | MF_DISABLED) != 0);
            }
            assert_eq!(tag(menu, 3), None);
        });
    }

    #[test]
    fn notice_goes_to_the_other_end_of_the_bar() {
        let line = |is_apart| Piece {
            label: "Versão 0.2.0 disponível",
            id: 9,
            is_apart,
            ..Piece::default()
        };
        with_menu(&[line(false), line(true)], |menu| {
            let kind = |at| {
                let mut item = MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_FTYPE,
                    ..Default::default()
                };
                // SAFETY: the structure has the size it says.
                unsafe { GetMenuItemInfoW(menu, at, 1, &mut item) };
                item.fType & MFT_RIGHTJUSTIFY
            };
            assert_eq!([kind(0), kind(1)], [0, MFT_RIGHTJUSTIFY]);
        });
    }

    #[test]
    fn menu_has_only_the_columns_it_uses() {
        let sides = |tags: &[(u16, Mark)]| {
            let tag = |(symbol, mark): &(u16, Mark)| Tag {
                symbol: *symbol,
                mark: *mark,
                at: 0,
            };
            Sides::among(tags.iter().map(tag)).places()
        };
        let step = SYMBOL + SMALL;
        assert_eq!(sides(&[(0, Mark::Never)]), [MARGIN; 3]);
        assert_eq!(
            sides(&[(0, Mark::Never), (CHECK, Mark::Never)]),
            [MARGIN, MARGIN, MARGIN + step]
        );
        assert_eq!(
            sides(&[(0, Mark::Dot)]),
            [MARGIN, MARGIN + step, MARGIN + step]
        );
        assert_eq!(
            sides(&[(CHECK, Mark::Never), (0, Mark::Check)]),
            [MARGIN, MARGIN + step, MARGIN + step * 2]
        );
    }

    /// Windows looks at the address of the text even when the size is zero, and a line with no shortcut crashed the program.
    #[test]
    fn empty_text_does_not_reach_windows() {
        // SAFETY: the device context is created and deleted here.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            assert_eq!(wide_of(dc, &[], DT_NOPREFIX), 0);
            write(dc, &RECT::default(), &[], 0, 0);
            assert!(wide_of(dc, &[b'a' as u16], 0) > 0);
            DeleteDC(dc);
        }
    }

    #[test]
    fn arrows_only_show_on_a_menu_that_does_not_fit() {
        let outer = RECT {
            left: 0,
            top: 0,
            right: 200,
            bottom: 900,
        };
        assert!(strips(&outer, &paint::inset(&outer, BAR)).is_none());
        let inner = RECT {
            top: 20,
            bottom: 880,
            ..paint::inset(&outer, BAR)
        };
        let [above, below] = strips(&outer, &inner).unwrap();
        assert_eq!((above.top, above.bottom), (HAIR, 20));
        assert_eq!((below.top, below.bottom), (880, 900 - HAIR));
    }

    #[test]
    fn pointed_line_stands_out_and_grayed_one_does_not_respond() {
        for p in [DARK, LIGHT] {
            let (normal, on) = (colors(&p, 0), colors(&p, ODS_SELECTED));
            assert!(normal[0] != on[0]);
            let off = colors(&p, ODS_DISABLED | ODS_GRAYED);
            assert_eq!(off, colors(&p, ODS_DISABLED | ODS_GRAYED | ODS_SELECTED));
            assert!(off[0] == p.back && off[1] != normal[1] && off[2] != normal[2]);
        }
    }
}
