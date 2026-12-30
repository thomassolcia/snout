//! A janela com desenho próprio: fala direto com o gerenciador de janelas pelo Wayland e pinta cada ponto, como o Snout faz no Windows.

mod canvas;
mod field;
mod keys;
mod letters;
mod roll;
mod wire;

use canvas::{Area, Canvas};
use field::Field;
use janela_linux::{
    COLUMNS, Line, Wanted, Watch, color, connect, filters, foot, open, size, title,
};
use keys::{Keys, Pressed};
use letters::Letters;
use snout::client::{Client, Status};
use snout::protocol::{Row, Search};
use snout::search::Query;
use snout::text::text;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::time::{Duration, Instant};
use wire::{Arg::*, DISPLAY, Event, Wire};

const PATIENCE: Duration = Duration::from_millis(15);
const BLINK: Duration = Duration::from_millis(600);
/// Depois deste tempo sem ninguém escrever o cursor fica parado, e o programa dorme de verdade.
const BLINKS: Duration = Duration::from_secs(10);
const LEFT_BUTTON: u32 = 0x110;

/// O que o gerenciador de janelas oferece. Zero quer dizer que ele não tem.
#[derive(Default)]
struct Offers {
    compositor: u32,
    shm: u32,
    seat: u32,
    base: u32,
    decorations: u32,
    shapes: u32,
    viewporter: u32,
    fractions: u32,
}

/// Uma folha para desenhar, na memória que os dois lados enxergam.
struct Sheet {
    id: u32,
    dots: *mut u32,
    len: usize,
    is_busy: bool,
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: a folha foi mapeada com este tamanho e ninguém mais a usa deste lado.
        unsafe { libc::munmap(self.dots.cast(), self.len * 4) };
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Spot {
    #[default]
    Nothing,
    Edge(u32),
    Title,
    Least,
    Most,
    Close,
    Field,
    Filter(usize),
    Column(usize),
    Row(u32),
    Track,
}

/// Onde está cada parte, em pontos da tela.
#[derive(Default)]
struct Places {
    title: Area,
    field: Area,
    filters: Vec<Area>,
    head: Area,
    columns: [Area; 5],
    list: Area,
    foot: Area,
    track: Area,
}

struct Window {
    wire: Wire,
    offers: Offers,
    registry: u32,
    /// O pedido que volta quando a lista do que há terminou.
    end: u32,
    surface: u32,
    shell: u32,
    toplevel: u32,
    viewport: u32,
    fraction: u32,
    decoration: u32,
    pointer: u32,
    shape: u32,
    keyboard: u32,
    frame: u32,
    sheets: Vec<Sheet>,
    /// Tamanho sem a ampliação da tela, que vem em 120 avos.
    size: (i32, i32),
    next_size: (i32, i32),
    zoom: u32,
    is_ready: bool,
    is_dirty: bool,
    is_active: bool,
    is_wide: bool,
    has_frame: bool,
    is_over: bool,
    mouse: (f32, f32),
    serial: u32,
    enter: u32,
    cursor: u32,
    hover: Spot,
    pressed: Spot,
    /// A distância entre o mouse e o topo da barra de rolagem, quando ela é arrastada.
    grab: f32,
    last_click: Option<(Instant, u32)>,
    repeat: Option<(u32, Instant)>,
    pace: (u32, u32),
    typed: Instant,
    keys: Keys,
    letters: Letters,
    client: Client,
    field: Field,
    wanted: Wanted,
    query: Query,
    top: f64,
    chosen: Option<u32>,
    /// O número da última busca pedida e o da que está na tela.
    asked: u64,
    shown: u64,
    places: Places,
    watch: Watch,
}

impl Window {
    fn px(&self, value: i32) -> i32 {
        (value * self.zoom as i32 + 60) / 120
    }

    fn row(&self) -> i32 {
        self.px(size::ROW)
    }

    fn put_places(&mut self) {
        let (w, h) = (self.px(self.size.0), self.px(self.size.1));
        let (margin, small) = (self.px(size::MARGIN), self.px(size::SMALL));
        let mut y = 0;
        let mut take = |high: i32, after: i32| {
            y += high + after;
            y - high - after
        };
        let title = if self.has_frame {
            0
        } else {
            self.px(size::TITLE)
        };
        let title = Area::new(
            0,
            take(
                title,
                if self.has_frame {
                    small
                } else {
                    self.px(size::TIGHT)
                },
            ),
            w,
            title,
        );
        let high = self.px(size::FIELD);
        let field = Area::new(margin, take(high, small), w - margin * 2, high);
        let row = self.row();
        let line = take(row, self.px(size::TIGHT));
        let mut x = margin;
        let (letter, tight) = (self.px(size::LETTER), self.px(size::TIGHT));
        let filters = filters().iter().map(|(name, _)| {
            let wide = self.letters.measure(name, letter).wide().ceil() as i32 + margin * 2;
            x += wide + tight;
            Area::new(x - wide - tight, line, wide, row)
        });
        let filters = filters.collect();
        let head = Area::new(0, take(row, 0), w, row);
        let list = Area::new(0, y, w, (h - row - y).max(0));
        let track = Area::new(w - margin, list.y, margin, list.h);
        let fixed: i32 = COLUMNS.iter().map(|(_, wide)| self.px(*wide)).sum();
        let rest = (w - margin * 2 - fixed).max(0);
        let mut x = margin;
        let columns = std::array::from_fn(|at| {
            let wide = match at {
                0 => rest * 45 / 100,
                1 => rest - rest * 45 / 100,
                _ => self.px(COLUMNS[at].1),
            };
            x += wide;
            Area::new(x - wide, head.y, wide, row)
        });
        self.places = Places {
            title,
            field,
            filters,
            head,
            columns,
            list,
            foot: Area::new(0, h - row, w, row),
            track,
        };
    }

