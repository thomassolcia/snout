//! O que aparece da janela, conforme o que a pessoa escolheu em Exibir, e o que o clique faz na lista.

use super::super::letters::letter;
use super::super::line::{FOLDER, SIZE};
use super::*;

/// O maior arquivo que a coluna do tamanho precisa mostrar inteiro, seja qual for a unidade.
const HUGE: u64 = 999_999_999_999;

impl Window {
    /// Relê o que outra janela pode ter mudado.
    pub(super) fn follow(&mut self) {
        self.follow_tastes();
        self.strokes = Strokes::load(&self.home).unwrap_or_default();
        self.theme = Theme::read(&self.home);
        self.fill_options();
        self.follow_runs();
        self.reread_roots();
    }

    /// Relê os gostos e acerta a janela com os que mudaram.
    pub(super) fn follow_tastes(&mut self) {
        let old = std::mem::replace(&mut self.tastes, Tastes::load(&self.home));
        if self.tastes == old {
            return;
        }
        self.is_dirty = true;
        if self.tastes.text != old.text {
            // Um tamanho ou uma data que coube na coluna continua cabendo. O nome e a pasta dividem o que sobra.
            let (old, new) = (old.text as i32, self.tastes.text as i32);
            let extras = self.extras.all.iter_mut().map(|extra| &mut extra.width);
            for wide in self.settings.widths.iter_mut().skip(2).chain(extras) {
                *wide = (*wide * new + old / 2) / old;
            }
        }
        if self.tastes.units != old.units {
            units::list_in(self.tastes.units);
            self.fit_units();
        }
        self.show_folders();
        if self.tastes.has(Taste::HideAll) != old.has(Taste::HideAll) {
            self.search();
        }
    }

    /// Depois de guardar um gosto, faz valer.
    pub(super) fn kept(&mut self, result: io::Result<()>) {
        self.follow_tastes();
        if result.is_err() {
            self.say(text().failed.to_owned());
        }
    }

    /// Alarga a coluna do tamanho se os números na unidade nova não couberem. Um tamanho cortado pareceria outro.
    fn fit_units(&mut self) {
        let sample = line::size_in(HUGE, self.tastes.units);
        let size = letter(self.zoom, self.listed());
        let wide = self.letters.borrow_mut().measure(&sample, size).wide();
        let least = (wide * 120.0 / self.zoom as f32).ceil() as i32 + SMALL * 2;
        let own = &mut self.settings.widths[SIZE];
        *own = (*own).max(least);
    }

    /// Se a barra de menus está à mostra. Quem a esconde ainda a vê enquanto o Alt a estiver usando, e na tela cheia também.
    pub fn shows_bar(&self) -> bool {
        self.open_title().is_some() || self.tastes.has(Taste::MenuBar) && !self.is_full
    }

    /// Quem esconde o rodapé ainda o vê enquanto há um aviso nele, porque é só ali que o Snout conta que uma cópia terminou ou quanto falta.
    pub fn shows_foot(&self) -> bool {
        self.tastes.has(Taste::Foot)
            || self.said.is_some()
            || self.progress().is_some()
            || self.leaving.is_some()
    }

    /// Se este clique abre alguma coisa. Com Ctrl ou Shift, um clique está escolhendo vários.
    pub(super) fn opens(&self, is_double: bool) -> bool {
        self.held == Held::default() && is_double != self.tastes.has(Taste::OneClick)
    }

    /// Abre o item clicado, ou a pasta dele se foi nela que se clicou e a pessoa prefere assim.
    pub(super) fn open_clicked(&mut self) {
        let x = self.mouse.0;
        let mut columns = self.places.columns.iter();
        let is_folder = columns
            .any(|(at, area)| *at == FOLDER && x >= area.x as f32 && x < area.right() as f32);
        self.act(if is_folder && self.tastes.has(Taste::OpenFolder) {
            Action::Reveal
        } else {
            Action::Open
        });
    }
}
