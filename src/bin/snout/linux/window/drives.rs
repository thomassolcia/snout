//! A tela dos discos: quais estão na busca, tirar um inteiro, pôr de volta e ler todos de novo.
//!
//! Quem sabe como eles estão é o serviço, e ele é perguntado de segundo em segundo enquanto a tela está aberta.

use super::super::drives::Ended;
use super::super::form::{Form, Item, List, Part, Purpose};
use super::super::panel::Place;
use super::*;
use crate::drives::{self, Drive, turn};
use snout::protocol::Alter;

/// De quanto em quanto tempo perguntar como os discos estão.
const LOOK: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Disks {
    all: Vec<Drive>,
    /// O que foi pedido ao administrador e ainda não acabou.
    asked: Option<Alter>,
}

impl Disks {
    pub fn is_off(&self, at: Option<usize>, answer: &Answer) -> bool {
        match answer {
            Answer::Drop => self.asked.is_some() || self.next(at).is_none(),
            Answer::Again => self.asked.is_some() || self.all.is_empty(),
            _ => false,
        }
    }

    fn next(&self, at: Option<usize>) -> Option<Alter> {
        turn(&self.all, at?)
    }

    fn items(&self) -> Vec<Item> {
        let t = text();
        let item = |drive: &Drive| Item {
            name: drive.title.clone(),
            ends: Some((drive.system.clone(), drives::standing(t, drive))),
            is_faint: drive.is_out(),
            spoken: Some(drives::spoken(t, drive)),
            ..Item::default()
        };
        self.all.iter().map(item).collect()
    }
}

impl Window {
    pub(super) fn show_drives(&mut self) {
        let t = text();
        self.show_form(Form {
            purpose: Purpose::Drives(Disks::default()),
            title: t.drives_title.to_owned(),
            wide: ORGANIZE_WIDE,
            parts: vec![
                Part::Note(format!("{} {}", t.drives_notes[0], t.drives_note_here)),
                Part::List,
                Part::News,
            ],
            inputs: Vec::new(),
            checks: Vec::new(),
            list: List {
                can_choose: true,
                empty: t.busy,
                beside: vec![(t.take, Answer::Drop), (t.drives_again, Answer::Again)],
                ..List::default()
            },
            news: (String::new(), false),
            can: true,
            buttons: vec![(t.close.to_owned(), Answer::Close)],
        });
        self.check_drives();
    }

    fn drives(&mut self) -> Option<&mut Form> {
        let form = self.panel.as_mut().and_then(Panel::as_form_mut);
        form.filter(|form| matches!(form.purpose, Purpose::Drives(_)))
    }

    fn disks(&mut self) -> Option<&mut Disks> {
        match &mut self.drives()?.purpose {
            Purpose::Drives(disks) => Some(disks),
            _ => None,
        }
    }

    pub(super) fn is_showing_drives(&self) -> bool {
        let form = self.panel.as_ref().and_then(Panel::as_form);
        form.is_some_and(|form| matches!(form.purpose, Purpose::Drives(_)))
    }

    /// Chegou a resposta do serviço, ou ninguém respondeu.
    pub(super) fn told_drives(&mut self, told: Option<Vec<Drive>>) {
        let Some(form) = self.drives() else { return };
        let Purpose::Drives(disks) = &mut form.purpose else {
            return;
        };
        if told.is_none() {
            form.list.empty = text().offline;
        }
        let all = told.unwrap_or_default();
        let is_first = disks.all.is_empty();
        if disks.all != all || is_first {
            let serial = |at: usize| disks.all.get(at).map(|drive| drive.info.serial);
            let old = form.list.at.and_then(serial);
            let at = all.iter().position(|drive| Some(drive.info.serial) == old);
            disks.all = all;
            form.list.at = at;
            let items = disks.items();
            form.list.fill(items);
            self.check_drives();
        }
        self.recheck = Some(Instant::now() + LOOK);
        let Some(panel) = &mut self.panel else { return };
        let has_any = panel
            .as_form()
            .is_some_and(|form| !form.list.items.is_empty());
        // A lista nasce vazia, e o teclado só pode ir para ela agora.
        if is_first && has_any && panel.pointed() == panel.main() {
            panel.point_to(Place::List);
        }
    }

    /// Acerta os botões com o disco escolhido e com o que estiver em andamento.
    pub(super) fn check_drives(&mut self) {
        let t = text();
        let Some(form) = self.drives() else { return };
        let Purpose::Drives(disks) = &form.purpose else {
            return;
        };
        let chosen = form.list.at.and_then(|at| disks.all.get(at));
        let is_out = chosen.is_some_and(Drive::is_out);
        let has_any = !disks.all.is_empty();
        if let Some((label, _)) = form.list.beside.first_mut() {
            *label = if is_out { t.drives_put } else { t.take };
        }
        self.place();
        if let Some(panel) = &mut self.panel {
            let is_lost = panel.is_lost();
            match has_any {
                true if is_lost => panel.point_to(Place::List),
                false => panel.point(panel.main()),
                _ => {}
            }
        }
        self.is_dirty = true;
    }

    /// Tira o disco escolhido da busca ou o põe de volta.
    pub(super) fn turn_drive(&mut self) {
        let at = self.drives().and_then(|form| form.list.at);
        if let Some(next) = self.disks().and_then(|disks| disks.next(at)) {
            self.alter_drives(next);
        }
    }

    /// O Del só tira. Num disco que já está fora ele não faz nada.
    pub(super) fn drop_drive(&mut self) {
        let at = self.drives().and_then(|form| form.list.at);
        let next = self.disks().and_then(|disks| disks.next(at));
        if let Some(next @ Alter::LeaveOut(_)) = next {
            self.alter_drives(next);
        }
    }

    pub(super) fn alter_drives(&mut self, what: Alter) {
        let Some(disks) = self.disks() else { return };
        if disks.asked.is_some() || disks.all.is_empty() {
            return;
        }
        disks.asked = Some(what);
        self.tell_drives(text().drives_asking_here.to_owned(), false);
        self.check_drives();
        self.wishes.push_back(Wish::Alter(what));
    }

    fn tell_drives(&mut self, line: String, is_wrong: bool) {
        if let Some(form) = self.drives() {
            form.news = (line, is_wrong);
        }
        self.is_dirty = true;
    }

    /// O que se pediu ao administrador acabou, mesmo que a tela já tenha fechado.
    pub(super) fn altered(&mut self, ended: Ended) {
        let t = text();
        let what = self.disks().and_then(|disks| disks.asked.take());
        if ended == Ended::Done {
            // A lista atrás ainda tem, ou ainda não tem, o que mudou.
            self.client.hurry();
            self.search();
        }
        let Some(what) = what else { return };
        match ended {
            Ended::Done => self.tell_drives(drives::done(t, what).to_owned(), false),
            Ended::GaveUp => self.tell_drives(String::new(), false),
            Ended::Unasked(line) => {
                self.wishes.push_back(Wish::Copy(Clip {
                    text: line,
                    ..Clip::default()
                }));
                self.tell_drives(t.drives_by_hand.to_owned(), true);
            }
            Ended::Failed(number) => {
                let line = match number {
                    // Não há ninguém no canal do serviço.
                    libc::ENOENT | libc::ECONNREFUSED => t.offline.to_owned(),
                    number => actions::reason(number, ""),
                };
                self.tell_drives(line, true);
            }
        }
        self.check_drives();
        self.recheck = Some(Instant::now());
    }
}