    /// A barra de rolagem, se a lista não cabe inteira.
    fn thumb(&self, total: u32) -> Option<Area> {
        let track = self.places.track;
        let whole = f64::from(total) * f64::from(self.row());
        let page = f64::from(track.h);
        if whole <= page {
            return None;
        }
        let high = (page * page / whole).max(f64::from(self.px(size::ROW)));
        let y = (page - high) * self.top / (whole - page);
        let wide = self.px(6);
        Some(Area::new(
            track.x + (track.w - wide) / 2,
            track.y + y as i32,
            wide,
            high as i32,
        ))
    }

    fn hold_top(&mut self) {
        let whole = f64::from(self.client.view().total) * f64::from(self.row());
        let most = (whole - f64::from(self.places.list.h)).max(0.0);
        self.top = self.top.clamp(0.0, most);
    }

    fn spot(&self, x: f32, y: f32) -> Spot {
        let places = &self.places;
        if !self.has_frame && !self.is_wide {
            let (w, h) = (self.px(self.size.0) as f32, self.px(self.size.1) as f32);
            let edge = self.px(5) as f32;
            let mut edges = 0;
            for (is_near, bit) in [
                (y < edge, 1),
                (y > h - edge, 2),
                (x < edge, 4),
                (x > w - edge, 8),
            ] {
                edges |= if is_near { bit } else { 0 };
            }
            if edges != 0 {
                return Spot::Edge(edges);
            }
        }
        if places.title.has(x, y) {
            let from_end = (places.title.w as f32 - x) as i32 / self.px(46).max(1);
            return [Spot::Close, Spot::Most, Spot::Least]
                .get(from_end as usize)
                .copied()
                .unwrap_or(Spot::Title);
        }
        let filter = places.filters.iter().position(|a| a.has(x, y));
        let column = places.columns.iter().position(|a| a.has(x, y));
        match () {
            _ if places.field.has(x, y) => Spot::Field,
            _ if filter.is_some() => Spot::Filter(filter.unwrap()),
            _ if column.is_some() => Spot::Column(column.unwrap()),
            _ if places.track.has(x, y) => Spot::Track,
            _ if places.list.has(x, y) => {
                let at =
                    (f64::from(y) - f64::from(places.list.y) + self.top) / f64::from(self.row());
                if at < f64::from(self.client.view().total) {
                    Spot::Row(at as u32)
                } else {
                    Spot::Nothing
                }
            }
            () => Spot::Nothing,
        }
    }

    fn sheet(&mut self, len: usize) -> io::Result<Option<usize>> {
        if self.sheets.first().is_some_and(|s| s.len != len) {
            for sheet in std::mem::take(&mut self.sheets) {
                self.wire.send(sheet.id, 0, &[]);
            }
        }
        if let Some(at) = self.sheets.iter().position(|s| !s.is_busy) {
            return Ok(Some(at));
        }
        // A segunda folha só existe com quem demora a soltar a primeira.
        if self.sheets.len() == 2 {
            return Ok(None);
        }
        let bytes = len * 4;
        // SAFETY: o arquivo na memória é novo, só nosso, e tem o tamanho mapeado.
        let (file, dots) = unsafe {
            let raw = libc::memfd_create(c"snout".as_ptr(), libc::MFD_CLOEXEC);
            if raw < 0 {
                return Err(io::Error::last_os_error());
            }
            let file = OwnedFd::from_raw_fd(raw);
            if libc::ftruncate(raw, bytes as i64) != 0 {
                return Err(io::Error::last_os_error());
            }
            let access = libc::PROT_READ | libc::PROT_WRITE;
            let dots = libc::mmap(
                std::ptr::null_mut(),
                bytes,
                access,
                libc::MAP_SHARED,
                raw,
                0,
            );
            if dots == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            (file, dots.cast())
        };
        let (w, h) = (self.px(self.size.0), self.px(self.size.1));
        let args = [Fd(file.as_raw_fd()), I(bytes as i32)];
        let pool = self.wire.make(self.offers.shm, 0, &args);
        let id = self.wire.make(pool, 0, &[I(0), I(w), I(h), I(w * 4), U(1)]);
        self.wire.send(pool, 1, &[]);
        self.wire.flush()?;
        self.sheets.push(Sheet {
            id,
            dots,
            len,
            is_busy: false,
        });
        Ok(Some(self.sheets.len() - 1))
    }

