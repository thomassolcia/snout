//! O que só se sabe de um item olhando as pastas em volta dele: a que profundidade ele está e o que há dentro de cada pasta.
//!
//! Nada disso fica guardado. Cada busca que precisa monta o seu, com um lugar para cada pasta na numeração única do catálogo, e joga fora no fim.

use crate::build::threads;
use crate::catalog::Catalog;
use crate::search::{Hits, units};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// O que contar dentro de uma pasta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Within {
    All,
    Files,
    Folders,
}

/// O que uma busca pergunta sobre as pastas.
#[derive(Default)]
pub(crate) struct Needs {
    pub depth: bool,
    pub length: bool,
    pub counts: bool,
}

#[derive(Default)]
pub(crate) struct Tree {
    depths: Vec<u32>,
    /// O comprimento do caminho de cada pasta.
    lengths: Vec<u32>,
    files: Vec<u32>,
    folders: Vec<u32>,
    /// Para cada `contém:` da busca, as pastas que têm o que ele pede.
    holders: Vec<Vec<bool>>,
}

impl Tree {
    /// Quantas pastas há acima do que está nesta.
    pub fn depth_in(&self, slot: usize) -> u64 {
        self.depths[slot] as u64 + 1
    }

    /// Quantas letras tem o caminho desta pasta.
    pub fn length(&self, slot: usize) -> u64 {
        self.lengths[slot] as u64
    }

    pub fn count(&self, slot: usize, what: Within) -> u64 {
        let (files, folders) = (self.files[slot] as u64, self.folders[slot] as u64);
        match what {
            Within::All => files + folders,
            Within::Files => files,
            Within::Folders => folders,
        }
    }

    pub fn holds(&self, slot: usize, at: usize) -> bool {
        self.holders[at][slot]
    }
}

impl Catalog {
    pub(crate) fn tree(&self, needs: Needs, inside: &[Hits]) -> Tree {
        let mut out = Tree::default();
        if needs.depth {
            out.depths = summed(&self.ups(), |_, is_root| !is_root as u32);
        }
        if needs.length {
            let mut name = Vec::new();
            out.lengths = summed(&self.ups(), |slot, is_root| {
                self.read_name(self.slot_ref(slot), &mut name);
                units(&name) as u32 + !is_root as u32
            });
        }
        if needs.counts {
            (out.files, out.folders) = self.counts();
        }
        out.holders = inside.iter().map(|hits| self.holders(hits)).collect();
        out
    }

    /// Quantos arquivos e quantas pastas há direto em cada pasta.
    fn counts(&self) -> (Vec<u32>, Vec<u32>) {
        let v = self.view();
        let slots = v.folders + self.recent.len();
        let empty = || (0..slots).map(|_| AtomicU32::new(0)).collect::<Vec<_>>();
        let (files, folders) = (empty(), empty());
        let add = |item: u32| {
            let list = if self.is_dir(item) { &folders } else { &files };
            list[self.parent_slot(item)].fetch_add(1, Relaxed);
        };
        let size = self.removed.len().div_ceil(threads()).max(256);
        std::thread::scope(|s| {
            for (part, removed) in self.removed.chunks(size).enumerate() {
                let add = &add;
                s.spawn(move || {
                    for (i, removed) in removed.iter().enumerate() {
                        let first = (part * size + i) * 64;
                        for item in first..(first + 64).min(v.items) {
                            if removed >> (item & 63) & 1 == 0 {
                                add(item as u32);
                            }
                        }
                    }
                });
            }
        });
        let recent = self.recent.iter().enumerate();
        recent
            .filter(|(_, r)| r.alive)
            .for_each(|(at, _)| add(Self::recent_ref(at)));
        let plain = |list: Vec<AtomicU32>| list.into_iter().map(AtomicU32::into_inner);
        let mut folders: Vec<u32> = plain(folders).collect();
        // A raiz de um disco consta como estando nela mesma.
        for volume in v.volumes {
            folders[volume.root as usize] -= 1;
        }
        (plain(files).collect(), folders)
    }

    /// As pastas em que estes itens estão.
    fn holders(&self, hits: &Hits) -> Vec<bool> {
        let mut out = vec![false; self.view().folders + self.recent.len()];
        for item in hits.page(0..hits.len()) {
            if self.parent(item) != item {
                out[self.parent_slot(item)] = true;
            }
        }
        out
    }
}

/// Soma, para cada pasta, o que ela e as de cima valem. `own` recebe a pasta e se ela é uma raiz, que está em si mesma.
fn summed(up: &[u32], mut own: impl FnMut(usize, bool) -> u32) -> Vec<u32> {
    const NOT_YET: u32 = u32::MAX;
    let mut out = vec![NOT_YET; up.len()];
    let mut climb = Vec::new();
    for start in 0..up.len() {
        let mut slot = start;
        while out[slot] == NOT_YET {
            if up[slot] as usize == slot {
                out[slot] = own(slot, true);
                break;
            }
            climb.push(slot);
            slot = up[slot] as usize;
        }
        let mut sum = out[slot];
        while let Some(slot) = climb.pop() {
            sum += own(slot, false);
            out[slot] = sum;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn depths(up: &[u32]) -> Vec<u32> {
        summed(up, |_, is_root| !is_root as u32)
    }

    #[test]
    fn profundidade_conta_as_pastas_de_cima() {
        //    1 é raiz, 0 está nela, 3 em 0 e 2 em 3; 4 é outra raiz.
        assert_eq!(depths(&[1, 1, 3, 0, 4]), [1, 0, 3, 2, 0]);
        assert_eq!(depths(&[]), []);
        let chain: Vec<u32> = (0..100_000u32).map(|i| i.saturating_sub(1)).collect();
        assert_eq!(depths(&chain)[99_999], 99_999);
        let names = [5, 2, 1, 3, 9];
        let lengths = summed(&[1, 1, 3, 0, 4], |slot, _| names[slot]);
        assert_eq!(lengths, [7, 2, 11, 10, 9]);
    }
}
