//! The help screen: search examples, grouped by what the user wants to do.
//!
//! Each example is a button that writes it in the search field. Seeing the list change teaches more than the explanation beside it.

use super::App;
use super::form::{Form, Letter, Screen, TOP};
use super::menu::Command;
use snout::design::*;
use snout::fold::to_utf16;
use snout::hotkey::HotKey;
use snout::paint::{self, Round};
use snout::text::{Text, text};
use std::cell::Cell;
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{
    CDIS_SELECTED, CDRF_DODEFAULT, CDRF_SKIPDEFAULT, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Measures in pixels of a screen at 100%. The groups are in two columns, and the last one, which combines several terms, takes the whole width.
const WIDTH: i32 = HELP_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const COLUMN: i32 = (ROOM - EDGE) / 2;
const LESSONS_TOP: i32 = TOP + LINE * 2 + LARGE;
/// From one example to the next, with some room so the outlines do not touch.
const STEP: i32 = ROW + TIGHT;

/// Number of each control in the Windows notices.
const CLOSE: usize = 1;
const FIRST: usize = 2;

/// The top corner and the width of each part.
type Place = [i32; 3];

#[derive(Default)]
struct Places {
    titles: Vec<Place>,
    examples: Vec<Place>,
    foot: i32,
}

impl Places {
    fn of(t: &Text) -> Self {
        let mut places = Self::default();
        let mut tops = [LESSONS_TOP; 2];
        let last = t.lessons.len() - 1;
        for (at, lesson) in t.lessons.iter().enumerate() {
            let (side, wide, top) = if at == last {
                (0, ROOM, tops[0].max(tops[1]))
            } else {
                (at / 2, COLUMN, tops[at / 2])
            };
            let left = EDGE + (COLUMN + EDGE) * side as i32;
            places.titles.push([left, top, wide]);
            let mut next = top + TITLE;
            for _ in lesson.examples {
                places.examples.push([left, next, wide]);
                next += STEP;
            }
            tops[side] = next + LARGE;
        }
        places.foot = tops[0];
        places
    }

    fn height(&self) -> i32 {
        self.foot + BUTTON + EDGE
    }
}

/// Each search with what it finds, in screen order.
fn examples(t: &Text) -> impl Iterator<Item = (&'static str, &'static str)> {
    let lessons = t.lessons.iter();
    lessons.flat_map(|lesson| lesson.examples.iter().copied())
}

/// Where the first column, the second and the screen end.
fn ends(t: &Text) -> [usize; 3] {
    let count = |upto: usize| t.lessons[..upto].iter().map(|l| l.examples.len()).sum();
    [count(2), count(4), count(5)]
}

/// The example an arrow leads to. At the end of the path it stays on the same one.
fn step(at: usize, key: VIRTUAL_KEY, [first, second, all]: [usize; 3]) -> Option<usize> {
    let is_left = at < first;
    let is_right = (first..second).contains(&at);
    Some(match key {
        // Both columns go down to the bottom part.
        VK_DOWN if at + 1 == first => second,
        VK_DOWN => (at + 1).min(all - 1),
        VK_UP if at == first => at,
        VK_UP if at == second => first - 1,
        VK_UP => at.saturating_sub(1),
        VK_RIGHT if is_left => (at + first).min(second - 1),
        VK_LEFT if is_right => (at - first).min(first - 1),
        VK_LEFT | VK_RIGHT => at,
        _ => return None,
    })
}

/// The bottom line, with whatever key is in use for saving a favorite.
fn foot(t: &Text, favorite: Option<HotKey>) -> String {
    match favorite {
        Some(key) => t.help_keys.replace('*', &key.short(t.space_bar)),
        None => t.help_keys_bare.to_owned(),
    }
}

struct Guide {
    form: Form,
    places: Places,
    notes: [HWND; 2],
    titles: Vec<HWND>,
    examples: Vec<HWND>,
    keys: HWND,
    close: HWND,
    picked: Cell<Option<usize>>,
}

impl App {
    /// Opens the screen and, if the user chose an example, runs its search. What was in the field comes back with Ctrl+Z.
    pub fn help(&self) {
        let favorite = self.keys.borrow().first(Command::AddFavorite);
        match Guide::show(self.window, favorite) {
            Ok(Some(search)) => self.write_whole(search),
            Ok(None) => {}
            Err(_) => super::warn_if(true),
        }
    }
}

impl Guide {
    fn show(owner: HWND, favorite: Option<HotKey>) -> io::Result<Option<&'static str>> {
        let t = text();
        let places = Places::of(t);
        let size = [WIDTH, places.height()];
        let form = Form::new::<Self>(w!("snout_help"), t.help_title, owner, size)?;
        let (mut titles, mut buttons) = (Vec::new(), Vec::new());
        let notes = t.help_notes.map(|note| form.line(note));
        // The order of creation is that of Tab. It stops only once on the examples, and inside them one moves with the arrows.
        for lesson in &t.lessons {
            titles.push(form.title(lesson.title));
            for (example, meaning) in lesson.examples {
                let at = buttons.len();
                let stop = if at == 0 { WS_TABSTOP } else { 0 };
                let spoken = format!("{example}, {meaning}");
                let style = BS_PUSHBUTTON as u32 | stop;
                buttons.push(form.child(w!("BUTTON"), &spoken, style, FIRST + at));
            }
        }
        let guide = Self {
            places,
            notes,
            titles,
            examples: buttons,
            keys: form.line(&foot(t, favorite)),
            close: form.main_button(t.close, CLOSE),
            picked: Cell::new(None),
            form,
        };
        Form::prepare(&guide);
        Form::run(&guide, guide.close);
        let picked = guide.picked.get().and_then(|at| examples(t).nth(at));
        Ok(picked.map(|(example, _)| example))
    }

    fn paint(&self) {
        let mut job = PAINTSTRUCT::default();
        // SAFETY: the device context is valid between the two calls.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, self.form.palette.get().back);
            EndPaint(self.form.window, &job);
        }
    }

    /// The example inside an outline, to show where it starts and ends, and beside it what it finds.
    fn draw(&self, draw: &NMCUSTOMDRAW, example: &str, meaning: &str) -> LRESULT {
        if !paint::is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let (form, brush, window) = (&self.form, self.form.brush(), draw.hdr.hwndFrom);
        let (p, dc, area) = (brush.palette, draw.hdc, draw.rc);
        let is_hot = paint::is_hot(draw);
        // In high contrast there is no shade between the background and the selected one.
        let is_chosen = draw.uItemState & CDIS_SELECTED != 0 || is_hot && p.is_system;
        let (back, front, muted) = if is_chosen {
            (p.chosen, p.on_chosen, p.muted_on_chosen)
        } else {
            (if is_hot { p.hover } else { p.back }, p.text, p.muted)
        };
        paint::fill(dc, &area, p.back);
        // SAFETY: the call only queries.
        let has_focus = unsafe { GetFocus() } == window && paint::shows_focus(form.window);
        brush.body(dc, &area, back, has_focus, is_hot);

        let units = to_utf16(example.as_bytes());
        let wide = form.with_letter(dc, Letter::Normal, || paint::width(dc, &units));
        let (left, gap) = (area.left + form.scale(TIGHT), form.scale(SMALL));
        let inside = (area.bottom - area.top - form.scale(LINE)) / 2;
        let frame = RECT {
            left,
            top: area.top + inside,
            right: left + wide + gap * 2,
            bottom: area.bottom - inside,
        };
        Round {
            back,
            line: if is_hot { muted } else { p.line },
            edge: form.scale(HAIR).max(1),
            around: back,
            radius: form.scale(ROUND_SMALL),
            under: None,
        }
        .draw(dc, &frame);
        let write = |left: i32, right: i32, units: &[u16], color: u32| {
            let line = RECT {
                left,
                right,
                ..area
            };
            form.write(dc, &line, units, Letter::Normal, color);
        };
        write(left + gap, frame.right, &units, front);
        // In a column the explanations all start at the same place.
        let start = frame.right.max(left + form.scale(EXAMPLE_WIDE)) + form.scale(MARGIN);
        write(start, area.right, &to_utf16(meaning.as_bytes()), muted);
        CDRF_SKIPDEFAULT as LRESULT
    }
}

