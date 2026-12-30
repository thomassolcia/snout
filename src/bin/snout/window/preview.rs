//! O painel ao lado da lista, com o arquivo escolhido e o que se sabe dele.
//!
//! Quem lê o arquivo é a thread de `crate::preview`, que só existe depois que alguém escolhe um item com o painel aberto. O texto fica num campo do Windows, para dar para rolar, marcar e copiar, e o resto é desenhado na própria janela.

use super::{App, client_area, is_inside, kind_name, send, unpacked};
use crate::format::Local;
use crate::preview::{Body, Found, Reader, Why, Wish};
use snout::design::*;
use snout::fold::to_utf16;
use snout::memory::give_back;
use snout::paint::{self, Ink};
use snout::pipe::wide;
use snout::protocol::Row;
use snout::text::text;
use std::cell::{Cell, RefCell};
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, HDC,
    InvalidateRect, SRCCOPY, ScreenToClient, SelectObject, SetViewportOrgEx,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{EM_SETSEL, EM_SETTABSTOPS};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, ReleaseCapture, SetCapture, SetFocus,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

/// A thread que lê os arquivos terminou um.
pub const PREVIEWED: u32 = WM_APP + 7;
/// O relógio de um arquivo que está demorando, e quanto o anterior ainda fica na tela, em milissegundos. Trocar na hora faria o painel piscar a cada passo na lista.
pub const LATE: usize = 2;
const LATE_AFTER: u32 = 250;

/// As linhas debaixo do nome, que pode ocupar duas.
const DETAILS: i32 = 3;
const NAME_LINES: i32 = 2;

#[derive(Default)]
pub struct Pane {
    is_on: Cell<bool>,
    /// A largura numa tela a 100%.
    width: Cell<i32>,
    /// O campo com o texto, criado quando aparece o primeiro.
    text: Cell<HWND>,
    reader: RefCell<Option<Reader>>,
    /// O que foi pedido por último.
    wanted: RefCell<Option<Wish>>,
    /// O que está na tela. Enquanto um arquivo demora, só o nome dele e os dados que já temos.
    shown: RefCell<Option<(Row, Option<Found>)>>,
    page: Cell<u32>,
    /// A distância entre o mouse e a borda, enquanto a pessoa a puxa.
    pull: Cell<Option<i32>>,
}

impl Pane {
    pub fn new(is_on: bool, width: i32) -> Self {
        Self {
            is_on: Cell::new(is_on),
            width: Cell::new(width),
            ..Self::default()
        }
    }

    pub fn is_on(&self) -> bool {
        self.is_on.get()
    }

    pub fn width(&self) -> i32 {
        self.width.get()
    }

    /// O campo do texto, se houver um arquivo de texto à mostra.
    pub fn text(&self) -> Option<HWND> {
        let text = self.text.get();
        // SAFETY: a chamada só consulta.
        (!text.is_null() && unsafe { IsWindowVisible(text) } != 0).then_some(text)
    }

    /// O campo do texto, mesmo escondido. Nulo enquanto ninguém precisou dele.
    pub fn text_window(&self) -> HWND {
        self.text.get()
    }

    pub fn is_pulling(&self) -> bool {
        self.pull.get().is_some()
    }
}

/// As partes do painel: ele todo, onde o arquivo aparece e onde fica o que se sabe dele.
struct Parts {
    all: RECT,
    body: RECT,
    about: RECT,
    /// A altura de uma linha de texto.
    line: i32,
}

/// A largura que o painel pode ter numa janela com `room` de largura, sem espremer a lista.
fn fit(wanted: i32, room: i32, least: i32, list: i32) -> i32 {
    wanted.min(room - list).max(least)
}

