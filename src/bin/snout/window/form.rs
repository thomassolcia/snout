//! The base of the screens that open on top of the search window: colors, fonts, keyboard, mouse and the controls they have in common.

use super::{is_down, send};
use snout::design::*;
use snout::paint::{self, Brush, ICON, Ink};
use snout::panel;
use snout::pipe::wide;
use snout::theme::Palette;
use std::cell::{Cell, RefCell};
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    DC_BRUSH, DeleteObject, GetDC, GetStockObject, HDC, HFONT, InvalidateRect, PtInRect,
    RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow, ReleaseDC, ScreenToClient,
    SelectObject, SetBkColor, SetDCBrushColor, SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{SS_CENTERIMAGE, SS_NOPREFIX};
use windows_sys::Win32::UI::Controls::{
    CDIS_DISABLED, CDRF_DODEFAULT, CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, NM_CUSTOMDRAW, NMCUSTOMDRAW,
    NMHDR, ODS_FOCUS, ODS_SELECTED, WM_MOUSELEAVE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

const STYLE: WINDOW_STYLE = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;

/// Where the top text starts. The line is taller than the letters, so this way the letters are what sit at that distance from the edge.
pub const TOP: i32 = EDGE - TIGHT;
/// The outline of a list with these rows in view.
pub const fn list_tall(rows: i32) -> i32 {
    ROW * rows + TIGHT * 2
}
/// Which of the fonts to use.
#[derive(Clone, Copy, PartialEq)]
pub enum Letter {
    Normal,
    Strong,
    Symbol,
}

/// What belongs to each screen.
pub trait Screen: Sized {
    fn form(&self) -> &Form;
    fn arrange(&self);
    /// Returns whether the key has already been handled.
    fn key(&self, message: &MSG) -> bool;
    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT>;
}

pub struct Form {
    pub window: HWND,
    owner: HWND,
    size: [i32; 2],
    pub palette: Cell<Palette>,
    fonts: Cell<[HFONT; 3]>,
    dpi: Cell<u32>,
    is_over: Cell<bool>,
    titles: RefCell<Vec<HWND>>,
    /// The lines that are reporting a problem, and so show up in the text color instead of dimmed.
    troubles: RefCell<Vec<HWND>>,
    lists: RefCell<Vec<HWND>>,
    /// The row that is under the mouse, and in which list.
    hot: Cell<Option<(HWND, u32)>>,
    /// The amber button, of which there is only one.
    main: Cell<HWND>,
}

impl Form {
    /// Creates the window, still hidden and with nothing inside. `T` is the screen that is going to receive the messages.
    pub fn new<T: Screen>(
        class: PCWSTR,
        title: &str,
        owner: HWND,
        size: [i32; 2],
    ) -> io::Result<Self> {
        // SAFETY: ordinary calls of the Windows interface. The texts live during them.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let description = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(procedure::<T>),
                hInstance: instance,
                hIcon: LoadIconW(instance, ICON),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                lpszClassName: class,
                ..Default::default()
            };
            // From the second time on the class already exists, and the window is created all the same.
            RegisterClassExW(&description);
            let window = create(class, title, STYLE, owner, 0);
            if window.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                window,
                owner,
                size,
                palette: Cell::new(Palette::current()),
                fonts: Cell::new([std::ptr::null_mut(); 3]),
                dpi: Cell::new(dpi_of(window)),
                is_over: Cell::new(false),
                titles: RefCell::default(),
                troubles: RefCell::default(),
                lists: RefCell::default(),
                hot: Cell::new(None),
                main: Cell::new(std::ptr::null_mut()),
            })
        }
    }

    pub fn child(&self, class: PCWSTR, title: &str, style: u32, id: usize) -> HWND {
        create(class, title, WS_CHILD | WS_VISIBLE | style, self.window, id)
    }

    pub fn line(&self, words: &str) -> HWND {
        self.child(w!("STATIC"), words, SS_NOPREFIX | SS_CENTERIMAGE, 0)
    }

    pub fn title(&self, words: &str) -> HWND {
        let title = self.line(words);
        self.titles.borrow_mut().push(title);
        title
    }

    /// An ordinary Windows button, which calls us at drawing time. It is what notices the mouse.
    pub fn button(&self, words: &str, id: usize) -> HWND {
        self.child(w!("BUTTON"), words, BS_PUSHBUTTON as u32 | WS_TABSTOP, id)
    }

    /// The main button, which is what the user is expected to press to leave the screen. Each screen has one.
    pub fn main_button(&self, words: &str, id: usize) -> HWND {
        let button = self.button(words, id);
        let old = self.main.replace(button);
        debug_assert!(old.is_null(), "two main buttons in the same dialog");
        button
    }

    /// A box that checks itself on the click. Whoever asks for it has to draw it with `draw_tick`.
    pub fn tick(&self, words: &str, id: usize) -> HWND {
        self.child(w!("BUTTON"), words, BS_AUTOCHECKBOX as u32 | WS_TABSTOP, id)
    }

    /// A list. The screen reader gives it the name of the label created right before.
    pub fn list(&self, id: usize) -> HWND {
        let style = LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT;
        let style = style as u32 | WS_TABSTOP | WS_VSCROLL;
        let list = self.child(w!("LISTBOX"), "", style, id);
        self.lists.borrow_mut().push(list);
        list
    }

    pub fn scale(&self, n: i32) -> i32 {
        self.brush().scale(n)
    }

    pub fn brush(&self) -> Brush {
        Brush {
            palette: self.palette.get(),
            dpi: self.dpi.get(),
        }
    }

    pub fn font(&self, letter: Letter) -> HFONT {
        self.fonts.get()[letter as usize]
    }

    pub fn close(&self) {
        self.is_over.set(true);
    }

    /// Puts the screen in place, with the fonts and colors, so that it can be filled.
    pub fn prepare<T: Screen>(screen: &T) {
        let form = screen.form();
        // SAFETY: the window loses this address in `run`, before the screen leaves memory.
        unsafe {
            let address = std::ptr::from_ref(screen) as isize;
            SetWindowLongPtrW(form.window, GWLP_USERDATA, address);
        }
        form.fit_dpi();
        form.dress();
        let size = form.size.map(|n| form.scale(n));
        panel::center(form.window, form.owner, STYLE, size, form.dpi.get());
        screen.arrange();
    }

    /// Shows the screen, with the keyboard on `first`, and only returns when it closes.
    pub fn run<T: Screen>(screen: &T, first: HWND) {
        let form = screen.form();
        // SAFETY: the windows are ours, all of this thread. The fonts are only deleted after no one uses them anymore.
        unsafe {
            EnableWindow(form.owner, 0);
            ShowWindow(form.window, SW_SHOWNORMAL);
            SetFocus(first);
            pump(screen);
            // Before closing this one, otherwise Windows passes the turn to another program's window.
            EnableWindow(form.owner, 1);
            SetWindowLongPtrW(form.window, GWLP_USERDATA, 0);
            DestroyWindow(form.window);
            for font in form.fonts.get() {
                DeleteObject(font);
            }
        }
    }

    /// The keys that do the same on all screens.
    fn key(&self, message: &MSG) -> bool {
        if message.message != WM_KEYDOWN {
            return false;
        }
        match message.wParam as VIRTUAL_KEY {
            VK_ESCAPE => self.close(),
            VK_TAB => self.next(is_down(VK_SHIFT)),
            VK_RETURN if !self.is_list(message.hwnd) => {
                send(message.hwnd, BM_CLICK, 0, 0);
            }
            _ => return false,
        }
        true
    }

    fn is_list(&self, window: HWND) -> bool {
        self.lists.borrow().contains(&window)
    }

    /// Lights up the list row that is under the mouse, something this Windows control does not do by itself.
    fn feel(&self, message: &MSG) {
        let list = message.hwnd;
        if !self.is_list(list) {
            return;
        }
        let hot = match message.message {
            WM_MOUSEMOVE | WM_MOUSEWHEEL => row_at(list, message.pt),
            WM_MOUSELEAVE => None,
            _ => return,
        };
        let hot = hot.map(|row| (list, row));
        let old = self.hot.replace(hot);
        if old == hot {
            return;
        }
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: list,
            dwHoverTime: 0,
        };
        // SAFETY: the list is ours, and the structures live during the calls.
        unsafe {
            TrackMouseEvent(&mut track);
            for (list, row) in [old, hot].into_iter().flatten() {
                InvalidateRect(list, &row_area(list, row), 0);
            }
        }
    }

    /// The focus outline only shows for someone who is using the keyboard, and from here on they are.
    pub fn show_focus(&self) {
        let show = UIS_CLEAR | UISF_HIDEFOCUS << 16;
        send(self.window, WM_CHANGEUISTATE, show as usize, 0);
    }

    fn next(&self, is_back: bool) {
        self.show_focus();
        // SAFETY: the calls only query and move the focus between our controls.
        unsafe { SetFocus(GetNextDlgTabItem(self.window, GetFocus(), is_back as i32)) };
    }

    /// Reports what happened on one of the lines of the screen.
    pub fn tell(&self, line: HWND, words: &str, is_trouble: bool) {
        let mut troubles = self.troubles.borrow_mut();
        troubles.retain(|other| *other != line);
        if is_trouble {
            troubles.push(line);
        }
        // Writing on the line already asks for its color.
        drop(troubles);
        // SAFETY: the control is ours and the text ends in zero.
        unsafe { SetWindowTextW(line, wide(words).as_ptr()) };
    }

    /// Enables or disables a control. The focus cannot stay on a disabled one, otherwise the keyboard gets lost, so it goes to `instead`.
    pub fn enable(&self, control: HWND, can: bool, instead: HWND) {
        // SAFETY: the controls are ours.
        unsafe {
            if !can && GetFocus() == control {
                SetFocus(instead);
            }
            EnableWindow(control, can as i32);
        }
    }

    /// Everything that depends on the monitor scale.
    fn fit_dpi(&self) {
        let new = fonts(self.dpi.get());
        let old = self.fonts.replace(new);
        let titles = self.titles.borrow();
        // SAFETY: the calls only walk through the screen's controls, and the old fonts are deleted after being replaced.
        unsafe {
            let mut child = GetWindow(self.window, GW_CHILD);
            while !child.is_null() {
                let letter = if titles.contains(&child) {
                    Letter::Strong
                } else {
                    Letter::Normal
                };
                send(child, WM_SETFONT, new[letter as usize] as usize, 0);
                child = GetWindow(child, GW_HWNDNEXT);
            }
            for font in old.into_iter().filter(|f| !f.is_null()) {
                DeleteObject(font);
            }
        }
        for list in self.lists.borrow().iter() {
            send(*list, LB_SETITEMHEIGHT, 0, self.scale(ROW) as isize);
        }
    }

    /// Dresses the window in the colors of the theme in use.
    fn dress(&self) {
        let p = Palette::current();
        self.palette.set(p);
        p.frame(self.window);
        for list in self.lists.borrow().iter() {
            p.control(*list);
        }
        let all = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
        // SAFETY: the window is ours, and the null areas mean all of it.
        unsafe { RedrawWindow(self.window, std::ptr::null(), std::ptr::null_mut(), all) };
    }

    /// The height of the text letters, to center a field inside its outline.
    pub fn letter_height(&self) -> i32 {
        // SAFETY: the device context belongs to our window and goes back to Windows at the end.
        unsafe {
            let dc = GetDC(self.window);
            let old = SelectObject(dc, self.font(Letter::Normal));
            let tall = paint::height(dc);
            SelectObject(dc, old);
            ReleaseDC(self.window, dc);
            tall
        }
    }

    pub fn write(&self, dc: HDC, area: &RECT, units: &[u16], letter: Letter, color: u32) {
        let ink = Ink {
            text: color,
            ..Ink::default()
        };
        self.with_letter(dc, letter, || paint::text(dc, area, units, &[], ink));
    }

    pub fn with_letter<T>(&self, dc: HDC, letter: Letter, job: impl FnOnce() -> T) -> T {
        // SAFETY: the font is ours and exists as long as the window exists. The previous one goes back in place.
        unsafe {
            let old = SelectObject(dc, self.font(letter));
            let done = job();
            SelectObject(dc, old);
            done
        }
    }

    /// Puts a list inside its outline, with room so as not to cover the round corners.
    pub fn place_list(&self, list: HWND, area: &RECT) {
        let inside = paint::inset(area, self.scale(TIGHT));
        let (wide, tall) = (inside.right - inside.left, inside.bottom - inside.top);
        // SAFETY: the list is ours.
        unsafe { MoveWindow(list, inside.left, inside.top, wide, tall, 0) };
    }

    /// The outline of a list. When it is empty and hidden, `empty` shows up in its place.
    pub fn draw_list_frame(&self, dc: HDC, area: &RECT, empty: Option<&[u16]>) {
        self.brush().frame(dc, area);
        if let Some(words) = empty {
            let top = area.top + self.scale(TIGHT);
            let line = RECT {
                left: area.left + self.scale(MARGIN),
                top,
                bottom: top + self.scale(ROW),
                ..*area
            };
            let muted = self.palette.get().muted;
            self.write(dc, &line, words, Letter::Normal, muted);
        }
    }

    /// The background of a list row, the same as in the search window. Returns where to write and whether the row is selected.
    pub fn draw_row(&self, item: &DRAWITEMSTRUCT) -> (RECT, bool) {
        let (brush, dc, mut area) = (self.brush(), item.hDC, item.rcItem);
        let p = brush.palette;
        let is_chosen = item.itemState & ODS_SELECTED != 0;
        let is_hot = self.hot.get() == Some((item.hwndItem, item.itemID));
        let back = if is_chosen {
            p.chosen
        } else if is_hot {
            p.hover
        } else {
            p.back
        };
        paint::fill(dc, &area, p.back);
        let body = RECT {
            bottom: area.bottom - 1,
            ..area
        };
        let has_focus = item.itemState & ODS_FOCUS != 0 && paint::shows_focus(self.window);
        brush.body(dc, &body, back, has_focus, is_hot);
        if is_chosen {
            brush.bar(dc, &body);
        }
        // On the same line as the text of a field, which does not have the list's padding.
        area.left += self.scale(MARGIN - TIGHT);
        area.right -= self.scale(SMALL);
        (area, is_chosen)
    }

    /// A check box or, in a single choice, its little circle.
    pub fn draw_tick(&self, draw: &NMCUSTOMDRAW, is_choice: bool) -> LRESULT {
        if !paint::is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let brush = self.brush();
        let (dc, mut area, window) = (draw.hdc, draw.rc, draw.hdr.hwndFrom);
        let label = paint::label(window);
        let wide = self.with_letter(dc, Letter::Normal, || paint::width(dc, &label));
        paint::fill(dc, &area, brush.palette.back);
        // SAFETY: the call only queries.
        let has_focus = unsafe { GetFocus() } == window && paint::shows_focus(self.window);
        let around = RECT {
            right: area.left + self.scale(TIGHT + BOX + SMALL) + wide + self.scale(SMALL),
            ..area
        };
        brush.body(dc, &around, brush.palette.back, has_focus, false);
        let side = self.scale(BOX);
        let left = area.left + self.scale(TIGHT);
        let top = area.top + (area.bottom - area.top - side) / 2;
        let square = RECT {
            left,
            top,
            right: left + side,
            bottom: top + side,
        };
        let (is_on, is_hot) = (send(window, BM_GETCHECK, 0, 0) != 0, paint::is_hot(draw));
        self.with_letter(dc, Letter::Symbol, || {
            if is_choice {
                brush.radio(dc, &square, is_on, is_hot);
            } else {
                brush.check(dc, &square, is_on, is_hot);
            }
        });
        area.left = square.right + self.scale(SMALL);
        let p = brush.palette;
        let is_off = draw.uItemState & CDIS_DISABLED != 0;
        let color = if is_off { p.off } else { p.text };
        self.write(dc, &area, &label, Letter::Normal, color);
        CDRF_SKIPDEFAULT as LRESULT
    }

    /// The colors of a control that Windows itself draws.
    pub fn color(&self, dc: HDC, front: u32, back: u32) -> LRESULT {
        // SAFETY: the device context is that of the control that asked, and the brush belongs to the system.
        unsafe {
            SetTextColor(dc, front);
            SetBkColor(dc, back);
            SetDCBrushColor(dc, back);
            GetStockObject(DC_BRUSH) as LRESULT
        }
    }

    fn color_line(&self, dc: HDC, line: HWND) -> LRESULT {
        let p = self.palette.get();
        let is_strong =
            self.titles.borrow().contains(&line) || self.troubles.borrow().contains(&line);
        self.color(dc, if is_strong { p.text } else { p.muted }, p.back)
    }
}

