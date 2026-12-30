//! The drawing of the parts that have Snout's look: the list row, the text field, the checkbox and the buttons. It is the same in every window, and the measurements come from `design`.

#![expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "an HDC or HWND is only the number of a sheet or a window, and Windows refuses one that does not exist"
)]

use crate::design::*;
use crate::fold::to_utf16;
use crate::theme::Palette;
use std::ops::Range;
use windows_sys::Win32::Foundation::{COLORREF, HWND, LRESULT, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, ETO_CLIPPED, ETO_OPAQUE, EndPaint, ExtTextOutW,
    GetTextExtentExPointW, GetTextMetricsW, HDC, PAINTSTRUCT, SRCCOPY, SelectObject, SetBkColor,
    SetBkMode, SetDIBitsToDevice, SetTextColor, TEXTMETRICW, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    CDDS_PREERASE, CDDS_PREPAINT, CDIS_DISABLED, CDIS_HOT, CDIS_SELECTED, CDRF_DODEFAULT,
    CDRF_SKIPDEFAULT, LoadIconWithScaleDown, NMCUSTOMDRAW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowTextW, HICON, SendMessageW, UISF_HIDEFOCUS, WM_GETFONT, WM_QUERYUISTATE,
};

/// Number of the icon in the program's resources.
pub const ICON: windows_sys::core::PCWSTR = 1 as _;
const DOTS: u16 = '…' as u16;

/// Our icon, at this size. When there is no exact drawing, the next larger one is scaled down carefully, something `LoadImageW` does not do. Whoever asks destroys it later.
pub fn load_icon(side: i32) -> HICON {
    let mut icon = std::ptr::null_mut();
    // SAFETY: the icon comes from the program's own resources. If it fails, `icon` stays null and nothing is drawn.
    unsafe {
        let program = GetModuleHandleW(std::ptr::null());
        LoadIconWithScaleDown(program, ICON, side, side, &mut icon);
    }
    icon
}

/// Handles a WM_PAINT by drawing on a separate surface and passing it all to the screen at once, so nothing flickers.
pub fn buffered(window: HWND, draw: impl FnOnce(HDC, &RECT)) {
    let (mut area, mut job) = (RECT::default(), PAINTSTRUCT::default());
    // SAFETY: the surfaces and the image are returned here, after the surface gets back the image it had.
    unsafe {
        GetClientRect(window, &mut area);
        let screen = BeginPaint(window, &mut job);
        let dc = CreateCompatibleDC(screen);
        let paper = CreateCompatibleBitmap(screen, area.right, area.bottom);
        let old = SelectObject(dc, paper);
        draw(dc, &area);
        BitBlt(screen, 0, 0, area.right, area.bottom, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(paper);
        DeleteDC(dc);
        EndPaint(window, &job);
    }
}

pub fn fill(dc: HDC, area: &RECT, color: COLORREF) {
    // SAFETY: without text, the call only paints the rectangle.
    unsafe {
        SetBkColor(dc, color);
        ExtTextOutW(
            dc,
            0,
            0,
            ETO_OPAQUE,
            area,
            std::ptr::null(),
            0,
            std::ptr::null(),
        );
    }
}

/// How many units fit in `room` and how much they take up.
fn measure(dc: HDC, units: &[u16], room: i32) -> (usize, i32) {
    let (mut fits, mut size) = (0, SIZE::default());
    // SAFETY: the text has the size passed and the outputs are only filled in.
    unsafe {
        GetTextExtentExPointW(
            dc,
            units.as_ptr(),
            units.len() as i32,
            room.max(0),
            &mut fits,
            std::ptr::null_mut(),
            &mut size,
        );
    }
    (fits as usize, size.cx)
}

pub fn width(dc: HDC, units: &[u16]) -> i32 {
    if units.is_empty() {
        0
    } else {
        measure(dc, units, i32::MAX).1
    }
}

pub fn height(dc: HDC) -> i32 {
    let mut metrics = TEXTMETRICW::default();
    // SAFETY: the structure is only filled in.
    unsafe { GetTextMetricsW(dc, &mut metrics) };
    metrics.tmHeight
}

/// Replaces the end with an ellipsis if it does not fit. Also returns how much of the original remained.
fn shorten(dc: HDC, units: &[u16], room: i32) -> (Vec<u16>, usize) {
    if units.is_empty() || width(dc, units) <= room {
        return (units.to_vec(), units.len());
    }
    let (mut keep, _) = measure(dc, units, room - width(dc, &[DOTS]));
    if keep > 0 && (0xD800..0xDC00).contains(&units[keep - 1]) {
        keep -= 1;
    }
    let mut out = units[..keep].to_vec();
    out.push(DOTS);
    (out, keep)
}

#[derive(Clone, Copy, Default)]
pub struct Ink {
    pub text: COLORREF,
    /// What is behind the text, to round off the highlight.
    pub back: COLORREF,
    pub mark: COLORREF,
    pub on_mark: COLORREF,
}

/// Writes at mid-height of `area`, with the stretches in `marks` highlighted.
pub fn text(dc: HDC, area: &RECT, units: &[u16], marks: &[Range<usize>], ink: Ink) {
    let (shown, keep) = shorten(dc, units, area.right - area.left);
    let tall = height(dc);
    let top = area.top + (area.bottom - area.top - tall) / 2;
    let write = |options, clip: &RECT| {
        // SAFETY: the text has the size passed and the rectangle lives for the duration of the call.
        unsafe {
            ExtTextOutW(
                dc,
                area.left,
                top,
                options,
                clip,
                shown.as_ptr(),
                shown.len() as u32,
                std::ptr::null(),
            );
        }
    };
    // SAFETY: the calls only change how the text is drawn.
    unsafe {
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, ink.text);
    }
    write(ETO_CLIPPED, area);
    for mark in marks {
        let (start, end) = (mark.start.min(keep), mark.end.min(keep));
        if start == end {
            continue;
        }
        // The whole text is written again, but only shows inside the highlight. This way the letters stay where they were.
        let clip = RECT {
            left: area.left + width(dc, &shown[..start]),
            top: top.max(area.top),
            right: (area.left + width(dc, &shown[..end])).min(area.right),
            bottom: (top + tall).min(area.bottom),
        };
        Round {
            back: ink.mark,
            line: ink.mark,
            edge: 0,
            around: ink.back,
            radius: tall / 5,
            under: None,
        }
        .draw(dc, &clip);
        // SAFETY: the call only changes the color.
        unsafe { SetTextColor(dc, ink.on_mark) };
        write(ETO_CLIPPED, &clip);
    }
}

