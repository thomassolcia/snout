//! O que uma busca não mostra no Linux: o que há dentro das pastas que uma conta não pode abrir.
//!
//! O índice só anota quais pastas não são abertas a todos, que são poucas. Quem pode abrir cada uma é o sistema que diz, na hora, para a conta que está perguntando.

use super::Catalog;
use crate::attributes::SHUT;

impl Catalog {
    /// Enquanto este número não muda, as pastas são as mesmas e quem podia abrir cada uma continua podendo.
    pub(crate) fn fences(&self) -> u64 {
        self.fences
    }

    /// Alguém mexeu nesta pasta. Se ela já não era aberta a todos, pode ter trocado de dono, e isso o índice não guarda.
    pub(crate) fn doubt_fence(&mut self, folder: u32) {
        let is_shut = self.is_dir(folder) && self.marks_of(folder) & SHUT != 0;
        self.fences += is_shut as u64;
    }

    /// As pastas que nem todo mundo pode abrir.
    pub(crate) fn shut_folders(&self) -> Vec<u32> {
        let v = self.view();
        let mut out = Vec::new();
        let is_shut = |item: &u32| self.is_alive(*item) && self.marks_of(*item) & SHUT != 0;
        let mut item = v.folder.next_one(0, v.items);
        while item < v.items {
            out.extend(Some(item as u32).filter(is_shut));
            item = v.folder.next_one(item + 1, v.items);
        }
        let recent = self.recent.iter().enumerate().filter(|(_, r)| r.is_dir);
        out.extend(recent.map(|(at, _)| Self::recent_ref(at)).filter(is_shut));
        out
    }
}
