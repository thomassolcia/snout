//! A tela que põe e tira as colunas com as propriedades dos arquivos.
//!
//! A lista de nomes vem de um processo que termina logo em seguida, e só existe aqui enquanto a tela está aberta.

use super::field::flatten;
use super::form::{Form, Letter, Screen, TOP, list_tall};
use super::{App, repaint, send};
use crate::extras::{self, Extra};
use snout::design::*;
use snout::fold::{folded, to_utf16};
use snout::paint;
use snout::pipe::wide;
use snout::property;
use snout::sieve;
use snout::text::{Text, text};
use std::cell::{Cell, RefCell};
use std::io;
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, EM_SETLIMITTEXT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Medidas em pixels de uma tela a 100%. Cada parte começa onde a de cima acaba.
const WIDTH: i32 = MORE_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const FIELD_TOP: i32 = TOP + TITLE + TIGHT;
const NOTE_TOP: i32 = FIELD_TOP + BUTTON + SMALL;
const LIST_TOP: i32 = NOTE_TOP + LINE + TIGHT;
const LIST_TALL: i32 = list_tall(12);
const NEWS_TOP: i32 = LIST_TOP + LIST_TALL + TIGHT;
const CLOSE_TOP: i32 = NEWS_TOP + LINE + LARGE;
const HEIGHT: i32 = CLOSE_TOP + BUTTON + EDGE;

/// Número de cada controle nos avisos do Windows.
const FIND: usize = 1;
const LIST: usize = 2;
const CLOSE: usize = 3;
const LONGEST_FIND: usize = 60;
/// A lista de nomes chegou.
const NAMED: u32 = WM_APP + 1;

type Names = Option<Vec<(String, String)>>;

/// Uma propriedade que pode virar coluna.
struct Choice {
    field: String,
    label: String,
    /// O nome e a propriedade como a busca os compara, sem acento nem maiúscula.
    folded: Vec<u8>,
}

impl Choice {
    fn new(field: &str, label: &str) -> Self {
        Self {
            field: field.to_owned(),
            label: label.to_owned(),
            folded: folded(format!("{label} {field}").as_bytes()),
        }
    }
}

struct Chooser<'a> {
    app: &'a App,
    form: Form,
    find_title: HWND,
    find: HWND,
    note: HWND,
    list: HWND,
    /// As teclas que servem aqui ou, se algo falhou, o motivo.
    news: HWND,
    close: HWND,
    all: RefCell<Vec<Choice>>,
    /// As que combinam com o que está escrito, pela posição em `all`.
    shown: RefCell<Vec<usize>>,
    arrived: Arc<Mutex<Option<Names>>>,
    is_waiting: Cell<bool>,
}

impl App {
    pub fn more_columns(&self) {
        super::warn_if(Chooser::show(self).is_err());
    }
}

/// As que já aparecem vêm primeiro, na ordem delas. Depois as nossas e as do Windows, menos as que têm o mesmo nome de uma nossa: a largura do Windows é só a das fotos, e a nossa vale também para os vídeos. As que o índice já tem ficam no menu Colunas, e aqui apareceriam pela segunda vez.
fn gather(t: &Text, extras: &[Extra], names: &[(String, String)]) -> Vec<Choice> {
    let mut out: Vec<Choice> = extras
        .iter()
        .map(|extra| Choice::new(&extra.field, extra.title()))
        .collect();
    let own = property::OWN
        .iter()
        .filter_map(|field| Some((*field, property::own_name(t, field)?)));
    let is_new = |label: &str| {
        let same = |field: &&str| property::own_name(t, field) == Some(label);
        !property::OWN.iter().any(same)
    };
    let is_new =
        |(field, label): &&(String, String)| is_new(label) && property::in_index(field).is_none();
    let names = names.iter().filter(is_new);
    let names = names.map(|(field, label)| (&**field, &**label));
    for (field, label) in own.chain(names) {
        if !extras.iter().any(|extra| extra.field == field) {
            out.push(Choice::new(field, label));
        }
    }
    out
}

/// Cada palavra escrita precisa aparecer no nome ou na propriedade.
fn matching(all: &[Choice], find: &str) -> Vec<usize> {
    let find = folded(find.as_bytes());
    let words: Vec<_> = find
        .split(|b| *b == b' ')
        .filter(|word| !word.is_empty())
        .collect();
    let suits = |choice: &Choice| {
        let has = |word: &&[u8]| memchr::memmem::find(&choice.folded, word).is_some();
        words.iter().all(has)
    };
    (0..all.len()).filter(|at| suits(&all[*at])).collect()
}