/// A sentence in up to `most` lines that fit in `room`, broken only at spaces. A word longer than the line stays alone on it.
pub fn lines(dc: HDC, units: &[u16], room: i32, most: usize) -> Vec<&[u16]> {
    let is_space = |unit: &u16| *unit == b' ' as u16;
    let (mut out, mut rest) = (Vec::new(), units);
    while out.len() + 1 < most && width(dc, rest) > room {
        let (fits, _) = measure(dc, rest, room);
        let at = rest[..rest.len().min(fits + 1)].iter().rposition(is_space);
        let Some(at) = at.or_else(|| rest.iter().position(is_space)) else {
            break;
        };
        out.push(&rest[..at]);
        rest = &rest[at + 1..];
    }
    out.push(rest);
    out
}

/// Where the first line of a text that does not fit in `room` ends: after a space or hyphen, if there is one near the end, or wherever it can.
fn split(dc: HDC, units: &[u16], room: i32) -> usize {
    if units.is_empty() {
        return 0;
    }
    let (fits, _) = measure(dc, units, room);
    if fits >= units.len() {
        return units.len();
    }
    // The period only serves if there is no other place, because it is almost always the extension's.
    for pauses in [&b" -_"[..], b".,"] {
        let is_pause = |unit: &u16| u8::try_from(*unit).is_ok_and(|b| pauses.contains(&b));
        if let Some(at) = units[..fits].iter().rposition(is_pause) {
            let cut = at + 1;
            if cut * 2 >= fits || width(dc, &units[cut..]) <= room {
                return cut;
            }
        }
    }
    let is_half = fits > 0 && (0xD800..0xDC00).contains(&units[fits - 1]);
    fits - is_half as usize
}
/// Writes a name in the center of `area`, on up to two lines.
pub fn name(dc: HDC, area: &RECT, units: &[u16], marks: &[Range<usize>], ink: Ink) {
    let (room, tall) = (area.right - area.left, height(dc));
    let cut = split(dc, units, room);
    let mut top = area.top;
    for part in [0..cut, cut..units.len()] {
        if part.is_empty() {
            continue;
        }
        let place = |at: usize| at.clamp(part.start, part.end) - part.start;
        let marks: Vec<_> = marks.iter().map(|m| place(m.start)..place(m.end)).collect();
        let units = &units[part.clone()];
        let wide = width(dc, units).min(room);
        let left = area.left + (room - wide) / 2;
        let line = RECT {
            left,
            top,
            right: left + wide,
            bottom: top + tall,
        };
        text(dc, &line, units, &marks, ink);
        top += tall;
    }
}

/// The largest corner we draw: that of 6 on a monitor at 500%.
const ROUNDEST: usize = 32;

/// A rectangle with rounded corners. GDI only makes these corners jagged, so all four are computed pixel by pixel.
#[derive(Clone, Copy)]
pub struct Round {
    pub back: COLORREF,
    pub line: COLORREF,
    /// The thickness of the outline.
    pub edge: i32,
    pub around: COLORREF,
    pub radius: i32,
    /// The color and thickness of the bottom line.
    pub under: Option<(COLORREF, i32)>,
}