fn row_area(list: HWND, row: u32) -> RECT {
    let mut area = RECT::default();
    send(list, LB_GETITEMRECT, row as usize, (&raw mut area) as isize);
    area
}

/// The row at this point of the monitor, if there is one.
fn row_at(list: HWND, mut at: POINT) -> Option<u32> {
    // SAFETY: the calls only query, and the point lives during them.
    unsafe {
        ScreenToClient(list, &mut at);
        if PtInRect(&super::client_area(list), at) == 0 {
            return None;
        }
        // Below the last row the answer is still that row.
        let packed = (at.y as u16 as u32) << 16 | at.x as u16 as u32;
        let row = send(list, LB_ITEMFROMPOINT, 0, packed as isize) as u32 & 0xFFFF;
        (PtInRect(&row_area(list, row), at) != 0).then_some(row)
    }
}

fn create(class: PCWSTR, title: &str, style: u32, parent: HWND, id: usize) -> HWND {
    // SAFETY: the class name is constant and the text lives during the call.
    unsafe {
        CreateWindowExW(
            0,
            class,
            wide(title).as_ptr(),
            style,
            0,
            0,
            0,
            0,
            parent,
            id as _,
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        )
    }
}

fn pump<T: Screen>(screen: &T) {
    let form = screen.form();
    let mut message = MSG::default();
    // SAFETY: the structure is only filled in and passed on.
    unsafe {
        while !form.is_over.get() {
            if GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) <= 0 {
                // The notice to quit arrives only once, and the search window also needs it.
                PostQuitMessage(0);
                break;
            }
            if !screen.key(&message) && !form.key(&message) {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            // After the control, which moves the rows around with the mouse wheel.
            form.feel(&message);
        }
    }
}

