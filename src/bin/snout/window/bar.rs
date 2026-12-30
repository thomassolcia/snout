//! The menu bar in our colors.
//!
//! Windows has no dark menu bar for ordinary programs. The keyboard and screen readers stay with it, and only the drawing is ours, through three notices it sends and does not document. If they disappear one day, the bar goes back to being the usual light one and nothing else changes.

use super::App;
use snout::design::ROUND_SMALL;
use snout::paint::{self, Round};
use snout::theme::Palette;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    DT_CENTER, DT_HIDEPREFIX, DT_SINGLELINE, DT_VCENTER, DrawTextW, GetWindowDC, HDC,
    MapWindowPoints, OffsetRect, ReleaseDC, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_GRAYED, ODS_HOTLIGHT, ODS_INACTIVE, ODS_NOACCEL, ODS_SELECTED,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMenuBarInfo, GetMenuStringW, GetWindowRect, HMENU, MENUBARINFO, MF_BYPOSITION, OBJID_MENU,
};

pub const DRAW_BAR: u32 = 0x91;
pub const DRAW_TITLE: u32 = 0x92;

#[repr(C)]
struct Bar {
    menu: HMENU,
    dc: HDC,
    flags: u32,
}

#[repr(C)]
struct Title {
    item: DRAWITEMSTRUCT,
    bar: Bar,
    place: i32,
}

/// Color of a title, according to what is happening to it: background and text.
fn colors(p: &Palette, state: u32) -> (u32, u32) {
    if state & ODS_SELECTED != 0 {
        (p.chosen, p.on_chosen)
    } else if state & ODS_HOTLIGHT != 0 {
        (p.hover, p.text)
    } else if state & (ODS_GRAYED | ODS_DISABLED | ODS_INACTIVE) != 0 {
        (p.back, p.muted)
    } else {
        (p.back, p.text)
    }
}

impl App {
    /// # Safety
    /// `l` must have come in the `DRAW_BAR` notice.
    pub unsafe fn draw_bar(&self, l: LPARAM) -> Option<LRESULT> {
        let p = self.palette.get();
        if p.is_system {
            return None;
        }
        // SAFETY: in this notice `l` points to a `Bar`, and the structures are only filled in.
        unsafe {
            let bar = &*(l as *const Bar);
            let mut info = MENUBARINFO {
                cbSize: size_of::<MENUBARINFO>() as u32,
                ..Default::default()
            };
            let mut outer = RECT::default();
            if GetMenuBarInfo(self.window, OBJID_MENU, 0, &mut info) == 0
                || GetWindowRect(self.window, &mut outer) == 0
            {
                return None;
            }
            let mut area = info.rcBar;
            OffsetRect(&mut area, -outer.left, -outer.top);
            paint::fill(bar.dc, &area, p.back);
        }
        Some(1)
    }