/// `much` goes from 0, only the first one, to 1, only the second.
fn mix(a: COLORREF, b: COLORREF, much: f32) -> COLORREF {
    let part = |shift: u32| {
        let (a, b) = ((a >> shift & 0xFF) as f32, (b >> shift & 0xFF) as f32);
        ((a + (b - a) * much).round() as u32) << shift
    };
    part(0) | part(8) | part(16)
}

impl Round {
    pub fn draw(&self, dc: HDC, area: &RECT) {
        let (wide, tall) = (area.right - area.left, area.bottom - area.top);
        if wide <= 0 || tall <= 0 {
            return;
        }
        fill(dc, area, self.line);
        if self.back != self.line {
            fill(dc, &inset(area, self.edge), self.back);
        }
        if let Some((color, thick)) = self.under {
            let top = area.bottom - thick;
            fill(dc, &RECT { top, ..*area }, color);
        }
        let side = self.radius.min(wide / 2).min(tall / 2).min(ROUNDEST as i32);
        if side <= 0 {
            return;
        }
        for is_right in [false, true] {
            for is_low in [false, true] {
                self.corner(dc, area, side, is_right, is_low);
            }
        }
    }

    fn corner(&self, dc: HDC, area: &RECT, side: i32, is_right: bool, is_low: bool) {
        let mut dots = [0_u32; ROUNDEST * ROUNDEST];
        for (at, dot) in dots[..(side * side) as usize].iter_mut().enumerate() {
            let (x, y) = (at as i32 % side, at as i32 / side);
            // Counted from the corner of the rectangle, whichever it is.
            let x = if is_right { side - 1 - x } else { x };
            let y = if is_low { side - 1 - y } else { y };
            let part = |n: i32| side as f32 - n as f32 - 0.5;
            let far = part(x).hypot(part(y));
            let reach = |radius: i32| (radius as f32 - far + 0.5).clamp(0.0, 1.0);
            let body = match self.under {
                Some((color, thick)) if is_low && y < thick => color,
                _ => mix(self.line, self.back, reach(side - self.edge)),
            };
            // The image stores blue first, and the Windows color stores red first.
            *dot = mix(self.around, body, reach(side)).swap_bytes() >> 8;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side,
                biHeight: -side,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let left = if is_right {
            area.right - side
        } else {
            area.left
        };
        let top = if is_low { area.bottom - side } else { area.top };
        let (wide, rows) = (side as u32, side as u32);
        // SAFETY: the image has the size the structure describes, and both live for the duration of the call.
        unsafe {
            let dots = dots.as_ptr().cast();
            SetDIBitsToDevice(
                dc,
                left,
                top,
                wide,
                rows,
                0,
                0,
                0,
                rows,
                dots,
                &info,
                DIB_RGB_COLORS,
            );
        }
    }
}

/// A symbol in the middle of `area`, with whatever font is already selected.
pub fn symbol(dc: HDC, area: &RECT, symbol: u16, color: COLORREF) {
    let ink = Ink {
        text: color,
        ..Ink::default()
    };
    let mut place = *area;
    place.left += (area.right - area.left - width(dc, &[symbol])) / 2;
    text(dc, &place, &[symbol], &[], ink);
}

/// The focus outline only shows for whoever is using the keyboard.
pub fn shows_focus(window: HWND) -> bool {
    // SAFETY: the message only queries, and takes no address.
    unsafe { SendMessageW(window, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0 }
}

/// Whether this is the notification in which a button is drawn. Whoever dismisses Windows before it clears the background is not asked again, so the whole drawing is done on the first one.
pub fn is_time(draw: &NMCUSTOMDRAW) -> bool {
    matches!(draw.dwDrawStage, CDDS_PREERASE | CDDS_PREPAINT)
}

/// Whether the mouse is over a button that responds to it, or pressing it.
pub fn is_hot(draw: &NMCUSTOMDRAW) -> bool {
    draw.uItemState & CDIS_DISABLED == 0 && draw.uItemState & (CDIS_HOT | CDIS_SELECTED) != 0
}

/// The background, outline and text of a button in this state.
fn dress(p: &Palette, is_main: bool, state: u32) -> [COLORREF; 3] {
    let is = |what: u32| state & what != 0;
    if is(CDIS_DISABLED) {
        return [p.back, p.hover, p.off];
    }
    // In high contrast there is no shade between the background and the selected. Under the mouse, the selected text and background colors swap places, so an ordinary button does not pass for the main one.
    if p.is_system && (is_main && is(CDIS_SELECTED) || is(CDIS_HOT) && !is(CDIS_SELECTED)) {
        return [p.on_chosen, p.chosen, p.chosen];
    }
    if is_main {
        let back = if is(CDIS_SELECTED) {
            p.pressed
        } else if is(CDIS_HOT) {
            mix(p.button, p.pressed, 0.5)
        } else {
            p.button
        };
        return [back, back, p.on_button];
    }
    if is(CDIS_SELECTED) {
        [p.chosen, p.line, p.on_chosen]
    } else if is(CDIS_HOT) {
        [p.hover, p.line, p.text]
    } else {
        [p.back, p.line, p.text]
    }
}

/// The colors and scale of the window being drawn in.
#[derive(Clone, Copy)]
pub struct Brush {
    pub palette: Palette,
    pub dpi: u32,
}

impl Brush {
    pub fn scale(&self, n: i32) -> i32 {
        n * self.dpi as i32 / 96
    }

    /// The background of what is selected: a row, a grid cell or a filter. The outline is that of whatever has the keyboard and, in high contrast, also that of the mouse, because there is no shade between the background and the selected there.
    pub fn body(&self, dc: HDC, area: &RECT, back: COLORREF, has_focus: bool, is_hot: bool) {
        let p = self.palette;
        let is_lit = is_hot && p.is_system;
        if back == p.back && !has_focus && !is_lit {
            return;
        }
        let is_inside = has_focus && back == p.accent;
        Round {
            back,
            line: if has_focus {
                p.accent
            } else if is_lit && back == p.back {
                p.line
            } else {
                back
            },
            edge: self.scale(HAIR).max(1),
            around: p.back,
            radius: self.scale(ROUND),
            under: None,
        }
        .draw(dc, area);
        if is_inside {
            self.ring(dc, area, back, p.on_chosen);
        }
    }

    /// The keyboard outline on the inside, for when the background is the same color as it and it would not show on the outside.
    fn ring(&self, dc: HDC, area: &RECT, back: COLORREF, line: COLORREF) {
        let thick = self.scale(THICK);
        Round {
            back,
            line,
            edge: self.scale(HAIR).max(1),
            around: back,
            radius: self.scale(ROUND) - thick,
            under: None,
        }
        .draw(dc, &inset(area, thick));
    }
    /// The mark of the selected row.
    pub fn bar(&self, dc: HDC, body: &RECT) {
        // In high contrast it is the color of the row: it cannot be seen, and it would still cover the keyboard outline.
        if self.palette.is_system {
            return;
        }
        let inside = (body.bottom - body.top) / 4;
        let bar = RECT {
            right: body.left + self.scale(BAR),
            top: body.top + inside,
            bottom: body.bottom - inside,
            ..*body
        };
        fill(dc, &bar, self.palette.accent);
    }

    /// Where one types. The bottom line says whether the keyboard is there.
    pub fn field(&self, dc: HDC, area: &RECT, has_focus: bool, is_hot: bool) {
        let p = self.palette;
        Round {
            back: if is_hot && !p.is_system {
                p.chosen
            } else {
                p.field
            },
            line: if is_hot && p.is_system {
                p.accent
            } else {
                p.line
            },
            edge: 1,
            around: p.back,
            radius: self.scale(ROUND),
            under: Some(if has_focus {
                (p.accent, self.scale(THICK))
            } else {
                (p.line, 1)
            }),
        }
        .draw(dc, area);
    }

    /// The outline around a list.
    pub fn frame(&self, dc: HDC, area: &RECT) {
        let p = self.palette;
        Round {
            back: p.back,
            line: p.line,
            edge: 1,
            around: p.back,
            radius: self.scale(ROUND),
            under: None,
        }
        .draw(dc, area);
    }

    /// A checkbox. The selected font has to be the symbol one.
    pub fn check(&self, dc: HDC, area: &RECT, is_on: bool, is_hot: bool) {
        self.mark(dc, area, self.scale(ROUND_SMALL), CHECK, is_on, is_hot);
    }

    /// The dot of a choice among several, with the same colors as the checkbox.
    pub fn radio(&self, dc: HDC, area: &RECT, is_on: bool, is_hot: bool) {
        self.mark(dc, area, (area.right - area.left) / 2, DOT, is_on, is_hot);
    }

    fn mark(&self, dc: HDC, area: &RECT, radius: i32, sign: u16, is_on: bool, is_hot: bool) {
        let p = self.palette;
        let (back, line) = match (is_on, is_hot) {
            // In high contrast the lit background is that of the checked box, and the outline is what responds to the mouse.
            (true, true) if p.is_system => (p.button, p.line),
            (false, true) if p.is_system => (p.field, p.accent),
            (true, _) => {
                let [back, line, _] = dress(&p, true, if is_hot { CDIS_HOT } else { 0 });
                (back, line)
            }
            (false, true) => (p.chosen, p.muted),
            (false, false) => (p.field, p.muted),
        };
        Round {
            back,
            line,
            edge: self.scale(HAIR).max(1),
            around: p.back,
            radius,
            under: None,
        }
        .draw(dc, area);
        if is_on {
            symbol(dc, area, sign, p.on_button);
        }
    }

    /// A Windows button with our drawing. The main one of each screen is in amber. `cues` says whether the user is using the keyboard.
    pub fn button(&self, draw: &NMCUSTOMDRAW, is_main: bool, cues: bool) -> LRESULT {
        if !is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let window = draw.hdr.hwndFrom;
        // SAFETY: the calls only query the button, and its font remains its own.
        let old = unsafe {
            let font = SendMessageW(window, WM_GETFONT, 0, 0);
            SelectObject(draw.hdc, font as _)
        };
        // SAFETY: the call only queries.
        let has_focus = cues && unsafe { GetFocus() } == window;
        let (state, label) = (draw.uItemState, label(window));
        self.push(draw.hdc, &draw.rc, &label, is_main, state, has_focus);
        // SAFETY: the previous font goes back into place.
        unsafe { SelectObject(draw.hdc, old) };
        CDRF_SKIPDEFAULT as LRESULT
    }

    fn push(
        &self,
        dc: HDC,
        area: &RECT,
        label: &[u16],
        is_main: bool,
        state: u32,
        has_focus: bool,
    ) {
        let p = self.palette;
        let [back, line, front] = dress(&p, is_main, state);
        let thick = self.scale(THICK);
        // The ordinary outline already exists, so the focus one has to be thicker to be noticed.
        // Amber on amber would not show.
        let is_inside = has_focus && (is_main || back == p.accent);
        let (line, edge) = if has_focus && !is_inside {
            (p.accent, thick)
        } else {
            (line, self.scale(HAIR).max(1))
        };
        let shape = Round {
            back,
            line,
            edge,
            around: p.back,
            radius: self.scale(ROUND),
            under: None,
        };
        fill(dc, area, p.back);
        shape.draw(dc, area);
        if is_inside {
            self.ring(dc, area, back, front);
        }
        let mut middle = *area;
        middle.left += (area.right - area.left - width(dc, label)) / 2;
        let ink = Ink {
            text: front,
            ..Ink::default()
        };
        text(dc, &middle, label, &[], ink);
    }
}
pub fn inset(area: &RECT, by: i32) -> RECT {
    RECT {
        left: area.left + by,
        top: area.top + by,
        right: area.right - by,
        bottom: area.bottom - by,
    }
}

/// What is written on a button.
pub fn label(button: HWND) -> Vec<u16> {
    let mut units = [0; 128];
    // SAFETY: the buffer has the size passed.
    let len = unsafe { GetWindowTextW(button, units.as_mut_ptr(), units.len() as i32) };
    to_utf16(String::from_utf16_lossy(&units[..len as usize]).as_bytes())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::theme::{DARK, LIGHT, contrasts};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetPixel,
        ReleaseDC, SelectObject,
    };

    /// A surface in memory, to check the pixels without opening a window.
    pub fn on_paper(check: impl FnOnce(HDC)) {
        // SAFETY: everything created here is destroyed here, in reverse order.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let dc = CreateCompatibleDC(screen);
            let paper = CreateCompatibleBitmap(screen, 400, 40);
            let old = SelectObject(dc, paper);
            fill(dc, &area(400), 0);
            check(dc);
            SelectObject(dc, old);
            DeleteObject(paper);
            DeleteDC(dc);
            ReleaseDC(std::ptr::null_mut(), screen);
        }
    }

