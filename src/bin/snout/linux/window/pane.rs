//! O painel ao lado da lista, com o arquivo escolhido e o que se sabe dele.
//!
//! Quem lê o arquivo é uma thread, que só existe depois que alguém escolhe um item com o painel aberto. O texto dá para rolar, marcar e copiar, mas não para mudar.

use super::super::brush::{Brush, Ink, Lean};
use super::super::glance::{self, Body, Found};
use super::super::letters::{Letters, letter};
use super::grid::{draw_picture, with_care};
use super::typing::{spelled, sym};
use super::*;
use crate::reader::{Reader, Why, Wish as Glance, fit};
use snout::memory::give_back;
use std::ops::Range;

/// Quanto o arquivo anterior ainda fica na tela quando o novo demora. Trocar na hora faria o painel piscar a cada passo na lista.
const LATE: Duration = Duration::from_millis(250);
/// As linhas debaixo do nome, que pode ocupar duas.
const DETAILS: i32 = 3;
const NAME_LINES: i32 = 2;

/// O começo de um arquivo de texto.
pub struct Page {
    /// Aqui ele só anda e marca.
    pub field: Field,
    is_cut: bool,
    /// Onde começa e acaba cada linha, com a largura e o tamanho da letra em que isso vale.
    lines: Vec<Range<usize>>,
    laid: (i32, i32),
    /// Quantas linhas já rolaram.
    pub top: f64,
}

impl Page {
    fn new(text: String, is_cut: bool) -> Self {
        Self {
            field: Field::with(text, 0..0),
            is_cut,
            lines: Vec::new(),
            laid: (0, 0),
            top: 0.0,
        }
    }

    /// Quebra o texto em linhas, se a largura ou a letra mudou.
    fn lay(&mut self, letters: &mut Letters, size: i32, wide: i32) {
        if self.laid != (wide, size) {
            self.lines = letters.lines(&self.field.text, size, wide as f32);
            self.laid = (wide, size);
        }
    }

    /// A linha em que está esta posição do texto.
    fn line_of(&self, at: usize) -> usize {
        let after = self.lines.partition_point(|line| line.start <= at);
        after.saturating_sub(1)
    }

    fn line(&self, at: usize) -> &str {
        self.lines
            .get(at)
            .map_or("", |line| &self.field.text[line.clone()])
    }

    /// Até onde o cursor vai nesta linha. Numa que só quebrou por falta de lugar, depois da última letra ele já estaria na de baixo.
    fn end_of(&self, at: usize) -> usize {
        let Some(line) = self.lines.get(at) else {
            return 0;
        };
        let is_broken = self
            .lines
            .get(at + 1)
            .is_some_and(|next| next.start == line.end);
        let last = self.line(at).chars().next_back().map_or(0, char::len_utf8);
        line.end - if is_broken { last } else { 0 }
    }

    fn roll(&mut self, by: f64, room: i32) {
        let most = (self.lines.len() as f64 - f64::from(room)).max(0.0);
        self.top = (self.top + by).clamp(0.0, most);
    }

    /// Rola o necessário para o cursor aparecer.
    fn follow(&mut self, room: i32) {
        let at = self.line_of(self.field.caret) as f64;
        self.top = self.top.clamp((at + 1.0 - f64::from(room)).max(0.0), at);
        self.top = self.top.floor();
    }
}

#[derive(Default)]
pub struct Pane {
    reader: Option<Reader<Found>>,
    /// O que foi pedido por último.
    wanted: Option<Glance>,
    /// Desde quando se espera por ele com outro arquivo na tela.
    late: Option<Instant>,
    /// O que está na tela. Enquanto um arquivo demora, só o nome dele e os dados que já temos.
    pub shown: Option<(Row, Option<Found>)>,
    pub page: Option<Page>,
    /// A altura de uma linha do texto. Fica guardada porque, durante o desenho, as letras já estão em uso.
    line: i32,
}

impl Pane {
    pub fn due(&self) -> Option<Instant> {
        self.late.map(|since| since + LATE)
    }
}

