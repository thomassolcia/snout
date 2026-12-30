//! O catálogo de um sistema em que as mudanças chegam pelo nome, como o Linux: a pasta e quem mudou nela, sem o registro de uma MFT.
//!
//! Aqui há um volume só, com todos os discos montados dentro dele. Quem chama já consultou o disco: nada daqui decide se um arquivo existe.

use super::{Before, Catalog, Recent};
use crate::build::{Data, hash};
use crate::fold::folded;
use crate::listing::{Item, Listing};
use crate::slash;
use std::collections::HashSet;

/// Como um nome está no disco agora. O tamanho de uma pasta não conta, porque o índice soma o que há nela.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fact {
    pub is_dir: bool,
    pub data: Data,
}

impl Fact {
    fn data(self) -> Data {
        Data {
            size: if self.is_dir { 0 } else { self.data.size },
            ..self.data
        }
    }
}

impl From<Item<'_>> for Fact {
    fn from(item: Item) -> Self {
        Self {
            is_dir: item.is_dir,
            data: item.data,
        }
    }
}

/// Quem está em cada pasta. O índice só sabe a pasta de cada item, e quem compara o disco inteiro com ele precisa do contrário.
pub struct Children {
    starts: Vec<u32>,
    items: Vec<u32>,
}

impl Children {
    fn of(&self, slot: usize) -> &[u32] {
        match self.starts.get(slot..slot + 2) {
            Some(ends) => &self.items[ends[0] as usize..ends[1] as usize],
            None => &[],
        }
    }
}

/// O que não bateu entre uma pasta do disco e a do índice.
#[derive(Debug, Default, PartialEq)]
pub struct Differences {
    pub names: Vec<Box<[u8]>>,
    /// Para cada pasta da lista, na ordem dela, qual é a do índice.
    pub folders: Vec<Option<u32>>,
}

/// Nos discos daqui o lugar do registro da MFT guarda um pedaço do nome, para achar um item recente sem passar por todos. As maiúsculas não contam, porque num pendrive é preciso achar também quem só difere nelas.
pub(super) fn code(name: &[u8]) -> u32 {
    hash(&folded(name)) as u32
}

impl Catalog {
    pub fn root(&self) -> u32 {
        self.slot_ref(self.volumes[0].root as usize)
    }

    /// Se este item ainda não foi tirado.
    pub fn is_here(&self, item: u32) -> bool {
        self.is_alive(item)
    }

    /// O número que a pasta tem no arquivo de índice. É por ele que os itens de lá dizem onde estão, mesmo depois de ela trocar de lugar.
    fn first_number(&self, folder: u32) -> Option<usize> {
        match Self::as_recent(folder) {
            Some(at) => self.was.get(&(at as u32)).map(|number| *number as usize),
            None => Some(self.view().folder.rank(folder as usize)),
        }
    }

    /// Quem tem este nome nesta pasta.
    pub fn child(&self, folder: u32, name: &[u8]) -> Option<u32> {
        let slot = self.slot(folder);
        let is_it = |item: &u32| {
            let at = Self::as_recent(*item).unwrap_or_default();
            *self.recent[at].name == *name && self.parent_slot(*item) == slot
        };
        let mut recents = self.recents(0, code(name)).into_iter();
        recents.find(is_it).or_else(|| {
            let item = self.view().child(self.first_number(folder)?, name)? as u32;
            self.is_alive(item).then_some(item)
        })
    }

    /// Quem está nesta pasta com um nome que só difere deste nas maiúsculas e nos acentos, e como o nome dele está escrito.
    pub fn alike(&self, folder: u32, name: &[u8]) -> Vec<(u32, Vec<u8>)> {
        let slot = self.slot(folder);
        let recents = self.recents(0, code(name)).into_iter();
        let recents =
            recents.filter(|item| self.is_alive(*item) && self.parent_slot(*item) == slot);
        let first = self.first_number(folder).into_iter();
        let view = self.view();
        let olds = first.flat_map(|folder| view.alike(folder, name));
        let olds = olds.map(|item| item as u32);
        let all = recents.chain(olds.filter(|item| self.is_alive(*item)));
        let named = all.map(|item| {
            let mut name = Vec::new();
            self.read_name(item, &mut name);
            (item, name)
        });
        named.collect()
    }

