//! A tela que liga a busca pelo navegador e diz quem pode usá-la.

use super::App;
use super::field::flatten;
use super::form::{Form, Screen, TOP};
use super::send;
use crate::actions;
use snout::design::*;
use snout::paint;
use snout::panel::explain;
use snout::setup::SETTINGS;
use snout::text::{Text, text};
use snout::web::{self, Config, LONGEST, SHORTEST, Secret};
use std::cell::RefCell;
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{EM_SETLIMITTEXT, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Medidas em pixels de uma tela a 100%. Cada parte começa onde a de cima acaba.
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

/// Número de cada controle nos avisos do Windows.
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
    /// O que vale agora.
    config: RefCell<Config>,
}

/// O que falta para a escolha valer.
#[derive(Debug, PartialEq)]
enum Flaw {
    Port,
    Password,
}

/// A escolha que está na tela. A senha vazia deixa a que já existe, e só falta se a rede for atendida.
fn wanted(before: &Config, is_on: bool, is_open: bool, port: &str) -> Result<Config, Flaw> {
    let port = port.trim().parse().ok().filter(|port| *port >= 1024);
    Ok(Config {
        is_on,
        is_open,
        port: port.ok_or(Flaw::Port)?,
        secret: before.secret.clone(),
    })
}

fn is_good(password: &str) -> bool {
    password.chars().count() >= SHORTEST && password.len() <= LONGEST
}

/// O que está errado com a escolha, na linha de baixo.
fn missing(t: &Text, flaw: &Flaw, password: &str) -> &'static str {
    match flaw {
        Flaw::Port => t.web_bad_port,
        Flaw::Password if password.is_empty() => t.web_need,
        Flaw::Password if password.chars().count() < SHORTEST => t.web_short,
        Flaw::Password => t.web_long,
    }
}

/// A regra da senha, embaixo do campo dela.
fn rule(t: &Text, config: &Config) -> &'static str {
    if config.secret.is_some() {
        t.web_keep
    } else {
        t.web_least
    }
}

fn state(t: &Text, config: &Config) -> String {
    if config.is_on {
        t.web_where.replace('*', &config.address())
    } else {
        t.web_is_off.to_owned()
    }
}

impl App {
    /// Abre a tela por cima de `owner` e só volta quando ela fecha.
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
        // A ordem de criação é a do Tab, e o leitor de tela dá a cada campo o nome do rótulo que vem antes dele.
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

    /// O que vale agora, na linha de baixo e no botão que abre o navegador.
    fn tell_state(&self) {
        let (t, config) = (text(), self.config.borrow());
        self.form.tell(self.keep, rule(t, &config), false);
        self.form.tell(self.news, &state(t, &config), false);
        self.form.enable(self.go, config.is_on, self.close);
    }

    fn save(&self) {
        let t = text();
        let is_on = |button| send(button, BM_GETCHECK, 0, 0) != 0;
        let read = |field| String::from_utf16_lossy(&paint::label(field));
        let before = self.config.borrow().clone();
        let password = read(self.word);
        let config = wanted(&before, is_on(self.on), is_on(self.open), &read(self.port));
        let config = config.and_then(|config| {
            let is_missing = config.is_open && config.secret.is_none() && password.is_empty();
            if is_missing || !(password.is_empty() || is_good(&password)) {
                return Err(Flaw::Password);
            }
            Ok(config)
        });
        let mut config = match config {
            Ok(config) => config,
            Err(flaw) => {
                let field = if flaw == Flaw::Port {
                    self.port
                } else {
                    self.word
                };
                self.form
                    .tell(self.news, missing(t, &flaw, &password), true);
                // SAFETY: o campo é nosso.
                unsafe { SetFocus(field) };
                return;
            }
        };
        let done = if password.is_empty() {
            Ok(())
        } else {
            Secret::new(&password).map(|secret| config.secret = Some(secret))
        };
        if let Err(error) = done.and_then(|()| web::change(&config)) {
            let line = trouble(t, config.port, &error);
            return self.form.tell(self.news, &line, true);
        }
        // A senha não fica na tela nem na memória do campo.
        // SAFETY: o campo é nosso e o texto é constante.
        unsafe { SetWindowTextW(self.word, w!("")) };
        self.config.replace(config);
        self.tell_state();
    }

    /// Um lugar na tela, contando da borda de dentro.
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
        // SAFETY: a folha vale entre as duas chamadas.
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

fn trouble(t: &Text, port: u16, error: &io::Error) -> String {
    match error.kind() {
        // O Windows guarda algumas portas para ele, e aí a resposta é que falta permissão.
        io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied => {
            t.web_taken.replace('*', &port.to_string())
        }
        _ => t.web_failed.replace('*', &explain(error)),
    }
}

impl Screen for Site {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let put = |window, area: RECT| {
            let (wide, tall) = (area.right - area.left, area.bottom - area.top);
            // SAFETY: o controle é nosso.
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
                        // SAFETY: a janela é nossa e o retângulo vive durante a chamada.
                        unsafe { InvalidateRect(self.form.window, &area, 0) };
                    }
                }
                (SAVE, BN_CLICKED) => self.save(),
                (GO, BN_CLICKED) => {
                    let port = self.config.borrow().port;
                    actions::browse(&format!("http://127.0.0.1:{port}/"));
                }
                (CLOSE, BN_CLICKED) => self.form.close(),
                _ => return None,
            },
            WM_PAINT => self.paint(),
            WM_NOTIFY => {
                // SAFETY: todo aviso começa por um NMHDR, e o código dele diz qual é a estrutura inteira.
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
    fn textos_cabem_na_tela() {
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

    #[test]
    fn escolha_da_tela_e_conferida() {
        let before = Config::default();
        let read = |port| wanted(&before, true, false, port);
        assert_eq!(read(" 8080 ").unwrap().port, 8080);
        for port in ["", "80", "0", "65536", "-1", "abc"] {
            assert_eq!(read(port), Err(Flaw::Port), "{port}");
        }
        assert!(is_good("açaí com") && !is_good("curta") && !is_good(&"a".repeat(129)));
        let t = BOTH[0];
        assert_eq!(state(t, &before), t.web_is_off);
        let on = read("8080").unwrap();
        assert!(state(t, &on).ends_with("http://127.0.0.1:8080/"));
        let taken = trouble(t, 8080, &io::ErrorKind::AddrInUse.into());
        assert!(taken.contains("8080"));
        let other = trouble(t, 8080, &io::ErrorKind::TimedOut.into());
        assert!(!other.contains("8080") && !other.contains('*'));
    }

    #[test]
    fn senha_recusada_diz_mais_do_que_a_regra_acima() {
        for t in BOTH {
            for password in ["", "curta", &"ã".repeat(LONGEST)] {
                let line = missing(t, &Flaw::Password, password);
                assert_ne!(line, rule(t, &Config::default()), "{password}");
            }
        }
    }
}
