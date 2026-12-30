//! The little window of the installer, the uninstaller and About: an icon, a title, a text and up to two buttons.
//!
//! The caller asks and waits for the answer, as with a message box. The window is the same from start to finish and only swaps its content.

use crate::design::*;
use crate::paint::{self, Brush, ICON, load_icon};
use crate::pipe::wide;
use crate::setup;
use crate::text::text;
use crate::theme::Palette;
use std::cell::Cell;
use std::io;
use std::sync::mpsc::{TryRecvError, channel};
use windows_sys::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, DC_BRUSH, DT_CALCRECT, DT_NOPREFIX, DT_WORDBREAK, DeleteObject, DrawTextW,
    EndPaint, GetDC, GetMonitorInfoW, GetStockObject, HDC, HFONT, InvalidateRect,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow, PAINTSTRUCT, RDW_ALLCHILDREN,
    RDW_ERASE, RDW_INVALIDATE, RedrawWindow, ReleaseDC, SelectObject, SetBkColor, SetDCBrushColor,
    SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::SS_NOPREFIX;
use windows_sys::Win32::UI::Controls::{NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, SetFocus, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("snout_panel");
const STYLE: WINDOW_STYLE = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
const TICK: usize = 1;

/// Measurements in pixels of a screen at 100%.
const WIDTH: i32 = PANEL_SIZE.0;
const HEIGHT: i32 = PANEL_SIZE.1;
const TEXT_LEFT: i32 = EDGE + BADGE + EDGE;
/// The title line is taller than the font, so it is the font that lines up with the top of the icon.
const TITLE_TOP: i32 = EDGE - TIGHT;
const BODY_TOP: i32 = TITLE_TOP + HEAD + TIGHT;
const BAR_TOP: i32 = BODY_TOP + LARGE;
/// What is below the text.
const FOOT: i32 = LARGE + BUTTON + EDGE;
/// What the window shows. A button with empty text does not appear.
#[derive(Clone, Copy, Default)]
pub struct Page<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub primary: &'a str,
    pub secondary: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Primary,
    /// The second button, Esc or closing the window.
    Secondary,
}

struct State {
    window: HWND,
    /// The window that waits for this one to close, or null.
    owner: HWND,
    /// Height in pixels of a screen at 100%. It grows if the text needs it.
    tall: Cell<i32>,
    title: HWND,
    body: HWND,
    buttons: [HWND; 2],
    choice: Cell<Option<Choice>>,
    is_busy: Cell<bool>,
    /// Position of the progress bar, which only goes back and forth: there is no way to know how much is left.
    step: Cell<i32>,
    palette: Cell<Palette>,
    fonts: Cell<[HFONT; 2]>,
    badge: Cell<HICON>,
    small: Cell<HICON>,
    dpi: Cell<u32>,
}