    fn paint(&mut self) -> io::Result<()> {
        let (w, h) = (self.px(self.size.0), self.px(self.size.1));
        let Some(at) = self.sheet((w * h) as usize)? else {
            return Ok(());
        };
        self.is_dirty = false;
        self.put_places();
        self.hold_top();
        let sheet = &mut self.sheets[at];
        sheet.is_busy = true;
        // SAFETY: a folha tem este tamanho, e o outro lado só a lê depois do aviso.
        let dots = unsafe { std::slice::from_raw_parts_mut(sheet.dots, sheet.len) };
        let id = sheet.id;
        let is_full = self.draw(&mut Canvas::new(dots, w, h));
        if self.viewport != 0 {
            let (w, h) = self.size;
            self.wire.send(self.viewport, 2, &[I(w), I(h)]);
        }
        self.wire.send(self.surface, 1, &[U(id), I(0), I(0)]);
        self.wire.send(self.surface, 9, &[I(0), I(0), I(w), I(h)]);
        self.frame = self.wire.make(self.surface, 3, &[]);
        self.wire.send(self.surface, 6, &[]);
        self.wire.flush()?;
        self.watch.drawn(is_full);
        Ok(())
    }

    /// Desenha a janela inteira, e diz se a lista já é a da última busca.
    fn draw(&mut self, canvas: &mut Canvas) -> bool {
        let row = self.row();
        let list = self.places.list;
        let seen = roll::visible(self.top, list.h, row);
        let view = self.client.rows(seen.clone(), PATIENCE);
        canvas.fill(canvas.clip, color::BACK);
        self.draw_top(canvas);
        let whole = canvas.clip;
        canvas.clip = list;
        let folded = self.px(size::ROUND);
        for at in seen.start..seen.end.min(view.total) {
            let y = list.y + roll::place(at, self.top, row);
            let area = Area::new(
                self.px(4),
                y,
                list.w - self.px(4) - self.places.track.w,
                row,
            );
            if self.chosen == Some(at) || self.hover == Spot::Row(at) {
                let is_chosen = self.chosen == Some(at);
                let back = if is_chosen {
                    color::CHOSEN
                } else {
                    color::HOVER
                };
                canvas.round(area, folded as f32, back);
                if is_chosen {
                    let bar = Area::new(area.x, y + self.px(7), self.px(3), row - self.px(14));
                    canvas.round(bar, 1.5, color::ACCENT);
                }
            }
            if let Some(item) = view.row(at) {
                self.draw_row(canvas, item, y);
            }
        }
        canvas.clip = whole;
        if let Some(thumb) = self.thumb(view.total) {
            let is_on = self.hover == Spot::Track || self.pressed == Spot::Track;
            let ink = if is_on { color::MUTED } else { color::LINE };
            canvas.round(thumb, thumb.w as f32 / 2.0, ink);
        }
        let below = self.places.foot;
        let hair = self.px(1).max(1);
        canvas.fill(Area::new(0, below.y, below.w, hair), color::LINE);
        let line = match view.status {
            Status::Ready => foot(view.total, view.space),
            Status::Offline => text().offline.to_owned(),
            _ => String::new(),
        };
        self.write(canvas, &line, below, size::LETTER, color::MUTED);
        view.status == Status::Ready && view.serial == self.asked
    }

    /// Escreve uma linha no meio da altura de `area`, a partir da margem.
    fn write(&mut self, canvas: &mut Canvas, line: &str, area: Area, letter: i32, ink: u32) {
        let (margin, letter) = (self.px(size::MARGIN), self.px(letter));
        let (run, _) = self.letters.fit(line, letter, (area.w - margin * 2) as f32);
        let y = self.base(area, letter);
        let at = ((area.x + margin) as f32, y);
        self.letters.draw(canvas, &run, letter, at, |_| ink);
    }

    fn base(&mut self, area: Area, letter: i32) -> i32 {
        let (up, down) = self.letters.heights(letter);
        area.y + (area.h - up - down) / 2 + up
    }