    fn area(right: i32) -> RECT {
        RECT {
            left: 0,
            top: 0,
            right,
            bottom: 40,
        }
    }

    const INK: Ink = Ink {
        text: 0xFFFFFF,
        back: 0,
        mark: 0x0000FF,
        on_mark: 0x00FF00,
    };

    #[test]
    fn long_text_gets_an_ellipsis_and_fits() {
        on_paper(|dc| {
            let units = to_utf16("relatório de um nome bem comprido 🎉🎉🎉🎉.txt".as_bytes());
            assert_eq!(shorten(dc, &units, 5000), (units.clone(), units.len()));
            for room in [0, 5, 60, 150, 200, 230, 260] {
                let (shown, keep) = shorten(dc, &units, room);
                assert_eq!(shown.last(), Some(&DOTS));
                assert_eq!(shown[..keep], units[..keep]);
                assert!(room < 20 || width(dc, &shown) <= room, "{room}");
                assert!(String::from_utf16(&shown).is_ok(), "emoji split at {room}");
            }
        });
    }

    #[test]
    fn long_sentence_becomes_lines_without_losing_anything() {
        on_paper(|dc| {
            let whole = "“foto|conteúdo:multa” não tem resposta: um depende de abrir";
            let units = to_utf16(whole.as_bytes());
            assert_eq!(lines(dc, &units, 5000, 4), [&units[..]]);
            for room in [90, 150, 220, 300] {
                let all = lines(dc, &units, room, 40);
                assert!(all.len() > 1, "{room}");
                assert_eq!(all.join(&(b' ' as u16)), units, "{room}");
                for line in all {
                    assert!(width(dc, line) <= room || !line.contains(&(b' ' as u16)));
                }
            }
            let all = lines(dc, &units, 90, 2);
            assert_eq!((all.len(), all.join(&(b' ' as u16))), (2, units.clone()));
            assert_eq!(lines(dc, &[], 90, 2), [&[] as &[u16]]);
        });
    }

