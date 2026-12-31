//! The options dialog.
//!
//! There is no confirm button: each change takes effect at once, and the list behind shows the effect right away. The parts are the same as on Windows. What has a dialog of its own, such as the global shortcut and the excluded folders, is behind a button, and closing that dialog brings you back here.

use super::super::form::{Block, Check, Form, List, Purpose, Sheet, Sheets};
use super::super::panel::Place;
use super::typing::sym;
use super::*;
use snout::how::Manner;
use snout::text::Text;
use snout::units::Units;

/// A block of a part. The titles are the menu texts, when there is already one that serves.
enum Kit {
    /// Things that are turned on and off, one per line. Each does the same as the menu line.
    Boxes(fn(&Text) -> &'static str, &'static [Command]),
    /// A choice among several, side by side.
    Choice(fn(&Text) -> &'static str, &'static [Command]),
    /// What has a dialog of its own, with the command that opens it.
    Another(Command),
}

/// What is in each part, in the order of `Text::parts`. A new option goes in here, and the dialog grows on its own if needed.
const PARTS: [&[Kit]; 6] = [
    &[
        Kit::Another(Command::HotKey),
        Kit::Another(Command::Shortcuts),
        Kit::Choice(
            |t| t.theme,
            &[
                Command::Colors(Theme::Windows),
                Command::Colors(Theme::Light),
                Command::Colors(Theme::Dark),
            ],
        ),
        Kit::Boxes(
            |t| t.icon_title,
            &[
                Command::Taste(Taste::Icon),
                Command::Taste(Taste::CloseToIcon),
            ],
        ),
    ],
    &[
        Kit::Boxes(
            |t| t.shown_title,
            &[
                Command::Taste(Taste::MenuBar),
                Command::FilterBar,
                Command::Taste(Taste::Foot),
            ],
        ),
        Kit::Boxes(
            |t| t.window_title,
            &[Command::OnTop, Command::Taste(Taste::Clear)],
        ),
        Kit::Boxes(|t| t.updates_title, &[Command::Taste(Taste::Updates)]),
    ],
    &[
        Kit::Choice(
            |t| t.unit,
            &[
                Command::Units(Units::Automatic),
                Command::Units(Units::Bytes),
                Command::Units(Units::Kilo),
                Command::Units(Units::Mega),
            ],
        ),
        Kit::Boxes(
            |t| t.list,
            &[
                Command::Taste(Taste::Stripes),
                Command::Taste(Taste::HideAll),
            ],
        ),
        Kit::Boxes(
            |t| t.mouse_title,
            &[
                Command::Taste(Taste::OneClick),
                Command::Taste(Taste::OpenFolder),
            ],
        ),
    ],
    &[
        Kit::Boxes(
            |t| t.history,
            &[
                Command::KeepHistory,
                Command::Taste(Taste::Suggest),
                Command::KeepRuns,
            ],
        ),
        Kit::Boxes(
            |t| t.comparing_title,
            &[
                Command::Compare(Manner::Case),
                Command::Compare(Manner::Accents),
                Command::Compare(Manner::Words),
                Command::Compare(Manner::Path),
                Command::Compare(Manner::Regex),
            ],
        ),
        Kit::Another(Command::Drives),
    ],
    &[Kit::Another(Command::Without)],
    &[Kit::Another(Command::Web)],
];

impl Window {
    pub(super) fn show_options(&mut self) {
        let t = text();
        self.show_form(Form {
            purpose: Purpose::Options(Sheets::default()),
            title: t.options_title.to_owned(),
            wide: PARTS_WIDE + OPTIONS_WIDE,
            parts: Vec::new(),
            inputs: Vec::new(),
            checks: Vec::new(),
            list: List::default(),
            news: (String::new(), false),
            can: false,
            buttons: vec![(t.close.to_owned(), Answer::Close)],
        });
    }

    /// Updates everything the dialog shows, because one option may change another, and another window may too.
    pub(super) fn fill_options(&mut self) {
        let Some((at, _)) = self.panel.as_ref().and_then(Panel::section) else {
            return;
        };
        let (mut sheets, checks) = self.sheets();
        sheets.at = at;
        if let Some(form) = self.panel.as_mut().and_then(Panel::as_form_mut) {
            (form.purpose, form.checks) = (Purpose::Options(sheets), checks);
        }
        self.is_dirty = true;
        self.place();
    }