    fn draw_top(&mut self, canvas: &mut Canvas) {
        let (margin, unit) = (self.px(size::MARGIN), self.zoom as f32 / 120.0);
        let round = self.px(size::ROUND) as f32;
        if !self.has_frame {
            let area = self.places.title;
            let name = self.name();
            let ink = if self.is_active {
                color::TEXT
            } else {
                color::MUTED
            };
            self.write(canvas, &name, area, size::LETTER, ink);
            let wide = self.px(46);
            for (at, spot) in [Spot::Close, Spot::Most, Spot::Least]
                .into_iter()
                .enumerate()
            {
                let button = Area::new(area.w - wide * (at as i32 + 1), 0, wide, area.h);
                if self.hover == spot {
                    canvas.fill(button, color::CHOSEN);
                }
                let (x, y) = (button.x as f32 + wide as f32 / 2.0, area.h as f32 / 2.0);
                let r = 5.0 * unit;
                match spot {
                    Spot::Close => {
                        canvas.line((x - r, y - r), (x + r, y + r), 1.2 * unit, ink);
                        canvas.line((x - r, y + r), (x + r, y - r), 1.2 * unit, ink);
                    }
                    Spot::Most => {
                        let edge = (r * 2.0) as i32;
                        let area = Area::new((x - r) as i32, (y - r) as i32, edge, edge);
                        canvas.outline(area, 1.0, unit, ink);
                    }
                    _ => canvas.line((x - r, y), (x + r, y), unit, ink),
                }
            }
        }

        let area = self.places.field;
        canvas.round(area, round, color::FIELD);
        canvas.outline(area, round, unit, color::LINE);
        let line = Area::new(area.x, area.y + area.h - self.px(2), area.w, self.px(2));
        let clip = std::mem::replace(&mut canvas.clip, line);
        canvas.round(area, round, color::ACCENT);
        canvas.clip = clip;
        let (x, y) = (
            (area.x + self.px(19)) as f32,
            area.y as f32 + area.h as f32 / 2.0,
        );
        canvas.ring((x - unit, y - unit), 5.0 * unit, 1.3 * unit, color::MUTED);
        canvas.line(
            (x + 3.0 * unit, y + 3.0 * unit),
            (x + 7.0 * unit, y + 7.0 * unit),
            1.3 * unit,
            color::MUTED,
        );
        let letter = self.px(size::FIELD_LETTER);
        let left = self.field_left();
        let base = self.base(area, letter);
        if self.field.text.is_empty() {
            let run = self.letters.measure(text().hint, letter);
            self.letters
                .draw(canvas, &run, letter, (left, base), |_| color::MUTED);
        }
        let run = self.letters.measure(&self.field.text, letter);
        let marked = self.field.marked();
        let (up, down) = self.letters.heights(letter);
        let caret = |at: usize| (left + run.at(at)) as i32;
        if !marked.is_empty() {
            let (from, to) = (caret(marked.start), caret(marked.end));
            canvas.fill(
                Area::new(from, base - up, to - from, up + down),
                color::SELECT,
            );
        }
        self.letters
            .draw(canvas, &run, letter, (left, base), |_| color::TEXT);
        let quiet = self.typed.elapsed();
        let is_lit = quiet > BLINKS || (quiet.as_millis() / BLINK.as_millis()).is_multiple_of(2);
        if self.is_active && is_lit {
            let bar = Area::new(
                caret(self.field.caret),
                base - up,
                self.px(1).max(1),
                up + down,
            );
            canvas.fill(bar, color::TEXT);
        }

        for (at, (name, kind)) in filters().iter().enumerate() {
            let area = self.places.filters[at];
            let is_on = self.wanted.kind == *kind;
            if is_on || self.hover == Spot::Filter(at) {
                let back = if is_on { color::CHOSEN } else { color::HOVER };
                canvas.round(area, round, back);
            }
            let ink = if is_on { color::TEXT } else { color::MUTED };
            self.write(
                canvas,
                name,
                Area::new(area.x, area.y, area.w + margin, area.h),
                size::LETTER,
                ink,
            );
        }

        let head = self.places.head;
        let letter = self.px(size::LETTER);
        for at in 0..COLUMNS.len() {
            let area = self.places.columns[at];
            let is_order = COLUMNS[at].0 == self.wanted.order;
            let ink = if is_order || self.hover == Spot::Column(at) {
                color::TEXT
            } else {
                color::MUTED
            };
            let run = self.letters.measure(&title(at), letter);
            let x = if at == 3 {
                (area.x + area.w - margin) as f32 - run.wide()
            } else {
                area.x as f32
            };
            let base = self.base(area, letter);
            self.letters.draw(canvas, &run, letter, (x, base), |_| ink);
            if is_order {
                let x = if at == 3 {
                    x - 12.0 * unit
                } else {
                    x + run.wide() + 9.0 * unit
                };
                let (y, r) = (area.y as f32 + area.h as f32 / 2.0, 3.5 * unit);
                let tip = if self.wanted.descending {
                    r / 2.0
                } else {
                    -r / 2.0
                };
                canvas.line((x - r, y - tip), (x, y + tip), unit, color::MUTED);
                canvas.line((x, y + tip), (x + r, y - tip), unit, color::MUTED);
            }
        }
        let hair = self.px(1).max(1);
        canvas.fill(
            Area::new(0, head.y + head.h - hair, head.w, hair),
            color::LINE,
        );
    }

    fn field_left(&self) -> f32 {
        (self.places.field.x + self.px(36)) as f32
    }

