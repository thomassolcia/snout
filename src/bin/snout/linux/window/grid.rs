//! A grade de miniaturas: o que muda em relação aos detalhes, como cada item é desenhado e a dica com o que não cabe nele.

use super::super::brush::{Brush, Ink, Lean};
use super::super::png::Picture;
use super::super::signs;
use super::*;
use crate::cells::{BETWEEN, INSIDE, Look};
use crate::thumbs::Thumbs;
use snout::memory::give_back;

/// Quanto o mouse precisa parar em cima de um item para a dica dele aparecer.
const TIP_AFTER: Duration = Duration::from_millis(500);

/// A dica de um item da grade, de uma aba ou de uma pasta da árvore, esperando a hora ou já na tela.
#[derive(Clone, Copy, Debug)]
pub struct Tip {
    spot: Spot,
    since: Instant,
    corner: (f32, f32),
    pub is_on: bool,
}

impl Tip {
    pub fn due(&self) -> Option<Instant> {
        (!self.is_on).then(|| self.since + TIP_AFTER)
    }
}

/// Faz o trabalho de uma thread e devolve a memória que ele usou.
pub fn with_care(work: &mut dyn FnMut()) {
    work();
    give_back();
}

impl Window {
    pub fn is_grid(&self) -> bool {
        self.settings.look.is_grid()
    }

    pub(super) fn set_look(&mut self, look: Look) {
        if self.settings.look == look {
            return;
        }
        self.settings.look = look;
        self.tip = None;
        self.place();
        if let Some(at) = self.choice.now.focus {
            self.reveal(at);
        }
        self.is_dirty = true;
    }

    /// Um passo da roda com o Ctrl. O texto cresce até o maior tamanho e, dali em diante, a lista vira miniaturas. O caminho de volta é o mesmo.
    pub(super) fn turn(&mut self, is_larger: bool) {
        let look = self.settings.look;
        if !look.is_grid() && next_size(self.tastes.text, is_larger).is_some() {
            let how = if is_larger {
                Zoom::Larger
            } else {
                Zoom::Smaller
            };
            self.zoom_text(how);
        } else {
            self.set_look(look.next(is_larger));
        }
    }

    /// O canto de um item, na janela.
    pub fn corner(&self, at: u32) -> (i32, i32) {
        let p = &self.places;
        let (x, y) = p.flow.place(at, self.top);
        (p.list.x + x, p.list.y + y)
    }

    /// O que se vê de um item. Entre um e outro da grade há um intervalo que não é de nenhum.
    pub fn item_area(&self, at: u32) -> Area {
        let (x, y) = self.corner(at);
        if self.is_grid() {
            let (cells, gap) = (self.places.cells, self.px(BETWEEN));
            return Area::new(x + gap, y + gap, cells.wide - gap * 2, cells.body);
        }
        Area::new(x, y, self.places.list.w, self.row())
    }

    /// Onde fica o nome de um item da grade, em até duas linhas.
    pub fn name_area(&self, at: u32) -> Area {
        let (body, cells, inside) = (self.item_area(at), self.places.cells, self.px(INSIDE));
        let top = body.y + inside * 2 + cells.picture;
        Area::new(
            body.x + inside / 2,
            top,
            body.w - inside / 2 * 2,
            cells.line * 2,
        )
    }

    /// Pede as miniaturas do que está na tela.
    pub fn want_pictures(&mut self) {
        let (true, Some(pictures)) = (self.is_grid(), &self.pictures) else {
            return;
        };
        let side = self.places.cells.picture;
        let thumbs = self.thumbs.get_or_insert_with(|| {
            let (pictures, post) = (pictures.clone(), self.post.clone());
            Thumbs::start(
                move |(path, _)| pictures.take(path, (side, side)),
                with_care,
                move || post.send(News::Pictured),
            )
        });
        let seen = self.places.flow.visible(self.top, self.places.list.h);
        let view = &self.view;
        thumbs.show(seen.filter_map(|at| view.row(at)));
    }