    #[test]
    fn highlight_covers_only_the_stretch_found() {
        on_paper(|dc| {
            let units = to_utf16(b"abcdef");
            text(dc, &area(400), &units, std::slice::from_ref(&(2..4)), INK);
            let (start, end) = (width(dc, &units[..2]), width(dc, &units[..4]));
            // Below the round corner, and still above the letters.
            let top = (40 - height(dc)) / 2 + height(dc) / 5;
            // SAFETY: the call only reads a pixel of the surface.
            let at = |x| unsafe { GetPixel(dc, x, top) };
            assert_eq!((at(start - 1), at(start)), (0, INK.mark));
            assert_eq!((at(end - 1), at(end)), (INK.mark, 0));
        });
    }

    #[test]
    fn round_corner_shows_what_is_around_and_stays_in_place() {
        const SHAPE: Round = Round {
            back: 0x203040,
            line: 0x506070,
            edge: 1,
            around: 0x0A0B0C,
            radius: 6,
            under: Some((0x3DB3F2, 2)),
        };
        on_paper(|dc| {
            let place = RECT {
                left: 10,
                top: 5,
                right: 60,
                bottom: 35,
            };
            fill(dc, &area(400), SHAPE.around);
            SHAPE.draw(dc, &place);
            // SAFETY: the call only reads a pixel of the surface.
            let at = |x, y| unsafe { GetPixel(dc, x, y) };
            for (x, y) in [(10, 5), (59, 5), (10, 34), (59, 34)] {
                assert_eq!(at(x, y), SHAPE.around, "corner {x}, {y}");
            }
            assert_eq!((at(35, 5), at(10, 20)), (SHAPE.line, SHAPE.line));
            assert_eq!((at(35, 20), at(16, 11)), (SHAPE.back, SHAPE.back));
            assert_eq!((at(35, 33), at(35, 32)), (0x3DB3F2, SHAPE.back));
            // One side is the mirror of the other, and nothing goes past the area.
            for y in 0..40 {
                for x in 0..25 {
                    assert_eq!(at(10 + x, y), at(59 - x, y), "{x}, {y}");
                }
                assert_eq!((at(9, y), at(60, y)), (SHAPE.around, SHAPE.around));
            }
            // The middle of the corner is neither the inside color nor the outside one: that is what removes the jagged edge.
            let edge: Vec<_> = (10..16).map(|x| at(x, 5)).collect();
            assert!(edge.iter().any(|c| *c != SHAPE.around && *c != SHAPE.line));
        });
    }

