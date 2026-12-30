//! As colunas com o que cada arquivo diz de si mesmo, e a tela que as põe e tira.
//!
//! Nas contas da janela elas vêm depois das do índice: a coluna `COLUMNS` é a primeira destas.

use super::super::form::{Form, Input, Item, List, Part, Purpose};
use super::*;
use crate::extras::{self, Choice, Extra, choices, fields, matching};
use crate::gather::Gather;
use snout::property::{self, labels};
use std::time::SystemTime;

/// O que a tela sabe: tudo o que pode virar coluna, o que a procura deixou à mostra e o que estava escrito nela.
pub struct Chooser {
    all: Vec<Choice>,
    shown: Vec<usize>,
    typed: Option<String>,
}

/// As colunas a mais desta janela, a que ordena a lista e quem busca os valores.
#[derive(Default)]
pub struct Extras {
    pub all: Vec<Extra>,
    pub order: extras::Order,
    gather: Gather,
    /// De quando são as contas de aberturas que estão na tela.
    counted: Option<SystemTime>,
}

impl Extras {
    /// Se não der para ler, a lista abre só com as colunas de sempre, e nada é gravado por cima até a pessoa mexer nelas.
    pub fn load(home: &str) -> Self {
        let (all, order) = extras::load(home).unwrap_or_default();
        let this = Self {
            all,
            order,
            counted: runs::stamp(home),
            ..Self::default()
        };
        this.gather.reset(fields(&this.all));
        this
    }

    /// De quando são as contas mostradas.
    #[cfg(test)]
    pub fn stamp(&self) -> Option<SystemTime> {
        self.counted
    }

    /// Chegaram valores, e o próximo pode avisar de novo.
    pub fn heard(&self) {
        self.gather.heard();
    }
}

impl Window {
    pub fn is_shown(&self, column: usize) -> bool {
        match column.checked_sub(COLUMNS) {
            Some(at) => at < self.extras.all.len(),
            None => self.settings.shown >> column & 1 != 0,
        }
    }

    pub fn title_of(&self, column: usize) -> String {
        let extra = column.checked_sub(COLUMNS);
        match extra.and_then(|at| self.extras.all.get(at)) {
            Some(extra) => extra.title().to_owned(),
            None => line::title(column),
        }
    }

    /// Se é esta coluna que ordena a lista e, sendo, se vai da maior para a menor.
    pub fn order_of(&self, column: usize) -> Option<bool> {
        match (&self.extras.order, column.checked_sub(COLUMNS)) {
            (None, None) => {
                let is_this = ORDER_OF[column] == self.settings.order;
                is_this.then_some(self.settings.is_descending)
            }
            (Some((field, is_down)), Some(at)) => {
                (self.extras.all.get(at)?.field == *field).then_some(*is_down)
            }
            _ => None,
        }
    }

    pub(super) fn width_of(&mut self, column: usize) -> &mut i32 {
        match column.checked_sub(COLUMNS) {
            Some(at) => &mut self.extras.all[at].width,
            None => &mut self.settings.widths[column],
        }
    }

    /// A largura de todas, em pixels de uma tela a 100%.
    pub fn widths(&self) -> Vec<i32> {
        let extras = self.extras.all.iter().map(|extra| extra.width);
        self.settings.widths.iter().copied().chain(extras).collect()
    }

    /// O que este arquivo diz de si, na ordem das colunas. Vazio enquanto não se sabe, e a janela é avisada quando chegar.
    pub fn facts(&self, row: &Row) -> Vec<String> {
        if self.extras.all.is_empty() {
            return Vec::new();
        }
        let post = self.post.clone();
        let facts = self.extras.gather.of(row, move || post.ring());
        facts.unwrap_or_default()
    }

    /// O texto de cada coluna à mostra a partir de `from`.
    pub fn cells(&self, row: &Row, from: usize) -> Vec<String> {
        let own = (from..COLUMNS).filter(|column| self.is_shown(*column));
        let own = own.map(|column| line::cell(row, column));
        own.chain(self.facts(row)).collect()
    }

    /// Clicar no título ordena por ele, e clicar de novo inverte. As aberturas começam pelo mais aberto e pelo mais recente, que é o que se procura.
    pub(super) fn sort_by_column(&mut self, column: usize) {
        let now = self.order_of(column);
        let Some(at) = column.checked_sub(COLUMNS) else {
            let order = ORDER_OF[column];
            let is_down = now.map_or(order.starts_descending(), |is_down| !is_down);
            return self.sort_by(order, is_down);
        };
        if let Some(extra) = self.extras.all.get(at) {
            let field = extra.field.clone();
            let is_down = now.map_or(property::is_run(&field), |is_down| !is_down);
            self.extras.order = Some((field, is_down));
            self.search();
        }
    }

    /// Inverte a ordem que estiver valendo.
    pub(super) fn sort_down(&mut self, is_down: bool) {
        match &mut self.extras.order {
            Some((_, now)) => {
                *now = is_down;
                self.search();
            }
            None => self.sort_by(self.settings.order, is_down),
        }
    }

    /// Relê as contas de aberturas, se há uma coluna delas e elas mudaram, aqui ou em outra janela.
    pub(super) fn follow_runs(&mut self) {
        let extras = &mut self.extras;
        let now = runs::stamp(&self.home);
        let is_new = std::mem::replace(&mut extras.counted, now) != now;
        if is_new && extras.all.iter().any(|one| property::is_run(&one.field)) {
            extras.gather.reset(fields(&extras.all));
            self.is_dirty = true;
        }
    }