    fn draw_row(&mut self, canvas: &mut Canvas, item: &Row, y: i32) {
        let line = Line::of(item, &self.query);
        let (letter, margin) = (self.px(size::LETTER), self.px(size::MARGIN));
        let icon = self.px(16);
        let row = self.row();
        let base = self.base(Area::new(0, y, 0, row), letter);
        self.icon(
            canvas,
            line.is_dir,
            (self.places.columns[0].x, y + (row - icon) / 2),
        );
        for at in 0..COLUMNS.len() {
            let mut area = self.places.columns[at];
            if at == 0 {
                area.x += icon + self.px(size::SMALL);
                area.w -= icon + self.px(size::SMALL);
            }
            let cell = line.cell(at);
            let (run, end) = self.letters.fit(cell, letter, (area.w - margin) as f32);
            let x = if at == 3 {
                (area.x + area.w - margin) as f32 - run.wide()
            } else {
                area.x as f32
            };
            for mark in line.marks(at).iter().filter(|m| m.start < end) {
                let (from, to) = (x + run.at(mark.start), x + run.at(mark.end.min(end)));
                let high = self.px(18);
                let back = Area::new(
                    from as i32,
                    y + (row - high) / 2,
                    (to - from).ceil() as i32,
                    high,
                );
                canvas.round(back, self.px(3) as f32, color::MARK);
            }
            let ink = if at == 0 { color::TEXT } else { color::MUTED };
            let marks = line.marks(at);
            self.letters.draw(canvas, &run, letter, (x, base), |at| {
                if marks.iter().any(|m| m.contains(&at)) {
                    color::ON_MARK
                } else {
                    ink
                }
            });
        }
    }

    fn icon(&self, canvas: &mut Canvas, is_dir: bool, (x, y): (i32, i32)) {
        let px = |v: i32| self.px(v);
        if is_dir {
            canvas.round(
                Area::new(x, y + px(2), px(7), px(6)),
                px(2) as f32,
                color::MUTED,
            );
            canvas.round(
                Area::new(x, y + px(4), px(16), px(10)),
                px(2) as f32,
                color::MUTED,
            );
        } else {
            let unit = self.zoom as f32 / 120.0;
            let page = Area::new(x + px(3), y + px(1), px(11), px(14));
            canvas.outline(page, px(2) as f32, unit, color::MUTED);
            for at in [5, 8, 11] {
                canvas.fill(
                    Area::new(x + px(6), y + px(at), px(5), px(1).max(1)),
                    color::MUTED,
                );
            }
        }
    }

    fn name(&self) -> String {
        if self.field.text.is_empty() {
            "Snout".to_owned()
        } else {
            format!("{} - Snout", self.field.text)
        }
    }

    fn search(&mut self) {
        self.wanted.text.clone_from(&self.field.text);
        self.query = self.wanted.query();
        let search: Search = self.wanted.search();
        self.asked = self.client.search(search);
        // A primeira busca sai antes de a janela existir.
        if self.toplevel != 0 {
            let name = self.name();
            self.wire.send(self.toplevel, 2, &[S(&name)]);
        }
        self.is_dirty = true;
    }

    /// Chegou resposta do serviço.
    fn arrived(&mut self) {
        let view = self.client.view();
        if view.serial != self.shown {
            self.shown = view.serial;
            (self.top, self.chosen) = (0.0, None);
        }
        self.is_dirty = true;
    }

    fn choose(&mut self, to: i64) {
        let total = i64::from(self.client.view().total);
        if total == 0 {
            return;
        }
        let at = to.clamp(0, total - 1);
        self.chosen = Some(at as u32);
        let (row, high) = (f64::from(self.row()), f64::from(self.places.list.h));
        let y = at as f64 * row;
        self.top = self.top.clamp((y + row - high).max(0.0), y.max(0.0));
        self.is_dirty = true;
    }

    fn open_row(&self, at: u32) {
        if let Some(row) = self.client.view().row(at) {
            open(row.path());
        }
    }

    fn press(&mut self, key: u32) {
        let Some(Pressed {
            sym,
            text,
            ctrl,
            shift,
        }) = self.keys.press(key)
        else {
            return;
        };
        self.typed = Instant::now();
        self.is_dirty = true;
        let page = i64::from(self.places.list.h / self.row().max(1) - 1);
        let from = self.chosen.map_or(-1, i64::from);
        let field = &mut self.field;
        let before = field.text.len();
        match sym {
            0xFF52 => self.choose(from - 1),
            0xFF54 => self.choose(from + 1),
            0xFF55 => self.choose(from - page),
            0xFF56 => self.choose(from.max(0) + page),
            0xFF50 if ctrl => self.choose(0),
            0xFF57 if ctrl => self.choose(i64::MAX),
            0xFF50 => field.go(0, shift),
            0xFF57 => field.go(field.text.len(), shift),
            0xFF51 => field.go(field.before(), shift),
            0xFF53 => field.go(field.after(), shift),
            0xFF08 if ctrl => field.erase(field.word()),
            0xFF08 => field.erase(field.before()),
            0xFFFF => field.erase(field.after()),
            0xFF0D | 0xFF8D => {
                if let Some(at) = self.chosen {
                    self.open_row(at);
                }
            }
            0xFF1B if field.text.is_empty() => self.is_over = true,
            0xFF1B => *field = Field::default(),
            0x61 if ctrl => {
                (field.anchor, field.caret) = (0, field.text.len());
            }
            _ if !text.is_empty() => {
                field.put(&text);
                self.watch.typed();
                self.search();
                return;
            }
            _ => {}
        }
        if self.field.text.len() != before {
            self.watch.typed();
            self.search();
        }
    }