/// As linhas debaixo do nome. A última é o que só se descobre abrindo o arquivo, ou por que ele não aparece.
fn details(row: &Row, found: Option<&Found>, is_cut: bool) -> [String; DETAILS as usize] {
    let t = text();
    let mut parts = Vec::new();
    if let Some(found) = found {
        if let Some((wide, high)) = found.sides {
            parts.push(format!("{wide} × {high}"));
        }
        parts.extend(match found.body {
            Body::Text(..) => is_cut.then(|| t.preview_cut.to_owned()),
            Body::Nothing(Why::Empty) => Some(t.preview_blank.to_owned()),
            Body::Nothing(Why::Unknown) => Some(t.preview_none.to_owned()),
            Body::Nothing(Why::Folder) | Body::Image(_) => None,
        });
    }
    let kind = [2, line::SIZE].map(|column| line::cell(row, column));
    [
        kind.join(" · "),
        line::date(row.modified),
        parts.join(" · "),
    ]
}

impl Window {
    /// Reparte o lugar do painel entre o arquivo e o que se sabe dele.
    pub fn lay_pane(&mut self, letters_line: i32) {
        let all = self.places.pane;
        if all.w == 0 {
            return;
        }
        let high = letters_line * (NAME_LINES + DETAILS) + self.px(TIGHT);
        let inside = Area::new(
            all.x + self.px(MARGIN),
            all.y + self.px(SMALL),
            all.w - self.px(MARGIN) * 2,
            (all.h - self.px(SMALL) * 2).max(0),
        );
        let middle = (inside.below() - high).max(inside.y);
        let body = (middle - self.px(SMALL) - inside.y).max(0);
        self.places.body = Area { h: body, ..inside };
        self.places.about = Area::new(inside.x, middle, inside.w, inside.below() - middle);
        self.pane.line = letters_line;
        let size = letter(self.zoom, LIST_TEXT);
        if let Some(page) = &mut self.pane.page {
            page.lay(&mut self.letters.borrow_mut(), size, inside.w);
        }
        let room = self.page_room();
        if let Some(page) = &mut self.pane.page {
            page.roll(0.0, room);
        }
    }

    /// Quantas linhas do texto cabem inteiras. A última pela metade pareceria defeito.
    fn page_room(&self) -> i32 {
        (self.places.body.h / self.pane.line.max(1)).max(1)
    }

    pub(super) fn toggle_pane(&mut self) {
        self.settings.has_pane = !self.settings.has_pane;
        self.is_dirty = true;
        if !self.settings.has_pane {
            self.pane = Pane::default();
            self.leave_page();
            give_back();
        }
    }

    /// Sem texto no painel, o teclado volta para a lista em vez de se perder.
    fn leave_page(&mut self) {
        if self.focus == Focus::Pane && self.pane.page.is_none() {
            self.focus = Focus::List;
        }
    }

    /// Pede o item escolhido, se ainda não for ele que está no painel.
    pub fn follow_pane(&mut self) {
        let body = self.places.body;
        if !self.settings.has_pane || self.pressed == Spot::Grip || body.w <= 0 || body.h <= 0 {
            return;
        }
        let Some(row) = self.one().cloned() else {
            if self.pane.wanted.take().is_some() {
                self.pane.late = None;
                if let Some(reader) = &self.pane.reader {
                    reader.ask(None);
                }
                self.show_file(None);
            }
            return;
        };
        let wish = Glance {
            row,
            room: (body.w, body.h),
            icon: 0,
            page: 0,
        };
        if self.pane.wanted.as_ref() == Some(&wish) {
            return;
        }
        let old = self.pane.wanted.replace(wish.clone());
        let is_same = old.is_some_and(|old| old.row == wish.row);
        // Só uma imagem depende do tamanho do painel, e ler o texto de novo o faria voltar ao começo.
        let is_fixed = matches!(
            &self.pane.shown,
            Some((_, Some(found))) if !matches!(found.body, Body::Image(_))
        );
        if is_same && is_fixed {
            return;
        }
        if !is_same {
            self.pane.late = Some(Instant::now());
        }
        let reader = self.pane.reader.get_or_insert_with(|| {
            let (pictures, post) = (self.pictures.clone(), self.post.clone());
            Reader::start(
                move |wish| glance::load(pictures.as_deref(), wish),
                with_care,
                move || post.send(News::Pictured),
            )
        });
        reader.ask(Some(wish));
    }

