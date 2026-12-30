//! The screen that turns on browser search and says who can use it.

use super::App;
use super::field::flatten;
use super::form::{Form, Screen, TOP};
use super::send;
use crate::actions;
use crate::site::{self, Flaw};
use snout::design::*;
use snout::paint;
use snout::panel::explain;
use snout::setup::SETTINGS;
use snout::text::text;
use snout::web::{self, Config, LONGEST};
use std::cell::RefCell;
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{EM_SETLIMITTEXT, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Sizes in pixels of a screen at 100%. Each part starts where the one above ends.
const WIDTH: i32 = WEB_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const NOTE_TOP: i32 = TOP + ROW;
const PORT_TOP: i32 = NOTE_TOP + LINE + SMALL;
const PORT_FIELD: i32 = PORT_TOP + TITLE + TIGHT;
const OPEN_TOP: i32 = PORT_FIELD + BUTTON + SMALL;
const NET_TOP: i32 = OPEN_TOP + ROW;
const WORD_TOP: i32 = NET_TOP + LINE + SMALL;
const WORD_FIELD: i32 = WORD_TOP + TITLE + TIGHT;
const KEEP_TOP: i32 = WORD_FIELD + BUTTON + TIGHT;
const NEWS_TOP: i32 = KEEP_TOP + LINE + SMALL;
const BUTTONS_TOP: i32 = NEWS_TOP + LINE + SMALL;
const HEIGHT: i32 = BUTTONS_TOP + BUTTON + EDGE;
const _: () = assert!(HEIGHT * 3 / 2 <= 1080 - 120);

/// Number of each control in the Windows notifications.
const ON: usize = 1;
const PORT: usize = 2;
const OPEN: usize = 3;
const WORD: usize = 4;
const SAVE: usize = 5;
const GO: usize = 6;
const CLOSE: usize = 7;

struct Site {
    form: Form,
    on: HWND,
    note: HWND,
    port_title: HWND,
    port: HWND,
    open: HWND,
    net: HWND,
    word_title: HWND,
    word: HWND,
    keep: HWND,
    news: HWND,
    save: HWND,
    go: HWND,
    close: HWND,
    /// What is in effect now.
    config: RefCell<Config>,
}

impl App {
    /// Opens the screen on top of `owner` and only returns when it closes.
    pub fn web(&self, owner: HWND) {
        super::warn_if(Site::show(self, owner).is_err());
        snout::memory::give_back();
    }
}

impl Site {
    fn show(app: &App, owner: HWND) -> io::Result<()> {
        let t = text();
        let config = web::load(SETTINGS);
        let form = Form::new::<Site>(w!("snout_site"), t.web_title, owner, [WIDTH, HEIGHT])?;
        let edit = ES_AUTOHSCROLL as u32 | WS_TABSTOP;
        let check = BS_AUTOCHECKBOX as u32 | WS_TABSTOP;
        let port = config.port.to_string();
        // The creation order is the Tab order, and the screen reader names each field after the label that comes before it.
        let site = Site {
            on: form.child(w!("BUTTON"), t.web_on, check, ON),
            note: form.line(t.web_note),
            port_title: form.title(t.web_port),
            port: form.child(w!("EDIT"), &port, edit | ES_NUMBER as u32, PORT),
            open: form.child(w!("BUTTON"), t.web_open, check, OPEN),
            net: form.line(t.web_net),
            word_title: form.title(t.web_password),
            word: form.child(w!("EDIT"), "", edit | ES_PASSWORD as u32, WORD),
            keep: form.line(""),
            news: form.line(""),
            save: form.main_button(t.web_save, SAVE),
            go: form.button(t.web_go, GO),
            close: form.button(t.close, CLOSE),
            config: RefCell::new(config),
            form,
        };
        send(site.port, EM_SETLIMITTEXT, 5, 0);
        send(site.word, EM_SETLIMITTEXT, LONGEST, 0);
        app.give_menu(site.port);
        app.give_menu(site.word);
        let config = site.config.borrow().clone();
        for (button, is_on) in [(site.on, config.is_on), (site.open, config.is_open)] {
            send(button, BM_SETCHECK, is_on as usize, 0);
        }
        Form::prepare(&site);
        site.tell_state();
        Form::run(&site, site.on);
        Ok(())
    }

    /// What is in effect now, on the bottom line and in the button that opens the browser.
    fn tell_state(&self) {
        let (t, config) = (text(), self.config.borrow());
        self.form.tell(self.keep, site::rule(t, &config), false);
        self.form.tell(self.news, &site::state(t, &config), false);
        self.form.enable(self.go, config.is_on, self.close);
    }

    fn save(&self) {
        let t = text();
        let is_on = |button| send(button, BM_GETCHECK, 0, 0) != 0;
        let read = |field| String::from_utf16_lossy(&paint::label(field));
        let before = self.config.borrow().clone();
        let password = read(self.word);
        let ticks = [is_on(self.on), is_on(self.open)];
        let config = match site::wanted(&before, ticks, &read(self.port), &password) {
            Ok(config) => config,
            Err(flaw) => {
                let field = match flaw {
                    Flaw::Port => self.port,
                    Flaw::Password => self.word,
                };
                let line = site::missing(t, flaw, &password);
                self.form.tell(self.news, line, true);
                // SAFETY: the field is ours.
                unsafe { SetFocus(field) };
                return;
            }
        };
        let port = config.port;
        let config = match site::settle(config, &password) {
            Ok(config) => config,
            Err(error) => {
                let line = site::trouble(t, port, &error, &explain(&error));
                return self.form.tell(self.news, &line, true);
            }
        };
        // The password stays neither on screen nor in the memory of the field.
        // SAFETY: the field is ours and the text is constant.
        unsafe { SetWindowTextW(self.word, w!("")) };
        self.config.replace(config);
        self.tell_state();
    }

    /// A place on the screen, counting from the inner edge.
    fn place(&self, left: i32, top: i32, wide: i32, tall: i32) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(EDGE + left),
            top: s(top),
            right: s(EDGE + left + wide),
            bottom: s(top + tall),
        }
    }

    fn fields(&self) -> [(HWND, RECT); 2] {
        [
            (self.port, self.place(0, PORT_FIELD, BUTTON_WIDTH, BUTTON)),
            (self.word, self.place(0, WORD_FIELD, ROOM, BUTTON)),
        ]
    }

    fn paint(&self) {
        let p = self.form.palette.get();
        let mut job = PAINTSTRUCT::default();
        // SAFETY: the sheet is valid between the two calls.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, p.back);
            let focus = GetFocus();
            for (field, area) in self.fields() {
                self.form.brush().field(dc, &area, focus == field, false);
            }
            EndPaint(self.form.window, &job);
        }
    }
}