    /// # Safety
    /// `l` must have come in the `DRAW_TITLE` notice.
    pub unsafe fn draw_title(&self, l: LPARAM) -> Option<LRESULT> {
        let p = self.palette.get();
        if p.is_system {
            return None;
        }
        // SAFETY: in this notice `l` points to a `Title`, and the text buffer has the size given.
        unsafe {
            let title = &*(l as *const Title);
            let mut label = [0u16; 64];
            let len = GetMenuStringW(
                title.bar.menu,
                title.place as u32,
                label.as_mut_ptr(),
                label.len() as i32,
                MF_BYPOSITION,
            );
            let (state, dc) = (title.item.itemState, title.bar.dc);
            let (back, front) = colors(&p, state);
            let mut area = title.item.rcItem;
            paint::fill(dc, &area, p.back);
            if back != p.back {
                Round {
                    back,
                    line: back,
                    edge: 0,
                    around: p.back,
                    radius: self.scale(ROUND_SMALL),
                    under: None,
                }
                .draw(dc, &paint::inset(&area, 1));
            }
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, front);
            // The line under the letter only shows for someone who pressed Alt.
            let hide = if state & ODS_NOACCEL != 0 {
                DT_HIDEPREFIX
            } else {
                0
            };
            let how = DT_CENTER | DT_VCENTER | DT_SINGLELINE | hide;
            DrawTextW(dc, label.as_ptr(), len, &mut area, how);
        }
        Some(0)
    }

    /// Between the bar and the rest of the window Windows leaves a light line.
    pub fn cover_line(&self) {
        let p = self.palette.get();
        if p.is_system {
            return;
        }
        let mut area = super::client_area(self.window);
        let mut outer = RECT::default();
        // SAFETY: the structures are only filled in, a RECT is the same as two POINTs, and the device context is released in the same call.
        unsafe {
            let points = (&raw mut area).cast::<POINT>();
            MapWindowPoints(self.window, std::ptr::null_mut(), points, 2);
            GetWindowRect(self.window, &mut outer);
            OffsetRect(&mut area, -outer.left, -outer.top);
            area.bottom = area.top;
            area.top -= 1;
            let dc = GetWindowDC(self.window);
            paint::fill(dc, &area, p.back);
            ReleaseDC(self.window, dc);
        }
    }

    /// Where the two scroll bars of a list meet, Windows leaves a light square even in the dark theme.
    pub fn cover_corner(&self, list: HWND) {
        let p = self.palette.get();
        if p.is_system {
            return;
        }
        let mut inner = super::client_area(list);
        let mut outer = RECT::default();
        // SAFETY: as in the function above.
        unsafe {
            let points = (&raw mut inner).cast::<POINT>();
            MapWindowPoints(list, std::ptr::null_mut(), points, 2);
            GetWindowRect(list, &mut outer);
            let Some(mut area) = corner(&outer, &inner) else {
                return;
            };
            OffsetRect(&mut area, -outer.left, -outer.top);
            let dc = GetWindowDC(list);
            paint::fill(dc, &area, p.back);
            ReleaseDC(list, dc);
        }
    }
}

/// What is left below and to the right of the content of a list, when both scroll bars are showing.
fn corner(outer: &RECT, inner: &RECT) -> Option<RECT> {
    (inner.right < outer.right && inner.bottom < outer.bottom).then_some(RECT {
        left: inner.right,
        top: inner.bottom,
        ..*outer
    })
}

/// The version number Windows reports is no use for knowing whether the notices exist, so the way is to check their shape.
#[cfg(test)]
mod tests {
    use super::*;
    use snout::pipe::wide;
    use snout::theme::{DARK, LIGHT};

    #[test]
    fn corner_only_exists_with_both_bars() {
        let area = |right, bottom| RECT {
            left: 10,
            top: 20,
            right,
            bottom,
        };
        let outer = area(500, 400);
        let found = corner(&outer, &area(483, 383)).unwrap();
        let sides = (found.left, found.top, found.right, found.bottom);
        assert_eq!(sides, (483, 383, 500, 400));
        for inner in [area(500, 383), area(483, 400), outer] {
            assert!(corner(&outer, &inner).is_none());
        }
    }

    #[test]
    fn structures_have_the_shape_windows_sends() {
        assert_eq!(size_of::<DRAWITEMSTRUCT>(), 64);
        assert_eq!(std::mem::offset_of!(Title, bar), 64);
        assert_eq!(std::mem::offset_of!(Title, place), 88);
    }

    #[test]
    fn open_title_and_title_under_the_mouse_stand_out() {
        for p in [DARK, LIGHT] {
            let (normal, hot) = (colors(&p, 0), colors(&p, ODS_HOTLIGHT));
            let open = colors(&p, ODS_SELECTED | ODS_HOTLIGHT);
            assert!(normal.0 != hot.0 && hot.0 != open.0 && normal.0 != open.0);
            assert_eq!(colors(&p, ODS_INACTIVE).1, p.muted);
        }
    }

    #[test]
    fn title_text_fits_in_the_buffer() {
        for title in snout::text::text().bar {
            assert!(wide(title).len() < 64);
        }
    }
}