    /// Mostra o arquivo que chegou, se ainda for ele que se quer ver.
    pub(super) fn previewed(&mut self) {
        let done = self.pane.reader.as_ref().and_then(Reader::take);
        let Some((wish, found)) = done else { return };
        let is_wanted = self.pane.wanted.as_ref().map(|wanted| &wanted.row) == Some(&wish.row);
        if is_wanted {
            self.pane.late = None;
            self.show_file(Some((wish.row, Some(found))));
        }
    }

    /// O arquivo está demorando: sai o anterior e fica só o que já se sabe deste.
    pub(super) fn pane_is_late(&mut self) {
        self.pane.late = None;
        let row = self.pane.wanted.as_ref().map(|wanted| wanted.row.clone());
        self.show_file(row.map(|row| (row, None)));
    }

    fn show_file(&mut self, mut new: Option<(Row, Option<Found>)>) {
        self.pane.page = None;
        if let Some((_, Some(found))) = &mut new
            && let Body::Text(text, is_cut) = &mut found.body
        {
            // O texto fica num lugar só.
            self.pane.page = Some(Page::new(std::mem::take(text), *is_cut));
        }
        self.pane.shown = new;
        self.leave_page();
        self.place();
        self.is_dirty = true;
    }

    /// O que se sabe do arquivo que está no painel, linha por linha.
    pub fn pane_details(&self) -> Option<(String, [String; DETAILS as usize])> {
        let (row, found) = self.pane.shown.as_ref()?;
        let is_cut = self.pane.page.as_ref().is_some_and(|page| page.is_cut);
        let details = details(row, found.as_ref(), is_cut);
        Some((line::shown(&row.name), details))
    }

    pub fn draw_pane(&self, b: &mut Brush) {
        let p = b.p;
        let (all, body, about) = (self.places.pane, self.places.body, self.places.about);
        if all.w == 0 {
            return;
        }
        let whole = std::mem::replace(&mut b.canvas.clip, all);
        b.canvas.fill(all, p.back);
        let is_held = [self.hover, self.pressed].contains(&Spot::Grip);
        let edge = if is_held { p.muted } else { p.line };
        b.canvas
            .fill(Area::new(all.x, all.y, b.hair(), all.h), edge);
        let Some((name, details)) = self.pane_details() else {
            let middle = Area::new(body.x, all.y, body.w, all.h);
            let ink = Ink::new(LIST_TEXT, p.muted).lean(Lean::Middle);
            b.line(text().preview_empty, middle, ink);
            b.canvas.clip = whole;
            return;
        };
        if let Some((row, Some(found))) = &self.pane.shown {
            match &found.body {
                Body::Text(..) => self.draw_page(b),
                Body::Image(picture) => {
                    b.canvas.clip = body;
                    draw_picture(b, body, Some(picture), row, PANE_ICON, p.muted);
                    b.canvas.clip = all;
                }
                Body::Nothing(_) => draw_picture(b, body, None, row, PANE_ICON, p.muted),
            }
        }
        let style = (LIST_TEXT, p.text, Lean::Left);
        let mut y = about.y + self.draw_name(b, &name, &[], about, style) + b.px(TIGHT);
        let (up, down) = b.letters.heights(letter(self.zoom, LIST_TEXT));
        for line in &details {
            let area = Area::new(about.x, y, about.w, up + down);
            b.line(line, area, Ink::new(LIST_TEXT, p.muted));
            y += up + down;
        }
        b.canvas.clip = whole;
    }