impl Screen for Guide {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let s = |n| self.form.scale(n);
        let place = |window, left, top, wide, tall| {
            // SAFETY: the control is ours.
            unsafe { MoveWindow(window, s(left), s(top), s(wide), s(tall), 0) };
        };
        for (at, note) in self.notes.into_iter().enumerate() {
            place(note, EDGE, TOP + LINE * at as i32, ROOM, LINE);
        }
        for (title, [left, top, wide]) in self.titles.iter().zip(&self.places.titles) {
            place(*title, *left, *top, *wide, TITLE);
        }
        for (example, [left, top, wide]) in self.examples.iter().zip(&self.places.examples) {
            // A little outward, because the lit background goes around the example, and it is the example that lines up with the title.
            place(*example, left - TIGHT, *top, wide + TIGHT * 2, ROW);
        }
        let foot = self.places.foot;
        place(self.keys, EDGE, foot, ROOM - BUTTON_WIDTH - SMALL, BUTTON);
        let left = WIDTH - EDGE - BUTTON_WIDTH;
        place(self.close, left, foot, BUTTON_WIDTH, BUTTON);
    }

    fn key(&self, message: &MSG) -> bool {
        if message.message != WM_KEYDOWN {
            return false;
        }
        let at = self.examples.iter().position(|e| *e == message.hwnd);
        let to = at.and_then(|at| step(at, message.wParam as VIRTUAL_KEY, ends(text())));
        if let Some(to) = to {
            self.form.show_focus();
            // SAFETY: the button is ours.
            unsafe { SetFocus(self.examples[to]) };
        }
        to.is_some()
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND if (w >> 16) as u32 == BN_CLICKED => {
                self.picked.set((w & 0xFFFF).checked_sub(FIRST));
                self.form.close();
            }
            WM_PAINT => self.paint(),
            WM_NOTIFY => {
                // SAFETY: every notice starts with an NMHDR, and its code says what the whole structure is.
                unsafe {
                    let header = &*(l as *const NMHDR);
                    if header.code != NM_CUSTOMDRAW {
                        return None;
                    }
                    let at = header.idFrom.checked_sub(FIRST)?;
                    let (example, meaning) = examples(text()).nth(at)?;
                    return Some(self.draw(&*(l as *const NMCUSTOMDRAW), example, meaning));
                }
            }
            _ => return None,
        }
        Some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::form::Ruler;
    use super::*;
    use snout::text::BOTH;

    /// A line that did not fit would be cut off without anyone noticing.
    #[test]
    fn texts_fit_on_the_screen() {
        let ruler = Ruler::new();
        let fits = |line: &str, room| ruler.fits(line, Letter::Normal, room);
        for t in BOTH {
            for note in t.help_notes {
                fits(note, ROOM);
            }
            let longest = HotKey {
                ctrl: true,
                alt: true,
                shift: true,
                key: VK_BACK,
            };
            for favorite in [None, Some(longest)] {
                let line = foot(t, favorite);
                fits(&line, ROOM - BUTTON_WIDTH - SMALL);
                assert!(!line.contains('*'), "{line}");
            }
            fits(t.close, BUTTON_WIDTH - LARGE);
            let last = t.lessons.len() - 1;
            for (at, lesson) in t.lessons.iter().enumerate() {
                let wide = if at == last { ROOM } else { COLUMN };
                ruler.fits(lesson.title, Letter::Strong, wide);
                for (example, meaning) in lesson.examples {
                    if at == last {
                        let line = format!("{example}{meaning}");
                        fits(&line, ROOM - SMALL * 2 - MARGIN);
                    } else {
                        fits(example, EXAMPLE_WIDE - SMALL * 2);
                        fits(meaning, COLUMN - EXAMPLE_WIDE - MARGIN);
                    }
                }
            }
        }
    }

    #[test]
    fn parts_do_not_touch_and_the_screen_fits_the_monitor() {
        for t in BOTH {
            let places = Places::of(t);
            let titles = places.titles.iter().map(|p| (*p, TITLE));
            let all: Vec<_> = titles
                .chain(places.examples.iter().map(|p| (*p, ROW)))
                .chain([([EDGE, places.foot, ROOM], BUTTON)])
                .collect();
            for (i, ([left, top, wide], tall)) in all.iter().enumerate() {
                assert!(*left >= EDGE && left + wide <= WIDTH - EDGE);
                assert!(*top >= LESSONS_TOP && top + tall <= places.height() - EDGE);
                for ([other, high, broad], deep) in &all[i + 1..] {
                    let is_beside = left + wide <= *other || other + broad <= *left;
                    let is_apart = top + tall <= *high || high + deep <= *top;
                    assert!(is_beside || is_apart, "{left},{top} e {other},{high}");
                }
            }
            // A 1080 line monitor at 150%, with the taskbar and the title, and a 768 one at 100%.
            assert!(places.height() * 3 / 2 <= 1080 - 120);
            assert!(places.height() <= 768 - 80);
        }
    }

    #[test]
    fn arrows_go_through_all_the_examples() {
        let ends = ends(BOTH[0]);
        assert_eq!(ends, super::ends(BOTH[1]));
        let [first, second, all] = ends;
        let walk = |mut at: usize, key: VIRTUAL_KEY| {
            let mut seen = vec![at];
            while let Some(next) = step(at, key, ends).filter(|next| *next != at) {
                assert!(next < all && !seen.contains(&next));
                seen.push(next);
                at = next;
            }
            seen
        };
        let left: Vec<usize> = (0..first).chain(second..all).collect();
        let right: Vec<usize> = (first..all).collect();
        assert_eq!(walk(0, VK_DOWN), left);
        assert_eq!(walk(first, VK_DOWN), right);
        assert_eq!(
            walk(second - 1, VK_UP),
            (first..second).rev().collect::<Vec<_>>()
        );
        assert_eq!(
            walk(all - 1, VK_UP),
            left.into_iter().rev().collect::<Vec<_>>()
        );
        for at in 0..first {
            let over = step(at, VK_RIGHT, ends).unwrap();
            assert!((first..second).contains(&over));
            assert_eq!(step(over, VK_LEFT, ends), Some(at));
        }
        assert_eq!(step(0, VK_LEFT, ends), Some(0));
        assert_eq!(step(0, VK_RETURN, ends), None);
    }
}
