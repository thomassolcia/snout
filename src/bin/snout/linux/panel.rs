//! A ajuda, o Sobre e os avisos, que abrem por cima da lista. No Windows cada um é uma janela, e aqui são desenhados na nossa, que assim não depende de como cada área de trabalho arruma as janelas pequenas.

use super::brush::{Brush, Ink, Lean, Touch};
use super::canvas::Area;
use super::letters::{Letters, Style, letter};
use super::menu::Action;
use super::popup::px;
use super::signs;
use snout::design::*;
use snout::palette::Palette;
use snout::protocol::Row;
use snout::text::{Lesson, Text, text};

/// O que sobra da ajuda para as duas colunas.
const HELP_ROOM: i32 = HELP_WIDE - EDGE * 2;

/// O que fazer quando a pessoa aperta alguma coisa.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Close,
    /// Escreve isto no campo de busca.
    Search(String),
    Go(Action, Vec<Row>),
    /// Fica sem tecla para abrir o Snout.
    Unbind,
}

enum What {
    /// Um aviso, com os botões da direita para a esquerda a partir do principal.
    Words {
        title: String,
        body: String,
        buttons: Vec<(String, Answer)>,
    },
    Help,
    /// A combinação que abre o Snout, e o que se sabe dela.
    Key {
        shown: String,
        notes: String,
        has_one: bool,
    },
}

/// Um texto já no lugar dele, contando do canto do painel.
struct Line {
    text: String,
    area: Area,
    size: (i32, i32),
    style: Style,
    is_muted: bool,
}

/// O que se pode apertar.
struct Spot {
    label: String,
    area: Area,
    answer: Answer,
    /// O que um exemplo acha, ao lado dele.
    meaning: Option<(String, Area)>,
    /// Fica sempre embaixo, mesmo com o resto rolando.
    is_foot: bool,
}

pub struct Panel {
    what: What,
    /// Onde ele está na janela.
    pub area: Area,
    lines: Vec<Line>,
    spots: Vec<Spot>,
    badge: Option<Area>,
    /// O campo que mostra a combinação.
    field: Option<Area>,
    /// O que o teclado está apontando, e se foi ele que apontou.
    at: usize,
    has_keys: bool,
    top: i32,
    /// A altura do que rola e o lugar que há para isso.
    whole: i32,
    room: i32,
}

/// Uma linha de exemplo que serve aqui, com a barra daqui. O que depende de letra de disco ou de abrir os arquivos fica de fora.
fn example(line: &str) -> Option<String> {
    let is_other = ["c:", "conteúdo:", "content:"]
        .iter()
        .any(|word| line.contains(word));
    (!is_other).then(|| line.replace('\\', "/"))
}