    /// Ficaram prontas algumas miniaturas, ou o arquivo do painel.
    pub(super) fn pictured(&mut self) {
        self.is_dirty |= self.thumbs.as_mut().is_some_and(Thumbs::collect);
        self.previewed();
    }

    /// Solta as miniaturas e quem as busca.
    pub fn drop_pictures(&mut self) {
        if self.thumbs.take().is_some() {
            give_back();
        }
    }

    pub fn draw_cell(&self, b: &mut Brush, at: u32) {
        let p = b.p;
        let body = self.item_area(at);
        let is_chosen = self.choice.now.items.has(at);
        if is_chosen {
            b.round(body, ROUND, p.chosen);
            let aside = body.w / 3;
            let bar = Area::new(
                body.x + aside,
                body.below() - b.px(BAR),
                body.w - aside * 2,
                b.px(BAR),
            );
            b.round(bar, THICK, p.accent);
        } else if self.hover == Spot::Row(at) {
            b.round(body, ROUND, p.hover);
        }
        if self.is_pointed(at) {
            b.outline(body, ROUND, HAIR, p.accent);
        }
        let Some(item) = self.view.row(at) else {
            return;
        };
        let room = Area::new(
            body.x,
            body.y + b.px(INSIDE),
            body.w,
            self.places.cells.picture,
        );
        let picture = self.thumbs.as_ref().and_then(|thumbs| thumbs.get(item));
        let muted = if is_chosen {
            p.muted_on_chosen
        } else {
            p.muted
        };
        let side = self.settings.look.sides().icon;
        draw_picture(b, room, picture, item, side, muted);
        let front = if is_chosen { p.on_chosen } else { p.text };
        let [marks, _] = line::marks(item, &self.query);
        let name = line::shown(&item.name);
        let area = self.name_area(at);
        self.draw_name(b, &name, &marks, area, (self.listed(), front, Lean::Middle));
    }

    /// Escreve um nome em até duas linhas, com os trechos que a busca achou, e devolve a altura que ele ocupou.
    pub fn draw_name(
        &self,
        b: &mut Brush,
        name: &str,
        marks: &[std::ops::Range<usize>],
        area: Area,
        (size, color, lean): ((i32, i32), u32, Lean),
    ) -> i32 {
        let size = super::super::letters::letter(self.zoom, size);
        let (up, down) = b.letters.heights(size);
        let lines = b.letters.two_lines(name, size, area.w as f32);
        let mut top = area.y;
        for (run, part) in lines {
            let x = match lean {
                Lean::Middle => area.x as f32 + ((area.w as f32 - run.wide()) / 2.0).floor(),
                _ => area.x as f32,
            };
            let base = top + up;
            let inside = |at: usize| at.clamp(part.start, part.end) - part.start;
            for mark in marks {
                let (from, to) = (inside(mark.start), inside(mark.end));
                if from < to {
                    let (from, to) = (x + run.at(from), x + run.at(to));
                    let back = Area::new(from as i32, top, (to - from).ceil() as i32, up + down);
                    b.round(back, ROUND_SMALL, b.p.mark);
                }
            }
            let on_mark = b.p.on_mark;
            b.letters.draw(&mut b.canvas, &run, size, (x, base), |at| {
                let at = at + part.start;
                if at < part.end && marks.iter().any(|mark| mark.contains(&at)) {
                    on_mark
                } else {
                    color
                }
            });
            top += up + down;
        }
        top - area.y
    }

    // A dica.

    /// O mouse andou, ou a lista andou embaixo dele.
    pub(super) fn follow_tip(&mut self) {
        let is_free = self.menus.is_empty() && self.pressed == Spot::Nothing;
        let spot = self.hover;
        let has_tip = match spot {
            Spot::Row(_) => self.is_grid(),
            Spot::Tab(at) => self.is_cut(at),
            Spot::Branch(at) => self.is_folder_cut(at),
            _ => false,
        };
        if !has_tip || !is_free {
            return self.drop_tip();
        }
        let (since, corner) = (Instant::now(), self.mouse);
        match &mut self.tip {
            Some(tip) if tip.spot == spot && tip.is_on => {}
            Some(tip) if tip.spot == spot => (tip.since, tip.corner) = (since, corner),
            _ => {
                self.drop_tip();
                self.tip = Some(Tip {
                    spot,
                    since,
                    corner,
                    is_on: false,
                });
            }
        }
    }