/// What the screens answer alike.
fn handle<T: Screen>(screen: &T, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let form = screen.form();
    let p = form.palette.get();
    match message {
        WM_CLOSE => form.close(),
        WM_ERASEBKGND => return Some(1),
        WM_CTLCOLORSTATIC => return Some(form.color_line(w as HDC, l as HWND)),
        WM_CTLCOLORLISTBOX => return Some(form.color(w as HDC, p.text, p.back)),
        WM_CTLCOLOREDIT => return Some(form.color(w as HDC, p.text, p.field)),
        WM_NOTIFY => {
            // SAFETY: every notice starts with an NMHDR, and its code says what the whole structure is. Here only the buttons send this one.
            unsafe {
                let header = &*(l as *const NMHDR);
                if header.code != NM_CUSTOMDRAW {
                    return None;
                }
                let (is_main, cues) = (
                    header.hwndFrom == form.main.get(),
                    paint::shows_focus(form.window),
                );
                let draw = &*(l as *const NMCUSTOMDRAW);
                return Some(form.brush().button(draw, is_main, cues));
            }
        }
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
            if p != Palette::current() {
                form.dress();
            }
            return None;
        }
        WM_DPICHANGED => {
            form.dpi.set((w & 0xFFFF) as u32);
            form.fit_dpi();
            // SAFETY: in this message `l` points to the rectangle suggested by Windows.
            unsafe {
                let to = &*(l as *const RECT);
                let (wide, tall) = (to.right - to.left, to.bottom - to.top);
                MoveWindow(form.window, to.left, to.top, wide, tall, 0);
            }
            screen.arrange();
            form.dress();
        }
        _ => return None,
    }
    Some(0)
}