/// A linha como um leitor de tela a diz.
fn spoken(t: &Text, label: &str, is_on: bool) -> String {
    if is_on {
        t.more_checked.replace('*', label)
    } else {
        label.to_owned()
    }
}

impl<'a> Chooser<'a> {
    fn show(app: &'a App) -> io::Result<()> {
        let t = text();
        let form = Form::new::<Chooser>(
            w!("snout_columns"),
            t.more_title,
            app.window,
            [WIDTH, HEIGHT],
        )?;
        // A ordem de criação é a do Tab, e o leitor de tela dá ao campo e à lista o nome do rótulo que vem antes deles.
        let chooser = Chooser {
            app,
            find_title: form.title(t.more_find),
            find: form.child(w!("EDIT"), "", ES_AUTOHSCROLL as u32 | WS_TABSTOP, FIND),
            note: form.line(t.more_note),
            list: form.list(LIST),
            news: form.line(t.more_keys),
            close: form.main_button(t.close, CLOSE),
            all: RefCell::new(gather(t, &app.extras.borrow(), &[])),
            shown: RefCell::default(),
            arrived: Arc::default(),
            is_waiting: Cell::new(true),
            form,
        };
        send(chooser.find, EM_SETLIMITTEXT, LONGEST_FIND, 0);
        app.give_menu(chooser.find);
        Form::prepare(&chooser);
        chooser.fill();
        chooser.ask_names()?;
        Form::run(&chooser, chooser.find);
        drop(chooser);
        snout::memory::give_back();
        Ok(())
    }

    /// Juntar os nomes leva uma fração de segundo, e a tela não espera por eles para aparecer.
    fn ask_names(&self) -> io::Result<()> {
        let program = std::env::current_exe()?;
        let (arrived, window) = (self.arrived.clone(), self.form.window as isize);
        std::thread::spawn(move || {
            *arrived.lock().unwrap() = Some(sieve::all_fields(&program));
            // SAFETY: a chamada só deixa um recado, e uma janela que já fechou não o recebe.
            unsafe { PostMessageW(window as HWND, NAMED, 0, 0) };
        });
        Ok(())
    }

    fn named(&self) {
        let Some(names) = self.arrived.lock().unwrap().take() else {
            return;
        };
        self.is_waiting.set(false);
        if names.is_none() {
            self.form.tell(self.news, text().more_failed, true);
        }
        let names = names.unwrap_or_default();
        let all = gather(text(), &self.app.extras.borrow(), &names);
        self.all.replace(all);
        self.fill();
    }

    fn is_on(&self, field: &str) -> bool {
        let extras = self.app.extras.borrow();
        extras.iter().any(|extra| extra.field == field)
    }

    /// Mostra as que combinam com o que está escrito, a partir da primeira.
    fn fill(&self) {
        let find = String::from_utf16_lossy(&paint::label(self.find));
        let shown = matching(&self.all.borrow(), &find);
        send(self.list, WM_SETREDRAW, 0, 0);
        send(self.list, LB_RESETCONTENT, 0, 0);
        for at in &shown {
            let this = &self.all.borrow()[*at];
            let line = wide(&spoken(text(), &this.label, self.is_on(&this.field)));
            send(self.list, LB_ADDSTRING, 0, line.as_ptr() as isize);
        }
        let is_empty = shown.is_empty();
        self.shown.replace(shown);
        send(self.list, LB_SETCURSEL, 0, 0);
        send(self.list, WM_SETREDRAW, 1, 0);
        // SAFETY: a lista é nossa.
        unsafe { ShowWindow(self.list, if is_empty { SW_HIDE } else { SW_SHOWNA }) };
        repaint(self.form.window);
        repaint(self.list);
    }