type Example = (String, &'static str);

/// Os grupos de exemplos que valem neste sistema.
fn lessons(t: &Text) -> Vec<(&'static str, Vec<Example>)> {
    let of = |lesson: &Lesson| {
        let examples = lesson.examples.iter();
        let examples = examples.filter_map(|(line, what)| Some((example(line)?, *what)));
        (lesson.title, examples.collect())
    };
    t.lessons.iter().map(of).collect()
}

impl Panel {
    fn new(what: What) -> Self {
        Self {
            what,
            area: Area::default(),
            lines: Vec::new(),
            spots: Vec::new(),
            badge: None,
            field: None,
            at: 0,
            has_keys: false,
            top: 0,
            whole: 0,
            room: 0,
        }
    }

    pub fn help() -> Self {
        Self::new(What::Help)
    }

    pub fn tell(title: &str, body: &str) -> Self {
        Self::new(What::Words {
            title: title.to_owned(),
            body: body.to_owned(),
            buttons: vec![(text().close.to_owned(), Answer::Close)],
        })
    }

    /// `shown` é a combinação, ou nada se não houver nenhuma.
    pub fn key(shown: Option<String>, notes: String) -> Self {
        Self::new(What::Key {
            has_one: shown.is_some(),
            shown: shown.unwrap_or_else(|| text().key_none.to_owned()),
            notes,
        })
    }

    pub fn is_key(&self) -> bool {
        matches!(self.what, What::Key { .. })
    }

    pub fn about() -> Self {
        let body = text().about_body.replace('*', env!("CARGO_PKG_VERSION"));
        Self::tell("Snout", &body)
    }

    pub fn ask([title, body, go]: [String; 3], action: Action, rows: Vec<Row>) -> Self {
        Self::new(What::Words {
            title,
            body,
            buttons: vec![
                (go, Answer::Go(action, rows)),
                (text().cancel.to_owned(), Answer::Close),
            ],
        })
    }

    /// Põe cada coisa no lugar, para uma janela deste tamanho em pontos.
    pub fn lay(&mut self, (wide, high): (i32, i32), letters: &mut Letters, zoom: u32) {
        (self.lines, self.spots) = Default::default();
        (self.badge, self.field) = (None, None);
        let s = |value: i32| px(zoom, value);
        let most = wide - s(MARGIN) * 2;
        let wide_wanted = match self.what {
            What::Help => HELP_WIDE,
            What::Words { .. } | What::Key { .. } => PANEL_SIZE.0,
        };
        self.area.w = s(wide_wanted).min(most);
        let tall = match self.what {
            What::Help => self.lay_help(letters, zoom),
            What::Words { .. } => self.lay_words(letters, zoom),
            What::Key { .. } => self.lay_key(letters, zoom),
        };
        let foot = s(BUTTON) + s(LARGE) + s(EDGE);
        self.whole = tall;
        self.area.h = (tall + foot).min(high - s(MARGIN) * 2);
        self.room = self.area.h - foot;
        self.area.x = (wide - self.area.w) / 2;
        self.area.y = (high - self.area.h) / 2;
        for spot in self.spots.iter_mut().filter(|spot| spot.is_foot) {
            spot.area.y = self.area.h - s(EDGE) - s(BUTTON);
        }
        self.roll(0);
        self.at = self.at.min(self.spots.len().saturating_sub(1));
    }

    fn put(&mut self, text: String, area: Area, size: (i32, i32), style: Style, is_muted: bool) {
        self.lines.push(Line {
            text,
            area,
            size,
            style,
            is_muted,
        });
    }

    /// Os botões de baixo, com o principal na ponta direita.
    fn put_buttons(&mut self, all: Vec<(String, Answer)>, letters: &mut Letters, zoom: u32) {
        let s = |value: i32| px(zoom, value);
        let mut right = self.area.w - s(EDGE);
        for (label, answer) in all {
            let run = letters.measure(&label, letter(zoom, SCREEN_TEXT));
            let wide = s(BUTTON_WIDTH).max(run.wide().ceil() as i32 + s(MARGIN) * 2);
            right -= wide;
            self.spots.push(Spot {
                label,
                area: Area::new(right, 0, wide, s(BUTTON)),
                answer,
                meaning: None,
                is_foot: true,
            });
            right -= s(SMALL);
        }
    }

    fn lay_words(&mut self, letters: &mut Letters, zoom: u32) -> i32 {
        let s = |value: i32| px(zoom, value);
        let What::Words {
            title,
            body,
            buttons,
        } = &self.what
        else {
            return 0;
        };
        let (title, body, buttons) = (title.clone(), body.clone(), buttons.clone());
        self.badge = Some(Area::new(s(EDGE), s(EDGE), s(BADGE), s(BADGE)));
        let left = s(EDGE + BADGE + LARGE);
        let wide = self.area.w - left - s(EDGE);
        let mut y = s(EDGE);
        let area = Area::new(left, y, wide, s(HEAD));
        self.put(title, area, HEAD_TEXT, Style::Strong, false);
        y += s(HEAD + SMALL);
        for line in letters.wrap(&body, letter(zoom, SCREEN_TEXT), wide as f32) {
            let area = Area::new(left, y, wide, s(LINE));
            self.put(line, area, SCREEN_TEXT, Style::Plain, false);
            y += s(LINE);
        }
        self.put_buttons(buttons, letters, zoom);
        y.max(s(EDGE + BADGE)) + s(SMALL)
    }

    fn lay_key(&mut self, letters: &mut Letters, zoom: u32) -> i32 {
        let t = text();
        let s = |value: i32| px(zoom, value);
        let What::Key {
            shown,
            notes,
            has_one,
        } = &self.what
        else {
            return 0;
        };
        let (shown, notes, has_one) = (shown.clone(), notes.clone(), *has_one);
        let (left, wide) = (s(EDGE), self.area.w - s(EDGE) * 2);
        let mut y = s(EDGE);
        let title = Area::new(left, y, wide, s(HEAD));
        self.put(
            t.key_title.to_owned(),
            title,
            HEAD_TEXT,
            Style::Strong,
            false,
        );
        y += s(HEAD + SMALL);
        let field = Area::new(left, y, wide, s(FIELD));
        self.field = Some(field);
        let inside = Area::new(left + s(MARGIN), y, wide - s(MARGIN) * 2, s(FIELD));
        self.put(shown, inside, SCREEN_TEXT, Style::Plain, !has_one);
        y += s(FIELD + SMALL);
        for line in letters.wrap(&notes, letter(zoom, SCREEN_TEXT), wide as f32) {
            let area = Area::new(left, y, wide, s(LINE));
            self.put(line, area, SCREEN_TEXT, Style::Plain, true);
            y += s(LINE);
        }
        let mut buttons = vec![(t.close.to_owned(), Answer::Close)];
        buttons.extend(has_one.then(|| (t.key_none.to_owned(), Answer::Unbind)));
        self.put_buttons(buttons, letters, zoom);
        y + s(SMALL)
    }

    fn lay_help(&mut self, letters: &mut Letters, zoom: u32) -> i32 {
        let t = text();
        let s = |value: i32| px(zoom, value);
        let (left, room) = (s(EDGE), self.area.w - s(EDGE) * 2);
        let mut y = s(EDGE);
        let area = Area::new(left, y, room, s(HEAD));
        self.put(
            t.help_title.to_owned(),
            area,
            HEAD_TEXT,
            Style::Strong,
            false,
        );
        y += s(HEAD + SMALL);
        let mut groups = lessons(t);
        let last = groups.pop();
        // Numa janela estreita as duas colunas viram uma.
        let is_double = room >= s(HELP_ROOM);
        let wide = if is_double {
            (room - s(EDGE)) / 2
        } else {
            room
        };
        let mut ends = [y; 2];
        for (at, group) in groups.into_iter().enumerate() {
            let side = usize::from(is_double && at >= 2);
            let x = left + side as i32 * (wide + s(EDGE));
            ends[side] = self.lay_group(group, Area::new(x, ends[side], wide, 0), zoom);
        }
        y = ends[0].max(ends[1]);
        if let Some((title, examples)) = last {
            y = self.lay_group((title, Vec::new()), Area::new(left, y, room, 0), zoom);
            y -= s(LARGE);
            // Aqui o exemplo é comprido, e o que ele acha vem depois do fim dele.
            for (line, what) in examples {
                let run = letters.measure(&line, letter(zoom, LIST_TEXT));
                let mine = (run.wide().ceil() as i32 + s(SMALL) * 2).min(room);
                let spare = room - mine - s(MARGIN);
                let fits = letters.measure(what, letter(zoom, LIST_TEXT)).wide() <= spare as f32;
                let area = Area::new(left, y, mine, s(ROW));
                let meaning = if fits {
                    Area::new(left + mine + s(MARGIN), y, spare, s(ROW))
                } else {
                    y += s(ROW);
                    Area::new(left, y, room, s(ROW))
                };
                self.put_example(line, what, area, meaning);
                y += s(ROW + TIGHT);
            }
            y += s(SMALL);
        }
        let keys = t.help_keys.replace('*', "Ctrl+D");
        for note in t.help_notes.iter().copied().chain([keys.as_str()]) {
            for line in letters.wrap(note, letter(zoom, SCREEN_TEXT), room as f32) {
                let area = Area::new(left, y, room, s(LINE));
                self.put(line, area, SCREEN_TEXT, Style::Plain, true);
                y += s(LINE);
            }
        }
        self.put_buttons(vec![(t.close.to_owned(), Answer::Close)], letters, zoom);
        // O principal é o primeiro que o teclado aponta.
        self.spots.rotate_right(1);
        y + s(SMALL)
    }

    /// Um grupo de exemplos numa coluna. Devolve onde ele acaba, já com o espaço até o próximo.
    fn lay_group(&mut self, (title, examples): (&str, Vec<Example>), at: Area, zoom: u32) -> i32 {
        let s = |value: i32| px(zoom, value);
        let mut y = at.y;
        let area = Area::new(at.x, y, at.w, s(TITLE));
        self.put(title.to_owned(), area, SCREEN_TEXT, Style::Strong, false);
        y += s(TITLE + TIGHT);
        let mine = s(EXAMPLE_WIDE).min(at.w / 2);
        for (line, what) in examples {
            let beside = at.x + mine + s(MARGIN);
            let meaning = Area::new(beside, y, at.x + at.w - beside, s(ROW));
            self.put_example(line, what, Area::new(at.x, y, mine, s(ROW)), meaning);
            y += s(ROW + TIGHT);
        }
        y + s(MARGIN)
    }

    fn put_example(&mut self, line: String, what: &str, area: Area, meaning: Area) {
        self.spots.push(Spot {
            answer: Answer::Search(line.clone()),
            label: line,
            area,
            meaning: Some((what.to_owned(), meaning)),
            is_foot: false,
        });
    }

    pub fn roll(&mut self, by: i32) {
        self.top = (self.top + by).clamp(0, (self.whole - self.room).max(0));
    }

    fn place(&self, spot: &Spot) -> Area {
        let rolled = if spot.is_foot { 0 } else { self.top };
        let area = spot.area;
        Area::new(
            self.area.x + area.x,
            self.area.y + area.y - rolled,
            area.w,
            area.h,
        )
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        let is_in_room = y < (self.area.y + self.room) as f32;
        self.spots.iter().position(|spot| {
            let area = self.place(spot);
            area.has(x, y) && (spot.is_foot || is_in_room)
        })
    }

    pub fn answer(&self, at: usize) -> Answer {
        let spot = self.spots.get(at);
        spot.map_or(Answer::Close, |spot| spot.answer.clone())
    }

    /// O título e o texto, para quem ouve a janela.
    pub fn words(&self) -> (&str, &str) {
        match &self.what {
            What::Words { title, body, .. } => (title, body),
            What::Help => (text().help_title, ""),
            What::Key { notes, .. } => (text().key_title, notes),
        }
    }

    /// A combinação que está no campo.
    pub fn combo(&self) -> Option<(&str, Area)> {
        match (&self.what, self.field) {
            (What::Key { shown, .. }, Some(field)) => Some((shown, self.moved(field))),
            _ => None,
        }
    }

    fn moved(&self, area: Area) -> Area {
        Area {
            x: self.area.x + area.x,
            y: self.area.y + area.y - self.top,
            ..area
        }
    }

    /// O que se pode apertar, o que cada um acha e onde ele está.
    pub fn buttons(&self) -> impl Iterator<Item = (&str, &str, Area)> {
        self.spots.iter().map(|spot| {
            let meaning = spot.meaning.as_ref().map_or("", |(what, _)| what);
            (spot.label.as_str(), meaning, self.place(spot))
        })
    }

    pub fn pointed(&self) -> usize {
        self.at
    }

    /// O que o teclado está apontando.
    pub fn chosen(&self) -> Answer {
        self.answer(self.at)
    }

    /// Passa para o próximo ou o anterior, dando a volta, e rola até ele aparecer.
    pub fn step(&mut self, is_down: bool) {
        let count = self.spots.len().max(1);
        self.at = if is_down {
            (self.at + 1) % count
        } else {
            (self.at + count - 1) % count
        };
        self.has_keys = true;
        if let Some(spot) = self.spots.get(self.at).filter(|spot| !spot.is_foot) {
            let (above, below) = (spot.area.y - self.top, spot.area.below() - self.top);
            let edge = spot.area.h;
            let by = (above - edge).min(0) + (below + edge - self.room).max(0);
            self.roll(by);
        }
    }

    pub fn draw(&self, b: &mut Brush, over: Option<usize>, down: Option<usize>) {
        let p = b.p;
        b.canvas.veil(p.back, VEIL);
        b.round(self.area, ROUND, p.back);
        b.outline(self.area, ROUND, HAIR, p.line);
        let whole = b.canvas.clip;
        let inside = self.area.inset(b.hair());
        b.canvas.clip = Area {
            h: self.room - b.hair(),
            ..inside
        };
        let moved = |area: Area| self.moved(area);
        if let Some(field) = self.field.map(moved) {
            // Ele ouve o teclado o tempo todo, e o traço diz isso.
            b.field(field, true);
        }
        if let Some(badge) = self.badge.map(moved) {
            signs::icon(&mut b.canvas, (badge.x, badge.y), badge.w, None);
        }
        for line in &self.lines {
            let color = if line.is_muted { p.muted } else { p.text };
            let ink = Ink {
                size: line.size,
                style: line.style,
                color,
                lean: Lean::Left,
            };
            b.line(&line.text, moved(line.area), ink);
        }
        for (at, spot) in self.spots.iter().enumerate() {
            let has_focus = self.has_keys && at == self.at;
            let area = self.place(spot);
            if spot.is_foot {
                b.canvas.clip = whole;
                let touch = Touch {
                    is_main: at == self.main(),
                    is_over: over == Some(at),
                    is_down: down == Some(at),
                    has_focus,
                };
                b.button(&spot.label, area, touch);
                b.canvas.clip = Area {
                    h: self.room - b.hair(),
                    ..inside
                };
                continue;
            }
            draw_example(b, p, spot, area, over == Some(at), has_focus);
            if let Some((what, place)) = &spot.meaning {
                b.line(what, moved(*place), Ink::new(LIST_TEXT, p.muted));
            }
        }
        b.canvas.clip = whole;
        if self.whole > self.room {
            let y = self.area.y + self.room;
            let line = Area::new(inside.x, y, inside.w, b.hair());
            b.canvas.fill(line, p.line);
            // O quanto falta ver, no mesmo jeito da lista.
            let part = |value: i32| {
                (i64::from(value) * i64::from(self.room) / i64::from(self.whole)) as i32
            };
            let x = inside.right() - b.px(SCROLL) - b.px(TIGHT);
            let thumb = Area::new(
                x,
                self.area.y + part(self.top),
                b.px(SCROLL),
                part(self.room),
            );
            b.round(thumb.meet(&inside), SCROLL / 2, p.line);
        }
    }

    fn main(&self) -> usize {
        self.spots.iter().position(|spot| spot.is_foot).unwrap_or(0)
    }
}

fn draw_example(
    b: &mut Brush,
    p: &Palette,
    spot: &Spot,
    area: Area,
    is_over: bool,
    has_focus: bool,
) {
    if is_over {
        b.round(area, ROUND_SMALL, p.hover);
    }
    let (thick, color) = if has_focus {
        (THICK, p.accent)
    } else {
        (HAIR, p.line)
    };
    b.outline(area, ROUND_SMALL, thick, color);
    let inside = Area::new(
        area.x + b.px(SMALL),
        area.y,
        area.w - b.px(SMALL) * 2,
        area.h,
    );
    b.line(&spot.label, inside, Ink::new(LIST_TEXT, p.text));
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::calendar::{Calendar, Habits};
    use snout::how::Manners;
    use snout::local::divide;
    use snout::search::Query;

    fn letters() -> Letters {
        Letters::open("sans").unwrap()
    }

    /// Um exemplo que não funciona ensina errado.
    #[test]
    fn todo_exemplo_da_ajuda_e_entendido_aqui() {
        let calendar = Calendar::now(Habits::default());
        let groups = lessons(text());
        assert_eq!(groups.len(), 5);
        for (title, examples) in groups {
            assert!(!examples.is_empty(), "{title}");
            for (line, _) in examples {
                assert!(!line.contains('\\'), "{line}");
                let parts = divide(&line, Manners::NONE, &calendar);
                assert!(parts.wants.is_none() && parts.unclear.is_none(), "{line}");
                let query = Query::read_as(&parts.rest, Manners::NONE, &calendar);
                assert_eq!(query.unclear(), None, "{line}");
            }
        }
    }

    #[test]
    fn painel_cabe_em_qualquer_janela() {
        let mut letters = letters();
        for zoom in [120, 180, 240] {
            for (wide, high) in [LEAST_SIZE, FIRST_SIZE, (1920, 1080)] {
                let (wide, high) = (px(zoom, wide), px(zoom, high));
                let rows = Vec::new();
                let ask = ["Um".to_owned(), "dois ".repeat(40), "Abrir".to_owned()];
                for mut panel in [
                    Panel::help(),
                    Panel::about(),
                    Panel::ask(ask, Action::Open, rows),
                ] {
                    panel.lay((wide, high), &mut letters, zoom);
                    let area = panel.area;
                    assert!(area.x >= 0 && area.right() <= wide, "{area:?}");
                    assert!(area.y >= 0 && area.below() <= high, "{area:?}");
                    for spot in &panel.spots {
                        assert!(spot.area.x >= 0 && spot.area.right() <= area.w);
                    }
                }
            }
        }
    }

    #[test]
    fn teclado_passa_por_tudo_e_mostra_onde_esta() {
        let mut letters = letters();
        let mut panel = Panel::help();
        panel.lay(LEAST_SIZE, &mut letters, 120);
        assert_eq!(panel.chosen(), Answer::Close);
        assert!(panel.whole > panel.room);
        let mut seen = Vec::new();
        for _ in 0..panel.spots.len() {
            panel.step(true);
            let spot = &panel.spots[panel.at];
            let area = panel.place(spot);
            let (x, y) = ((area.x + 2) as f32, (area.y + area.h / 2) as f32);
            assert_eq!(panel.hit(x, y), Some(panel.at), "{}", spot.label);
            seen.push(panel.at);
        }
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), panel.spots.len());
        assert_eq!(panel.chosen(), Answer::Close);
    }
}