pub struct Panel(&'static State);

fn send(window: HWND, message: u32, w: usize, l: isize) -> isize {
    // SAFETY: the caller passes a message whose parameters are valid during the call.
    unsafe { SendMessageW(window, message, w, l) }
}

/// The Windows message without the number at the end, which only matters to programmers.
pub fn explain(error: &io::Error) -> String {
    let full = error.to_string();
    let end = full.find(" (os error ").unwrap_or(full.len());
    full[..end].to_owned()
}

impl Panel {
    pub fn open() -> io::Result<Self> {
        Self::open_over(std::ptr::null_mut())
    }

    /// Opens in the middle of another window, which does not respond while this one exists.
    #[expect(
        clippy::not_unsafe_ptr_arg_deref,
        reason = "an HWND is only the number of a window, and Windows refuses one that does not exist"
    )]
    pub fn open_over(owner: HWND) -> io::Result<Self> {
        // SAFETY: ordinary Windows interface calls, all on this thread. The `w!` texts are constants.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hIcon: LoadIconW(instance, ICON),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                lpszClassName: CLASS,
                ..Default::default()
            };
            if RegisterClassExW(&class) == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_CLASS_ALREADY_EXISTS as i32) {
                    return Err(error);
                }
            }
            let create = |class, title, style, parent, id: isize| {
                CreateWindowExW(
                    0,
                    class,
                    title,
                    style,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    0,
                    0,
                    parent,
                    id as _,
                    instance,
                    std::ptr::null(),
                )
            };
            let style = if owner.is_null() {
                STYLE
            } else {
                STYLE & !WS_MINIMIZEBOX
            };
            let window = create(CLASS, w!("Snout"), style, owner, 0);
            if window.is_null() {
                return Err(io::Error::last_os_error());
            }
            let child =
                |class, style, id| create(class, std::ptr::null(), WS_CHILD | style, window, id);
            let button = BS_PUSHBUTTON as u32 | WS_TABSTOP;
            let state = Box::leak(Box::new(State {
                window,
                owner,
                tall: Cell::new(HEIGHT),
                title: child(w!("STATIC"), WS_VISIBLE | SS_NOPREFIX, 0),
                body: child(w!("STATIC"), WS_VISIBLE | SS_NOPREFIX, 0),
                buttons: [
                    child(w!("BUTTON"), button, 1),
                    child(w!("BUTTON"), button, 2),
                ],
                choice: Cell::new(None),
                is_busy: Cell::new(false),
                step: Cell::new(0),
                palette: Cell::new(Palette::current()),
                fonts: Cell::new([std::ptr::null_mut(); 2]),
                badge: Cell::new(std::ptr::null_mut()),
                small: Cell::new(std::ptr::null_mut()),
                dpi: Cell::new(dpi_of(window)),
            }));
            SetWindowLongPtrW(window, GWLP_USERDATA, (&raw const *state) as isize);
            state.palette.get().frame(window);
            state.fit_dpi();
            state.center();
            if !owner.is_null() {
                EnableWindow(owner, 0);
            }
            Ok(Self(state))
        }
    }

    /// Shows the page and waits for the answer.
    pub fn ask(&self, page: &Page) -> Choice {
        self.0.choice.set(None);
        self.0.show(page);
        self.0.pump(|| self.0.choice.get().is_some());
        self.0.choice.get().unwrap_or(Choice::Secondary)
    }

    /// Shows the progress while `job` works on another thread. The window does not close until it finishes.
    pub fn work<T: Send + 'static>(
        &self,
        title: &str,
        job: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        self.0.is_busy.set(true);
        self.0.step.set(0);
        self.0.show(&Page {
            title,
            ..Page::default()
        });
        let (done, wait) = channel();
        std::thread::spawn(move || _ = done.send(job()));
        // SAFETY: the window is ours. The timer is what wakes the loop below, besides moving the bar.
        unsafe { SetTimer(self.0.window, TICK, 16, None) };
        let mut result = Err(TryRecvError::Empty);
        self.0.pump(|| {
            result = wait.try_recv();
            !matches!(result, Err(TryRecvError::Empty))
        });
        // SAFETY: the window and the timer are ours.
        unsafe { KillTimer(self.0.window, TICK) };
        self.0.is_busy.set(false);
        result.expect("the task ended without a result")
    }

    /// Asks, does it and tells how it went. Answering "No" to Windows goes back to the question. Returns what was chosen on the last page, or `None` if nothing was done.
    pub fn guide(
        &self,
        start: &Page,
        doing: &str,
        job: fn() -> io::Result<()>,
        done: &Page,
    ) -> Option<Choice> {
        let mut reason = String::new();
        loop {
            let failed = Page {
                title: text().failed,
                body: &reason,
                primary: text().retry,
                secondary: text().close,
            };
            let page = if reason.is_empty() { start } else { &failed };
            if self.ask(page) == Choice::Secondary {
                return None;
            }
            match self.work(doing, job) {
                Ok(()) => return Some(self.ask(done)),
                Err(e) if setup::was_refused(&e) => reason.clear(),
                Err(e) => reason = explain(&e),
            }
        }
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        let state = self.0;
        // SAFETY: the window, the fonts and the icons are ours. The `State` stays, because Windows still sends messages during destruction.
        unsafe {
            // Before closing this one, otherwise Windows hands the turn to another program's window.
            if !state.owner.is_null() {
                EnableWindow(state.owner, 1);
            }
            DestroyWindow(state.window);
            for font in state.fonts.replace([std::ptr::null_mut(); 2]) {
                DeleteObject(font);
            }
            for icon in [&state.badge, &state.small] {
                DestroyIcon(icon.replace(std::ptr::null_mut()));
            }
        }
    }
}

