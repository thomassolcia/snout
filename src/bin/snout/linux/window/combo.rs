//! A tela em que se escolhe a tecla que abre o Snout, e o que se conta à pessoa dela e do ícone.

use super::super::combo::{Combo, Flaw};
use super::super::gnome;
use super::super::outside::{Outcome, Report};
use super::typing::sym;
use super::*;

/// As que só mudam o que as outras escrevem.
pub(super) const HOLDERS: [std::ops::RangeInclusive<u32>; 2] = [0xFFE1..=0xFFEE, 0xFE01..=0xFE13];
/// As que andam pelos botões da tela, quando vêm sozinhas.
pub(super) const WALKERS: [u32; 11] = [
    sym::ESC,
    sym::TAB,
    sym::BACK_TAB,
    sym::ENTER,
    sym::SPACE,
    sym::UP,
    sym::DOWN,
    sym::LEFT,
    sym::RIGHT,
    sym::PAGE_UP,
    sym::PAGE_DOWN,
];

fn named(line: &str, combo: Combo) -> String {
    line.replace('*', &combo.name(text().space_bar))
}

impl Window {
    pub(super) fn combo(&self) -> Option<Combo> {
        Outside::load(&self.home).combo
    }

    pub(super) fn open_combo(&mut self) {
        self.show_combo(self.combo(), None);
    }

    /// `said` é o que há para contar agora. Sem nada, vale o convite, ou que a combinação está pronta.
    fn show_combo(&mut self, combo: Option<Combo>, said: Option<String>) {
        let t = text();
        let ready = || combo.map_or_else(|| t.key_hint.to_owned(), |it| named(t.key_ready, it));
        let cost = if gnome::is_here() {
            t.key_system
        } else {
            t.key_note
        };
        let notes = format!("{}\n{cost}", said.unwrap_or_else(ready));
        self.put_combo(combo, notes);
    }

    fn put_combo(&mut self, combo: Option<Combo>, notes: String) {
        let shown = combo.map(|combo| combo.name(text().space_bar));
        self.show_panel(Panel::key(shown, notes));
    }

    pub(super) fn bind(&mut self, combo: Option<Combo>) {
        let asking = combo.map(|combo| named(text().key_asking, combo));
        self.show_combo(combo, asking);
        self.wishes.push_back(Wish::Outside(Swap::Key(combo)));
    }

    /// Com a tela aberta, uma combinação apertada é a escolhida. Devolve se a tecla era para ela.
    pub(super) fn key_in_combo(&mut self, key: &Pressed) -> bool {
        if HOLDERS.iter().any(|range| range.contains(&key.sym)) {
            return true;
        }
        let is_alone = !key.ctrl && !key.alt && !key.logo;
        if is_alone && WALKERS.contains(&key.sym) {
            return false;
        }
        let combo = Combo {
            ctrl: key.ctrl,
            alt: key.alt,
            shift: key.shift,
            logo: key.logo,
            key: match u8::try_from(key.sym) {
                Ok(letter) => letter.to_ascii_lowercase().into(),
                Err(_) => key.sym,
            },
        };
        let now = self.combo();
        match combo.check() {
            Ok(()) if now == Some(combo) => self.show_combo(now, None),
            Ok(()) => self.bind(Some(combo)),
            Err(Flaw::Key) => self.show_combo(now, Some(text().key_wrong.to_owned())),
            Err(Flaw::Few) => self.show_combo(now, Some(named(text().key_few, combo))),
        }
        true
    }

    /// Conta o que deu uma troca do ícone ou da tecla.
    pub(super) fn swapped(&mut self, swap: Swap, report: Report) {
        let t = text();
        self.is_dirty = true;
        self.fill_options();
        match swap {
            Swap::Icon(true) if report.icon != Outcome::Done => {
                self.tell(t.icon_title, t.icon_lost)
            }
            Swap::Icon(_) => {}
            Swap::Key(combo) => {
                let said = combo.and_then(|combo| match report.key {
                    Outcome::Taken => Some(named(t.key_taken, combo)),
                    Outcome::Lost => Some(t.key_lost.to_owned()),
                    Outcome::Unset => Some(t.key_unset.to_owned()),
                    Outcome::Done | Outcome::Off => None,
                });
                if self.panel.as_ref().is_some_and(Panel::is_key) {
                    let now = self.combo();
                    // Onde não dá para ter tecla, não há processo de que falar.
                    if report.key == Outcome::Lost && now.is_none() {
                        return self.put_combo(now, t.key_lost.to_owned());
                    }
                    self.show_combo(now, said);
                } else if let Some(said) = said {
                    // Quem já tinha fechado a tela também precisa saber que não deu.
                    self.tell(t.key_title, &said);
                }
            }
        }
    }
}