    pub(super) fn drop_tip(&mut self) {
        self.is_dirty |= self.tip.take().is_some_and(|tip| tip.is_on);
    }

    /// O que a dica diz: o nome inteiro, a pasta, o tamanho e a data.
    pub(super) fn tip_lines(item: &Row) -> [String; 3] {
        let about = [line::cell(item, line::SIZE), line::date(item.modified)];
        let about: Vec<_> = about.into_iter().filter(|part| !part.is_empty()).collect();
        let folder = if item.name.is_empty() {
            String::new()
        } else {
            line::shown(&item.folder)
        };
        [line::shown(&item.name), folder, about.join(" · ")]
    }

    pub fn draw_tip(&self, b: &mut Brush) {
        let Some(tip) = self.tip.filter(|tip| tip.is_on) else {
            return;
        };
        let words = match tip.spot {
            Spot::Row(at) => match self.view.row(at) {
                Some(item) => Self::tip_lines(item).to_vec(),
                None => return,
            },
            Spot::Tab(at) => vec![self.tab_name(at)],
            Spot::Branch(at) => self.folder_tip(at),
            _ => return,
        };
        let p = b.p;
        let size = super::super::letters::letter(self.zoom, LIST_TEXT);
        let room = b.px(TIP).min(self.places.list.w - b.px(EDGE)).max(1) as f32;
        let mut lines = Vec::new();
        for (at, words) in words.iter().enumerate() {
            let ink = if at == 0 { p.text } else { p.muted };
            for part in b.letters.lines(words, size, room) {
                if !part.is_empty() {
                    lines.push((words[part].trim_end().to_owned(), ink));
                }
            }
        }
        let wide = lines.iter().map(|(line, _)| b.letters.measure(line, size));
        let wide = wide.map(|run| run.wide().ceil() as i32).max().unwrap_or(0);
        let (up, down) = b.letters.heights(size);
        let (line, inside) = (up + down + b.px(HAIR), b.px(SMALL));
        let (w, h) = (wide + inside * 2, line * lines.len() as i32 + inside * 2);
        let whole = b.canvas.clip;
        // Abaixo da seta do mouse. Sem lugar, acima dela.
        let (x, y) = (tip.corner.0 as i32, tip.corner.1 as i32);
        let below = y + b.px(EDGE);
        let top = if below + h <= whole.below() {
            below
        } else {
            y - h - b.px(TIGHT)
        };
        let left = x.min(whole.right() - w - b.px(TIGHT)).max(b.px(TIGHT));
        let area = Area::new(left, top.max(0), w, h);
        b.round(area, ROUND, p.field);
        b.outline(area, ROUND, HAIR, p.line);
        let mut place = Area::new(area.x + inside, area.y + inside, wide, line);
        for (words, ink) in &lines {
            // Uma sobra da conta das letras não pode virar reticências.
            let whole = Area {
                w: place.w + 1,
                ..place
            };
            b.line(words, whole, Ink::new(LIST_TEXT, *ink));
            place.y += line;
        }
    }
}

/// A miniatura no meio de `room` ou, sem ela, o símbolo do tipo, com `side` de lado numa tela a 100%.
pub fn draw_picture(
    b: &mut Brush,
    room: Area,
    picture: Option<&Picture>,
    item: &Row,
    side: i32,
    ink: u32,
) {
    if let Some(picture) = picture {
        let x = room.x + (room.w - picture.wide) / 2;
        let y = room.y + (room.h - picture.high) / 2;
        return b.canvas.image(picture, (x, y));
    }
    let side = b.px(side).min(room.w).min(room.h);
    if side > 0 {
        let symbol = menu::kind_symbol(Some(line::kind_of(item)));
        let thick = b.px(THICK);
        signs::fine(&mut b.canvas, room, side, symbol, thick, ink);
    }
}
