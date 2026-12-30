//! The hint of the empty search field.
//!
//! The Windows field has its own, but in a fixed gray that disappears in the dark theme. The rest stays with it: the keyboard, the caret, the clipboard and the screen readers.

use super::client_area;
use snout::design::{THICK, dpi_of};
use snout::fold::to_utf16;
use snout::paint::{self, Ink};
use snout::theme::Palette;
use std::cell::Cell;
use std::rc::Rc;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetDC, HDC, HFONT, ReleaseDC, SelectObject};
use windows_sys::Win32::UI::Controls::EM_SETMARGINS;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const OURS: usize = 2;

pub struct Field {
    hint: Vec<u16>,
    look: Cell<Option<(HFONT, Palette)>>,
    is_covered: Cell<bool>,
}

impl Field {
    pub fn new(hint: &str) -> Self {
        Self {
            hint: to_utf16(hint.as_bytes()),
            look: Cell::default(),
            is_covered: Cell::default(),
        }
    }

    /// Starts taking care of this field, until it ceases to exist. Only once per field.
    pub fn follow(self: &Rc<Self>, edit: HWND) {
        // SAFETY: the field is ours. The copy stored in it keeps it alive, and is let go when Windows says the field is finished.
        unsafe {
            let held = Rc::into_raw(self.clone());
            if SetWindowSubclass(edit, Some(procedure), OURS, held as usize) == 0 {
                drop(Rc::from_raw(held));
            }
        }
    }

    pub fn dress(&self, font: HFONT, palette: Palette) {
        self.look.set(Some((font, palette)));
    }

    /// The field asked for the colors, and that is what it does every time it is going to draw itself. On a click it draws itself right away, without the WM_PAINT, and covers the hint.
    pub fn covered(&self) {
        self.is_covered.set(true);
    }

    fn draw(&self, edit: HWND) {
        let Some((font, palette)) = self.look.get() else {
            return;
        };
        // SAFETY: the device context is released here, with the font it had.
        unsafe {
            if GetWindowTextLengthW(edit) > 0 {
                return;
            }
            // Without hiding the caret, the drawing would go over it.
            HideCaret(edit);
            let dc = GetDC(edit);
            let old = SelectObject(dc, font);
            self.draw_hint(dc, edit, &palette);
            SelectObject(dc, old);
            ReleaseDC(edit, dc);
            ShowCaret(edit);
        }
    }

    fn draw_hint(&self, dc: HDC, edit: HWND, palette: &Palette) {
        let ink = Ink {
            text: palette.muted,
            ..Default::default()
        };
        let all = client_area(edit);
        let mut area = all;
        // SAFETY: the width of the caret goes into a variable of the size Windows expects.
        unsafe {
            // The user may have asked Windows for a wider caret.
            let mut caret = 1_u32;
            SystemParametersInfoW(SPI_GETCARETWIDTH, 0, (&raw mut caret).cast(), 0);
            area.left += caret as i32 + THICK * dpi_of(edit) as i32 / 96;
        }
        // The field does not always erase the background first, and the hint written over itself gets thicker.
        paint::fill(dc, &all, palette.field);
        paint::text(dc, &area, &self.hint, &[], ink);
    }
}

/// Removes the padding Windows puts on the sides of the text. It comes after the field gets the font, because the padding changes with it.
pub fn flatten(edit: HWND) {
    let sides = EC_LEFTMARGIN | EC_RIGHTMARGIN;
    // SAFETY: the field is ours, and the message carries no address.
    unsafe { SendMessageW(edit, EM_SETMARGINS, sides as usize, 0) };
}

/// The height of a line, with the font the field is using.
pub fn line(edit: HWND) -> i32 {
    // SAFETY: the device context is released here, with the font it had. The field's font belongs to whoever gave it to it.
    unsafe {
        let dc = GetDC(edit);
        let old = SelectObject(dc, SendMessageW(edit, WM_GETFONT, 0, 0) as HFONT);
        let tall = paint::height(dc);
        SelectObject(dc, old);
        ReleaseDC(edit, dc);
        tall
    }
}