unsafe extern "system" fn procedure<T: Screen>(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    // SAFETY: the stored address is that of the screen between `prepare` and the end of `run`. Before and after that, the value is null.
    unsafe {
        let screen = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const T).as_ref();
        if let Some(screen) = screen {
            let result = screen.handle(message, w, l);
            if let Some(result) = result.or_else(|| handle(screen, message, w, l)) {
                return result;
            }
        }
        DefWindowProcW(window, message, w, l)
    }
}

/// The text font, the same one in bold and the one of the symbols. Whoever asks deletes them afterwards.
fn fonts(dpi: u32) -> [HFONT; 3] {
    [
        letter(dpi, SCREEN_TEXT, false),
        letter(dpi, SCREEN_TEXT, true),
        symbols(SYMBOL * dpi as i32 / 96),
    ]
}
/// Measures the texts as the screen writes them, because a line that did not fit would be cut off without anyone noticing.
#[cfg(test)]
pub struct Ruler {
    dc: HDC,
    fonts: [HFONT; 3],
}

#[cfg(test)]
impl Ruler {
    pub fn new() -> Self {
        // SAFETY: the device context is released in `drop`.
        let dc = unsafe { GetDC(std::ptr::null_mut()) };
        let fonts = fonts(96);
        Self { dc, fonts }
    }

