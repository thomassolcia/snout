//! The dialog that turns on search through the browser and says who can use it.

use super::super::field::Field;
use super::super::form::{Check, Form, Input, List, Part, Purpose};
use super::super::panel::Place;
use super::*;
use crate::site::{self, Flaw};
use snout::web::{self, Config, LONGEST};

/// Where on screen the password rule is, which changes once there is one.
const RULE: usize = 6;
const PORT_FIELD: usize = 0;
const WORD_FIELD: usize = 1;

/// What is in effect now, and whether a choice is on the way.
pub struct Site {
    config: Config,
    is_busy: bool,
}

impl Site {
    pub fn is_off(&self, answer: &Answer) -> bool {
        *answer == Answer::Browse && (self.is_busy || !self.config.is_on)
    }
}

impl Window {
    pub(super) fn show_web(&mut self) {
        let t = text();
        let config = web::load(&self.home);
        let mut port = Input::new(t.web_port, config.port.to_string());
        (port.field.most, port.wide) = (Some(5), Some(BUTTON_WIDTH));
        let mut word = Input::new(t.web_password, String::new());
        word.field = Field::secret(LONGEST);
        self.show_form(Form {
            title: t.web_title.to_owned(),
            wide: WEB_WIDE,
            parts: vec![
                Part::Check(0),
                Part::Note(t.web_note.to_owned()),
                Part::Input(PORT_FIELD),
                Part::Check(1),
                Part::Note(t.web_net.to_owned()),
                Part::Input(WORD_FIELD),
                Part::Note(site::rule(t, &config).to_owned()),
                Part::News,
            ],
            inputs: vec![port, word],
            checks: vec![
                Check::new(t.web_on, config.is_on),
                Check::new(t.web_open, config.is_open),
            ],
            list: List::default(),
            news: (site::state(t, &config), false),
            can: true,
            buttons: vec![
                (t.web_save.to_owned(), Answer::Give),
                (t.web_go.to_owned(), Answer::Browse),
                (t.close.to_owned(), Answer::Close),
            ],
            purpose: Purpose::Web(Site {
                config,
                is_busy: false,
            }),
        });
        if let Some(panel) = &mut self.panel {
            panel.point_to(Place::Check(0));
        }
    }

    fn site(&mut self) -> Option<(&mut Form, Config)> {
        let form = self.panel.as_mut().and_then(Panel::as_form_mut)?;
        let Purpose::Web(site) = &form.purpose else {
            return None;
        };
        let config = site.config.clone();
        Some((form, config))
    }

    pub(super) fn is_on_web(&self) -> bool {
        let form = self.panel.as_ref().and_then(Panel::as_form);
        form.is_some_and(|form| matches!(form.purpose, Purpose::Web(_)))
    }

    /// Checks what is on screen and puts it into effect. Computing the password hash is slow on purpose, and the window doesn't wait for it.
    pub(super) fn save_web(&mut self) {
        let Some((form, before)) = self.site() else {
            return;
        };
        if !form.can {
            return;
        }
        let ticks = [0, 1].map(|at| form.checks[at].is_on);
        let password = form.text(WORD_FIELD).to_owned();
        match site::wanted(&before, ticks, form.text(PORT_FIELD), &password) {
            Ok(config) => {
                (form.can, form.news) = (false, (String::new(), false));
                form.purpose = Purpose::Web(Site {
                    config: before,
                    is_busy: true,
                });
                self.wishes.push_back(Wish::Serve(config, password));
            }
            Err(flaw) => {
                form.news = (site::missing(text(), flaw, &password).to_owned(), true);
                let field = match flaw {
                    Flaw::Port => PORT_FIELD,
                    Flaw::Password => WORD_FIELD,
                };
                if let Some(panel) = &mut self.panel {
                    panel.point_to(Place::Input(field));
                }
            }
        }
        self.place();
        self.is_dirty = true;
    }

    /// The choice took effect, or it didn't work and the previous one stays in effect.
    pub(super) fn served(&mut self, port: u16, done: io::Result<Config>) {
        let t = text();
        let line = match &done {
            Ok(config) => site::state(t, config),
            Err(error) => {
                let why = match error.raw_os_error() {
                    Some(number) => actions::reason(number, ""),
                    None => t.failed.to_owned(),
                };
                site::trouble(t, port, error, &why)
            }
        };
        let is_wrong = done.is_err();
        let Some((form, before)) = self.site() else {
            // Whoever already closed the dialog only needs to know about what didn't work.
            if is_wrong {
                self.tell(t.web_title, &line);
            }
            return;
        };
        if done.is_ok() {
            // The password doesn't stay on screen or in the field's memory.
            form.inputs[WORD_FIELD].field = Field::secret(LONGEST);
        }
        let config = done.unwrap_or(before);
        form.parts[RULE] = Part::Note(site::rule(t, &config).to_owned());
        (form.can, form.news) = (true, (line, is_wrong));
        form.purpose = Purpose::Web(Site {
            config,
            is_busy: false,
        });
        self.place();
        self.is_dirty = true;
    }

    pub(super) fn browse(&mut self) {
        if let Some((_, config)) = self.site() {
            actions::open(site::here(&config).into_bytes(), &self.post);
        }
    }
}