    /// A pasta com este nome dentro da outra.
    pub fn folder_named(&self, folder: u32, name: &[u8]) -> Option<u32> {
        self.child(folder, name).filter(|item| self.is_dir(*item))
    }

    /// A pasta que está neste caminho, que começa na raiz.
    pub fn folder_of(&self, path: &[u8]) -> Option<u32> {
        let mut parts = path.split(|b| *b == slash::BYTE).filter(|p| !p.is_empty());
        parts.try_fold(self.root(), |folder, name| self.folder_named(folder, name))
    }

    /// Anota como está alguém que já se conhecia e continua do mesmo tipo.
    pub fn update(&mut self, item: u32, fact: Fact, now: u32) {
        self.renew(item, fact.data(), now);
    }

    /// Um nome que não estava nesta pasta.
    pub fn add(&mut self, folder: u32, name: &[u8], fact: Fact, now: u32) -> u32 {
        let data = Data {
            seen: now,
            ..fact.data()
        };
        // Um arquivo que voltou ocupa o lugar que era dele, como quando um editor salva. Uma pasta não: os itens que estavam na outra diriam que estão nela.
        let gone = self.first_number(folder).filter(|_| !fact.is_dir);
        let gone = gone.and_then(|number| self.view().child(number, name));
        let gone = gone.filter(|item| !self.view().folder.get(*item));
        if let Some(item) = gone.map(|item| item as u32)
            && self.revive(item)
        {
            self.renamed.remove(&item);
            let before = self.data(item).0;
            self.store(item, data);
            self.grow(folder, data.size as i64 - before as i64);
            return item;
        }
        let item = self.insert(Recent {
            name: name.into(),
            parent: folder,
            data,
            record: code(name),
            volume: 0,
            is_dir: fact.is_dir,
            alive: true,
            born: 0,
        });
        self.renamed.remove(&item);
        item
    }

    /// Tira um item. Se for uma pasta, o que estava nela continua no catálogo até [`Catalog::sweep`].
    pub fn drop_out(&mut self, item: u32) {
        self.remove(item);
    }

    /// Tira tudo o que ficou dentro destas pastas, que já saíram.
    ///
    /// Quase sempre não há nada, porque quem apaga uma pasta apaga antes o que há nela. O índice não sabe dizer isso sem passar por todos os itens, e por isso a pergunta é feita uma vez para várias pastas.
    pub fn sweep(&mut self, gone: &[u32]) {
        let mut slots: HashSet<usize> = gone.iter().map(|folder| self.slot(*folder)).collect();
        while !slots.is_empty() {
            let v = self.view();
            let mut numbers = vec![0u64; v.folders / 64 + 1];
            let mut has_indexed = false;
            for slot in &slots {
                let number = match slot.checked_sub(v.folders) {
                    Some(at) => self.was.get(&(at as u32)).map(|number| *number as usize),
                    None => Some(*slot),
                };
                if let Some(number) = number {
                    numbers[number / 64] |= 1 << (number % 64);
                    has_indexed = true;
                }
            }
            let mut left = Vec::new();
            if has_indexed {
                let is_here = |item: &u32| {
                    let number = v.parent.get(*item as usize) as usize;
                    numbers[number / 64] >> (number % 64) & 1 == 1 && self.is_alive(*item)
                };
                left.extend((0..v.items as u32).filter(is_here));
            }
            let recents = (0..self.recent.len()).map(Self::recent_ref);
            left.extend(
                recents.filter(|item| {
                    self.is_alive(*item) && slots.contains(&self.parent_slot(*item))
                }),
            );
            slots.clear();
            for item in left {
                if self.is_dir(item) {
                    slots.insert(self.slot(item));
                }
                self.remove(item);
            }
        }
    }