    fn draw_page(&self, b: &mut Brush) {
        let Some(page) = &self.pane.page else { return };
        let (p, body) = (b.p, self.places.body);
        let size = letter(self.zoom, LIST_TEXT);
        let (up, down) = b.letters.heights(size);
        let line = up + down;
        let clip = b.canvas.clip;
        b.canvas.clip = Area {
            w: body.w + b.hair(),
            ..body
        };
        let marked = page.field.marked();
        let first = page.top as usize;
        let room = (body.h / line.max(1)).max(1) as usize;
        for (at, part) in page.lines.iter().enumerate().skip(first).take(room) {
            let base = body.y + (at - first) as i32 * line + up;
            let run = b.letters.measure(&page.field.text[part.clone()], size);
            let (from, to) = (marked.start.max(part.start), marked.end.min(part.end));
            // Uma linha vazia no meio do trecho também aparece marcada.
            let goes_on = marked.start <= part.end && marked.end > part.end;
            if from < to || goes_on {
                let x = |at: usize| body.x as f32 + run.at(at.saturating_sub(part.start));
                let tail = if goes_on { b.px(TIGHT) } else { 0 };
                let (left, right) = (x(from.min(part.end)), x(to));
                let wide = (right - left).ceil() as i32 + tail;
                let back = Area::new(left as i32, base - up, wide, line);
                b.canvas.fill(back, p.select);
            }
            let left = body.x as f32;
            b.letters
                .draw(&mut b.canvas, &run, size, (left, base), |at| {
                    if marked.contains(&(at + part.start)) {
                        p.on_select
                    } else {
                        p.text
                    }
                });
        }
        if self.has_focus(Focus::Pane) && self.is_lit() && marked.is_empty() {
            let caret = self.page_place(b.letters, page.field.caret..page.field.caret);
            b.canvas.fill(caret, p.text);
        }
        b.canvas.clip = clip;
        if let Some(thumb) = self.page_thumb() {
            let is_on = [self.hover, self.pressed].contains(&Spot::Rail);
            let ink = if is_on { p.muted } else { p.line };
            b.round(thumb, SCROLL / 2, ink);
        }
    }

    /// O cursor no texto do painel, em pontos da janela.
    fn page_caret(&self) -> Area {
        let Some(page) = &self.pane.page else {
            return Area::default();
        };
        self.page_area(page.field.caret..page.field.caret)
    }

    /// Onde está um trecho do texto do painel, contando só a linha em que ele começa.
    pub fn page_area(&self, range: Range<usize>) -> Area {
        self.page_place(&mut self.letters.borrow_mut(), range)
    }

    fn page_place(&self, letters: &mut Letters, range: Range<usize>) -> Area {
        let Some(page) = &self.pane.page else {
            return Area::default();
        };
        let at = page.line_of(range.start);
        let start = page.lines.get(at).map_or(0, |line| line.start);
        let size = letter(self.zoom, LIST_TEXT);
        let run = letters.measure(page.line(at), size);
        let [from, to] = [range.start, range.end].map(|at| run.at(at - start) as i32);
        let (body, line) = (self.places.body, self.pane.line);
        let y = body.y + (at as i32 - page.top as i32) * line;
        Area::new(
            body.x + from,
            y,
            (to - from).max(self.px(HAIR).max(1)),
            line,
        )
    }

    /// Por onde o texto do painel rola.
    pub fn page_track(&self) -> Area {
        let body = self.places.body;
        match self.pane.page {
            Some(_) => Area::new(body.right(), body.y, self.px(MARGIN), body.h),
            None => Area::default(),
        }
    }

    pub fn page_thumb(&self) -> Option<Area> {
        let (page, track) = (self.pane.page.as_ref()?, self.page_track());
        let (whole, room) = (page.lines.len() as f64, f64::from(self.page_room()));
        if whole <= room || track.h <= 0 {
            return None;
        }
        let all = f64::from(track.h);
        let high = (all * room / whole).max(f64::from(self.px(ROW))).min(all);
        let y = (all - high) * page.top / (whole - room);
        let wide = self.px(SCROLL);
        let x = track.x + (track.w - wide) / 2;
        Some(Area::new(x, track.y + y as i32, wide, high as i32))
    }

    pub(super) fn drag_rail(&mut self) {
        let (Some(thumb), track) = (self.page_thumb(), self.page_track()) else {
            return;
        };
        let room = f64::from(track.h - thumb.h).max(1.0);
        let at = f64::from(self.mouse.1 - self.grab) - f64::from(track.y);
        let lines = self.page_room();
        if let Some(page) = &mut self.pane.page {
            let whole = page.lines.len() as f64 - f64::from(lines);
            page.top = ((at / room).clamp(0.0, 1.0) * whole).round();
            self.is_dirty = true;
        }
    }

    /// Muda a largura do painel com o mouse na borda dele.
    pub(super) fn drag_grip(&mut self) {
        let room = self.dots().0;
        let wanted = room - (self.mouse.0 - self.grab) as i32;
        let room = room - self.places.tree.w;
        let wide = fit(wanted, room, self.px(PANE_LEAST), self.px(LIST_LEAST));
        self.settings.pane = wide * 120 / self.zoom as i32;
        self.is_dirty = true;
    }

