//! The color of what is marked with the mouse: the text of a field and the rectangle dragged over the list.
//!
//! Windows is the one that draws both, with its blue, and it has no way of taking another color. Covering it afterwards is not enough, because the blue reaches the screen first and flickers at each step of the mouse. So we replace, only inside this program, the function in which its libraries ask for the color. If one day they ask for it some other way, the blue comes back and nothing else changes.

use snout::theme::Palette;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::COLORREF;
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, GetSysColor, SYS_COLOR_INDEX,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    IMAGE_DIRECTORY_ENTRY_IMPORT, IMAGE_NT_HEADERS64,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::SystemServices::{IMAGE_DOS_HEADER, IMAGE_IMPORT_DESCRIPTOR};
use windows_sys::core::{s, w};

static SELECT: AtomicU32 = AtomicU32::new(0);
static ON_SELECT: AtomicU32 = AtomicU32::new(0);
static ACCENT: AtomicU32 = AtomicU32::new(0);

/// It applies to the whole program, and again on each theme change.
pub fn dress(palette: &Palette) {
    SELECT.store(palette.select, Ordering::Relaxed);
    ON_SELECT.store(palette.on_select, Ordering::Relaxed);
    ACCENT.store(palette.accent, Ordering::Relaxed);
    // SAFETY: the three libraries stay in memory as long as the program exists, and the functions that go in have the signature of the one that goes out.
    unsafe {
        let Some(old) = GetProcAddress(GetModuleHandleW(w!("user32.dll")), s!("GetSysColor"))
        else {
            return;
        };
        // The fields leave the text to the library that writes in any language, and it is the one that paints the marked stretch.
        for (library, ours) in [
            (w!("gdi32full.dll"), in_text as *const () as usize),
            (w!("comctl32.dll"), in_controls as *const () as usize),
        ] {
            let library = GetModuleHandleW(library);
            if let Some(place) = import(library.cast(), old as usize) {
                replace(place, ours);
            }
        }
    }
}

unsafe extern "system" fn in_text(index: SYS_COLOR_INDEX) -> COLORREF {
    match index {
        COLOR_HIGHLIGHT => SELECT.load(Ordering::Relaxed),
        COLOR_HIGHLIGHTTEXT => ON_SELECT.load(Ordering::Relaxed),
        // SAFETY: the call only queries a color.
        _ => unsafe { GetSysColor(index) },
    }
}

/// The list's rectangle has its outline in the color of what is marked and its filling, transparent, in that of a link. No other control of ours uses either.
unsafe extern "system" fn in_controls(index: SYS_COLOR_INDEX) -> COLORREF {
    match index {
        COLOR_HIGHLIGHT | COLOR_HOTLIGHT => ACCENT.load(Ordering::Relaxed),
        // SAFETY: the call only queries a color.
        _ => unsafe { GetSysColor(index) },
    }
}

/// Where the library keeps the address of a function it uses from another.
///
/// # Safety
/// `library` is null or the address of a loaded library.
unsafe fn import(library: *const u8, function: usize) -> Option<*const AtomicUsize> {
    if library.is_null() {
        return None;
    }
    // SAFETY: the headers of a loaded library are at its start, and the lists end in zero.
    unsafe {
        let start = (*library.cast::<IMAGE_DOS_HEADER>()).e_lfanew as usize;
        let header = &*library.add(start).cast::<IMAGE_NT_HEADERS64>();
        let table = header.OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT as usize];
        if table.Size == 0 {
            return None;
        }
        let from = library.add(table.VirtualAddress as usize);
        let from = from.cast::<IMAGE_IMPORT_DESCRIPTOR>();
        let lists = (0..)
            .map(|at| (*from.add(at)).FirstThunk as usize)
            .take_while(|list| *list != 0);
        for list in lists {
            let list = library.add(list).cast::<AtomicUsize>();
            let mut all = (0..)
                .map(|at| (*list.add(at)).load(Ordering::Relaxed))
                .take_while(|this| *this != 0);
            if let Some(at) = all.position(|this| this == function) {
                return Some(list.add(at));
            }
        }
    }
    None
}