    pub fn fits(&self, line: &str, letter: Letter, room: i32) {
        let units = snout::fold::to_utf16(line.as_bytes());
        // SAFETY: the font exists until `drop`.
        unsafe { SelectObject(self.dc, self.fonts[letter as usize]) };
        let wide = paint::width(self.dc, &units);
        assert!(wide <= room, "{line}: {wide} in {room}");
    }
}

#[cfg(test)]
impl Drop for Ruler {
    fn drop(&mut self) {
        // SAFETY: the device context and the fonts belong to this ruler, and the device context goes out before them.
        unsafe {
            ReleaseDC(std::ptr::null_mut(), self.dc);
            for font in self.fonts {
                DeleteObject(font);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;

    #[test]
    fn row_under_the_mouse_is_found_and_empty_space_does_not_count() {
        const WIDE: i32 = 200;
        let style = (LBS_NOINTEGRALHEIGHT | LBS_HASSTRINGS) as u32 | WS_POPUP | WS_VSCROLL;
        let list = create(w!("LISTBOX"), "", style, std::ptr::null_mut(), 0);
        // SAFETY: the list belongs to this test, and does not even get to show.
        unsafe { MoveWindow(list, 0, 0, WIDE, ROW * 4, 0) };
        send(list, LB_SETITEMHEIGHT, 0, ROW as isize);
        let at = |x, y| {
            let mut point = POINT { x, y };
            // SAFETY: the call only does the math on the point.
            unsafe { ClientToScreen(list, &mut point) };
            row_at(list, point)
        };
        assert_eq!(at(5, 5), None);
        for word in ["um", "dois"] {
            send(list, LB_ADDSTRING, 0, wide(word).as_ptr() as isize);
        }
        assert_eq!(
            [at(5, 0), at(5, ROW - 1), at(5, ROW)],
            [Some(0), Some(0), Some(1)]
        );
        // Below the last row and outside the list there is nothing to light up.
        assert_eq!(
            [at(5, ROW * 2), at(-1, 5), at(5, -1), at(WIDE, 5)],
            [None; 4]
        );
        for _ in 0..20 {
            send(list, LB_ADDSTRING, 0, wide("mais").as_ptr() as isize);
        }
        send(list, LB_SETTOPINDEX, 7, 0);
        assert_eq!(at(5, ROW + 1), Some(8));
        // SAFETY: the list belongs to this test.
        unsafe { DestroyWindow(list) };
    }
}