    fn sheets(&self) -> (Sheets, Vec<Check>) {
        let t = text();
        let (mut out, mut checks) = (Sheets::default(), Vec::new());
        for (name, kits) in t.parts.into_iter().zip(PARTS) {
            let mut blocks = Vec::new();
            for kit in kits {
                let mut put = |title: &fn(&Text) -> &'static str, all: &[Command]| {
                    let from = checks.len();
                    for command in all.iter().filter(|command| self.has(**command)) {
                        let (can, is_on) = self.state(*command);
                        checks.push(Check {
                            label: plain(menu::label(t, *command)),
                            is_on,
                            is_off: !can,
                        });
                        out.commands.push(*command);
                    }
                    (plain(title(t)), from..checks.len())
                };
                blocks.push(match kit {
                    Kit::Boxes(title, all) => {
                        let (title, all) = put(title, all);
                        if all.is_empty() {
                            continue;
                        }
                        Block::Boxes(title, all)
                    }
                    Kit::Choice(title, all) => {
                        let (title, all) = put(title, all);
                        Block::Choice(title, all)
                    }
                    Kit::Another(command) => self.another(*command),
                });
            }
            if !blocks.is_empty() {
                out.all.push(Sheet { name, blocks });
            }
        }
        (out, checks)
    }

    /// The title, what is in the dialog and what the button says.
    fn another(&self, command: Command) -> Block {
        let t = text();
        let (title, line) = match command {
            Command::HotKey => {
                let combo = self.combo().map(|combo| combo.name(t.space_bar));
                let line = combo.unwrap_or_else(|| t.key_none.to_owned());
                (t.key_title, line)
            }
            Command::Shortcuts => (t.shortcuts_title, t.shortcuts_about.to_owned()),
            Command::Drives => (t.drives_title, t.drives_about.to_owned()),
            Command::Web => (t.web_title, t.web_about.to_owned()),
            _ => (t.without_title, t.without_note.to_owned()),
        };
        Block::Another {
            title: title.to_owned(),
            line,
            button: match command {
                Command::Drives => t.drives_open,
                _ => t.shortcuts_change,
            },
            command,
        }
    }

    /// A checkbox or a radio button pressed.
    pub(super) fn toggle_option(&mut self, at: usize) {
        let form = self.panel.as_ref().and_then(Panel::as_form);
        let Some((form, sheets)) = form.and_then(|form| Some((form, form.sheets()?))) else {
            return;
        };
        let Some(command) = sheets.commands.get(at).copied() else {
            return;
        };
        // Choosing again what is already in effect changes nothing.
        let is_choice = matches!(command, Command::Colors(_) | Command::Units(_));
        if !(is_choice && form.checks[at].is_on) {
            self.run(command);
            self.fill_options();
        }
    }

    pub(super) fn show_section(&mut self, at: usize) {
        if let Some(panel) = &mut self.panel {
            panel.show_section(at);
        }
        self.is_dirty = true;
        self.place();
    }

    /// Opens the dialog of one of the buttons on top of this one.
    pub(super) fn open_over(&mut self, command: Command) {
        self.under.extend(self.panel.take());
        self.run(command);
        if self.panel.is_none() {
            self.back();
        }
    }

    /// Closes the front dialog and shows the one waiting under it, if there is one.
    pub(super) fn back(&mut self) {
        self.panel = self.under.pop();
        self.is_dirty = true;
        self.fill_options();
        self.place();
    }

    /// The arrows on the parts and on the radio buttons, which already choose. Returns whether the key was meant for them.
    pub(super) fn key_in_options(&mut self, key: &Pressed) -> bool {
        let Some(panel) = &mut self.panel else {
            return false;
        };
        let by = match key.sym {
            sym::UP | sym::LEFT => -1,
            sym::DOWN | sym::RIGHT => 1,
            _ => return false,
        };
        let at = panel.pointed();
        match panel.kind(at) {
            Some(Place::Section(section)) => {
                let last = panel.section().map_or(0, |(_, count)| count - 1);
                let to = section.saturating_add_signed(by).min(last);
                panel.point_to(Place::Section(section));
                self.show_section(to);
            }
            Some(Place::Radio(_)) => {
                if let Some(near) = panel.beside(at, by) {
                    panel.point(near);
                    let answer = panel.chosen();
                    answer.into_iter().for_each(|answer| self.answer(answer));
                }
            }
            _ => return false,
        }
        true
    }
}