    fn toggle(&self) {
        let row = send(self.list, LB_GETCURSEL, 0, 0) as usize;
        let Some(at) = self.shown.borrow().get(row).copied() else {
            return;
        };
        let (field, label) = {
            let this = &self.all.borrow()[at];
            (this.field.clone(), this.label.clone())
        };
        let Some(is_on) = self.app.toggle_extra(&field, &label) else {
            let full = text().more_full.replace('*', &extras::MOST.to_string());
            return self.form.tell(self.news, &full, true);
        };
        self.form.tell(self.news, text().more_keys, false);
        // Trocar o que o leitor de tela diz da linha é tirar e pôr.
        let line = wide(&spoken(text(), &label, is_on));
        let top = send(self.list, LB_GETTOPINDEX, 0, 0) as usize;
        send(self.list, WM_SETREDRAW, 0, 0);
        send(self.list, LB_DELETESTRING, row, 0);
        send(self.list, LB_INSERTSTRING, row, line.as_ptr() as isize);
        send(self.list, LB_SETCURSEL, row, 0);
        send(self.list, LB_SETTOPINDEX, top, 0);
        send(self.list, WM_SETREDRAW, 1, 0);
        repaint(self.list);
    }

    /// Se o clique foi na linha escolhida, e não no vazio abaixo dela.
    fn is_on_chosen(&self, l: LPARAM) -> bool {
        let row = send(self.list, LB_GETCURSEL, 0, 0);
        let mut area = RECT::default();
        send(
            self.list,
            LB_GETITEMRECT,
            row as usize,
            (&raw mut area) as isize,
        );
        row >= 0 && super::is_inside(&area, l)
    }

    fn list_area(&self) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(EDGE),
            top: s(LIST_TOP),
            right: s(EDGE + ROOM),
            bottom: s(LIST_TOP + LIST_TALL),
        }
    }

    fn field(&self) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(EDGE),
            top: s(FIELD_TOP),
            right: s(EDGE + ROOM),
            bottom: s(FIELD_TOP + BUTTON),
        }
    }

    fn paint(&self) {
        let p = self.form.palette.get();
        let none = to_utf16(text().more_none.as_bytes());
        // Enquanto os nomes não chegam, ainda não se sabe se não há nenhum.
        let is_empty = self.shown.borrow().is_empty() && !self.is_waiting.get();
        let mut job = PAINTSTRUCT::default();
        // SAFETY: a folha vale entre as duas chamadas.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, p.back);
            let empty = is_empty.then_some(&none[..]);
            self.form.draw_list_frame(dc, &self.list_area(), empty);
            let has_focus = GetFocus() == self.find;
            self.form.brush().field(dc, &self.field(), has_focus, false);
            EndPaint(self.form.window, &job);
        }
    }

    /// A caixa, o nome e, apagada à direita, a propriedade como a busca a conhece.
    fn draw_choice(&self, item: &DRAWITEMSTRUCT) {
        let all = self.all.borrow();
        let shown = self.shown.borrow();
        let Some(this) = shown.get(item.itemID as usize).and_then(|at| all.get(*at)) else {
            return;
        };
        let p = self.form.palette.get();
        let (area, is_chosen) = self.form.draw_row(item);
        let (front, muted) = if is_chosen {
            (p.on_chosen, p.muted_on_chosen)
        } else {
            (p.text, p.muted)
        };
        let side = self.form.scale(BOX);
        let top = area.top + (area.bottom - area.top - side) / 2;
        let square = RECT {
            left: area.left,
            top,
            right: area.left + side,
            bottom: top + side,
        };
        let is_on = self.is_on(&this.field);
        self.form.with_letter(item.hDC, Letter::Symbol, || {
            let brush = self.form.brush();
            brush.check(item.hDC, &square, is_on, false);
        });
        let half = RECT {
            left: (area.left + area.right) / 2,
            ..area
        };
        let title = RECT {
            left: square.right + self.form.scale(SMALL),
            right: half.left - self.form.scale(SMALL),
            ..area
        };
        for (area, line, color) in [(title, &this.label, front), (half, &this.field, muted)] {
            let units = to_utf16(line.as_bytes());
            let letter = Letter::Normal;
            self.form.write(item.hDC, &area, &units, letter, color);
        }
    }
}