    #[test]
    fn corner_does_not_exceed_half_of_a_small_area() {
        on_paper(|dc| {
            let shape = Round {
                back: 0xFFFFFF,
                line: 0xFFFFFF,
                edge: 0,
                around: 0,
                radius: 50,
                under: None,
            };
            for (wide, tall) in [(0, 10), (1, 10), (3, 16), (10, 1), (100, 40)] {
                let place = RECT {
                    left: 5,
                    top: 0,
                    right: 5 + wide,
                    bottom: tall,
                };
                fill(dc, &area(400), 0);
                shape.draw(dc, &place);
                // SAFETY: the call only reads a pixel of the surface.
                let at = |x, y| unsafe { GetPixel(dc, x, y) };
                assert_eq!((at(4, tall / 2), at(5 + wide, tall / 2)), (0, 0));
                let is_drawn = at(5 + wide / 2, tall / 2) == 0xFFFFFF;
                assert_eq!(is_drawn, wide > 0, "{wide}x{tall}");
            }
        });
    }

    /// The states a button can be seen in.
    const STATES: [u32; 4] = [0, CDIS_HOT, CDIS_SELECTED | CDIS_HOT, CDIS_DISABLED];

    #[test]
    fn button_shows_each_state_in_its_own_way() {
        for p in [DARK, LIGHT] {
            for is_main in [false, true] {
                let looks = STATES.map(|state| dress(&p, is_main, state));
                for (at, look) in looks.iter().enumerate() {
                    let is_new = looks[..at].iter().all(|other| other != look);
                    assert!(is_new, "dark={} {is_main} {at}", p.is_dark);
                }
            }
            // The mouse does not make an ordinary button look like the main one, or the other way around.
            for (common, main) in STATES[..3].iter().zip(STATES) {
                assert_ne!(dress(&p, false, *common)[0], dress(&p, true, main)[0]);
            }
        }
        // Whoever chose high contrast also needs to see the mouse over it.
        let high = Palette {
            is_system: true,
            hover: DARK.back,
            ..DARK
        };
        assert_ne!(dress(&high, false, 0), dress(&high, false, CDIS_HOT));
    }