/// Uma duração como `3:07` ou `1:02:45`.
fn clock(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// As linhas debaixo do nome. A última é o que só se descobre abrindo o arquivo, ou por que ele não aparece.
fn details(row: &Row, found: Option<&Found>) -> [String; DETAILS as usize] {
    let (t, local) = (text(), Local::current());
    let mut parts = Vec::new();
    if let Some(found) = found {
        if let Some((wide, tall)) = found.sides {
            parts.push(format!("{wide} × {tall}"));
        }
        parts.extend(found.lasts.map(clock));
        let count = |n: u32| local.count(n as u64);
        parts.extend(match &found.body {
            Body::Page(_, at, many) => {
                let page = t.preview_page.replace('*', &count(at + 1));
                Some(page.replace('#', &count(*many)))
            }
            Body::Text(_, true) => Some(t.preview_cut.to_owned()),
            Body::Icon(_, Why::Away) => Some(t.preview_away.to_owned()),
            Body::Icon(_, Why::Empty) => Some(t.preview_blank.to_owned()),
            Body::Icon(_, Why::Unknown) => Some(t.preview_none.to_owned()),
            Body::Icon(_, Why::Folder) | Body::Image(_) | Body::Text(_, false) => None,
        });
    }
    let size = local.size(row.size);
    let kind = [kind_name(row), size].join(" · ");
    [kind, local.date(row.modified), parts.join(" · ")]
}

impl App {
    /// A área do painel, que vai da altura da lista até o rodapé. `None` quando ele está fechado.
    pub fn pane_area(&self) -> Option<RECT> {
        if !self.pane.is_on() {
            return None;
        }
        let area = client_area(self.window);
        let (least, list) = (self.scale(PANE_LEAST), self.scale(LIST_LEAST));
        let wanted = self.scale(self.pane.width());
        Some(RECT {
            left: area.right - fit(wanted, area.right, least, list),
            top: self.list_top(),
            right: area.right,
            bottom: area.bottom - self.scale(ROW) - 1,
        })
    }

    fn pane_parts(&self) -> Option<Parts> {
        let all = self.pane_area()?;
        let mut line = 0;
        self.with_dc(self.window, |dc| {
            self.with_font(dc, 0, || line = paint::height(dc));
        });
        let tall = line * (NAME_LINES + DETAILS) + self.scale(TIGHT);
        let inside = RECT {
            left: all.left + self.scale(MARGIN),
            top: all.top + self.scale(SMALL),
            right: all.right - self.scale(MARGIN),
            bottom: all.bottom - self.scale(SMALL),
        };
        let middle = (inside.bottom - tall).max(inside.top);
        Some(Parts {
            all,
            line,
            body: RECT {
                bottom: (middle - self.scale(SMALL)).max(inside.top),
                ..inside
            },
            about: RECT {
                top: middle,
                ..inside
            },
        })
    }

    pub fn toggle_pane(&self) {
        let is_on = !self.pane.is_on.get();
        self.pane.is_on.set(is_on);
        if !is_on {
            self.pane.wanted.take();
            self.show_file(None);
            self.pane.reader.take();
        }
        self.arrange();
        if !is_on {
            give_back();
        }
    }

    /// Mostra o item escolhido, se ainda não for ele que está no painel.
    pub fn follow_pane(&self) {
        if !self.pane.is_on() || self.pane.is_pulling() {
            return;
        }
        let row = self.only.borrow().as_ref().map(|(_, row)| row.clone());
        let Some(row) = row else {
            if self.pane.wanted.take().is_some() {
                self.ask_pane(None);
                self.show_file(None);
            }
            return;
        };
        let Some(Parts { body, .. }) = self.pane_parts() else {
            return;
        };
        let old = self.pane.wanted.borrow().clone();
        let is_same = old.as_ref().is_some_and(|old| old.row == row);
        if !is_same {
            self.pane.page.set(0);
        }
        let wish = Wish {
            row,
            room: (body.right - body.left, body.bottom - body.top),
            icon: self.scale(PANE_ICON),
            page: self.pane.page.get(),
        };
        let is_page = old.as_ref().is_some_and(|old| old.page == wish.page);
        if old.as_ref() == Some(&wish) || wish.room.0 <= 0 || wish.room.1 <= 0 {
            return;
        }
        self.pane.wanted.replace(Some(wish.clone()));
        // O texto e o ícone não dependem do tamanho do painel, e ler de novo faria o texto voltar ao começo.
        let is_fixed = self.pane.shown.borrow().as_ref().is_some_and(|(_, found)| {
            let body = found.as_ref().map(|f| &f.body);
            matches!(body, Some(Body::Text(..) | Body::Icon(..)))
        });
        if is_same && is_page && is_fixed {
            return;
        }
        self.ask_pane(Some(wish));
        if !is_same {
            // SAFETY: a janela é nossa. Com um arquivo ainda a caminho, a espera recomeça.
            unsafe { SetTimer(self.window, LATE, LATE_AFTER, None) };
        }
    }

    fn ask_pane(&self, wish: Option<Wish>) {
        // SAFETY: a janela é nossa.
        unsafe { KillTimer(self.window, LATE) };
        let mut reader = self.pane.reader.borrow_mut();
        if wish.is_none() && reader.is_none() {
            return;
        }
        let target = self.window as isize;
        let reader = reader.get_or_insert_with(|| {
            Reader::start(move || {
                // SAFETY: se a janela já tiver fechado, a mensagem só não chega.
                unsafe { PostMessageW(target as HWND, PREVIEWED, 0, 0) };
            })
        });
        reader.ask(wish);
    }

    /// O arquivo pedido chegou.
    pub fn previewed(&self) {
        let done = self.pane.reader.borrow().as_ref().and_then(Reader::take);
        let Some((wish, found)) = done else { return };
        {
            let mut wanted = self.pane.wanted.borrow_mut();
            let Some(wanted) = wanted.as_mut() else {
                return;
            };
            if wanted.row != wish.row || wanted.page != wish.page {
                return;
            }
            if let Body::Page(_, at, _) = found.body {
                wanted.page = at;
                self.pane.page.set(at);
            }
        }
        // SAFETY: a janela é nossa.
        unsafe { KillTimer(self.window, LATE) };
        self.show_file(Some((wish.row, Some(found))));
    }

    /// O arquivo está demorando: sai o anterior e fica só o que já se sabe deste.
    pub fn pane_is_late(&self) {
        // SAFETY: a janela é nossa.
        unsafe { KillTimer(self.window, LATE) };
        let row = self.pane.wanted.borrow().as_ref().map(|w| w.row.clone());
        if let Some(row) = row {
            self.show_file(Some((row, None)));
        }
    }

    /// Troca o que está no painel.
    fn show_file(&self, mut new: Option<(Row, Option<Found>)>) {
        let words = new.as_mut().and_then(|(_, found)| match found {
            // O campo guarda a cópia dele.
            Some(Found {
                body: Body::Text(words, _),
                ..
            }) => Some(std::mem::take(words)),
            _ => None,
        });
        self.pane.shown.replace(new);
        match words {
            Some(mut words) => {
                words.push(0);
                let field = self.text_field();
                // SAFETY: o campo é nosso e o texto termina em zero.
                unsafe {
                    SetWindowTextW(field, words.as_ptr());
                    ShowWindow(field, SW_SHOWNA);
                }
            }
            None => self.hide_text(),
        }
        self.repaint_pane();
    }

    fn hide_text(&self) {
        let Some(field) = self.pane.text() else {
            return;
        };
        // SAFETY: as janelas são nossas, e o texto é constante.
        unsafe {
            // Num campo escondido o teclado se perderia.
            if GetFocus() == field {
                SetFocus(self.list);
            }
            ShowWindow(field, SW_HIDE);
            SetWindowTextW(field, w!(""));
        }
    }

    fn text_field(&self) -> HWND {
        let old = self.pane.text.get();
        if !old.is_null() {
            return old;
        }
        let child = |class: PCWSTR, style: u32| {
            // SAFETY: os textos são constantes, e a janela dona é nossa.
            unsafe {
                CreateWindowExW(
                    0,
                    class,
                    std::ptr::null(),
                    WS_CHILD | style,
                    0,
                    0,
                    0,
                    0,
                    self.window,
                    std::ptr::null_mut(),
                    GetModuleHandleW(std::ptr::null()),
                    std::ptr::null(),
                )
            }
        };
        let label = child(w!("STATIC"), WS_VISIBLE);
        // SAFETY: o texto termina em zero. É deste rótulo sem tamanho que o leitor de tela tira o nome do campo.
        unsafe { SetWindowTextW(label, wide(text().preview_text).as_ptr()) };
        let style = (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32;
        let field = child(w!("EDIT"), WS_VSCROLL | WS_TABSTOP | style);
        self.pane.text.set(field);
        self.give_menu(field);
        self.palette.get().control(field);
        self.set_pane_font();
        self.place_text();
        field
    }

    pub fn set_pane_font(&self) {
        let field = self.pane.text_window();
        if field.is_null() {
            return;
        }
        send(field, WM_SETFONT, self.fonts.get()[0] as usize, 1);
        // Quatro letras, que no Windows são quatro partes cada uma.
        let stop = 16_u32;
        send(field, EM_SETTABSTOPS, 1, (&raw const stop) as isize);
    }

    /// Põe o campo do texto no lugar dele.
    pub fn place_text(&self) {
        let field = self.pane.text_window();
        if let Some(Parts { body, line, .. }) = self.pane_parts()
            && !field.is_null()
        {
            let (wide, tall) = (body.right - body.left, body.bottom - body.top);
            // Só linhas inteiras, senão a última aparece cortada ao meio.
            let tall = tall - tall % line.max(1);
            // SAFETY: o campo é nosso.
            unsafe { MoveWindow(field, body.left, body.top, wide, tall, 1) };
        }
    }

    pub fn repaint_pane(&self) {
        if let Some(area) = self.pane_area() {
            // SAFETY: a janela é nossa e o retângulo vive durante a chamada.
            unsafe { InvalidateRect(self.window, &area, 0) };
        }
    }

    /// Desenha o painel numa folha à parte e só depois na tela, para a imagem não piscar enquanto a borda é puxada.
    pub fn draw_pane(&self, dc: HDC) {
        let Some(parts) = self.pane_parts() else {
            return;
        };
        let Parts { all, .. } = parts;
        let (wide, tall) = (all.right - all.left, all.bottom - all.top);
        if wide <= 0 || tall <= 0 {
            return;
        }
        // SAFETY: a folha e a imagem são criadas e desfeitas aqui, e a folha anda para que os lugares sejam os da janela.
        unsafe {
            let paper = CreateCompatibleDC(dc);
            let image = CreateCompatibleBitmap(dc, wide, tall);
            let old = SelectObject(paper, image);
            SetViewportOrgEx(paper, -all.left, -all.top, std::ptr::null_mut());
            self.draw_parts(paper, &parts);
            let (left, top) = (all.left, all.top);
            BitBlt(dc, left, top, wide, tall, paper, left, top, SRCCOPY);
            SelectObject(paper, old);
            DeleteObject(image);
            DeleteDC(paper);
        }
    }

    fn draw_parts(&self, dc: HDC, parts: &Parts) {
        let p = self.palette.get();
        paint::fill(dc, &parts.all, p.back);
        let edge = RECT {
            right: parts.all.left + 1,
            ..parts.all
        };
        paint::fill(dc, &edge, p.line);
        let muted = Ink {
            text: p.muted,
            ..Ink::default()
        };
        let write = |area: &RECT, words: &[u16], ink| {
            self.with_font(dc, 0, || paint::name(dc, area, words, &[], ink));
        };
        let shown = self.pane.shown.borrow();
        let Some((row, found)) = &*shown else {
            let middle = (parts.body.top + parts.about.bottom) / 2;
            let area = RECT {
                top: middle - self.scale(LINE),
                ..parts.body
            };
            return write(&area, &to_utf16(text().preview_empty.as_bytes()), muted);
        };
        if let Some(Found {
            body: Body::Image(image) | Body::Page(image, ..) | Body::Icon(Some(image), _),
            ..
        }) = found
        {
            image.draw_inside(dc, &parts.body);
        }
        let ink = Ink {
            text: p.text,
            ..Ink::default()
        };
        let mut area = parts.about;
        let name = to_utf16(&row.name);
        write(&area, &name, ink);
        self.with_font(dc, 0, || {
            let line = parts.line;
            let is_long = paint::width(dc, &name) > area.right - area.left;
            area.top += if is_long { line * NAME_LINES } else { line } + self.scale(TIGHT);
            for words in details(row, found.as_ref()) {
                paint::name(dc, &area, &to_utf16(words.as_bytes()), &[], muted);
                area.top += line;
            }
        });
    }

    /// Se o ponto está na borda que muda a largura do painel.
    pub fn is_on_grip(&self, l: LPARAM) -> bool {
        self.pane_area().is_some_and(|area| {
            let grip = RECT {
                right: area.left + self.scale(SMALL),
                ..area
            };
            is_inside(&grip, l)
        })
    }

    pub fn start_pull(&self, l: LPARAM) {
        if let Some(area) = self.pane_area() {
            self.pane.pull.set(Some(unpacked(l).x - area.left));
            // SAFETY: a janela é nossa, e o mouse é solto junto com o botão.
            unsafe { SetCapture(self.window) };
        }
    }

    pub fn pull(&self, l: LPARAM) {
        let Some(from) = self.pane.pull.get() else {
            return;
        };
        let room = client_area(self.window).right;
        let (least, list) = (self.scale(PANE_LEAST), self.scale(LIST_LEAST));
        let wide = fit(room - unpacked(l).x + from, room, least, list);
        let dpi = self.dpi.get() as i32;
        let width = (wide * 96 + dpi / 2) / dpi;
        if self.pane.width.replace(width) != width {
            self.arrange();
        }
    }

    pub fn end_pull(&self) {
        // SAFETY: a chamada só solta o mouse, e o aviso dela é que termina o trabalho.
        unsafe { ReleaseCapture() };
    }

    /// O mouse foi solto, pela pessoa ou pelo Windows. A imagem agora vem do tamanho certo.
    pub fn pulled(&self) {
        if self.pane.pull.take().is_some() {
            self.follow_pane();
        }
    }

    /// A roda do mouse em cima de um PDF passa as páginas. Devolve se era o caso.
    pub fn turn_page(&self, w: WPARAM, l: LPARAM) -> bool {
        let mut at: POINT = unpacked(l);
        // SAFETY: o ponto só é convertido.
        unsafe { ScreenToClient(self.window, &mut at) };
        let is_here = self
            .pane_area()
            .is_some_and(|area| is_inside(&area, super::packed(at)));
        let pages = match &*self.pane.shown.borrow() {
            Some((_, Some(found))) if is_here => match found.body {
                Body::Page(_, _, many) => many,
                _ => return false,
            },
            _ => return false,
        };
        let now = self.pane.page.get();
        let next = if (w >> 16) as i16 > 0 {
            now.saturating_sub(1)
        } else {
            (now + 1).min(pages.saturating_sub(1))
        };
        if self.pane.page.replace(next) != next {
            self.follow_pane();
        }
        true
    }

    pub fn select_pane_text(&self) {
        send(self.pane.text_window(), EM_SETSEL, 0, -1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> Row {
        Row {
            name: b"praia.jpg".to_vec(),
            size: 2048,
            modified: 1_700_000_000,
            ..Default::default()
        }
    }

    fn found(body: Body) -> Found {
        Found {
            body,
            sides: None,
            lasts: None,
        }
    }

    #[test]
    fn painel_nao_espreme_a_lista_nem_some() {
        assert_eq!(fit(320, 1100, 200, 320), 320);
        assert_eq!(fit(900, 1100, 200, 320), 780);
        assert_eq!(fit(50, 1100, 200, 320), 200);
        // Na menor janela os dois ainda cabem.
        let room = LEAST_SIZE.0;
        let pane = fit(900, room, PANE_LEAST, LIST_LEAST);
        assert!(pane >= PANE_LEAST && room - pane >= LIST_LEAST);
        const { assert!(PANE >= PANE_LEAST && FIRST_SIZE.0 - PANE >= LIST_LEAST) };
    }

    #[test]
    fn duracao_so_mostra_as_horas_quando_ha() {
        let all = [(7, "0:07"), (187, "3:07"), (3765, "1:02:45")];
        for (seconds, shown) in all {
            assert_eq!(clock(seconds), shown);
        }
    }

    #[test]
    fn linhas_do_painel_dizem_o_que_se_sabe_do_arquivo() {
        let bare = details(&row(), None);
        assert!(bare[0].contains("JPG") && bare[0].contains('2'), "{bare:?}");
        assert!(!bare[1].is_empty());
        assert_eq!(bare[2], "");
        let mut video = found(Body::Icon(None, Why::Folder));
        video.sides = Some((1920, 1080));
        video.lasts = Some(65);
        assert_eq!(details(&row(), Some(&video))[2], "1920 × 1080 · 1:05");
        let last = |body| details(&row(), Some(&found(body)))[2].clone();
        assert_eq!(last(Body::Text(Vec::new(), false)), "");
        let said = [
            last(Body::Text(Vec::new(), true)),
            last(Body::Icon(None, Why::Away)),
            last(Body::Icon(None, Why::Empty)),
            last(Body::Icon(None, Why::Unknown)),
        ];
        for (at, line) in said.iter().enumerate() {
            assert!(!line.is_empty() && !said[..at].contains(line), "{line}");
        }
    }
}
