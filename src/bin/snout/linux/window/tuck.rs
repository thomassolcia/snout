//! Guardar a janela no ícone perto do relógio em vez de fechá-la, para quem prefere assim.
//!
//! Ela sai da tela e fica parada, com a busca e as abas como estavam, até alguém a chamar pelo ícone, pela tecla ou pelo menu de programas. Só vale para a última janela, e só com o ícone na tela: sem ele ela ficaria perdida.

use super::*;

/// Quanto esperar a resposta de quem mostra o ícone. Passado isso, a janela fecha como sempre.
const PATIENCE: Duration = Duration::from_millis(500);
/// Quanto esperar por outro ícone quando o de agora some. Trocar a tecla troca também quem o mostra.
const ORPHAN: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Tuck {
    #[default]
    Shown,
    /// O X foi apertado, e falta saber se há onde guardar a janela.
    Asking(Instant),
    /// Fora da tela. A hora é a de desistir de esperar por outro ícone.
    Away(Option<Instant>),
}

impl Window {
    /// O que fechar a janela faz.
    pub(super) fn shut(&mut self) {
        self.end_naming(true);
        // O ícone só sabe chamar de volta a busca no computador.
        let is_wanted = self.tastes.has(Taste::CloseToIcon)
            && self.saved.is_none()
            && Outside::load(&self.home).has_icon;
        let is_asked = is_wanted && self.desk.as_mut().is_some_and(Desk::seek_icon);
        if is_asked {
            self.tuck = Tuck::Asking(Instant::now() + PATIENCE);
        } else {
            self.is_over = true;
        }
    }

    /// Veio a resposta. A janela pode ter sido chamada de volta enquanto isso.
    pub(super) fn tuck(&mut self, can: bool) {
        if !matches!(self.tuck, Tuck::Asking(_)) {
            return;
        }
        if !can {
            self.is_over = true;
            return;
        }
        self.close_menus();
        self.finish();
        if self.tastes.has(Taste::Clear) {
            self.clear_search();
        }
        if self.is_growing() {
            // Quem fechou a janela não está esperando o resultado.
            self.inside = Inside::default();
        }
        self.drop_pictures();
        self.client.pause(true);
        self.tuck = Tuck::Away(None);
        (self.is_active, self.repeat, self.rising) = (false, None, None);
        if let Some(desk) = &mut self.desk {
            desk.tuck(true);
        }
        self.wishes.push_back(Wish::Hide(self.settings.size));
    }

    pub fn is_away(&self) -> bool {
        matches!(self.tuck, Tuck::Away(_))
    }

    /// Volta para a tela, com a busca marcada para quem quiser escrever outra por cima.
    pub(super) fn untuck(&mut self) {
        if !self.is_away() {
            self.tuck = Tuck::Shown;
            return;
        }
        self.tuck = Tuck::Shown;
        if let Some(desk) = &mut self.desk {
            desk.tuck(false);
        }
        self.client.pause(false);
        let is_partial = self.parts.wants.is_some() || self.extras.order.is_some();
        if is_partial && !self.has_inside() {
            self.search();
        }
        if self.panel.is_none() {
            self.go_to_field();
        }
        self.is_dirty = true;
    }

    /// Quem mostra o ícone saiu, ou outro entrou no lugar dele.
    pub(super) fn waiter_changed(&mut self, is_there: bool) {
        if self.is_away() {
            self.tuck = Tuck::Away((!is_there).then(|| Instant::now() + ORPHAN));
        }
    }

    pub(super) fn tuck_due(&self) -> Option<Instant> {
        match self.tuck {
            Tuck::Shown => None,
            Tuck::Asking(at) => Some(at),
            Tuck::Away(at) => at,
        }
    }

    /// Tira a busca e o filtro. Ctrl+Z ainda traz o texto de volta.
    pub(super) fn clear_search(&mut self) {
        if self.asked.is_empty() && self.kind.is_none() {
            return;
        }
        self.kind = None;
        self.field.write("");
        self.slide_field();
        self.search();
    }

    /// A janela vai ser minimizada, ou acabou de ser.
    pub(super) fn minimized(&mut self) {
        if self.tastes.has(Taste::Clear) {
            self.clear_search();
        }
    }
}