unsafe extern "system" fn procedure(
    edit: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    field: usize,
) -> LRESULT {
    // SAFETY: `field` is the copy `follow` stored, and it is only let go here, on the last notice the field receives.
    unsafe {
        let field = field as *const Field;
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(edit, Some(procedure), OURS);
            drop(Rc::from_raw(field));
            return DefSubclassProc(edit, message, w, l);
        }
        let result = DefSubclassProc(edit, message, w, l);
        if message == WM_ERASEBKGND {
            // It is only the start of a WM_PAINT, and our drawing waits for it.
            return result;
        }
        let field = &*field;
        if field.is_covered.take() || message == WM_PAINT {
            field.draw(edit);
        }
        result
    }
}
#[cfg(test)]
pub mod tests {
    use super::*;
    use snout::pipe::wide;
    use snout::theme::DARK;
    use std::cell::RefCell;
    use std::ops::Range;
    use windows_sys::Win32::Foundation::{COLORREF, POINT};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
        ACTCTXW, ActivateActCtx, CreateActCtxW,
    };
    use windows_sys::Win32::System::SystemServices::MK_LBUTTON;
    use windows_sys::Win32::UI::Controls::{EM_POSFROMCHAR, EM_SETSEL, WM_MOUSELEAVE};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_END, VK_LEFT};
    use windows_sys::core::{PCWSTR, w};

    pub const WIDE: i32 = 300;
    const LINE: i32 = ES_AUTOHSCROLL;
    const LINES: i32 = ES_MULTILINE | ES_CENTER | ES_AUTOVSCROLL;
    /// The field in which the pane shows a text file.
    const PAGE: i32 = ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL;

    thread_local! {
        /// The notices after which the Windows field left its blue on screen.
        static BLUE: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    fn blue() -> u32 {
        // SAFETY: the call only queries a color.
        seen(unsafe { GetSysColor(COLOR_HIGHLIGHT) })
    }

    /// Sits between the Windows field and what is ours, and looks at the screen before any fix.
    unsafe extern "system" fn spy(
        edit: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        // SAFETY: the field is the test's.
        let result = unsafe { DefSubclassProc(edit, message, w, l) };
        let is_drawing = matches!(
            message,
            WM_PAINT | WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_KEYDOWN | WM_SETFOCUS | EM_SETSEL
        );
        if is_drawing && picture(edit).contains(&blue()) {
            BLUE.with_borrow_mut(|all| all.push(message));
        }
        result
    }

    /// The color as it comes out in the picture, with red first.
    pub fn seen(color: COLORREF) -> u32 {
        color.swap_bytes() >> 8
    }

    unsafe extern "system" fn parent(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: the stored address is that of the test's field, which lives until the window's field ends.
        unsafe {
            let field = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Field).as_ref();
            match (message, field) {
                (WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC, Some(field)) => {
                    field.covered();
                    SetTextColor(w as HDC, DARK.text);
                    SetBkColor(w as HDC, DARK.field);
                    SetDCBrushColor(w as HDC, DARK.field);
                    GetStockObject(DC_BRUSH) as LRESULT
                }
                (WM_COMMAND, _) if (w >> 16) as u32 == EN_CHANGE => {
                    InvalidateRect(l as HWND, std::ptr::null(), 1);
                    0
                }
                _ => DefWindowProcW(window, message, w, l),
            }
        }
    }

    /// A transparent window that lets the mouse through, with a control of its size.
    pub fn stage(control: PCWSTR, style: u32, tall: i32) -> HWND {
        // SAFETY: the texts end in zero, and the windows go away with the test's thread.
        unsafe {
            // The test program does not carry the manifest, and without it we would get the old Windows field, which does not redraw itself with the mouse.
            let manifest = wide(concat!(env!("CARGO_MANIFEST_DIR"), r"\snout.manifest"));
            let context = ACTCTXW {
                cbSize: size_of::<ACTCTXW>() as u32,
                lpSource: manifest.as_ptr(),
                ..Default::default()
            };
            let mut cookie = 0;
            assert_ne!(ActivateActCtx(CreateActCtxW(&context), &mut cookie), 0);
            let class = WNDCLASSW {
                lpfnWndProc: Some(parent),
                lpszClassName: w!("snout_dica"),
                ..Default::default()
            };
            // The tests run in the same process, and only the first one succeeds.
            RegisterClassW(&class);
            let make = |more, class, style, wide, tall, owner| {
                let (none, name) = (std::ptr::null_mut(), std::ptr::null());
                CreateWindowExW(
                    more,
                    class,
                    name,
                    style,
                    0,
                    0,
                    wide,
                    tall,
                    owner,
                    none,
                    none,
                    name.cast(),
                )
            };
            let more = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let none = std::ptr::null_mut();
            let window = make(more, w!("snout_dica"), WS_POPUP, WIDE, tall, none);
            SetLayeredWindowAttributes(window, 0, 0, LWA_ALPHA);
            let inside = make(
                0,
                control,
                WS_CHILD | WS_VISIBLE | style,
                WIDE,
                tall,
                window,
            );
            ShowWindow(window, SW_SHOWNOACTIVATE);
            super::super::highlight::dress(&DARK);
            inside
        }
    }

    /// The same field as the program's.
    fn field(style: i32, tall: i32, hint: &str) -> HWND {
        let edit = stage(w!("EDIT"), style as u32, tall);
        // SAFETY: the texts end in zero, and the windows go away with the test's thread.
        unsafe {
            SetWindowSubclass(edit, Some(spy), 9, 0);
            let font = CreateFontW(-20, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 0, 0, w!("Segoe UI"));
            SendMessageW(edit, WM_SETFONT, font as usize, 0);
            let field = Rc::new(Field::new(hint));
            field.dress(font, DARK);
            flatten(edit);
            field.follow(edit);
            // The field keeps its copy, and only ends along with the window.
            let window = GetParent(edit);
            SetWindowLongPtrW(window, GWLP_USERDATA, Rc::as_ptr(&field) as isize);
            edit
        }
    }

    /// Handles what is in the queue, as the real window does between one notice and another.
    pub fn pump() {
        let mut message = MSG::default();
        // SAFETY: the structure is only filled in, and the windows belong to this thread.
        unsafe {
            while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
        }
    }

    /// What is on screen, without the caret, which blinks.
    pub fn picture(edit: HWND) -> Vec<u32> {
        let area = client_area(edit);
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = area.right;
        info.bmiHeader.biHeight = -area.bottom;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut out = vec![0_u32; (area.right * area.bottom) as usize];
        // SAFETY: everything created here is deleted here, and the vector has the size the structure describes.
        unsafe {
            HideCaret(edit);
            let dc = GetDC(edit);
            let copy = CreateCompatibleDC(dc);
            let image = CreateCompatibleBitmap(dc, area.right, area.bottom);
            let old = SelectObject(copy, image);
            BitBlt(copy, 0, 0, area.right, area.bottom, dc, 0, 0, SRCCOPY);
            SelectObject(copy, old);
            let (rows, to) = (area.bottom as u32, out.as_mut_ptr().cast());
            GetDIBits(copy, image, 0, rows, to, &mut info, DIB_RGB_COLORS);
            DeleteObject(image);
            DeleteDC(copy);
            ReleaseDC(edit, dc);
            ShowCaret(edit);
        }
        out.iter().map(|pixel| pixel & 0x00FF_FFFF).collect()
    }

    /// The first and the last column with something written.
    fn ends(picture: &[u32]) -> Option<(i32, i32)> {
        let used = |at: &usize| {
            let mut column = picture.iter().skip(*at).step_by(WIDE as usize);
            column.any(|pixel| *pixel != seen(DARK.field))
        };
        let first = (0..WIDE as usize).find(used)?;
        let last = (0..WIDE as usize).rev().find(used)?;
        Some((first as i32, last as i32))
    }

    #[test]
    fn field_that_ends_lets_go_of_what_was_its_own() {
        let field = Rc::new(Field::new(""));
        for _ in 0..3 {
            let (none, name) = (std::ptr::null_mut(), std::ptr::null());
            // SAFETY: the field belongs to this test, and stays off screen.
            unsafe {
                let on = HWND_MESSAGE;
                let edit = CreateWindowExW(
                    0,
                    w!("EDIT"),
                    name,
                    0,
                    0,
                    0,
                    9,
                    9,
                    on,
                    none,
                    none,
                    name.cast(),
                );
                field.follow(edit);
                assert_eq!(Rc::strong_count(&field), 2);
                DestroyWindow(edit);
            }
            assert_eq!(Rc::strong_count(&field), 1);
        }
    }
    #[test]
    fn hint_stays_until_the_first_letter_and_clears_the_caret() {
        let edit = field(LINE, 30, "Buscar arquivos");
        let send = |message, w: usize, l: isize| {
            // SAFETY: the field belongs to this test, and none of these messages carries an address.
            unsafe { SendMessageW(edit, message, w, l) };
        };
        pump();
        let empty = picture(edit);
        let (first, _) = ends(&empty).expect("no hint");
        send(WM_SETFOCUS, 0, 0);
        let mut caret = POINT::default();
        // SAFETY: the structure is only filled in.
        unsafe { GetCaretPos(&mut caret) };
        let middle = 15 << 16 | 60;
        let mut gone = Vec::new();
        for (name, message, w, l) in [
            ("ganhar o foco", WM_SETFOCUS, 0, 0),
            ("mouse em cima", WM_MOUSEMOVE, 0, middle),
            ("mouse andando", WM_MOUSEMOVE, 0, middle + 9),
            ("mouse fora", WM_MOUSELEAVE, 0, 0),
            ("clique", WM_LBUTTONDOWN, 1, middle),
            ("soltar", WM_LBUTTONUP, 0, middle),
            ("segundo clique", WM_LBUTTONDBLCLK, 1, middle),
            ("soltar de novo", WM_LBUTTONUP, 0, middle),
            ("selecionar tudo", EM_SETSEL, 0, -1),
            ("seta", WM_KEYDOWN, VK_LEFT as usize, 0),
            ("fim", WM_KEYDOWN, VK_END as usize, 0),
            ("deleting what is not there", WM_CHAR, VK_BACK as usize, 0),
            ("perder o foco", WM_KILLFOCUS, 0, 0),
        ] {
            send(message, w, l);
            pump();
            if picture(edit) != empty {
                gone.push(name);
            }
        }
        send(WM_SETFOCUS, 0, 0);
        send(WM_CHAR, 'i' as usize, 0);
        pump();
        let (_, end) = ends(&picture(edit)).expect("the letter did not show");
        assert!(end < 20, "the hint stayed behind the letter, up to {end}");
        send(WM_CHAR, VK_BACK as usize, 0);
        pump();
        assert!(picture(edit) == empty, "the hint did not come back");
        assert_eq!(gone, [""; 0], "the hint is gone or has changed");
        // The caret is one pixel wide, and there must be at least one more left before the letter.
        assert!(
            first >= caret.x + 2,
            "hint at {first}, caret at {}",
            caret.x
        );
    }

    /// Writes in the field, puts the caret in it and marks from `start` to `end`.
    fn choose(edit: HWND, text: &str, start: usize, end: isize) {
        // SAFETY: the text ends in zero, and the field belongs to this test.
        unsafe {
            SetWindowTextW(edit, wide(text).as_ptr());
            SendMessageW(edit, WM_SETFOCUS, 0, 0);
            SendMessageW(edit, EM_SETSEL, start, end);
        }
        pump();
    }

    /// Where a letter starts. It also works for the ones scrolled out of view.
    fn place(edit: HWND, at: usize) -> POINT {
        // SAFETY: in an ordinary field the message only carries the number of the letter.
        super::super::unpacked(unsafe { SendMessageW(edit, EM_POSFROMCHAR, at, 0) })
    }

    /// The columns with the color of the marked stretch. Fails if anything of Windows's blue is left.
    fn chosen_columns(picture: &[u32]) -> Vec<i32> {
        assert!(!picture.contains(&blue()), "there is still blue");
        let is_ours = |at: &i32| {
            let mut column = picture.iter().skip(*at as usize).step_by(WIDE as usize);
            column.any(|pixel| *pixel == seen(DARK.select))
        };
        (0..WIDE).filter(is_ours).collect()
    }

    #[test]
    fn marked_stretch_has_our_color_and_letters_stay_put() {
        let edit = field(LINE, 30, "");
        choose(edit, "relatório de vendas", 0, 0);
        let plain = picture(edit);
        assert!(chosen_columns(&plain).is_empty());
        choose(edit, "relatório de vendas", 3, 9);
        let marked = picture(edit);
        let columns = chosen_columns(&marked);
        let (left, right) = (place(edit, 3).x, place(edit, 9).x);
        assert_eq!(columns.first(), Some(&left));
        assert_eq!(columns.last(), Some(&right));
        // Where there was background there is still background, and where there was a letter there is still a letter.
        let tall = chosen_rows(&marked);
        for (at, (old, new)) in plain.iter().zip(&marked).enumerate() {
            let (x, y) = (at as i32 % WIDE, at as i32 / WIDE);
            let is_inside = (left..=right).contains(&x) && tall.contains(&y);
            let back = if is_inside { DARK.select } else { DARK.field };
            assert_eq!(*old == seen(DARK.field), *new == seen(back), "{x}, {y}");
        }
        // SAFETY: the field belongs to this test.
        unsafe { SendMessageW(edit, WM_KILLFOCUS, 0, 0) };
        pump();
        assert!(chosen_columns(&picture(edit)).is_empty());
    }

    /// The rows of the picture in which there is a marked stretch.
    fn chosen_rows(picture: &[u32]) -> Range<i32> {
        let mut rows = picture.chunks(WIDE as usize);
        let is_ours = |row: &[u32]| row.contains(&seen(DARK.select));
        let first = rows.position(is_ours).unwrap() as i32;
        first..first + 1 + rows.filter(|row| is_ours(row)).count() as i32
    }

    #[test]
    fn scrolled_text_marked_whole_fills_the_whole_field() {
        let edit = field(LINE, 30, "");
        choose(edit, &"nome comprido ".repeat(9), 0, -1);
        assert_eq!(chosen_columns(&picture(edit)).len(), WIDE as usize);
    }

    #[test]
    fn marking_across_two_lines_leaves_no_blue() {
        let edit = field(LINES, 60, "");
        let name = "um nome bem comprido que não cabe numa linha só";
        choose(edit, name, 4, -1);
        let picture = picture(edit);
        assert!(!chosen_columns(&picture).is_empty());
        let rows = chosen_rows(&picture);
        assert!(rows.end - rows.start > 30, "{rows:?}");
    }

    /// Covering the blue afterwards is not enough: during a drag it reaches the screen at each step of the mouse.
    #[test]
    fn blue_does_not_show_even_for_an_instant() {
        let line = "uma frase comprida que ocupa o campo de ponta a ponta";
        let page = "Lista\r\n\tpão\tdois\r\nUma frase que não cabe numa linha só";
        for (name, style, tall, text) in [
            ("uma linha", LINE, 30, line),
            ("várias linhas", LINES, 90, line),
            ("painel", PAGE, 120, page),
        ] {
            let edit = field(style, tall, "");
            choose(edit, text, 0, 0);
            BLUE.take();
            let at = |x: i32| ((tall / 2) << 16 | x) as isize;
            let send = |message, w: u32, x| {
                // SAFETY: the field belongs to this test, and none of these messages carries an address.
                unsafe { SendMessageW(edit, message, w as usize, at(x)) };
                pump();
            };
            send(WM_LBUTTONDOWN, MK_LBUTTON, 20);
            for x in (20..280).step_by(20).chain((10..280).rev().step_by(30)) {
                send(WM_MOUSEMOVE, MK_LBUTTON, x);
            }
            send(WM_MOUSEMOVE, MK_LBUTTON, 200);
            assert_eq!(BLUE.take(), [0; 0], "{name}");
            assert!(!chosen_columns(&picture(edit)).is_empty(), "{name}");
            send(WM_LBUTTONUP, 0, 200);
        }
    }
}
