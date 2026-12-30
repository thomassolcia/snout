//! As telas em que se escreve ou escolhe, e o que se faz com o que há nelas.

use super::super::carry::{Clash, Job, Meter, Outcome, Reply};
use super::super::desk::Errand;
use super::super::form::{Form, Input, List, Part, Purpose};
use super::super::panel::Place;
use super::typing::sym;
use super::*;
use std::path::PathBuf;

/// O que está sendo copiado ou movido.
pub struct Carrying {
    meter: Arc<Meter>,
    is_move: bool,
}

/// A pasta pessoal, para o `~` e para começar a escolha de uma pasta.
fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// Uma pasta escrita à mão. Só vale a que existe, contada a partir da raiz ou da pasta pessoal.
fn typed_folder(text: &str) -> Option<PathBuf> {
    let text = text.trim();
    let path = match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            home().join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(text),
    };
    (path.is_absolute() && path.is_dir()).then_some(path)
}

impl Window {
    /// Se o teclado está num campo de uma tela aberta.
    pub(super) fn is_in_form(&self) -> bool {
        self.panel
            .as_ref()
            .is_some_and(|panel| panel.pen().is_some())
    }

    /// Abre uma tela, com o teclado no primeiro campo dela ou, sem nenhum, na lista.
    pub(super) fn show_form(&mut self, form: Form) {
        self.show_panel(Panel::form(form));
        self.check_form();
        self.place();
        if let Some(panel) = &mut self.panel {
            panel.point_first();
        }
        self.typed = Instant::now();
        self.slide_field();
    }

    /// Alguma coisa mudou no que está escrito ou marcado.
    pub(super) fn check_form(&mut self) {
        let Some(form) = self.panel.as_mut().and_then(Panel::as_form_mut) else {
            return;
        };
        match &form.purpose {
            Purpose::Into(_) => {
                let is_empty = form.text(0).trim().is_empty();
                form.can = typed_folder(form.text(0)).is_some();
                let is_wrong = !form.can && !is_empty;
                let line = if is_wrong { text().folder_wrong } else { "" };
                form.news = (line.to_owned(), is_wrong);
            }
        }
        self.is_dirty = true;
    }

    /// Um botão, uma caixa ou o Enter de uma tela aberta.
    pub(super) fn answer_form(&mut self, answer: Answer) {
        let Some(form) = self.panel.as_mut().and_then(Panel::as_form_mut) else {
            return;
        };
        match answer {
            Answer::Toggle(at) => {
                if let Some(check) = form.checks.get_mut(at) {
                    check.is_on = !check.is_on;
                }
                self.check_form();
            }
            Answer::Give if form.can => self.give_form(),
            _ => {}
        }
    }

    fn give_form(&mut self) {
        let Some(form) = self.panel.take().and_then(Panel::into_form) else {
            return;
        };
        let written = form.text(0).to_owned();
        match form.purpose {
            Purpose::Into(errand) => {
                if let Some(folder) = typed_folder(&written) {
                    self.found_folder(errand, folder);
                }
            }
        }
    }

    /// As teclas de uma tela com campos. Devolve se a tecla era para ela.
    pub(super) fn key_in_form(&mut self, key: &Pressed) -> bool {
        let page = self.panel.as_ref().and_then(Panel::as_form);
        let Some(page) = page.map(|form| form.list.room as isize) else {
            return false;
        };
        let Some(panel) = &mut self.panel else {
            return false;
        };
        let place = panel.kind(panel.pointed());
        let is_writing = matches!(place, Some(Place::Input(_)));
        let has_list = panel.as_form().is_some_and(|form| {
            let is_listed = form.parts.iter().any(|part| matches!(part, Part::List));
            is_listed && (is_writing || place == Some(Place::List))
        });
        let steps = match key.sym {
            sym::UP => -1,
            sym::DOWN => 1,
            sym::PAGE_UP => -page,
            sym::PAGE_DOWN => page,
            // Num campo estas andam pelo texto.
            sym::HOME if !is_writing => isize::MIN / 2,
            sym::END if !is_writing => isize::MAX / 2,
            _ => 0,
        };
        if steps != 0
            && has_list
            && let Some(form) = panel.as_form_mut()
        {
            form.list.step(steps);
            return true;
        }
        if key.sym == sym::ENTER
            && matches!(place, Some(Place::Input(_) | Place::List | Place::Check(_)))
        {
            self.answer(Answer::Give);
            return true;
        }
        if key.sym == sym::DEL && place == Some(Place::List) {
            self.answer(Answer::Drop);
            return true;
        }
        if !is_writing {
            return false;
        }
        if matches!(
            key.sym,
            sym::ESC | sym::TAB | sym::BACK_TAB | sym::UP | sym::DOWN
        ) {
            return false;
        }
        if !key.text.is_empty() {
            self.pen_mut().put(&key.text);
            self.wrote();
        } else if typing::spelled(key) == "Ctrl+A" {
            self.edit(Typing::All);
        } else {
            self.key_in_text(key);
        }
        true
    }