    /// A letra do texto do painel mais perto do mouse.
    pub(super) fn letter_in_page(&self) -> usize {
        let Some(page) = &self.pane.page else {
            return 0;
        };
        let body = self.places.body;
        let down = (self.mouse.1 - body.y as f32) / self.pane.line.max(1) as f32;
        let at = (page.top.floor() + f64::from(down).floor()).max(0.0) as usize;
        let at = at.min(page.lines.len().saturating_sub(1));
        self.letter_in_line(page, at, self.mouse.0 - body.x as f32)
    }

    fn letter_in_line(&self, page: &Page, at: usize, x: f32) -> usize {
        let size = letter(self.zoom, LIST_TEXT);
        let line = page.line(at);
        let run = self.letters.borrow_mut().measure(line, size);
        let start = page.lines.get(at).map_or(0, |line| line.start);
        (start + run.near(x, line.len())).min(page.end_of(at))
    }

    /// O texto do painel, se é nele que as teclas valem.
    pub fn read_page(&self) -> Option<&Page> {
        self.pane
            .page
            .as_ref()
            .filter(|_| self.focus == Focus::Pane)
    }

    pub(super) fn copy_page(&mut self) {
        let Some(page) = &self.pane.page else { return };
        let text = page.field.chosen().to_owned();
        if !text.is_empty() {
            self.wishes.push_back(Wish::Copy(Clip {
                text,
                ..Clip::default()
            }));
        }
    }

    pub(super) fn roll_page(&mut self, lines: f64) {
        let room = self.page_room();
        if let Some(page) = &mut self.pane.page {
            page.roll(lines, room);
            self.is_dirty = true;
        }
    }

    /// As teclas de quem está no texto do painel.
    pub(super) fn key_in_page(&mut self, key: &Pressed) -> bool {
        let room = self.page_room();
        let Some(page) = &self.pane.page else {
            return false;
        };
        let last = page.lines.len().saturating_sub(1);
        let now = page.line_of(page.field.caret);
        let up_or_down = |by: i64| {
            let x = self.page_caret().x - self.places.body.x;
            let to = (now as i64 + by).clamp(0, last as i64) as usize;
            self.letter_in_line(page, to, x as f32)
        };
        let line = page.lines.get(now).cloned().unwrap_or_default();
        let to = match key.sym {
            sym::UP => Some(up_or_down(-1)),
            sym::DOWN => Some(up_or_down(1)),
            sym::PAGE_UP => Some(up_or_down(-i64::from(room))),
            sym::PAGE_DOWN => Some(up_or_down(i64::from(room))),
            sym::HOME if key.ctrl => Some(0),
            sym::END if key.ctrl => Some(page.field.text.len()),
            sym::HOME => Some(line.start),
            sym::END => Some(page.end_of(now)),
            _ => None,
        };
        let Some(page) = &mut self.pane.page else {
            return false;
        };
        match (to, key.sym) {
            (Some(to), _) => page.field.go(to, key.shift),
            (_, sym::LEFT | sym::RIGHT) => {
                let is_right = key.sym == sym::RIGHT;
                page.field.walk(is_right, key.shift, key.ctrl);
            }
            _ => {
                match spelled(key).as_str() {
                    "Ctrl+A" => page.field.mark_all(),
                    "Ctrl+C" => self.copy_page(),
                    _ => return false,
                }
                return true;
            }
        }
        page.follow(room);
        self.typed = Instant::now();
        true
    }

    /// Leva a marca do texto até onde o mouse está, e rola quando ele passa das pontas.
    pub(super) fn pull_page(&mut self, at: usize, y: i32) {
        let body = self.places.body;
        if y < body.y || y >= body.below() {
            self.roll_page(if y < body.y { -1.0 } else { 1.0 });
        }
        if let Some(page) = &mut self.pane.page {
            page.field.go(at, true);
        }
        self.is_dirty = true;
    }

    /// Marca um trecho do texto, ou só leva o cursor, e o traz para a vista.
    pub(super) fn mark_page(&mut self, range: Range<usize>) {
        let room = self.page_room();
        if let Some(page) = &mut self.pane.page {
            page.field.go(range.start, false);
            page.field.go(range.end, true);
            page.follow(room);
        }
        self.typed = Instant::now();
        self.is_dirty = true;
    }

    /// De onde sai o menu do texto, pedido pelo teclado.
    pub(super) fn page_menu_area(&self) -> Area {
        self.page_caret()
    }
}
