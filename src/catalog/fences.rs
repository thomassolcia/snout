//! O que uma busca não mostra no Linux: o que há dentro das pastas que uma conta não pode abrir e o que está na Lixeira.
//!
//! O índice só anota quais pastas não são abertas a todos, que são poucas. Quem pode abrir cada uma é o sistema que diz, na hora, para a conta que está perguntando.

use super::Catalog;
use super::named::code;
use crate::attributes::SHUT;
use crate::slash::IS_UNIX;

/// As duas pastas que toda Lixeira precisa ter, pela regra que os programas do Linux seguem.
const INFO: &[u8] = b"info";
const FILES: &[u8] = b"files";

/// Se todos os sinais deste texto são algarismos, como no número de uma conta.
fn is_number(text: &[u8]) -> bool {
    !text.is_empty() && text.iter().all(u8::is_ascii_digit)
}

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

    /// As pastas da Lixeira: a de cada conta, que se chama `Trash`, e as dos outros discos, em `.Trash-1000` ou em `.Trash/1000`.
    pub(crate) fn trashes(&self) -> Vec<u32> {
        if !IS_UNIX {
            return Vec::new();
        }
        let v = self.view();
        let indexed = v.names.find(INFO).map_or(0..0, |name| v.items_named(name));
        let indexed = indexed.map(|item| item as u32);
        let recent = self.recents(0, code(INFO)).into_iter();
        let recent = recent.filter(|item| self.is_named(*item, |name| name == INFO));
        let info = indexed.chain(recent);
        let info = info.filter(|item| self.is_alive(*item) && self.is_dir(*item));
        let mut out: Vec<u32> = info.map(|item| self.parent(item)).collect();
        out.retain(|folder| self.is_trash(*folder) && self.folder_named(*folder, FILES).is_some());
        out
    }

    fn is_trash(&self, folder: u32) -> bool {
        self.is_named(folder, |name| {
            let of_disk = name.strip_prefix(b".Trash-");
            name == b"Trash" || of_disk.is_some_and(is_number)
        }) || self.is_named(folder, is_number)
            && self.is_named(self.parent(folder), |name| name == b".Trash")
    }

    fn is_named(&self, item: u32, is_it: impl Fn(&[u8]) -> bool) -> bool {
        let mut name = Vec::new();
        self.read_name(item, &mut name);
        is_it(&name)
    }
}