impl Screen for Site {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let put = |window, area: RECT| {
            let (wide, tall) = (area.right - area.left, area.bottom - area.top);
            // SAFETY: the control is ours.
            unsafe { MoveWindow(window, area.left, area.top, wide, tall, 0) };
        };
        let button = |at: i32| {
            let left = ROOM - BUTTON_WIDTH * at - SMALL * (at - 1);
            [left, BUTTONS_TOP, BUTTON_WIDTH, BUTTON]
        };
        for (window, [left, top, wide, tall]) in [
            (self.on, [0, TOP, ROOM, ROW]),
            (self.note, [0, NOTE_TOP, ROOM, LINE]),
            (self.port_title, [0, PORT_TOP, ROOM, TITLE]),
            (self.open, [0, OPEN_TOP, ROOM, ROW]),
            (self.net, [0, NET_TOP, ROOM, LINE]),
            (self.word_title, [0, WORD_TOP, ROOM, TITLE]),
            (self.keep, [0, KEEP_TOP, ROOM, LINE]),
            (self.news, [0, NEWS_TOP, ROOM, LINE]),
            (self.save, button(1)),
            (self.go, button(2)),
            (self.close, button(3)),
        ] {
            put(window, self.place(left, top, wide, tall));
        }
        let tall = self.form.letter_height();
        for (field, area) in self.fields() {
            let top = area.top + (area.bottom - area.top - tall) / 2;
            put(
                field,
                RECT {
                    left: area.left + self.form.scale(MARGIN),
                    top,
                    right: area.right - self.form.scale(MARGIN),
                    bottom: top + tall,
                },
            );
            flatten(field);
        }
    }

    fn key(&self, message: &MSG) -> bool {
        let is_field = [self.port, self.word].contains(&message.hwnd);
        let is_enter = message.message == WM_KEYDOWN && message.wParam as VIRTUAL_KEY == VK_RETURN;
        if is_field && is_enter {
            self.save();
        }
        is_field && is_enter
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND => match (w & 0xFFFF, (w >> 16) as u32) {
                (PORT | WORD, EN_SETFOCUS | EN_KILLFOCUS) => {
                    for (_, area) in self.fields() {
                        // SAFETY: the window is ours and the rectangle lives through the call.
                        unsafe { InvalidateRect(self.form.window, &area, 0) };
                    }
                }
                (SAVE, BN_CLICKED) => self.save(),
                (GO, BN_CLICKED) => {
                    actions::browse(&site::here(&self.config.borrow()));
                }
                (CLOSE, BN_CLICKED) => self.form.close(),
                _ => return None,
            },
            WM_PAINT => self.paint(),
            WM_NOTIFY => {
                // SAFETY: every notification starts with an NMHDR, and its code says which the whole structure is.
                let draw = unsafe {
                    let header = &*(l as *const NMHDR);
                    let is_box = [self.on, self.open].contains(&header.hwndFrom);
                    if header.code != NM_CUSTOMDRAW || !is_box {
                        return None;
                    }
                    &*(l as *const NMCUSTOMDRAW)
                };
                return Some(self.form.draw_tick(draw, false));
            }
            _ => return None,
        }
        Some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::form::{Letter, Ruler};
    use super::*;
    use snout::text::BOTH;

    #[test]
    fn texts_fit_on_the_screen() {
        let ruler = Ruler::new();
        for t in BOTH {
            for label in [t.web_on, t.web_open] {
                ruler.fits(label, Letter::Normal, ROOM - TIGHT - BOX - SMALL * 2);
            }
            let place = t.web_where.replace('*', "http://desktop-abcdefg:65535/");
            let taken = t.web_taken.replace('*', "65535");
            let lines = [
                t.web_note,
                t.web_net,
                t.web_keep,
                t.web_least,
                t.web_need,
                t.web_short,
                t.web_long,
                t.web_bad_port,
                t.web_is_off,
            ];
            for line in lines.into_iter().chain([&*place, &*taken]) {
                ruler.fits(line, Letter::Normal, ROOM);
            }
            for label in [t.web_save, t.web_go, t.close] {
                ruler.fits(label, Letter::Normal, BUTTON_WIDTH - LARGE);
            }
        }
    }
}