    fn click(&mut self) {
        let (x, y) = self.mouse;
        self.pressed = self.spot(x, y);
        self.is_dirty = true;
        let seat = self.offers.seat;
        match self.pressed {
            Spot::Edge(edges) => {
                let args = [U(seat), U(self.serial), U(edges)];
                self.wire.send(self.toplevel, 6, &args);
            }
            Spot::Title => {
                self.wire.send(self.toplevel, 5, &[U(seat), U(self.serial)]);
            }
            Spot::Field => {
                let letter = self.px(size::FIELD_LETTER);
                let run = self.letters.measure(&self.field.text, letter);
                let at = run.near(x - self.field_left(), self.field.text.len());
                self.field.go(at, false);
                self.typed = Instant::now();
            }
            Spot::Filter(at) => {
                self.wanted.kind = filters()[at].1;
                self.watch.typed();
                self.search();
            }
            Spot::Column(at) => {
                self.wanted.sort_by(COLUMNS[at].0);
                self.watch.typed();
                self.search();
            }
            Spot::Row(at) => {
                self.chosen = Some(at);
                let now = Instant::now();
                let last = self.last_click.replace((now, at));
                let is_double = |(when, place): (Instant, u32)| {
                    place == at && now - when < Duration::from_millis(400)
                };
                if last.is_some_and(is_double) {
                    self.open_row(at);
                }
            }
            Spot::Track => {
                if let Some(thumb) = self.thumb(self.client.view().total) {
                    let is_on = y >= thumb.y as f32 && y < (thumb.y + thumb.h) as f32;
                    self.grab = if is_on {
                        y - thumb.y as f32
                    } else {
                        thumb.h as f32 / 2.0
                    };
                    self.drag();
                }
            }
            _ => {}
        }
    }

    fn drag(&mut self) {
        let total = self.client.view().total;
        let Some(thumb) = self.thumb(total) else {
            return;
        };
        let track = self.places.track;
        let room = f64::from(track.h - thumb.h).max(1.0);
        let at = f64::from(self.mouse.1 - self.grab) - f64::from(track.y);
        let whole = f64::from(total) * f64::from(self.row()) - f64::from(track.h);
        self.top = (at / room).clamp(0.0, 1.0) * whole;
        self.is_dirty = true;
    }

    fn release(&mut self) {
        let (x, y) = self.mouse;
        let pressed = std::mem::take(&mut self.pressed);
        self.is_dirty = true;
        // Um botão da moldura só vale se o mouse ainda estiver nele ao soltar.
        if pressed != self.spot(x, y) {
            return;
        }
        match pressed {
            Spot::Close => self.is_over = true,
            Spot::Most => self
                .wire
                .send(self.toplevel, if self.is_wide { 10 } else { 9 }, &[]),
            Spot::Least => self.wire.send(self.toplevel, 13, &[]),
            _ => {}
        }
    }

    fn moved(&mut self, x: f32, y: f32) {
        let zoom = self.zoom as f32 / 120.0;
        self.mouse = (x * zoom, y * zoom);
        if self.pressed == Spot::Track {
            self.drag();
        }
        let hover = self.spot(self.mouse.0, self.mouse.1);
        self.is_dirty |= std::mem::replace(&mut self.hover, hover) != hover;
        let cursor = match hover {
            Spot::Field => 9,
            Spot::Edge(edges) => match edges {
                1 => 19,
                2 => 22,
                4 => 25,
                8 => 18,
                5 => 21,
                9 => 20,
                6 => 24,
                _ => 23,
            },
            _ => 1,
        };
        if self.shape != 0 && self.cursor != cursor {
            self.cursor = cursor;
            self.wire.send(self.shape, 1, &[U(self.enter), U(cursor)]);
        }
    }

    fn offer(&mut self, mut event: Event) {
        let (name, interface, version) = (event.u(), event.text(), event.u());
        let offers = &mut self.offers;
        let (place, most) = match interface.as_str() {
            "wl_compositor" => (&mut offers.compositor, 4),
            "wl_shm" => (&mut offers.shm, 1),
            "wl_seat" => (&mut offers.seat, 5),
            "xdg_wm_base" => (&mut offers.base, 2),
            "zxdg_decoration_manager_v1" => (&mut offers.decorations, 1),
            "wp_cursor_shape_manager_v1" => (&mut offers.shapes, 1),
            "wp_viewporter" => (&mut offers.viewporter, 1),
            "wp_fractional_scale_manager_v1" => (&mut offers.fractions, 1),
            _ => return,
        };
        if *place == 0 {
            *place = self.wire.new_id();
            let args = [U(name), S(&interface), U(version.min(most)), U(*place)];
            self.wire.send(self.registry, 0, &args);
        }
    }

