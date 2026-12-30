//! A tela de ajuda: exemplos de busca, separados pelo que a pessoa quer fazer.
//!
//! Cada exemplo é um botão que o escreve no campo de busca. Ver a lista mudar ensina mais do que a explicação ao lado.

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

/// Medidas em pixels de uma tela a 100%. Os grupos ficam em duas colunas, e o último, que junta vários termos, ocupa a largura toda.
const WIDTH: i32 = HELP_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const COLUMN: i32 = (ROOM - EDGE) / 2;
const LESSONS_TOP: i32 = TOP + LINE * 2 + LARGE;
/// De um exemplo ao seguinte, com uma folga para os contornos não se encostarem.
const STEP: i32 = ROW + TIGHT;

/// Número de cada controle nos avisos do Windows.
const CLOSE: usize = 1;
const FIRST: usize = 2;

/// O canto de cima e a largura de cada parte.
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

/// Cada busca com o que ela acha, na ordem da tela.
fn examples(t: &Text) -> impl Iterator<Item = (&'static str, &'static str)> {
    let lessons = t.lessons.iter();
    lessons.flat_map(|lesson| lesson.examples.iter().copied())
}

/// Onde acabam a primeira coluna, a segunda e a tela.
fn ends(t: &Text) -> [usize; 3] {
    let count = |upto: usize| t.lessons[..upto].iter().map(|l| l.examples.len()).sum();
    [count(2), count(4), count(5)]
}

/// O exemplo para onde uma seta leva. No fim do caminho fica no mesmo.
fn step(at: usize, key: VIRTUAL_KEY, [first, second, all]: [usize; 3]) -> Option<usize> {
    let is_left = at < first;
    let is_right = (first..second).contains(&at);
    Some(match key {
        // As duas colunas descem para a parte de baixo.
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

/// A linha de baixo, com a tecla que estiver valendo para guardar um favorito.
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
    /// Abre a tela e, se a pessoa escolheu um exemplo, faz a busca dele. O que estava no campo volta com Ctrl+Z.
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
        // A ordem de criação é a do Tab. Ele para uma vez só nos exemplos, e dentro deles se anda com as setas.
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
        // SAFETY: a folha vale entre as duas chamadas.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, self.form.palette.get().back);
            EndPaint(self.form.window, &job);
        }
    }

    /// O exemplo dentro de um contorno, para se ver onde ele começa e acaba, e ao lado o que ele acha.
    fn draw(&self, draw: &NMCUSTOMDRAW, example: &str, meaning: &str) -> LRESULT {
        if !paint::is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let (form, brush, window) = (&self.form, self.form.brush(), draw.hdr.hwndFrom);
        let (p, dc, area) = (brush.palette, draw.hdc, draw.rc);
        let is_hot = paint::is_hot(draw);
        // No alto contraste não há um tom entre o fundo e o escolhido.
        let is_chosen = draw.uItemState & CDIS_SELECTED != 0 || is_hot && p.is_system;
        let (back, front, muted) = if is_chosen {
            (p.chosen, p.on_chosen, p.muted_on_chosen)
        } else {
            (if is_hot { p.hover } else { p.back }, p.text, p.muted)
        };
        paint::fill(dc, &area, p.back);
        // SAFETY: a chamada só consulta.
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
        // Numa coluna as explicações começam todas no mesmo lugar.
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
            // SAFETY: o controle é nosso.
            unsafe { MoveWindow(window, s(left), s(top), s(wide), s(tall), 0) };
        };
        for (at, note) in self.notes.into_iter().enumerate() {
            place(note, EDGE, TOP + LINE * at as i32, ROOM, LINE);
        }
        for (title, [left, top, wide]) in self.titles.iter().zip(&self.places.titles) {
            place(*title, *left, *top, *wide, TITLE);
        }
        for (example, [left, top, wide]) in self.examples.iter().zip(&self.places.examples) {
            // Um pouco para fora, porque o fundo aceso passa em volta do exemplo, e é o exemplo que se alinha com o título.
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
            // SAFETY: o botão é nosso.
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
                // SAFETY: todo aviso começa por um NMHDR, e o código dele diz qual é a estrutura inteira.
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

    /// Uma linha que não coubesse seria cortada sem ninguém perceber.
    #[test]
    fn textos_cabem_na_tela() {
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
    fn partes_nao_se_encostam_e_a_tela_cabe_no_monitor() {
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
            // Um monitor de 1080 linhas a 150%, com a barra de tarefas e o título, e um de 768 a 100%.
            assert!(places.height() * 3 / 2 <= 1080 - 120);
            assert!(places.height() <= 768 - 80);
        }
    }

    #[test]
    fn setas_passam_por_todos_os_exemplos() {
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