    /// O botão do mouse desceu num campo ou na lista de uma tela aberta.
    pub(super) fn press_in_form(&mut self, at: usize, count: u32) {
        let (x, y) = self.mouse;
        let Some(panel) = &mut self.panel else { return };
        match panel.kind(at) {
            Some(Place::Input(_)) => {
                panel.point(at);
                let (at, shift) = (self.letter_at(x), self.held.shift);
                let pen = self.pen_mut();
                match count {
                    1 => pen.go(at, shift),
                    2 => pen.mark_word(at),
                    _ => pen.mark_all(),
                }
                self.typed = Instant::now();
                self.slide_field();
            }
            Some(Place::List) => {
                panel.point(at);
                let line = panel.line_at(y);
                if let (Some(line), Some(form)) = (line, panel.as_form_mut()) {
                    form.list.point(line);
                    if count == 2 {
                        self.pressed = Spot::Nothing;
                        self.answer(Answer::Give);
                    }
                }
            }
            _ => {}
        }
    }

    // Copiar e mover.

    /// Pergunta a pasta a quem o sistema tem para isso.
    pub(super) fn ask_folder(&mut self, errand: Errand) {
        let (title, label) = errand.words();
        let start = self.last_folder.clone();
        let start = start.filter(|folder| folder.is_dir()).unwrap_or_else(home);
        let left = match &mut self.desk {
            Some(desk) => desk.seek_folder([&title, label], &start, errand),
            None => Some(Told::Unasked(errand)),
        };
        left.into_iter().for_each(|told| self.hear(told));
    }

    /// Ninguém pergunta por nós, e então a pasta é escrita aqui.
    pub(super) fn type_folder(&mut self, errand: Errand) {
        let t = text();
        let (title, label) = errand.words();
        let start = self.last_folder.clone().unwrap_or_else(home);
        let start = line::shown(std::os::unix::ffi::OsStrExt::as_bytes(start.as_os_str()));
        self.show_form(Form {
            purpose: Purpose::Into(errand),
            title,
            wide: PANEL_SIZE.0,
            parts: vec![Part::Input(0), Part::News],
            inputs: vec![Input::new(t.folder, start)],
            checks: Vec::new(),
            list: List::default(),
            news: (String::new(), false),
            can: false,
            buttons: vec![
                (label.to_owned(), Answer::Give),
                (t.cancel.to_owned(), Answer::Close),
            ],
        });
    }

    pub(super) fn found_folder(&mut self, errand: Errand, folder: PathBuf) {
        self.last_folder = Some(folder.clone());
        match errand {
            Errand::Carry { rows, is_move } => {
                let rows = actions::outermost(&rows).into_iter().cloned().collect();
                self.carry(Job {
                    rows,
                    to: folder,
                    is_move,
                    clash: Clash::Ask,
                });
            }
        }
    }

    pub(super) fn is_carrying(&self) -> bool {
        self.carrying.is_some()
    }

    pub(super) fn carry(&mut self, job: Job) {
        if self.is_carrying() {
            return self.say(text().carry_busy.to_owned());
        }
        let meter = Arc::new(Meter::new(&job.rows));
        self.carrying = Some(Carrying {
            meter: meter.clone(),
            is_move: job.is_move,
        });
        self.said = None;
        self.is_dirty = true;
        self.wishes.push_back(Wish::Carry(job, meter));
    }

    pub(super) fn halt(&self) {
        if let Some(carrying) = &self.carrying {
            carrying.meter.stop();
        }
    }

    /// Quanto já foi, para o rodapé.
    pub(super) fn progress(&self) -> Option<String> {
        let (t, now) = (text(), self.carrying.as_ref()?);
        let what = t.carrying[usize::from(now.is_move)];
        if now.meter.whole() == 0 {
            return Some(what.to_owned());
        }
        let part = t.carrying_part;
        let part = part.replace('*', &now.meter.percent().to_string());
        let part = part.replace('#', &line::size(now.meter.whole()));
        Some(format!("{what} {part}"))
    }

    /// Como terminou, ou o que falta decidir.
    pub(super) fn carried(&mut self, reply: Reply) {
        self.carrying = None;
        self.is_dirty = true;
        match reply {
            Reply::Clash(job, names) => {
                let words = actions::clash(&names, &job.to);
                self.show_panel(Panel::clash(words, &job));
            }
            Reply::Done(out) => self.tell_carried(&out),
        }
    }

    fn tell_carried(&mut self, out: &Outcome) {
        let (t, at) = (text(), usize::from(out.is_move));
        if out.is_nothing {
            return self.tell(t.nothing_to_move, t.nothing_to_move_body);
        }
        // Até o que foi pela metade mudou a pasta.
        self.client.hurry();
        if out.is_stopped {
            self.say(t.halted[at].to_owned());
        } else if out.done > 0 {
            let lines = if out.is_move { t.moved } else { t.copied };
            let line = match out.done {
                1 => lines[0].to_owned(),
                many => lines[1].replace('*', &line::number(many as u64)),
            };
            self.say(line.replace('#', &actions::folder_name(&out.to)));
        }
        if let Some([title, body]) = actions::uncarried(out) {
            self.tell(&title, &body);
        }
    }
}