    /// The button as it comes out on the surface, with the outside color already put around it.
    fn drawn(dc: HDC, p: Palette, is_main: bool, state: u32, has_focus: bool) -> Vec<COLORREF> {
        let brush = Brush {
            palette: p,
            dpi: 96,
        };
        let place = RECT {
            right: BUTTON_WIDTH,
            bottom: BUTTON,
            ..area(0)
        };
        brush.push(dc, &place, &[], is_main, state, has_focus);
        let dots = (0..place.bottom).flat_map(|y| (0..place.right).map(move |x| (x, y)));
        // SAFETY: the call only reads a pixel of the surface.
        dots.map(|(x, y)| unsafe { GetPixel(dc, x, y) }).collect()
    }

    #[test]
    fn button_with_keyboard_focus_has_a_visible_outline() {
        on_paper(|dc| {
            for p in [DARK, LIGHT] {
                for is_main in [false, true] {
                    let [calm, focused] = [false, true].map(|f| drawn(dc, p, is_main, 0, f));
                    let corner = calm[0];
                    assert_eq!((corner, focused[0]), (p.back, p.back));
                    let ring = if is_main { p.on_button } else { p.accent };
                    let count = |dots: &[COLORREF]| dots.iter().filter(|c| **c == ring).count();
                    // The four sides, not counting the corners or what already was this color.
                    let around = (BUTTON_WIDTH + BUTTON - ROUND * 4) as usize * 2;
                    let new = count(&focused) - count(&calm);
                    assert!(new >= around, "{is_main}: {new}");
                }
            }
        });
    }

    #[test]
    fn checked_and_empty_boxes_respond_to_the_mouse() {
        on_paper(|dc| {
            for palette in [DARK, LIGHT] {
                let brush = Brush { palette, dpi: 96 };
                let place = RECT {
                    right: BOX,
                    bottom: BOX,
                    ..area(0)
                };
                let looks = [(false, false), (false, true), (true, false), (true, true)];
                let looks = looks.map(|(is_on, is_hot)| {
                    brush.check(dc, &place, is_on, is_hot);
                    // SAFETY: the call only reads a pixel of the surface, next to the check mark.
                    unsafe { GetPixel(dc, BOX / 2, THICK) }
                });
                assert!(
                    (1..4).all(|at| !looks[..at].contains(&looks[at])),
                    "{looks:?}"
                );
            }
        });
    }

    #[test]
    fn field_with_the_keyboard_gets_the_bottom_line() {
        on_paper(|dc| {
            let brush = Brush {
                palette: DARK,
                dpi: 96,
            };
            let place = RECT {
                right: 200,
                bottom: BUTTON,
                ..area(0)
            };
            // SAFETY: the call only reads a pixel of the surface.
            let at = |y| unsafe { GetPixel(dc, 100, y) };
            brush.field(dc, &place, false, false);
            assert_eq!((at(BUTTON - 1), at(BUTTON - 2)), (DARK.line, DARK.field));
            brush.field(dc, &place, true, false);
            assert_eq!(
                (at(BUTTON - 1), at(BUTTON - THICK)),
                (DARK.accent, DARK.accent)
            );
            assert_eq!(at(BUTTON - THICK - 1), DARK.field);
            brush.field(dc, &place, true, true);
            assert_eq!(at(BUTTON / 2), DARK.chosen);
        });
    }

    /// All the pixels from the corner of the surface up to there.
    fn dots(dc: HDC, wide: i32, tall: i32) -> Vec<COLORREF> {
        let all = (0..tall).flat_map(|y| (0..wide).map(move |x| (x, y)));
        // SAFETY: the call only reads a pixel of the surface.
        all.map(|(x, y)| unsafe { GetPixel(dc, x, y) }).collect()
    }

    #[test]
    fn high_contrast_button_shows_mouse_and_disabled() {
        for (name, p) in contrasts() {
            // Only these pairs were made for each other.
            let pairs = [
                (p.back, p.text),
                (p.back, p.off),
                (p.chosen, p.on_chosen),
                (p.on_chosen, p.chosen),
            ];
            for is_main in [false, true] {
                let looks = STATES.map(|state| dress(&p, is_main, state));
                for (at, [back, _, front]) in looks.into_iter().enumerate() {
                    assert!(pairs.contains(&(back, front)), "{name} {is_main} {at}");
                    assert!(at == 0 || looks[at] != looks[0], "{name} {is_main} {at}");
                }
                assert_eq!(looks[3][2], p.off, "{name} {is_main}");
            }
            // In a question dialog the two are side by side, and the one under the mouse cannot pass for the main one.
            let (common, main) = (dress(&p, false, CDIS_HOT), dress(&p, true, 0));
            assert_ne!(common[0], main[0], "{name}");
        }
    }