/// That part of the library is read-only. It is unprotected during the swap and goes back to how it was.
///
/// # Safety
/// `place` must have come from [`import`], and `function` must have the signature of the one that is there.
unsafe fn replace(place: *const AtomicUsize, function: usize) {
    let mut old = 0;
    let len = size_of::<usize>();
    // SAFETY: the swap only applies to the copy of the library this program has, and it happens all at once for whoever is calling it.
    unsafe {
        if VirtualProtect(place.cast(), len, PAGE_READWRITE, &mut old) != 0 {
            (*place).store(function, Ordering::Relaxed);
            VirtualProtect(place.cast(), len, old, &mut old);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::field::tests::{WIDE, picture, pump, seen, stage};
    use super::super::send;
    use snout::theme::DARK;
    use std::cell::RefCell;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::UpdateWindow;
    use windows_sys::Win32::System::SystemServices::MK_LBUTTON;
    use windows_sys::Win32::UI::Controls::*;
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const LOOK: u32 = WM_APP + 77;

    thread_local! {
        static SEEN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    /// From the click until the button comes up the list handles the notices in a loop of its own, so the picture has to be one of those notices.
    unsafe extern "system" fn spy(
        list: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        // SAFETY: the list is the test's.
        unsafe {
            if message == LOOK {
                UpdateWindow(list);
                SEEN.set(picture(list));
            }
            DefSubclassProc(list, message, w, l)
        }
    }

    /// The rectangle dragged over the empty area of the list to select several items.
    #[test]
    fn list_rectangle_has_our_color() {
        let style = LVS_REPORT | LVS_OWNERDATA | LVS_NOCOLUMNHEADER;
        let list = stage(WC_LISTVIEWW, style, 200);
        let double = LVS_EX_DOUBLEBUFFER as usize;
        send(list, LVM_SETEXTENDEDLISTVIEWSTYLE, double, double as isize);
        send(list, LVM_SETBKCOLOR, 0, DARK.back as isize);
        send(list, LVM_SETITEMCOUNT, 1, 0);
        pump();
        assert!(picture(list).iter().all(|pixel| *pixel == seen(DARK.back)));
        let at = |x: i32, y: i32| (y << 16 | x) as isize;
        // SAFETY: the list belongs to this test, and none of these messages carries an address.
        unsafe {
            SetWindowSubclass(list, Some(spy), 9, 0);
            PostMessageW(list, WM_LBUTTONDOWN, MK_LBUTTON as usize, at(200, 150));
            for step in 1..=5 {
                let to = at(200 - 30 * step, 150 - 15 * step);
                PostMessageW(list, WM_MOUSEMOVE, MK_LBUTTON as usize, to);
            }
            PostMessageW(list, LOOK, 0, 0);
            PostMessageW(list, WM_LBUTTONUP, 0, at(50, 75));
        }
        pump();
        let picture = SEEN.take();
        // SAFETY: the call only makes a query.
        if unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0 {
            // Over Remote Desktop Windows only dashes the border, with the background inverted, and there is no blue to replace.
            let mut colors = picture.clone();
            colors.sort();
            colors.dedup();
            let mut wanted = [seen(DARK.back), !seen(DARK.back) & 0xFF_FFFF];
            wanted.sort();
            assert_eq!(colors, wanted);
            return;
        }
        let inside = picture[(100 * WIDE + 100) as usize];
        assert_ne!(inside, seen(DARK.back), "the rectangle did not show");
        let is_cold = |pixel: &&u32| (*pixel & 0xFF) > (*pixel >> 16 & 0xFF);
        let cold: Vec<_> = picture.iter().filter(is_cold).take(1).collect();
        assert!(cold.is_empty(), "blue in the list: {:06X}", cold[0]);
    }
}