    /// Troca um item de nome ou de pasta, com tudo o que há nele. `None` se o destino estiver dentro do próprio item, e nada muda.
    pub fn rename(
        &mut self,
        item: u32,
        folder: u32,
        name: &[u8],
        fact: Fact,
        now: u32,
    ) -> Option<u32> {
        let is_dir = self.is_dir(item);
        if is_dir && self.is_inside(folder, item) {
            return None;
        }
        let since = match self.recent_at(item) {
            Some(r) => r.born,
            None => self.revived.get(&item).copied().unwrap_or(0),
        };
        let size = self.data(item).0;
        let new = match Self::as_recent(item).filter(|_| is_dir) {
            // Uma pasta que já está entre os recentes continua no mesmo lugar, porque quem está nela aponta para ele.
            Some(at) => {
                self.grow(self.parent(item), -(size as i64));
                self.version += 1;
                self.fences += 1;
                let born = self.version;
                let r = &mut self.recent[at];
                let old = std::mem::replace(&mut r.record, code(name));
                (r.parent, r.name, r.born) = (folder, name.into(), born);
                self.by_record.remove(&(0, old, at as u32));
                self.by_record.insert((0, code(name), at as u32));
                self.grow(folder, size as i64);
                self.renamed.remove(&item);
                item
            }
            None => {
                let number = self.first_number(item).filter(|_| is_dir);
                self.remove(item);
                let new = self.add(folder, name, fact, now);
                if let Some(number) = number {
                    let at = new & !super::RECENT;
                    self.moved.insert(number as u32, at);
                    self.was.insert(at, number as u32);
                    self.grow(new, size as i64);
                }
                new
            }
        };
        let seen = Data {
            seen: now,
            size: self.data(new).0,
            ..fact.data()
        };
        if is_dir {
            self.store(new, seen);
        }
        let before = Before {
            item,
            since,
            until: self.version,
        };
        self.renamed.insert(new, before);
        Some(new)
    }

    /// Quem está em cada pasta agora.
    pub fn children(&self) -> Children {
        let slots = self.view().folders + self.recent.len();
        let mut starts = vec![0u32; slots + 1];
        let root = self.root();
        let each = |see: &mut dyn FnMut(usize, u32)| {
            for item in self.all_items().filter(|item| *item != root) {
                see(self.parent_slot(item), item);
            }
        };
        each(&mut |slot, _| starts[slot + 1] += 1);
        for at in 0..slots {
            starts[at + 1] += starts[at];
        }
        let mut items = vec![0; starts[slots] as usize];
        each(&mut |slot, item| {
            items[starts[slot] as usize] = item;
            starts[slot] += 1;
        });
        // Preencher andou cada começo até o começo do seguinte.
        starts.copy_within(0..slots, 1);
        starts[0] = 0;
        Children { starts, items }
    }

    /// Compara uma pasta do índice com o que foi lido dela no disco. O que não bater precisa ser consultado de novo, porque a leitura pode ser de antes de uma mudança que o índice já tem.
    pub fn compare(&self, folder: u32, known: &Children, read: &Listing) -> Differences {
        let v = self.view();
        let mut before: Vec<(Vec<u8>, u32)> = Vec::new();
        let slot = self.slot(folder);
        let own = known.of(slot).iter();
        let first = self.first_number(folder).filter(|number| *number != slot);
        let first = first.map_or(&[][..], |number| known.of(number)).iter();
        // Um lugar que ficou vago depois da tabela pode já ser de outro item.
        let is_here = |item: &&u32| self.is_alive(**item) && self.parent_slot(**item) == slot;
        for item in own.chain(first).filter(is_here) {
            let mut name = Vec::new();
            match self.recent_at(*item) {
                Some(r) => name.extend_from_slice(&r.name),
                None => v.read_name(*item as usize, &mut name),
            }
            before.push((name, *item));
        }
        before.sort_unstable();
        let mut is_read = vec![false; before.len()];
        let mut out = Differences::default();
        for item in read.items() {
            let at = before.binary_search_by(|(name, _)| name.as_slice().cmp(item.name));
            let old = match at {
                Ok(at) => {
                    is_read[at] = true;
                    Some(before[at].1)
                }
                // Chegou depois da tabela.
                Err(_) => self.child(folder, item.name),
            };
            let old = old.filter(|old| self.is_dir(*old) == item.is_dir);
            let is_same = old.is_some_and(|old| {
                let (was, is) = (self.facts(old), item.data());
                let size = if item.is_dir { was.size } else { is.size };
                // Ler um arquivo muda a data de acesso, e guardar isso de cada um encheria a memória. Ela é a de quando algo mais mudou.
                was == Data {
                    size,
                    accessed: was.accessed,
                    seen: was.seen,
                    ..is
                }
            });
            if !is_same {
                out.names.push(item.name.into());
            }
            if item.is_dir {
                out.folders.push(old);
            }
        }
        let gone = before
            .into_iter()
            .zip(is_read)
            .filter(|(_, is_read)| !is_read);
        out.names.extend(gone.map(|((name, _), _)| name.into()));
        out
    }
}
