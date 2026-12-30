//! A tela de opções.
//!
//! Não há um botão de confirmar: cada mudança já vale, e a janela de busca atrás mostra o efeito na hora.

use super::form::{Form, Letter, Screen, TOP, list_tall};
use super::menu::Command;
use super::{App, is_down, send};
use crate::excluded::{self, Added};
use crate::picker::Purpose;
use snout::design::*;
use snout::fold::to_utf16;
use snout::hotkey::{self, Flaw, HotKey};
use snout::paint;
use snout::panel::explain;
use snout::pipe::wide;
use snout::setup::SETTINGS;
use snout::text::{Text, plain, text};
use std::cell::RefCell;
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{
    CDRF_DODEFAULT, CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Medidas em pixels de uma tela a 100%. Cada parte começa onde a de cima acaba: um título, uma explicação, o controle e o que aconteceu com ele.
const WIDTH: i32 = OPTIONS_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const KEY_TOP: i32 = TOP;
const FIELD_TOP: i32 = KEY_TOP + TITLE + LINE + TIGHT;
const KEY_NEWS: i32 = FIELD_TOP + BUTTON + TIGHT;
const FOLDERS_TOP: i32 = KEY_NEWS + LINE + LARGE;
const LIST_TOP: i32 = FOLDERS_TOP + TITLE + LINE + TIGHT;
const LIST_TALL: i32 = list_tall(4);
const FOLDERS_NEWS: i32 = LIST_TOP + LIST_TALL + TIGHT;
const RULE_TOP: i32 = FOLDERS_NEWS + LINE + SMALL;
const BOXES_TOP: i32 = RULE_TOP + MARGIN;
const HEIGHT: i32 = BOXES_TOP + ROW * BOXES.len() as i32 + EDGE;

/// Os botões ao lado da lista não passam dela, e o de fechar, ao lado das caixas de marcar, não chega na linha acima delas.
const _: () = {
    assert!(BUTTON * 2 + SMALL <= LIST_TALL);
    assert!(HEIGHT - EDGE - BUTTON >= BOXES_TOP);
};
/// O que cada caixa de marcar liga e desliga, que é o mesmo que a linha do menu faz.
const BOXES: [Command; 3] = [Command::KeepHistory, Command::FilterBar, Command::OnTop];

/// Número de cada controle nos avisos do Windows.
const KEY: usize = 1;
const FORGET: usize = 2;
const LIST: usize = 3;
const ADD: usize = 4;
const TAKE: usize = 5;
const CLOSE: usize = 6;
const FIRST_BOX: usize = 7;

struct Options<'a> {
    app: &'a App,
    form: Form,
    /// Os dois títulos e a explicação de cada um.
    titles: [HWND; 2],
    notes: [HWND; 2],
    /// O campo que recebe a combinação e o botão que a tira.
    key: HWND,
    forget: HWND,
    list: HWND,
    add: HWND,
    take: HWND,
    /// O que aconteceu com a última mudança, uma linha para a combinação e outra para as pastas.
    news: [HWND; 2],
    boxes: [HWND; BOXES.len()],
    close: HWND,
    folders: RefCell<Vec<String>>,
}

/// Por que a combinação não serve, para mostrar abaixo do campo.
fn reason(t: &Text, flaw: &Flaw, name: &str) -> String {
    match flaw {
        Flaw::Key => t.key_wrong.to_owned(),
        Flaw::Few => t.key_few.replace('*', name),
        Flaw::Types(typed) => t.key_types.replace('*', name).replace('#', typed),
        Flaw::Taken => t.key_taken.replace('*', name),
    }
}

/// As teclas de apoio que estão apertadas, enquanto falta a principal.
fn held(ctrl: bool, alt: bool, shift: bool) -> String {
    let marks = [(ctrl, "Ctrl + "), (alt, "Alt + "), (shift, "Shift + ")];
    let marks = marks.iter().filter(|m| m.0).map(|m| m.1);
    marks.chain(["…"]).collect()
}

impl App {
    /// Abre a tela e só volta quando ela fecha.
    pub fn options(&self) {
        super::warn_if(Options::show(self).is_err());
    }

    /// Relê as pastas que ficam de fora e, se mudaram, refaz a busca.
    fn leave_out(&self, folders: &[String]) {
        if *self.without.borrow() != folders {
            self.without.replace(folders.to_vec());
            self.search();
        }
    }
}