impl State {
    fn scale(&self, n: i32) -> i32 {
        self.brush().scale(n)
    }

    fn brush(&self) -> Brush {
        Brush {
            palette: self.palette.get(),
            dpi: self.dpi.get(),
        }
    }

    /// The amber button. When there is only one, it is that one.
    fn main(&self) -> HWND {
        let [primary, secondary] = self.buttons;
        if Self::is_shown(primary) {
            primary
        } else {
            secondary
        }
    }

    fn pump(&self, mut is_over: impl FnMut() -> bool) {
        let mut message = MSG::default();
        // SAFETY: the structure is only filled in and passed on.
        unsafe {
            while !is_over() {
                if GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) <= 0 {
                    // The quit message arrives only once, and whoever is around needs it too.
                    PostQuitMessage(0);
                    break;
                }
                if message.message != WM_KEYDOWN || !self.key(message.wParam as u16) {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }

    fn is_shown(window: HWND) -> bool {
        // SAFETY: the call only queries a button of ours. `IsWindowVisible` will not do: it also looks at the surrounding window, which has not appeared yet on the first page.
        unsafe { GetWindowLongPtrW(window, GWL_STYLE) as u32 & WS_VISIBLE != 0 }
    }

    fn key(&self, key: u16) -> bool {
        if self.is_busy.get() {
            return false;
        }
        let [primary, secondary] = self.buttons;
        // SAFETY: the calls only query and move the focus between buttons of ours.
        unsafe {
            let focus = GetFocus();
            match key {
                VK_ESCAPE => self.choice.set(Some(Choice::Secondary)),
                VK_RETURN if focus == secondary || !Self::is_shown(primary) => {
                    self.choice.set(Some(Choice::Secondary));
                }
                VK_RETURN => self.choice.set(Some(Choice::Primary)),
                VK_TAB | VK_LEFT | VK_RIGHT => {
                    // The focus outline only shows for whoever is using the keyboard.
                    let show = UIS_CLEAR | UISF_HIDEFOCUS << 16;
                    send(self.window, WM_CHANGEUISTATE, show as usize, 0);
                    let next = if focus == primary { secondary } else { primary };
                    if Self::is_shown(next) {
                        SetFocus(next);
                    }
                }
                _ => return false,
            }
        }
        true
    }

    fn show(&self, page: &Page) {
        // SAFETY: the windows are ours and the texts live during the calls.
        unsafe {
            SetWindowTextW(self.title, wide(page.title).as_ptr());
            SetWindowTextW(self.body, wide(page.body).as_ptr());
            let labels = [page.primary, page.secondary];
            for (button, label) in self.buttons.into_iter().zip(labels) {
                SetWindowTextW(button, wide(label).as_ptr());
                EnableWindow(button, !label.is_empty() as i32);
                let how = if label.is_empty() { SW_HIDE } else { SW_SHOWNA };
                ShowWindow(button, how);
            }
            self.fit_body();
            self.arrange();
            ShowWindow(self.window, SW_SHOWNORMAL);
            let first = if page.primary.is_empty() { 1 } else { 0 };
            if Self::is_shown(self.buttons[first]) {
                SetFocus(self.buttons[first]);
            }
            self.redraw();
        }
    }

    fn redraw(&self) {
        // SAFETY: the window is ours.
        unsafe {
            RedrawWindow(
                self.window,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
            );
        }
    }

    /// Everything that depends on the monitor's scale.
    fn fit_dpi(&self) {
        let dpi = self.dpi.get();
        // SAFETY: the old fonts and icons are only destroyed after being replaced.
        unsafe {
            let normal = letter(dpi, SCREEN_TEXT, false);
            let big = letter(dpi, HEAD_TEXT, true);
            let old = self.fonts.replace([normal, big]);
            let [primary, secondary] = self.buttons;
            for window in [self.body, primary, secondary] {
                send(window, WM_SETFONT, normal as usize, 0);
            }
            send(self.title, WM_SETFONT, big as usize, 0);
            for font in old.into_iter().filter(|f| !f.is_null()) {
                DeleteObject(font);
            }
            let badge = self.badge.replace(load_icon(self.scale(BADGE)));
            let side = GetSystemMetricsForDpi(SM_CXSMICON, dpi);
            let small = self.small.replace(load_icon(side));
            let shown = self.small.get() as isize;
            send(self.window, WM_SETICON, ICON_SMALL as usize, shown);
            for icon in [badge, small].into_iter().filter(|i| !i.is_null()) {
                DestroyIcon(icon);
            }
        }
    }

    /// Gives the window the height the text needs.
    fn fit_body(&self) {
        let mut area = RECT {
            right: self.scale(WIDTH - TEXT_LEFT - EDGE),
            ..Default::default()
        };
        // SAFETY: the buffer has the size passed, counting the final zero, and with DT_CALCRECT the text is only measured.
        unsafe {
            let mut units = vec![0; GetWindowTextLengthW(self.body) as usize + 1];
            GetWindowTextW(self.body, units.as_mut_ptr(), units.len() as i32);
            let how = DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX;
            self.with_dc(self.body, |dc| {
                DrawTextW(dc, units.as_ptr(), -1, &mut area, how);
            });
        }
        let tall = tall_for(area.bottom * 96 / self.dpi.get() as i32 + 1);
        if self.tall.replace(tall) != tall {
            self.center();
        }
    }

    fn center(&self) {
        let size = [WIDTH, self.tall.get()].map(|n| self.scale(n));
        center(self.window, self.owner, STYLE, size, self.dpi.get());
    }
    fn arrange(&self) {
        let place = |window, left, top, wide, tall| {
            // SAFETY: the window is ours.
            unsafe { MoveWindow(window, left, top, wide, tall, 0) };
        };
        let s = |n| self.scale(n);
        let (left, room) = (s(TEXT_LEFT), s(WIDTH - TEXT_LEFT - EDGE));
        place(self.title, left, s(TITLE_TOP), room, s(HEAD));
        let foot = s(self.tall.get() - EDGE - BUTTON);
        // SAFETY: the call only measures the text of a control of ours.
        let is_empty = unsafe { GetWindowTextLengthW(self.body) } == 0;
        let body = body_height(is_empty, self.tall.get());
        place(self.body, left, s(BODY_TOP), room, s(body));
        let mut right = s(WIDTH - EDGE);
        for button in self.buttons.into_iter().rev() {
            if Self::is_shown(button) {
                let label = paint::label(button);
                let mut wide = 0;
                self.with_dc(button, |dc| wide = paint::width(dc, &label));
                let wide = (wide + s(LARGE) * 2).max(s(BUTTON_WIDTH));
                place(button, right - wide, foot, wide, s(BUTTON));
                right -= wide + s(SMALL);
            }
        }
    }

    /// Lends a window's device context, already with the text's font.
    fn with_dc(&self, window: HWND, draw: impl FnOnce(HDC)) {
        // SAFETY: the device context is returned right after use, with the font it had.
        unsafe {
            let dc = GetDC(window);
            let old = SelectObject(dc, self.fonts.get()[0]);
            draw(dc);
            SelectObject(dc, old);
            ReleaseDC(window, dc);
        }
    }

    fn draw_bar(&self, dc: HDC) {
        let top = self.scale(BAR_TOP);
        let area = RECT {
            left: self.scale(TEXT_LEFT),
            top,
            right: self.scale(WIDTH - EDGE),
            bottom: top + self.scale(TIGHT),
        };
        draw_bar(dc, &area, &self.palette.get(), self.step.get());
    }
    fn paint(&self) {
        let mut info = PAINTSTRUCT::default();
        // SAFETY: the device context is valid between the start and the end of painting.
        unsafe {
            let dc = BeginPaint(self.window, &mut info);
            paint::fill(dc, &info.rcPaint, self.palette.get().back);
            let (edge, side) = (self.scale(EDGE), self.scale(BADGE));
            let none = std::ptr::null_mut();
            DrawIconEx(
                dc,
                edge,
                edge,
                self.badge.get(),
                side,
                side,
                0,
                none,
                DI_NORMAL,
            );
            if self.is_busy.get() {
                self.draw_bar(dc);
            }
            EndPaint(self.window, &info);
        }
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND if w as u32 >> 16 == BN_CLICKED => match w & 0xFFFF {
                1 => self.choice.set(Some(Choice::Primary)),
                2 => self.choice.set(Some(Choice::Secondary)),
                _ => return None,
            },
            WM_CLOSE => {
                if !self.is_busy.get() {
                    self.choice.set(Some(Choice::Secondary));
                }
            }
            WM_TIMER => {
                self.step.set(self.step.get() + self.scale(TIGHT).max(1));
                self.with_dc(self.window, |dc| self.draw_bar(dc));
            }
            WM_ERASEBKGND => return Some(1),
            WM_PAINT => self.paint(),
            // SAFETY: every notification starts with an NMHDR, and its code says what the whole structure is. Here only the buttons send this one.
            WM_NOTIFY => unsafe {
                let header = &*(l as *const NMHDR);
                if header.code != NM_CUSTOMDRAW {
                    return None;
                }
                let is_main = header.hwndFrom == self.main();
                let cues = paint::shows_focus(self.window);
                let draw = &*(l as *const NMCUSTOMDRAW);
                return Some(self.brush().button(draw, is_main, cues));
            },
            WM_CTLCOLORSTATIC => {
                let p = self.palette.get();
                let is_body = l as HWND == self.body;
                // SAFETY: the device context belongs to the control that asked, and the brush is the system's.
                unsafe {
                    let dc = w as HDC;
                    SetTextColor(dc, if is_body { p.muted } else { p.text });
                    SetBkColor(dc, p.back);
                    SetDCBrushColor(dc, p.back);
                    return Some(GetStockObject(DC_BRUSH) as LRESULT);
                }
            }
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                self.palette.set(Palette::current());
                self.palette.get().frame(self.window);
                self.redraw();
                return None;
            }
            WM_DPICHANGED => {
                self.dpi.set((w & 0xFFFF) as u32);
                self.fit_dpi();
                // SAFETY: in this message `l` points to the rectangle suggested by Windows.
                unsafe {
                    let to = &*(l as *const RECT);
                    let (wide, tall) = (to.right - to.left, to.bottom - to.top);
                    MoveWindow(self.window, to.left, to.top, wide, tall, 0);
                    InvalidateRect(self.window, std::ptr::null(), 0);
                }
                self.arrange();
                self.redraw();
            }
            _ => return None,
        }
        Some(0)
    }
}

