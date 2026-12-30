//! O que só se sabe de um item olhando as pastas em volta dele: a que profundidade ele está e o que há dentro de cada pasta.
//!
//! Nada disso fica guardado. Cada busca que precisa monta o seu, com um lugar para cada pasta na numeração única do catálogo, e joga fora no fim.

use crate::build::threads;
use crate::catalog::Catalog;
use crate::search::{Hits, units};
use crate::terms::{Kin, Within};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// O que uma busca pergunta sobre as pastas.
#[derive(Default)]
pub(crate) struct Needs {
    pub depth: bool,
    pub length: bool,
    pub counts: bool,
    /// Também o que há em qualquer nível abaixo de cada uma.
    pub below: bool,
}

/// Nenhum achado nesta pasta, e mais de um.
const NOBODY: u32 = u32::MAX;
const MANY: u32 = u32::MAX - 1;

/// Quem tem como parente o que uma busca de dentro achou.
enum Relatives {
    /// As pastas que têm, direto nelas ou em qualquer nível.
    Holders(Vec<bool>),
    /// As pastas em que quem está dentro tem.
    Homes(Vec<bool>),
    /// O único achado de cada pasta, para ele não contar como irmão de si mesmo.
    Mates(Vec<u32>),
}

/// Quantos arquivos e quantas pastas há em cada pasta.
#[derive(Default)]
struct Counts {
    files: Vec<u32>,
    folders: Vec<u32>,
}

impl Counts {
    fn get(&self, slot: usize, what: Within) -> u64 {
        let (files, folders) = (self.files[slot] as u64, self.folders[slot] as u64);
        match what {
            Within::All => files + folders,
            Within::Files => files,
            Within::Folders => folders,
        }
    }
}

#[derive(Default)]
pub(crate) struct Tree {
    depths: Vec<u32>,
    /// O comprimento do caminho de cada pasta.
    lengths: Vec<u32>,
    direct: Counts,
    below: Counts,
    /// Um para cada parentesco da busca.
    relatives: Vec<Relatives>,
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

    /// Quantos filhos ou descendentes a pasta neste lugar tem.
    pub fn count(&self, slot: usize, kin: Kin, what: Within) -> u64 {
        let counts = if kin == Kin::Descendant {
            &self.below
        } else {
            &self.direct
        };
        counts.get(slot, what)
    }

    /// Se este item tem o parente que a busca nesta posição procura. `own` é o lugar dele, se for uma pasta, e `up` o da pasta em que está, que um disco não tem.
    pub fn is_related(
        &self,
        at: usize,
        item: u32,
        own: impl Fn() -> usize,
        up: Option<usize>,
    ) -> bool {
        match &self.relatives[at] {
            Relatives::Holders(has) => has[own()],
            Relatives::Homes(has) => up.is_some_and(|up| has[up]),
            Relatives::Mates(only) => up.is_some_and(|up| ![NOBODY, item].contains(&only[up])),
        }
    }
}

impl Catalog {
    pub(crate) fn tree(&self, needs: Needs, inside: &[(Kin, Hits)]) -> Tree {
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
        if needs.counts || needs.below {
            out.direct = self.counts();
        }
        if needs.below {
            let up = self.ups();
            out.below = Counts {
                files: gathered(&up, &out.direct.files),
                folders: gathered(&up, &out.direct.folders),
            };
        }
        let relatives = inside.iter().map(|(kin, hits)| self.relatives(*kin, hits));
        out.relatives = relatives.collect();
        out
    }

    /// Quantos arquivos e quantas pastas há direto em cada pasta.
    fn counts(&self) -> Counts {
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
        Counts {
            files: plain(files).collect(),
            folders,
        }
    }

    fn relatives(&self, kin: Kin, hits: &Hits) -> Relatives {
        let slots = self.view().folders + self.recent.len();
        let hits = hits.page(0..hits.len());
        // Um disco não está dentro de nada.
        let inner = hits.iter().filter(|item| self.parent(**item) != **item);
        let homes = inner.map(|item| (*item, self.parent_slot(*item)));
        match kin {
            Kin::Child => {
                let mut has = vec![false; slots];
                homes.for_each(|(_, up)| has[up] = true);
                Relatives::Holders(has)
            }
            Kin::Descendant => {
                let (up, mut has) = (self.ups(), vec![false; slots]);
                for (_, mut slot) in homes {
                    while !has[slot] {
                        has[slot] = true;
                        slot = up[slot] as usize;
                    }
                }
                Relatives::Holders(has)
            }
            Kin::Parent | Kin::Ancestor => {
                let mut has = vec![false; slots];
                let folders = hits.iter().filter(|item| self.is_dir(**item));
                folders.for_each(|item| has[self.slot(*item)] = true);
                if kin == Kin::Ancestor {
                    let above = summed(&self.ups(), |slot, _| has[slot] as u32);
                    has = above.into_iter().map(|count| count > 0).collect();
                }
                Relatives::Homes(has)
            }
            Kin::Sibling => {
                let mut only = vec![NOBODY; slots];
                for (item, up) in homes {
                    only[up] = if only[up] == NOBODY { item } else { MANY };
                }
                Relatives::Mates(only)
            }
        }
    }
}

/// Soma, para cada pasta, o que vale `own` nela e em todas as que há abaixo dela.
fn gathered(up: &[u32], own: &[u32]) -> Vec<u32> {
    let mut out = own.to_vec();
    let is_root = |slot: usize| up[slot] as usize == slot;
    // Uma pasta só passa a conta adiante depois de receber a de todas as de baixo.
    let mut waiting = vec![0u32; up.len()];
    let inner = (0..up.len()).filter(|slot| !is_root(*slot));
    inner.for_each(|slot| waiting[up[slot] as usize] += 1);
    let mut ready: Vec<usize> = (0..up.len()).filter(|slot| waiting[*slot] == 0).collect();
    while let Some(slot) = ready.pop() {
        if is_root(slot) {
            continue;
        }
        let above = up[slot] as usize;
        out[above] += out[slot];
        waiting[above] -= 1;
        if waiting[above] == 0 {
            ready.push(above);
        }
    }
    out
}

/// Soma, para cada pasta, o que ela e as de cima valem./// Soma, para cada pasta, o que ela e as de cima valem. `own` recebe a pasta e se ela é uma raiz, que está em si mesma.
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
    fn pasta_junta_o_que_ha_em_todas_as_de_baixo() {
        //    1 é raiz, 0 está nela, 3 em 0 e 2 em 3; 4 é outra raiz.
        let below = gathered(&[1, 1, 3, 0, 4], &[1, 10, 100, 1000, 7]);
        assert_eq!(below, [1101, 1111, 100, 1100, 7]);
        assert_eq!(gathered(&[], &[]), []);
        let chain: Vec<u32> = (0..100_000u32).map(|i| i.saturating_sub(1)).collect();
        assert_eq!(gathered(&chain, &vec![1; 100_000])[0], 100_000);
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