impl<'a> Options<'a> {
    fn show(app: &'a App) -> io::Result<()> {
        let t = text();
        let form = Form::new::<Options>(
            w!("snout_options"),
            t.options_title,
            app.window,
            [WIDTH, HEIGHT],
        )?;
        // A ordem de criação é a do Tab, e o leitor de tela dá à lista o nome do rótulo que vem antes dela.
        let (key_title, key_note) = (form.title(t.key_title), form.line(t.key_note));
        let (key, forget) = (form.button("", KEY), form.button(t.take, FORGET));
        let key_news = form.line("");
        let (list_note, list_title) = (form.line(t.without_note), form.title(t.without_title));
        let options = Options {
            app,
            titles: [key_title, list_title],
            notes: [key_note, list_note],
            key,
            forget,
            list: form.list(LIST),
            add: form.button(t.add, ADD),
            take: form.button(t.take, TAKE),
            news: [key_news, form.line("")],
            boxes: std::array::from_fn(|at| {
                let style = BS_AUTOCHECKBOX as u32 | WS_TABSTOP;
                let label = plain(super::menu::label(t, BOXES[at]));
                form.child(w!("BUTTON"), &label, style, FIRST_BOX + at)
            }),
            close: form.main_button(t.close, CLOSE),
            folders: RefCell::default(),
            form,
        };
        Form::prepare(&options);
        options.show_key();
        options.show_folders(None);
        for (at, command) in BOXES.into_iter().enumerate() {
            options.show_box(at, command);
        }
        Form::run(&options, key);
        Ok(())
    }
    /// Uma tecla com o campo da combinação em foco. As que servem para andar pela tela continuam servindo.
    fn catch(&self, message: u32, key: VIRTUAL_KEY, l: LPARAM) -> bool {
        let (ctrl, alt, shift) = (is_down(VK_CONTROL), is_down(VK_MENU), is_down(VK_SHIFT));
        match message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {}
            WM_KEYUP | WM_SYSKEYUP => {
                self.write_key();
                // Soltar o Alt sozinho abriria o menu da janela.
                return message == WM_SYSKEYUP || key == VK_MENU;
            }
            _ => return false,
        }
        let is_plain = !ctrl && !alt;
        match key {
            VK_TAB | VK_ESCAPE | VK_RETURN if is_plain => return false,
            VK_F4 if alt && !ctrl && !shift => return false,
            VK_BACK | VK_DELETE if is_plain => self.change_key(None),
            VK_CONTROL | VK_MENU | VK_SHIFT => {
                // SAFETY: o campo é nosso e o texto termina em zero.
                unsafe { SetWindowTextW(self.key, wide(&held(ctrl, alt, shift)).as_ptr()) };
            }
            // A tecla continua apertada, e isto é só a repetição dela.
            _ if l >> 30 & 1 == 1 => {}
            _ => self.try_key(HotKey {
                ctrl,
                alt,
                shift,
                key,
            }),
        }
        true
    }

    fn try_key(&self, chosen: HotKey) {
        if hotkey::load(SETTINGS) == Some(chosen) && hotkey::is_waiting() {
            return self.show_key();
        }
        match chosen.check() {
            Ok(()) => self.change_key(Some(chosen)),
            Err(flaw) => {
                let name = chosen.name(text().space_bar);
                self.tell(0, &reason(text(), &flaw, &name), true);
            }
        }
    }

    fn change_key(&self, chosen: Option<HotKey>) {
        match hotkey::change(chosen) {
            Ok(()) => self.show_key(),
            Err(error) => self.tell(0, &explain(&error), true),
        }
    }

    /// Escreve no campo a combinação que está valendo.
    fn write_key(&self) {
        let now = hotkey::load(SETTINGS);
        let line = now.map_or(text().key_none.to_owned(), |key| key.name(text().space_bar));
        // SAFETY: os controles são nossos e o texto termina em zero.
        unsafe {
            // Nesta ordem, porque a cor do campo depende de o botão estar aceso.
            EnableWindow(self.forget, now.is_some() as i32);
            SetWindowTextW(self.key, wide(&line).as_ptr());
        }
    }

    fn show_key(&self) {
        self.write_key();
        let Some(now) = hotkey::load(SETTINGS) else {
            return self.tell(0, text().key_hint, false);
        };
        let name = now.name(text().space_bar);
        if hotkey::is_waiting() {
            self.tell(0, &text().key_ready.replace('*', &name), false);
        } else {
            self.tell(0, &reason(text(), &Flaw::Taken, &name), true);
        }
    }

    /// Conta o que aconteceu, na linha da combinação ou na das pastas.
    fn tell(&self, which: usize, line: &str, is_trouble: bool) {
        self.form.tell(self.news[which], line, is_trouble);
    }

    /// Mostra as pastas guardadas, com esta escolhida.
    fn show_folders(&self, chosen: Option<usize>) {
        let (folders, trouble) = match excluded::load(SETTINGS) {
            Ok(folders) => (folders, String::new()),
            Err(error) => (Vec::new(), explain(&error)),
        };
        self.tell(1, &trouble, !trouble.is_empty());
        send(self.list, LB_RESETCONTENT, 0, 0);
        for folder in &folders {
            send(self.list, LB_ADDSTRING, 0, wide(folder).as_ptr() as isize);
        }
        if let Some(at) = chosen.filter(|_| !folders.is_empty()) {
            send(self.list, LB_SETCURSEL, at.min(folders.len() - 1), 0);
        }
        let how = if folders.is_empty() {
            SW_HIDE
        } else {
            SW_SHOWNA
        };
        // SAFETY: a lista é nossa.
        unsafe { ShowWindow(self.list, how) };
        self.app.leave_out(&folders);
        self.folders.replace(folders);
        self.folder_picked();
        super::repaint(self.form.window);
    }

    fn picked_folder(&self) -> Option<usize> {
        let at = send(self.list, LB_GETCURSEL, 0, 0);
        usize::try_from(at)
            .ok()
            .filter(|at| *at < self.folders.borrow().len())
    }

    fn folder_picked(&self) {
        let is_any = self.picked_folder().is_some();
        self.form.enable(self.take, is_any, self.add);
    }

    fn add(&self) {
        let picked = match self
            .app
            .ask_folder(self.form.window, Purpose::LeaveOut, 0, &[])
        {
            Ok(Some(picked)) => picked,
            Ok(None) => return,
            Err(error) => return self.tell(1, &explain(&error), true),
        };
        match excluded::leave_out(SETTINGS, &picked) {
            Ok(Added::New(at)) => self.show_folders(Some(at)),
            Ok(Added::Old(at)) => {
                self.show_folders(Some(at));
                self.tell(1, text().without_old, false);
            }
            Ok(Added::Full) => {
                let most = excluded::MOST.to_string();
                self.tell(1, &text().without_full.replace('*', &most), true);
            }
            Ok(Added::Far) => self.tell(1, text().without_far, true),
            Err(error) => self.tell(1, &explain(&error), true),
        }
    }

    fn take(&self) {
        let Some(at) = self.picked_folder() else {
            return;
        };
        let folder = self.folders.borrow()[at].clone();
        match excluded::remove(SETTINGS, &folder) {
            Ok(()) => self.show_folders(Some(at)),
            Err(error) => self.tell(1, &explain(&error), true),
        }
    }

    fn show_box(&self, at: usize, command: Command) {
        let is_on = self.app.state(command).1;
        send(self.boxes[at], BM_SETCHECK, is_on as usize, 0);
    }

    fn clicked(&self, id: usize) {
        match id {
            // SAFETY: o campo é nosso.
            KEY => unsafe { _ = SetFocus(self.key) },
            FORGET => {
                // SAFETY: o campo é nosso, e o botão vai ficar apagado.
                unsafe { SetFocus(self.key) };
                self.change_key(None);
            }
            ADD => self.add(),
            TAKE => self.take(),
            CLOSE => self.form.close(),
            _ => {
                let at = id - FIRST_BOX;
                if let Some(command) = BOXES.get(at) {
                    self.app.run(*command);
                    self.show_box(at, *command);
                }
            }
        }
    }

    /// O contorno da lista, que também guarda o lugar dela quando está vazia.
    fn list_area(&self) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(EDGE),
            top: s(LIST_TOP),
            right: s(WIDTH - EDGE - BUTTON_WIDTH - SMALL),
            bottom: s(LIST_TOP + LIST_TALL),
        }
    }
    fn paint(&self) {
        let (p, s) = (self.form.palette.get(), |n| self.form.scale(n));
        let is_empty = self.folders.borrow().is_empty();
        let none = to_utf16(text().without_none.as_bytes());
        let mut job = PAINTSTRUCT::default();
        // SAFETY: a folha vale entre as duas chamadas.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, p.back);
            let empty = is_empty.then_some(&none[..]);
            self.form.draw_list_frame(dc, &self.list_area(), empty);
            let rule = RECT {
                left: s(EDGE),
                top: s(RULE_TOP),
                right: s(WIDTH - EDGE),
                bottom: s(RULE_TOP) + 1,
            };
            paint::fill(dc, &rule, p.line);
            EndPaint(self.form.window, &job);
        }
    }
    /// O campo da combinação, com a mesma cara de um campo de texto. Por dentro é um botão, que recebe o teclado sem deixar escrever.
    fn draw_key(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        if !paint::is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let p = self.form.palette.get();
        let (dc, mut area) = (draw.hdc, draw.rc);
        // SAFETY: as chamadas só consultam. O botão ao lado só fica aceso com uma combinação valendo.
        let (has_focus, is_set) =
            unsafe { (GetFocus() == self.key, IsWindowEnabled(self.forget) != 0) };
        self.form
            .brush()
            .field(dc, &area, has_focus, paint::is_hot(draw));
        area.left += self.form.scale(MARGIN);
        area.right -= self.form.scale(MARGIN);
        let color = if is_set { p.text } else { p.muted };
        self.form
            .write(dc, &area, &paint::label(self.key), Letter::Normal, color);
        CDRF_SKIPDEFAULT as LRESULT
    }
    fn draw_folder(&self, item: &DRAWITEMSTRUCT) {
        let p = self.form.palette.get();
        if let Some(folder) = self.folders.borrow().get(item.itemID as usize) {
            let (area, is_chosen) = self.form.draw_row(item);
            let color = if is_chosen { p.on_chosen } else { p.text };
            let units = to_utf16(folder.as_bytes());
            self.form
                .write(item.hDC, &area, &units, Letter::Normal, color);
        }
    }

    fn draw_box(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        if !paint::is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let (form, brush) = (&self.form, self.form.brush());
        let (dc, mut area, window) = (draw.hdc, draw.rc, draw.hdr.hwndFrom);
        let label = paint::label(window);
        let wide = form.with_letter(dc, Letter::Normal, || paint::width(dc, &label));
        paint::fill(dc, &area, brush.palette.back);
        // SAFETY: a chamada só consulta.
        let has_focus = unsafe { GetFocus() } == window && paint::shows_focus(form.window);
        let around = RECT {
            right: area.left + form.scale(TIGHT + BOX + SMALL) + wide + form.scale(SMALL),
            ..area
        };
        brush.body(dc, &around, brush.palette.back, has_focus);
        let side = form.scale(BOX);
        let (left, top) = (
            area.left + form.scale(TIGHT),
            area.top + (area.bottom - area.top - side) / 2,
        );
        let square = RECT {
            left,
            top,
            right: left + side,
            bottom: top + side,
        };
        let is_on = send(window, BM_GETCHECK, 0, 0) != 0;
        form.with_letter(dc, Letter::Symbol, || {
            brush.check(dc, &square, is_on, paint::is_hot(draw));
        });
        area.left = square.right + form.scale(SMALL);
        form.write(dc, &area, &label, Letter::Normal, brush.palette.text);
        CDRF_SKIPDEFAULT as LRESULT
    }
}
impl Screen for Options<'_> {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let s = |n| self.form.scale(n);
        let place = |window, left, top, wide, tall| {
            // SAFETY: o controle é nosso.
            unsafe { MoveWindow(window, left, top, wide, tall, 0) };
        };
        let side = s(WIDTH - EDGE - BUTTON_WIDTH);
        let button = |window, top| place(window, side, top, s(BUTTON_WIDTH), s(BUTTON));
        for (at, top) in [KEY_TOP, FOLDERS_TOP].into_iter().enumerate() {
            place(self.titles[at], s(EDGE), s(top), s(ROOM), s(TITLE));
            place(self.notes[at], s(EDGE), s(top + TITLE), s(ROOM), s(LINE));
        }
        for (at, top) in [KEY_NEWS, FOLDERS_NEWS].into_iter().enumerate() {
            place(self.news[at], s(EDGE), s(top), s(ROOM), s(LINE));
        }
        let wide = side - s(EDGE + SMALL);
        place(self.key, s(EDGE), s(FIELD_TOP), wide, s(BUTTON));
        button(self.forget, s(FIELD_TOP));
        self.form.place_list(&self.list_area());
        button(self.add, s(LIST_TOP));
        button(self.take, s(LIST_TOP + BUTTON + SMALL));
        for (at, window) in self.boxes.into_iter().enumerate() {
            // Um pouco para fora, porque o contorno do foco passa em volta da caixa, e é a caixa que se alinha com o resto.
            let (left, top) = (s(EDGE - TIGHT), s(BOXES_TOP + ROW * at as i32));
            place(window, left, top, wide, s(ROW));
        }
        button(self.close, s(HEIGHT - EDGE - BUTTON));
    }
    fn key(&self, message: &MSG) -> bool {
        let key = message.wParam as VIRTUAL_KEY;
        if message.hwnd == self.key && self.catch(message.message, key, message.lParam) {
            return true;
        }
        let is_take = message.message == WM_KEYDOWN && key == VK_DELETE;
        if is_take && message.hwnd == self.list {
            self.take();
            return true;
        }
        false
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            // O seletor já apaga esta janela quando aparece, mas até lá passa um instante.
            WM_COMMAND | WM_CLOSE if self.app.is_asking() => {}
            WM_COMMAND => match (w & 0xFFFF, (w >> 16) as u32) {
                (LIST, LBN_SELCHANGE) => self.folder_picked(),
                (LIST, _) => return None,
                (id, BN_CLICKED) => self.clicked(id),
                _ => return None,
            },

            WM_PAINT => self.paint(),
            WM_DRAWITEM => {
                // SAFETY: nesta mensagem `l` aponta para a descrição do que desenhar, que aqui é sempre uma linha da lista.
                self.draw_folder(unsafe { &*(l as *const DRAWITEMSTRUCT) });
                return Some(1);
            }
            WM_NOTIFY => {
                // SAFETY: todo aviso começa por um NMHDR, e o código dele diz qual é a estrutura inteira.
                unsafe {
                    let header = &*(l as *const NMHDR);
                    if header.code != NM_CUSTOMDRAW {
                        return None;
                    }
                    let draw = &*(l as *const NMCUSTOMDRAW);
                    return if header.hwndFrom == self.key {
                        Some(self.draw_key(draw))
                    } else if self.boxes.contains(&header.hwndFrom) {
                        Some(self.draw_box(draw))
                    } else {
                        None
                    };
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

    const LONGEST: HotKey = HotKey {
        ctrl: true,
        alt: true,
        shift: true,
        key: VK_SPACE,
    };

    /// Uma linha que não coubesse seria cortada sem ninguém perceber.
    #[test]
    fn textos_cabem_na_tela() {
        let ruler = Ruler::new();
        let fits = |line: &str, room| ruler.fits(line, Letter::Normal, room);
        for t in BOTH {
            let name = LONGEST.name(t.space_bar);
            for title in [t.key_title, t.without_title] {
                ruler.fits(title, Letter::Strong, ROOM);
            }
            for line in [t.key_note, t.key_hint, t.without_note, t.without_old] {
                fits(line, ROOM);
            }
            fits(t.without_far, ROOM);
            fits(&t.without_full.replace('*', "30"), ROOM);
            fits(&t.key_ready.replace('*', &name), ROOM);
            for flaw in [Flaw::Key, Flaw::Few, Flaw::Types("ß".into()), Flaw::Taken] {
                fits(&reason(t, &flaw, &name), ROOM);
            }
            for label in [t.add, t.take, t.close] {
                fits(label, BUTTON_WIDTH - LARGE);
            }
            for command in BOXES {
                let label = plain(super::super::menu::label(t, command));
                fits(&label, ROOM - BUTTON_WIDTH - SMALL * 3 - TIGHT - BOX);
            }
        }
    }
    #[test]
    fn motivo_diz_a_combinacao_e_nao_deixa_marcas() {
        for t in BOTH {
            for flaw in [Flaw::Key, Flaw::Few, Flaw::Types("₢".into()), Flaw::Taken] {
                let line = reason(t, &flaw, "Ctrl + C");
                assert!(!line.contains(['*', '#']), "{line}");
                assert_eq!(line.contains("Ctrl + C"), flaw != Flaw::Key, "{line}");
            }
            assert!(reason(t, &Flaw::Types("₢".into()), "x").contains('₢'));
        }
        assert_eq!(held(true, true, false), "Ctrl + Alt + …");
        assert_eq!(held(false, false, false), "…");
    }
}