    fn build(&mut self) -> io::Result<()> {
        let offers = &self.offers;
        if offers.compositor == 0 || offers.shm == 0 || offers.base == 0 {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let wire = &mut self.wire;
        self.surface = wire.make(offers.compositor, 0, &[]);
        self.shell = wire.make(offers.base, 2, &[U(self.surface)]);
        self.toplevel = wire.make(self.shell, 1, &[]);
        wire.send(self.toplevel, 2, &[S("Snout")]);
        wire.send(self.toplevel, 3, &[S("snout")]);
        wire.send(self.toplevel, 8, &[I(size::LEAST.0), I(size::LEAST.1)]);
        if offers.viewporter != 0 && offers.fractions != 0 {
            self.viewport = wire.make(offers.viewporter, 1, &[U(self.surface)]);
            self.fraction = wire.make(offers.fractions, 1, &[U(self.surface)]);
        }
        if offers.decorations != 0 && std::env::var_os("SNOUT_MOLDURA").is_none() {
            self.decoration = wire.make(offers.decorations, 1, &[U(self.toplevel)]);
            wire.send(self.decoration, 1, &[U(2)]);
        }
        wire.send(self.surface, 6, &[]);
        Ok(())
    }

    fn handle(&mut self, mut event: Event) -> io::Result<()> {
        let object = event.object;
        match (object, event.code) {
            (DISPLAY, 0) => {
                let (object, code, why) = (event.u(), event.u(), event.text());
                return Err(io::Error::other(format!("{object} {code}: {why}")));
            }
            (DISPLAY, 1) => {
                let id = event.u();
                self.wire.give_back(id);
            }
            (id, 0) if id == self.registry => self.offer(event),
            // Tudo o que o gerenciador oferece já veio. O número volta a ser usado depois, e por isso é esquecido.
            (id, 0) if id == self.end => {
                self.end = 0;
                self.build()?;
            }
            (id, 0) if id == self.frame => self.frame = 0,
            (id, 0) if id == self.offers.base => {
                let serial = event.u();
                self.wire.send(id, 3, &[U(serial)]);
            }
            (id, 0) if id == self.toplevel => {
                let (w, h, states) = (event.i(), event.i(), event.bytes());
                if w > 0 && h > 0 {
                    self.next_size = (w, h);
                }
                let mut states = states.as_chunks::<4>().0.iter().map(|s| s[0]);
                (self.is_wide, self.is_active) = (false, false);
                states.by_ref().for_each(|s| {
                    self.is_wide |= s == 1;
                    self.is_active |= s == 4;
                });
            }
            (id, 1) if id == self.toplevel => self.is_over = true,
            (id, 0) if id == self.shell => {
                let serial = event.u();
                self.wire.send(id, 4, &[U(serial)]);
                self.size = self.next_size;
                (self.is_ready, self.is_dirty) = (true, true);
                // Quem ainda espera por um quadro da janela com o tamanho de antes não o receberia.
                self.frame = 0;
            }
            (id, 0) if id == self.fraction => {
                self.zoom = event.u().clamp(60, 1200);
                self.is_dirty = true;
            }
            (id, 0) if id == self.decoration => {
                self.has_frame = event.u() == 2;
                self.is_dirty = true;
            }
            (id, 0) if id == self.offers.seat => {
                let has = event.u();
                if has & 1 != 0 && self.pointer == 0 {
                    self.pointer = self.wire.make(id, 0, &[]);
                    if self.offers.shapes != 0 {
                        self.shape = self.wire.make(self.offers.shapes, 1, &[U(self.pointer)]);
                    }
                }
                if has & 2 != 0 && self.keyboard == 0 {
                    self.keyboard = self.wire.make(id, 1, &[]);
                }
                // O mouse e o teclado podem ser desligados e voltar com a janela aberta.
                if has & 1 == 0 && self.pointer != 0 {
                    if self.shape != 0 {
                        self.wire.send(std::mem::take(&mut self.shape), 0, &[]);
                    }
                    self.wire.send(std::mem::take(&mut self.pointer), 1, &[]);
                    (self.hover, self.pressed) = Default::default();
                }
                if has & 2 == 0 && self.keyboard != 0 {
                    self.wire.send(std::mem::take(&mut self.keyboard), 0, &[]);
                    self.repeat = None;
                }
            }
            (id, code) if id == self.pointer => self.point(code, event),
            (id, code) if id == self.keyboard => self.type_in(code, event),
            (id, 0) => {
                if let Some(sheet) = self.sheets.iter_mut().find(|s| s.id == id) {
                    sheet.is_busy = false;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn point(&mut self, code: u16, mut event: Event) {
        match code {
            0 => {
                (self.enter, self.cursor) = (event.u(), 0);
                event.u();
                self.moved(event.fixed(), event.fixed());
            }
            1 => {
                self.hover = Spot::Nothing;
                self.is_dirty = true;
            }
            2 => {
                event.u();
                self.moved(event.fixed(), event.fixed());
            }
            3 => {
                self.serial = event.u();
                event.u();
                let (button, is_down) = (event.u(), event.u() == 1);
                if button == LEFT_BUTTON {
                    if is_down {
                        self.click()
                    } else {
                        self.release()
                    }
                }
            }
            4 => {
                event.u();
                if event.u() == 0 {
                    // Um passo da roda vem como 10 ou 15, e anda três linhas.
                    let by = event.fixed() / 10.0 * self.row() as f32 * 2.0;
                    self.top += f64::from(by);
                    self.hold_top();
                    let (x, y) = self.mouse;
                    self.hover = self.spot(x, y);
                    self.is_dirty = true;
                }
            }
            _ => {}
        }
    }

    fn type_in(&mut self, code: u16, mut event: Event) {
        match code {
            0 => {
                event.u();
                if let Some(file) = self.wire.files.pop_front() {
                    self.keys.learn(file, event.u());
                }
            }
            2 => self.repeat = None,
            3 => {
                self.serial = event.u();
                event.u();
                let (key, is_down) = (event.u(), event.u() == 1);
                if is_down {
                    self.press(key);
                    if self.pace.0 > 0 && self.keys.repeats(key) {
                        let wait = Duration::from_millis(u64::from(self.pace.1));
                        self.repeat = Some((key, Instant::now() + wait));
                    }
                } else if self.repeat.is_some_and(|(held, _)| held == key) {
                    self.repeat = None;
                }
            }
            4 => {
                event.u();
                self.keys.hold([event.u(), event.u(), event.u(), event.u()]);
            }
            5 => self.pace = (event.u(), event.u()),
            _ => {}
        }
    }

    /// Quanto dá para dormir até a tecla segurada se repetir ou o cursor piscar.
    fn rest(&self) -> i32 {
        let now = Instant::now();
        let quiet = now - self.typed;
        let blink = (self.is_active && quiet < BLINKS).then(|| {
            let passed = quiet.as_millis() % BLINK.as_millis();
            BLINK - Duration::from_millis(passed as u64)
        });
        let repeat = self.repeat.map(|(_, at)| at.saturating_duration_since(now));
        let least = blink.into_iter().chain(repeat).min();
        least.map_or(-1, |rest| rest.as_millis() as i32 + 1)
    }

    fn run(mut self, bell: RawFd) -> io::Result<()> {
        self.registry = self.wire.make(DISPLAY, 1, &[]);
        self.end = self.wire.make(DISPLAY, 0, &[]);
        self.search();
        while !self.is_over {
            if self.is_ready && self.is_dirty && self.frame == 0 {
                self.paint()?;
            }
            self.wire.flush()?;
            let watch = |fd| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let mut both = [watch(self.wire.fd()), watch(bell)];
            // SAFETY: a lista tem o tamanho informado.
            let count = unsafe { libc::poll(both.as_mut_ptr(), 2, self.rest()) };
            if both[0].revents != 0 {
                for event in self.wire.read()? {
                    self.handle(event)?;
                }
            }
            if both[1].revents != 0 {
                let mut value = 0u64;
                // SAFETY: a campainha sempre entrega oito bytes.
                unsafe { libc::read(bell, (&raw mut value).cast(), 8) };
                self.arrived();
            }
            if let Some((key, at)) = self.repeat
                && at <= Instant::now()
            {
                let pace = Duration::from_millis(u64::from(1000 / self.pace.0.max(1)));
                self.repeat = Some((key, Instant::now() + pace));
                self.press(key);
            } else if count == 0 {
                self.is_dirty = true;
            }
        }
        Ok(())
    }
}

fn main() -> io::Result<()> {
    snout::memory::share_one_heap();
    // SAFETY: a chamada só recebe números, e a campainha dura até o fim do programa.
    let bell = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
    if bell < 0 {
        return Err(io::Error::last_os_error());
    }
    let client = connect(move || {
        let one = 1u64;
        // SAFETY: a campainha recebe oito bytes.
        unsafe { libc::write(bell, (&raw const one).cast(), 8) };
    });
    let wanted = Wanted::default();
    let window = Window {
        wire: Wire::open()?,
        offers: Offers::default(),
        registry: 0,
        end: 0,
        surface: 0,
        shell: 0,
        toplevel: 0,
        viewport: 0,
        fraction: 0,
        decoration: 0,
        pointer: 0,
        shape: 0,
        keyboard: 0,
        frame: 0,
        sheets: Vec::new(),
        size: size::FIRST,
        next_size: size::FIRST,
        zoom: 120,
        is_ready: false,
        is_dirty: true,
        is_active: false,
        is_wide: false,
        has_frame: false,
        is_over: false,
        mouse: (0.0, 0.0),
        serial: 0,
        enter: 0,
        cursor: 0,
        hover: Spot::Nothing,
        pressed: Spot::Nothing,
        grab: 0.0,
        last_click: None,
        repeat: None,
        pace: (25, 600),
        typed: Instant::now(),
        keys: Keys::new(),
        letters: Letters::open(size::FONT)?,
        client,
        field: Field::default(),
        query: wanted.query(),
        wanted,
        top: 0.0,
        chosen: None,
        asked: 0,
        shown: 0,
        places: Places::default(),
        watch: Watch::default(),
    };
    window.run(bell)
}
