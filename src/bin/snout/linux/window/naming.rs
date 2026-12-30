//! Deleting and renaming, which is done in the list itself. While a name is being typed the list doesn't update, so the name doesn't end up on another item.

use super::super::trash::Outcome;
use super::typing::{spelled, sym};
use super::*;

/// The name being changed.
pub struct Naming {
    /// The line of the list it is on.
    pub at: u32,
    row: Row,
    pub field: Field,
}

/// The name without the extension, which is rarely what you want to change.
fn stem(name: &str, is_dir: bool) -> usize {
    let dot = name.rfind('.').filter(|at| *at > 0 && !is_dir);
    dot.unwrap_or(name.len())
}

impl Window {
    /// The field being typed in now.
    pub fn pen_mut(&mut self) -> &mut Field {
        if self.is_in_form()
            && let Some(field) = self.panel.as_mut().and_then(Panel::pen_mut)
        {
            return field;
        }
        match &mut self.naming {
            Some(naming) => &mut naming.field,
            None => &mut self.field,
        }
    }

    pub(super) fn start_naming(&mut self) {
        let Some((at, row)) = self.choice.only.clone() else {
            return;
        };
        if !actions::can_change(&row) || !self.is_answered() {
            return;
        }
        let name = line::shown(&row.name);
        let end = stem(&name, row.is_dir);
        self.focus = Focus::List;
        self.reveal(at);
        self.naming = Some(Naming {
            at,
            row,
            field: Field::with(name, 0..end),
        });
        self.place();
        self.slide_field();
        self.typed = Instant::now();
        self.is_dirty = true;
    }

    /// Closes the editing, and with `keep` the name takes effect.
    pub(super) fn end_naming(&mut self, keep: bool) {
        let Some(Naming { row, field, .. }) = self.naming.take() else {
            return;
        };
        self.is_dirty = true;
        let name = field.text;
        let is_new = !name.trim().is_empty() && name != line::shown(&row.name);
        if keep && is_new {
            match actions::rename(&row, &name) {
                Ok(()) => {
                    let new = Row {
                        name: name.into(),
                        ..row.clone()
                    };
                    runs::rename(&self.home, &row.path(), &new.path());
                    self.client.hurry();
                }
                Err([title, body]) => self.tell(&title, &body),
            }
        }
        // What arrived during the editing was left waiting.
        self.arrived();
    }

    pub(super) fn key_in_name(&mut self, key: &Pressed) {
        match key.sym {
            sym::ENTER | sym::TAB | sym::BACK_TAB => self.end_naming(true),
            sym::ESC => self.end_naming(false),
            _ if key.text.contains('/') => {}
            _ if !key.text.is_empty() => {
                self.pen_mut().put(&key.text);
                self.wrote();
            }
            _ if spelled(key) == "Ctrl+A" => self.edit(Typing::All),
            _ => _ = self.key_in_text(key),
        }
    }

    /// The text that came from another program. A name can't have a slash, which is what separates folders.
    pub(super) fn pasted(&mut self, text: &str) {
        if self.is_in_form() {
            self.pen_mut().put(text);
        } else if self.naming.is_some() {
            self.pen_mut().put(&text.replace('/', ""));
        } else {
            self.focus = Focus::Field;
            self.field.put(text);
        }
        self.wrote();
    }

    /// Tells how what was asked to be deleted ended.
    pub(super) fn went(&mut self, out: Outcome) {
        let t = text();
        let lines = if out.is_forever { t.erased } else { t.binned };
        if out.done > 0 {
            self.client.hurry();
        }
        match out.done {
            0 => {}
            1 => self.say(lines[0].to_owned()),
            many => self.say(lines[1].replace('*', &line::number(many as u64))),
        }
        if let Some(question) = actions::homeless(&out.left) {
            let rows = out.left.into_iter().map(|(row, _)| row).collect();
            self.show_panel(Panel::ask(question, Action::Erase, rows));
        } else if let Some([title, body]) = actions::kept(&out.left) {
            self.tell(&title, &body);
        }
    }
}