    #[test]
    fn high_contrast_hovered_field_does_not_hide_the_text() {
        on_paper(|dc| {
            for (name, palette) in contrasts() {
                let brush = Brush { palette, dpi: 96 };
                let place = RECT {
                    right: 200,
                    bottom: BUTTON,
                    ..area(0)
                };
                let looks = [false, true].map(|is_hot| {
                    brush.field(dc, &place, false, is_hot);
                    dots(dc, 200, BUTTON)
                });
                let middle = (BUTTON / 2 * 200 + 100) as usize;
                assert_eq!(looks[1][middle], palette.field, "{name}");
                assert_ne!(looks[0], looks[1], "{name}");
            }
        });
    }

    #[test]
    fn high_contrast_hovered_empty_box_does_not_look_checked() {
        on_paper(|dc| {
            for (name, palette) in contrasts() {
                let brush = Brush { palette, dpi: 96 };
                let place = RECT {
                    right: BOX,
                    bottom: BOX,
                    ..area(0)
                };
                let looks = [(false, false), (false, true), (true, false), (true, true)];
                let looks = looks.map(|(is_on, is_hot)| {
                    brush.check(dc, &place, is_on, is_hot);
                    dots(dc, BOX, BOX)
                });
                assert!((1..4).all(|at| !looks[..at].contains(&looks[at])), "{name}");
                let inside = (BOX * THICK + BOX / 2) as usize;
                assert_eq!(looks[1][inside], palette.field, "{name}");
            }
        });
    }

    #[test]
    fn high_contrast_row_shows_mouse_and_keyboard() {
        on_paper(|dc| {
            for (name, palette) in contrasts() {
                let brush = Brush { palette, dpi: 96 };
                let place = RECT {
                    right: 200,
                    bottom: BUTTON,
                    ..area(0)
                };
                let look = |back, has_focus, is_hot| {
                    fill(dc, &area(400), palette.back);
                    brush.body(dc, &place, back, has_focus, is_hot);
                    if back == palette.chosen {
                        brush.bar(dc, &place);
                    }
                    dots(dc, 200, BUTTON)
                };
                let middle = (BUTTON / 2 * 200 + 100) as usize;
                let calm = look(palette.back, false, false);
                let (hot, focused) = (
                    look(palette.back, false, true),
                    look(palette.back, true, false),
                );
                assert!(hot != calm && focused != calm && hot != focused, "{name}");
                // What is under the mouse cannot pass for selected.
                assert_eq!(hot[middle], palette.back, "{name}");

                let count = |dots: &[COLORREF]| {
                    let ring = dots.iter().filter(|c| **c == palette.on_chosen);
                    ring.count()
                };
                let [calm, focused] = [false, true].map(|f| look(palette.chosen, f, false));
                assert_eq!((count(&calm), calm[middle]), (0, palette.chosen), "{name}");
                // The four whole sides, not counting the corners or the gap.
                let around = (200 + BUTTON - ROUND * 4 - THICK * 4) as usize * 2;
                assert!(count(&focused) >= around, "{name}: {}", count(&focused));
            }
        });
    }

    #[test]
    fn long_name_breaks_into_two_lines_without_losing_anything() {
        on_paper(|dc| {
            let units = to_utf16("praia com a família no verão.jpg".as_bytes());
            assert_eq!(split(dc, &units, 5000), units.len());
            assert_eq!(split(dc, &[], 100), 0);
            for room in [60, 80, 100, 140] {
                let cut = split(dc, &units, room);
                assert!(cut > 0 && cut < units.len(), "{room}");
                assert!(width(dc, &units[..cut]) <= room, "{room}");
                assert_eq!(units[cut - 1], b' ' as u16, "{room}");
            }
            // The extension alone below looks like something else. The name breaks earlier, if the rest fits.
            for (name, first) in [
                ("estrada para a serra.jpg", "estrada para a "),
                ("praia ao entardecer.jpg", "praia ao "),
            ] {
                let units = to_utf16(name.as_bytes());
                let room = width(dc, &units[..units.len() - 3]) + 1;
                assert_eq!(split(dc, &units, room), first.len(), "{name}");
            }
            // With no good place to break, it breaks wherever it can, but not in the middle of an emoji.
            let party = to_utf16("🎉🎉🎉🎉🎉🎉🎉🎉".as_bytes());
            for room in 0..60 {
                let cut = split(dc, &party, room);
                assert_eq!(cut % 2, 0, "{room}");
            }
        });
    }

    #[test]
    fn highlight_does_not_go_past_the_ellipsis() {
        on_paper(|dc| {
            let units = to_utf16(b"abcdefghijklmnopqrstuvwxyz");
            let (_, keep) = shorten(dc, &units, 60);
            text(dc, &area(60), &units, std::slice::from_ref(&(1..26)), INK);
            let end = width(dc, &units[..keep]);
            // Below the round corner, and still above the letters.
            let top = (40 - height(dc)) / 2 + height(dc) / 5;
            // SAFETY: the call only reads a pixel of the surface.
            let at = |x| unsafe { GetPixel(dc, x, top) };
            assert_eq!((at(end - 1), at(end)), (INK.mark, 0));
        });
    }
}