impl Screen for Chooser<'_> {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let s = |n| self.form.scale(n);
        let place = |window, left, top, wide, tall| {
            // SAFETY: o controle é nosso.
            unsafe { MoveWindow(window, left, top, wide, tall, 0) };
        };
        let line = |window, top, tall| place(window, s(EDGE), s(top), s(ROOM), s(tall));
        line(self.find_title, TOP, TITLE);
        line(self.note, NOTE_TOP, LINE);
        line(self.news, NEWS_TOP, LINE);
        self.form.place_list(self.list, &self.list_area());
        let side = s(WIDTH - EDGE - BUTTON_WIDTH);
        place(self.close, side, s(CLOSE_TOP), s(BUTTON_WIDTH), s(BUTTON));
        let (field, tall) = (self.field(), self.form.letter_height());
        let top = field.top + (field.bottom - field.top - tall) / 2;
        let wide = field.right - field.left - s(MARGIN) * 2;
        place(self.find, field.left + s(MARGIN), top, wide, tall);
        flatten(self.find);
    }

    fn key(&self, message: &MSG) -> bool {
        let is_list = message.hwnd == self.list;
        match (message.message, message.wParam as VIRTUAL_KEY) {
            (WM_KEYDOWN, VK_SPACE) if is_list => self.toggle(),
            (WM_KEYDOWN, VK_RETURN) if is_list => self.toggle(),
            // SAFETY: a lista é nossa.
            (WM_KEYDOWN, VK_DOWN | VK_RETURN) if message.hwnd == self.find => unsafe {
                SetFocus(self.list);
            },
            (WM_LBUTTONUP, _) if is_list && self.is_on_chosen(message.lParam) => {
                self.toggle();
                // A lista ainda precisa saber que o botão subiu.
                return false;
            }
            _ => return false,
        }
        true
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            NAMED => self.named(),
            WM_COMMAND => match (w & 0xFFFF, (w >> 16) as u32) {
                (FIND, EN_CHANGE) => self.fill(),
                (FIND, EN_SETFOCUS | EN_KILLFOCUS) => {
                    // SAFETY: a janela é nossa e o retângulo vive durante a chamada.
                    unsafe { InvalidateRect(self.form.window, &self.field(), 0) };
                }
                (CLOSE, BN_CLICKED) => self.form.close(),
                _ => return None,
            },
            WM_PAINT => self.paint(),
            WM_DRAWITEM => {
                // SAFETY: nesta mensagem `l` aponta para a descrição do que desenhar, que aqui é sempre uma linha da lista.
                self.draw_choice(unsafe { &*(l as *const DRAWITEMSTRUCT) });
                return Some(1);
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

    #[test]
    fn textos_cabem_na_tela() {
        let ruler = Ruler::new();
        for t in BOTH {
            ruler.fits(t.more_find, Letter::Strong, ROOM);
            for line in [t.more_note, t.more_keys, t.more_failed] {
                ruler.fits(line, Letter::Normal, ROOM);
            }
            let full = t.more_full.replace('*', &extras::MOST.to_string());
            ruler.fits(&full, Letter::Normal, ROOM);
            ruler.fits(t.close, Letter::Normal, BUTTON_WIDTH - LARGE);
        }
    }

    #[test]
    fn colunas_em_uso_vem_primeiro_e_nao_se_repetem() {
        let names = [
            ("System.Author", "Autores"),
            ("System.Title", "Título"),
            ("System.Music.Artist", "Artistas participantes"),
        ];
        let names = names.map(|(field, label)| (field.to_owned(), label.to_owned()));
        let extras = [Extra::new("System.Title", "Título")];
        for t in BOTH {
            let mut names = names.to_vec();
            let width = property::own_name(t, property::WIDTH).unwrap();
            names.push(("System.Image.HorizontalSize".into(), width.into()));
            // Estas duas já são colunas do índice.
            names.push(("System.DateCreated".into(), "Data da criação".into()));
            names.push(("System.Size".into(), "Tamanho".into()));
            let all = gather(t, &extras, &names);
            assert_eq!(all[0].field, "System.Title");
            assert_eq!(all.len(), names.len() - 3 + property::OWN.len());
            let found = |find: &str| -> Vec<String> {
                let at = matching(&all, find);
                at.into_iter().map(|at| all[at].label.clone()).collect()
            };
            assert_eq!(found("titulo"), ["Título"]);
            assert_eq!(found("part ART"), ["Artistas participantes"]);
            assert_eq!(found("system.author"), ["Autores"]);
            assert_eq!(found("sha-256").len(), 1);
            assert_eq!(found("nada assim"), [""; 0]);
            assert_eq!(found("  ").len(), all.len());
            assert!(spoken(t, "Título", true).starts_with("Título, "));
            assert_eq!(spoken(t, "Título", false), "Título");
        }
    }
}
