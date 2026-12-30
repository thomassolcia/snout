//! The filter bar: a button for each file type.
//!
//! They are Windows's own radio buttons, with our drawing, so that a screen reader says which one is checked and how many there are.

use super::{App, client_area, send};
use snout::design::{MARGIN, ROW, TIGHT};
use snout::fold::to_utf16;
use snout::kind::Kind;
use snout::paint::{self, Ink};
use snout::pipe::wide;
use snout::text::{plain, text};
use windows_sys::Win32::Foundation::{HWND, LRESULT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, CDRF_DODEFAULT, CDRF_SKIPDEFAULT, NMCUSTOMDRAW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// How many filters there are, counting "All".
pub const COUNT: usize = 9;
/// Number of the first button. The last one is the one that opens the whole list when it does not fit.
pub const FIRST: usize = 100;
const MORE: usize = FIRST + COUNT;

/// How many buttons to show to fit in `room`. If they do not all fit, room is left for the button that opens the list.
fn fit(widths: &[i32], gap: i32, more: i32, room: i32) -> usize {
    let total: i32 = widths.iter().map(|w| w + gap).sum::<i32>() - gap;
    if total <= room {
        return widths.len();
    }
    let mut left = room - more;
    let mut count = 0;
    for width in widths {
        left -= width + gap;
        if left < 0 {
            break;
        }
        count += 1;
    }
    count
}

pub fn kind_at(place: usize) -> Option<Kind> {
    place.checked_sub(1).map(|at| Kind::ALL[at])
}

impl App {
    /// Creates the buttons, still with no size. Returns nulls if Windows refuses.
    pub fn make_filters(window: HWND) -> [HWND; COUNT + 1] {
        let button = |label: &str, style: i32, id: usize| {
            // SAFETY: the texts end in zero and live during the call.
            unsafe {
                CreateWindowExW(
                    0,
                    w!("BUTTON"),
                    wide(label).as_ptr(),
                    WS_CHILD | style as u32,
                    0,
                    0,
                    0,
                    0,
                    window,
                    id as _,
                    GetModuleHandleW(std::ptr::null()),
                    std::ptr::null(),
                )
            }
        };
        let mut out = [std::ptr::null_mut(); COUNT + 1];
        for (at, label) in text().filters.into_iter().enumerate() {
            // We are the ones who check and uncheck, because the filter also changes from the menu and the keyboard.
            out[at] = button(&plain(label), BS_RADIOBUTTON | BS_PUSHLIKE, FIRST + at);
        }
        out[COUNT] = button(text().other_filters, BS_PUSHBUTTON, MORE);
        send(out[0], BM_SETCHECK, BST_CHECKED as usize, 0);
        out
    }

    /// Arranges the buttons on their line, which starts at `top`.
    pub fn place_filters(&self, top: i32) {
        let is_shown = self.has_filters.get();
        let s = |n| self.scale(n);
        let mut widths = [0; COUNT + 1];
        self.with_dc(self.window, |dc| {
            self.with_font(dc, 0, || {
                for (width, button) in widths.iter_mut().zip(self.filters) {
                    *width = paint::width(dc, &label(button)) + s(MARGIN) * 2;
                }
            });
        });
        let room = client_area(self.window).right - s(MARGIN) * 2;
        let more = widths[COUNT];
        let count = fit(&widths[..COUNT], s(TIGHT), more, room);
        let mut left = s(MARGIN);
        for (at, (button, width)) in self.filters.into_iter().zip(widths).enumerate() {
            let fits = if at == COUNT {
                count < COUNT
            } else {
                at < count
            };
            // SAFETY: the window is ours.
            unsafe {
                if is_shown && fits {
                    MoveWindow(button, left, top, width, s(ROW), 1);
                    left += width + s(TIGHT);
                }
                let how = if is_shown && fits { SW_SHOWNA } else { SW_HIDE };
                ShowWindow(button, how);
            }
        }
    }

    /// Changes the type shown and redoes the search.
    pub fn filter(&self, kind: Option<Kind>) {
        if self.mark_filter(kind) {
            self.search();
        }
    }

    /// Changes the type without searching. Returns whether it was a different one.
    pub fn mark_filter(&self, kind: Option<Kind>) -> bool {
        if self.kind.replace(kind) == kind {
            return false;
        }
        let current = super::menu::filter_place(kind);
        for (at, button) in self.filters[..COUNT].iter().enumerate() {
            let mark = if at == current {
                BST_CHECKED
            } else {
                BST_UNCHECKED
            };
            send(*button, BM_SETCHECK, mark as usize, 0);
        }
        // The "More" button lights up when the chosen one did not fit.
        super::repaint(self.filters[COUNT]);
        true
    }

    pub fn filter_clicked(&self, id: usize) {
        if id == MORE {
            self.filter_menu(self.filters[COUNT]);
        } else {
            self.filter(kind_at(id - FIRST));
        }
        // Choosing with the mouse takes no one out of the search field.
        // SAFETY: the window is ours.
        unsafe { SetFocus(self.edit) };
    }

    pub fn is_filter(&self, window: HWND) -> bool {
        self.filters.contains(&window)
    }

    /// The button where the keyboard enters the bar: the checked one, if it is in view.
    pub fn filter_stop(&self) -> Option<HWND> {
        let current = self.filters[super::menu::filter_place(self.kind.get())];
        // SAFETY: the call only queries.
        let is_shown = |window: &HWND| unsafe { IsWindowVisible(*window) != 0 };
        [current, self.filters[COUNT]].into_iter().find(is_shown)
    }

    /// Moves between the filters with the arrows, applying each one right away.
    pub fn step_filter(&self, step: isize) {
        // SAFETY: the call only queries.
        let is_shown = |at: usize| unsafe { IsWindowVisible(self.filters[at]) != 0 };
        let current = super::menu::filter_place(self.kind.get());
        if let Some(next) = current.checked_add_signed(step)
            && next < COUNT
            && is_shown(next)
        {
            self.filter(kind_at(next));
            // SAFETY: the window is ours.
            unsafe { SetFocus(self.filters[next]) };
        }
    }

    pub fn draw_filter(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        if !paint::is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let p = self.palette.get();
        let (dc, area, button) = (draw.hdc, draw.rc, draw.hdr.hwndFrom);
        let current = self.filters[super::menu::filter_place(self.kind.get())];
        // SAFETY: the calls only query.
        let (is_hidden, has_focus) =
            unsafe { (IsWindowVisible(current) == 0, GetFocus() == button) };
        let is_on = button == current || (button == self.filters[COUNT] && is_hidden);
        let (back, front) = if is_on {
            (p.chosen, p.on_chosen)
        } else if paint::is_hot(draw) {
            (p.hover, p.text)
        } else {
            (p.back, p.muted)
        };
        paint::fill(dc, &area, p.back);
        let has_focus = has_focus && paint::shows_focus(self.window);
        self.brush()
            .body(dc, &area, back, has_focus, paint::is_hot(draw));
        let units = label(button);
        self.with_font(dc, 0, || {
            let mut middle = area;
            middle.left += (area.right - area.left - paint::width(dc, &units)) / 2;
            let ink = Ink {
                text: front,
                ..Ink::default()
            };
            paint::text(dc, &middle, &units, &[], ink);
        });
        CDRF_SKIPDEFAULT as LRESULT
    }
}

fn label(button: HWND) -> Vec<u16> {
    let mut units = [0; 64];
    // SAFETY: the buffer has the size given.
    let len = unsafe { GetWindowTextW(button, units.as_mut_ptr(), units.len() as i32) };
    to_utf16(String::from_utf16_lossy(&units[..len as usize]).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_filters_that_fit() {
        let widths = [50, 60, 70];
        // The three with the two spaces between them: 50 + 60 + 70 + 8.
        assert_eq!(fit(&widths, 4, 40, 188), 3);
        assert_eq!(fit(&widths, 4, 40, 187), 2);
        // With two, "More" still has to fit: 54 + 64 + 40.
        assert_eq!(fit(&widths, 4, 40, 158), 2);
        assert_eq!(fit(&widths, 4, 40, 157), 1);
        assert_eq!(fit(&widths, 4, 40, 30), 0);
    }

    #[test]
    fn buttons_and_filters_match() {
        assert_eq!(kind_at(0), None);
        for at in 0..COUNT {
            assert_eq!(super::super::menu::filter_place(kind_at(at)), at);
        }
        assert_eq!(kind_at(COUNT - 1), Some(Kind::Code));
    }
}
