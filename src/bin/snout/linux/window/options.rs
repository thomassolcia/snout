//! A tela de opções.
//!
//! Não há um botão de confirmar: cada mudança já vale, e a lista atrás mostra o efeito na hora. As partes são as mesmas do Windows. O que tem uma tela só para si, como a combinação global e as pastas de fora, fica atrás de um botão, e fechar aquela tela traz de volta para cá.

use super::super::form::{Block, Check, Form, List, Purpose, Sheet, Sheets};
use super::super::panel::Place;
use super::typing::sym;
use super::*;
use snout::how::Manner;
use snout::text::Text;
use snout::units::Units;

/// Um bloco de uma parte. Os títulos são os textos dos menus, quando já há um que serve.
enum Kit {
    /// Coisas que se ligam e desligam, uma por linha. Cada uma faz o mesmo que a linha do menu.
    Boxes(fn(&Text) -> &'static str, &'static [Command]),
    /// Uma escolha entre várias, lado a lado.
    Choice(fn(&Text) -> &'static str, &'static [Command]),
    /// O que tem uma tela só para si, com o comando que a abre.
    Another(Command),
}

/// O que há em cada parte, na ordem de `Text::parts`. Uma opção nova entra aqui, e a tela cresce sozinha se precisar.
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

    /// Acerta tudo o que a tela mostra, porque uma opção pode mudar outra, e outra janela também.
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

    /// O título, o que há na tela e o que o botão diz.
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

    /// Uma caixa ou uma bolinha apertada.
    pub(super) fn toggle_option(&mut self, at: usize) {
        let form = self.panel.as_ref().and_then(Panel::as_form);
        let Some((form, sheets)) = form.and_then(|form| Some((form, form.sheets()?))) else {
            return;
        };
        let Some(command) = sheets.commands.get(at).copied() else {
            return;
        };
        // Escolher de novo o que já vale não muda nada.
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

    /// Abre a tela de um dos botões por cima desta.
    pub(super) fn open_over(&mut self, command: Command) {
        self.under.extend(self.panel.take());
        self.run(command);
        if self.panel.is_none() {
            self.back();
        }
    }

    /// Fecha a tela da frente e mostra a que esperava embaixo dela, se há uma.
    pub(super) fn back(&mut self) {
        self.panel = self.under.pop();
        self.is_dirty = true;
        self.fill_options();
        self.place();
    }

    /// As setas nas partes e nas bolinhas, que já escolhem. Devolve se a tecla era para elas.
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