    /// Guarda as colunas, as larguras e a ordem, se alguma coisa mudou.
    pub(super) fn save_extras(&mut self) {
        let now = (self.extras.all.clone(), self.extras.order.clone());
        if extras::load(&self.home).is_ok_and(|old| old != now) {
            let done = extras::save(&self.home, &now.0, &now.1);
            self.tried(done);
        }
    }

    /// O título e os valores de cada coluna a mais, para irem junto com as linhas copiadas. Uma que só foi lida em parte sairia com buracos, como se o arquivo não tivesse aquele dado.
    pub(super) fn known(&self, rows: &[Row]) -> Vec<(String, Vec<String>)> {
        if self.is_grid() {
            return Vec::new();
        }
        let facts = rows.iter().map(|row| self.extras.gather.known(row));
        let Some(facts) = facts.collect::<Option<Vec<_>>>() else {
            return Vec::new();
        };
        let all = self.extras.all.iter().enumerate();
        let values = |at: usize| {
            let value = |of: &Vec<String>| of.get(at).cloned().unwrap_or_default();
            facts.iter().map(value).collect()
        };
        all.map(|(at, extra)| (extra.title().to_owned(), values(at)))
            .collect()
    }

    // A tela.

    pub(super) fn show_columns(&mut self) {
        let t = text();
        self.show_form(Form {
            purpose: Purpose::Columns(Chooser {
                all: choices(t, &self.extras.all, &labels::all(t)),
                shown: Vec::new(),
                typed: None,
            }),
            title: t.more_title.to_owned(),
            wide: MORE_WIDE,
            parts: vec![
                Part::Input(0),
                Part::Note(t.more_note.to_owned()),
                Part::List,
                Part::News,
            ],
            inputs: vec![Input::new(t.more_find, String::new())],
            checks: Vec::new(),
            list: List {
                can_choose: true,
                empty: t.more_none,
                ..List::default()
            },
            news: (t.more_keys.to_owned(), false),
            can: true,
            buttons: vec![(t.close.to_owned(), Answer::Close)],
        });
    }

    fn chooser(&mut self) -> Option<(&mut Form, &Extras)> {
        let form = self.panel.as_mut().and_then(Panel::as_form_mut)?;
        matches!(form.purpose, Purpose::Columns(_)).then_some((form, &self.extras))
    }

    pub(super) fn is_choosing_columns(&self) -> bool {
        let form = self.panel.as_ref().and_then(Panel::as_form);
        form.is_some_and(|form| matches!(form.purpose, Purpose::Columns(_)))
    }

    /// Mostra as que a procura achou, com a marca das que já são colunas.
    pub(super) fn find_columns(&mut self) {
        let Some((form, extras)) = self.chooser() else {
            return;
        };
        let typed = form.text(0).to_owned();
        let Purpose::Columns(chooser) = &mut form.purpose else {
            return;
        };
        let is_new = chooser.typed.as_ref() != Some(&typed);
        if is_new {
            chooser.shown = matching(&chooser.all, &typed);
            chooser.typed = Some(typed);
        }
        let item = |at: &usize| {
            let one = &chooser.all[*at];
            Item {
                name: one.label.clone(),
                more: one.field.clone(),
                check: Some(extras.all.iter().any(|extra| extra.field == one.field)),
                ..Item::default()
            }
        };
        let items = chooser.shown.iter().map(item).collect();
        if is_new {
            (form.list.at, form.list.top) = (None, 0);
        }
        form.list.fill(items);
        self.is_dirty = true;
    }

    /// Põe ou tira a que está escolhida na lista.
    pub(super) fn toggle_column(&mut self) {
        let Some((form, _)) = self.chooser() else {
            return;
        };
        let Purpose::Columns(chooser) = &form.purpose else {
            return;
        };
        let Some(at) = form.list.at.and_then(|at| chooser.shown.get(at)) else {
            return;
        };
        let one = &chooser.all[*at];
        let new = Extra::new(&one.field, &one.label);
        let t = text();
        let news = if self.toggle_extra(new) {
            (t.more_keys.to_owned(), false)
        } else {
            let most = extras::MOST.to_string();
            (t.more_full.replace('*', &most), true)
        };
        if let Some((form, _)) = self.chooser() {
            form.news = news;
        }
        self.find_columns();
    }

    /// Põe a coluna, ou a tira se já houver uma igual. Diz que não quando já há colunas demais.
    pub(super) fn toggle_extra(&mut self, new: Extra) -> bool {
        let extras = &mut self.extras;
        let at = extras.all.iter().position(|old| old.field == new.field);
        match at {
            Some(at) => _ = extras.all.remove(at),
            None if extras.all.len() == extras::MOST => return false,
            None => extras.all.push(new.clone()),
        }
        extras.gather.reset(fields(&extras.all));
        // A lista não pode continuar ordenada por uma coluna que sumiu.
        let order = extras.order.as_ref();
        if at.is_some() && order.is_some_and(|order| order.0 == new.field) {
            extras.order = None;
            self.search();
        }
        self.save_extras();
        self.is_dirty = true;
        true
    }
}