/// Puts the window in the middle of the screen, or of the window of whoever opened it, with this size inside and without leaving the monitor.
#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "an HWND is only the number of a window, and Windows refuses one that does not exist"
)]
pub fn center(window: HWND, owner: HWND, style: WINDOW_STYLE, size: [i32; 2], dpi: u32) {
    let mut outer = RECT::default();
    [outer.right, outer.bottom] = size;
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structures are only filled in and the window is ours.
    unsafe {
        AdjustWindowRectExForDpi(&mut outer, style, 0, 0, dpi);
        // With no owner, it is the primary monitor.
        GetMonitorInfoW(
            MonitorFromWindow(owner, MONITOR_DEFAULTTOPRIMARY),
            &mut monitor,
        );
        let mut area = monitor.rcWork;
        if !owner.is_null() {
            GetWindowRect(owner, &mut area);
        }
        let [wide, tall] = [outer.right - outer.left, outer.bottom - outer.top];
        let [left, top] = middle(&area, &monitor.rcWork, [wide, tall]);
        SetWindowPos(
            window,
            std::ptr::null_mut(),
            left,
            top,
            wide,
            tall,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// The corner of a window of this size in the middle of `area`, pulled back if it goes past `screen`. If it is bigger than the monitor, what is seen is the start, where the title is.
fn middle(area: &RECT, screen: &RECT, [wide, tall]: [i32; 2]) -> [i32; 2] {
    let put = |from: i32, to: i32, first: i32, last: i32, size: i32| {
        (from + (to - from - size) / 2).min(last - size).max(first)
    };
    [
        put(area.left, area.right, screen.left, screen.right, wide),
        put(area.top, area.bottom, screen.top, screen.bottom, tall),
    ]
}

/// Height of the text. Empty it takes up nothing, otherwise it would cover the progress bar, which sits in the same place.
fn body_height(is_empty: bool, tall: i32) -> i32 {
    if is_empty { 0 } else { tall - FOOT - BODY_TOP }
}

/// The window's height for a text of this height.
fn tall_for(body: i32) -> i32 {
    (BODY_TOP + body + FOOT).max(HEIGHT)
}

/// Draws the bar in three pieces that do not overlap, so it does not flicker.
fn draw_bar(dc: HDC, area: &RECT, p: &Palette, step: i32) {
    let room = area.right - area.left;
    let long = room / 4;
    let start = area.left + swing(step, room - long);
    let part = |left, right, color| {
        let part = RECT {
            left,
            right,
            ..*area
        };
        if color != p.line || !p.is_system {
            return paint::fill(dc, &part, color);
        }
        // In high contrast the track is the color of the text, and the accent does not show on it. It becomes a thread, and what moves is thicker.
        let middle = (part.top + part.bottom) / 2;
        for (top, bottom, color) in [
            (part.top, middle, p.back),
            (middle, middle + 1, p.line),
            (middle + 1, part.bottom, p.back),
        ] {
            paint::fill(
                dc,
                &RECT {
                    top,
                    bottom,
                    ..part
                },
                color,
            );
        }
    };
    part(area.left, start, p.line);
    part(start, start + long, p.accent);
    part(start + long, area.right, p.line);
}
/// Goes from 0 to `end` and back, without stopping.
fn swing(step: i32, end: i32) -> i32 {
    let end = end.max(1);
    let at = step.rem_euclid(2 * end);
    at.min(2 * end - at)
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the stored address is that of a `State` that is never freed. Before it exists, the value is null.
    unsafe {
        let state = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const State).as_ref();
        if let Some(result) = state.and_then(|s| s.handle(message, w, l)) {
            return result;
        }
        DefWindowProcW(window, message, w, l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::tests::on_paper;
    use crate::theme::tests::contrast;
    use crate::theme::{DARK, LIGHT, contrasts};
    use windows_sys::Win32::Graphics::Gdi::GetPixel;

    #[test]
    fn error_appears_without_the_number() {
        let error = io::Error::from_raw_os_error(5);
        let shown = explain(&error);
        assert!(!shown.is_empty() && !shown.contains("os error"), "{shown}");
        assert_eq!(explain(&io::Error::other("sem número")), "sem número");
    }

    #[test]
    fn window_centered_on_another_stays_on_the_monitor() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let screen = rect(0, 0, 1920, 1040);
        let at = |area: RECT, size| middle(&area, &screen, size);
        assert_eq!(at(rect(400, 200, 1400, 800), [800, 500]), [500, 250]);
        assert_eq!(at(rect(0, 0, 500, 300), [800, 500]), [0, 0]);
        assert_eq!(at(rect(1500, 700, 1920, 1040), [800, 500]), [1120, 540]);
        assert_eq!(at(screen, [2000, 1200]), [0, 0]);
        // A second monitor to the left of the primary one.
        let left = rect(-1280, 100, 0, 1084);
        assert_eq!(
            middle(&rect(-1280, 100, -900, 500), &left, [800, 500]),
            [-1280, 100]
        );
    }

    #[test]
    fn empty_text_does_not_cover_the_bar() {
        assert!(BODY_TOP + body_height(true, HEIGHT) <= BAR_TOP);
        assert!(BODY_TOP + body_height(false, HEIGHT) > BAR_TOP);
    }

    #[test]
    fn window_grows_only_if_the_text_needs_it() {
        assert_eq!(tall_for(20), HEIGHT);
        for body in [20, 152, 153, 400] {
            assert!(body_height(false, tall_for(body)) >= body, "{body}");
        }
    }

    /// The installer and the uninstaller switch pages, and a window that changed height midway would jump on the screen.
    #[test]
    fn installer_pages_all_have_the_same_height() {
        for t in crate::text::BOTH {
            let plans = [t.plan, t.update_plan].map(|plan| format!("{}\n\n{plan}", t.tagline));
            let pages = [
                &plans[0],
                &plans[1],
                t.ready_body,
                t.updated_body,
                t.uninstall_body,
                t.removed_body,
            ];
            for dpi in [96, 144] {
                for body in pages {
                    let tall = tall_of(body, dpi);
                    assert_eq!(tall_for(tall), HEIGHT, "{dpi}, {tall}: {body}");
                }
            }
        }
    }

    /// About has to say what the program does, and not just repeat the installer's opening sentence, without turning into a page.
    #[test]
    fn about_introduces_the_program_and_fits_the_window() {
        for t in crate::text::BOTH {
            let body = t.about_body.replace('*', "10.20.30");
            let parts: Vec<&str> = body.split("\n\n").collect();
            let [what, how, who] = parts[..] else {
                panic!("three parts: {body}");
            };
            assert!(what.len() > t.tagline.len(), "{what}");
            assert!(how.contains("Rust") && how.contains("internet"), "{how}");
            assert_eq!(t.about_body.matches('*').count(), 1);
            assert!(who.contains("10.20.30") && who.contains("Thomas Solcia"));
            for dpi in [96, 144] {
                let tall = tall_for(tall_of(&body, dpi));
                assert!(tall <= WIDTH * 2 / 3, "{dpi}, {tall}: {body}");
            }
        }
    }

    /// The height of a text at the window's width, in pixels of a screen at 100%.
    fn tall_of(body: &str, dpi: i32) -> i32 {
        let mut area = RECT {
            right: (WIDTH - TEXT_LEFT - EDGE) * dpi / 96,
            ..Default::default()
        };
        let units = wide(body);
        // SAFETY: the device context is returned here, with the font it had, and with DT_CALCRECT the text is only measured.
        unsafe {
            let font = letter(dpi as u32, SCREEN_TEXT, false);
            let dc = GetDC(std::ptr::null_mut());
            let old = SelectObject(dc, font);
            let how = DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX;
            DrawTextW(dc, units.as_ptr(), -1, &mut area, how);
            SelectObject(dc, old);
            ReleaseDC(std::ptr::null_mut(), dc);
            DeleteObject(font);
        }
        area.bottom * 96 / dpi + 1
    }

    #[test]
    fn moving_piece_is_visible_in_every_theme() {
        let both = [("dark", DARK), ("light", LIGHT)];
        on_paper(|dc| {
            for (name, p) in both.into_iter().chain(contrasts()) {
                let area = RECT {
                    left: 0,
                    top: 10,
                    right: 200,
                    bottom: 14,
                };
                draw_bar(dc, &area, &p, 60);
                // SAFETY: the call only reads a pixel of the surface.
                let at = |x, y| unsafe { GetPixel(dc, x, y) };
                assert_eq!(at(80, 10), p.accent, "{name}");
                for x in [30, 170] {
                    let got = contrast(at(80, 10), at(x, 10));
                    assert!(got >= 2.5, "{name}, {x}: {got:.2}");
                    // The track can be seen too, so one knows how far it goes.
                    assert!((10..14).any(|y| at(x, y) != p.back), "{name}, {x}");
                }
            }
        });
    }

    #[test]
    fn bar_goes_back_and_forth_without_leaving_the_track() {
        assert_eq!(
            [0, 10, 90, 100, 110, 200, 210].map(|n| swing(n, 100)),
            [0, 10, 90, 100, 90, 0, 10]
        );
        assert!((0..500).all(|n| (0..=7).contains(&swing(n, 7))));
        assert_eq!(swing(50, 0), 0);
    }
}
