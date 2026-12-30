//! O índice em uso: a parte pronta, mapeada do disco, mais o que mudou depois dela.
//!
//! O arquivo de índice nunca é alterado. Item apagado ganha uma marca, tamanho e data novos ficam numa tabela à parte e item novo entra numa lista pequena. De vez em quando [`Catalog::merge`] grava tudo num índice novo e a lista volta a ficar vazia.
//!
//! Uma mudança do diário nunca é aplicada pelo que ela diz, e sim consultando como o arquivo está agora. Isso dispensa simular renomeações e hard links passo a passo, e repetir uma mudança não faz mal. Se a consulta enxergar um estado mais novo que a mudança, as próximas linhas do diário acertam o que faltar.

mod fences;
mod named;

pub use self::named::{Children, Fact};
use crate::attributes::{KEPT, SHUT};
use crate::build::{Builder, Data, Entry, Moment, NONE, hash};
use crate::fold::folded;
use crate::index::{Index, View, VolumeInfo};
use crate::journal::{Change, ENTRY_CHANGE};
use crate::listing::{self, Listing};
use crate::mft::{ROOT, Record, is_internal};
use crate::slash::{self, SLASH};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Uma referência com este bit aponta para a lista de itens recentes; sem ele, para o arquivo de índice.
const RECENT: u32 = 1 << 31;

/// Como um arquivo está no disco neste momento.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub sequence: u16,
    pub is_dir: bool,
    pub data: Data,
    /// Registro da pasta e nome. Hard links têm mais de um.
    pub links: Vec<(u32, Vec<u8>)>,
}

impl State {
    /// Junta o registro principal com os que o continuam.
    pub fn read(main: &Record, others: &[Vec<u8>]) -> Self {
        let mut out = Self {
            sequence: main.sequence,
            is_dir: main.is_dir,
            data: main.data(),
            links: Vec::new(),
        };
        out.add_links(main);
        for other in others.iter().filter_map(|raw| Record::parse(raw)) {
            out.data.size = other.size.unwrap_or(out.data.size);
            out.add_links(&other);
        }
        out
    }

    fn add_links(&mut self, record: &Record) {
        for link in &record.links {
            let mut name = Vec::new();
            crate::fold::utf16le_into(link.name, &mut name);
            self.links.push((link.parent as u32, name));
        }
    }

    fn has(&self, parent: u32, name: &[u8]) -> bool {
        self.links.iter().any(|(p, n)| *p == parent && n == name)
    }
}

pub(crate) struct Recent {
    pub name: Box<[u8]>,
    parent: u32,
    data: Data,
    record: u32,
    volume: u8,
    pub is_dir: bool,
    pub alive: bool,
    /// A versão do catálogo em que o item chegou aqui ou trocou de nome. O lugar de um arquivo apagado é reaproveitado, e só isto diz que quem está nele agora é outro.
    born: u64,
}

/// Os dados novos de um item do arquivo de índice. A data de criação quase nunca muda e fica à parte, para isto pesar menos.
#[derive(Clone, Copy)]
struct Changed {
    size: u64,
    modified: u32,
    accessed: u32,
    seen: u32,
    attributes: u32,
}

/// Quem um item era antes de trocar de nome ou de pasta. `item` só foi este arquivo da versão `since` até a `until`: antes e depois, a mesma referência pode ter sido de outro.
struct Before {
    item: u32,
    since: u64,
    until: u64,
}

/// Registro e sequência de um arquivo → o item que ele era e desde quando.
type Leaving = HashMap<(u32, u16), (u32, u64)>;

pub struct Catalog {
    index: Index,
    volumes: Vec<VolumeInfo>,
    pub(crate) removed: Vec<u64>,
    /// Itens do arquivo de índice cujo tamanho e data atuais estão em `changed`.
    touched: Vec<u64>,
    changed: HashMap<u32, Changed>,
    /// A data de criação dos que trocaram de uma para outra. Também estão em `changed`.
    reborn: HashMap<u32, u32>,
    /// Número da pasta no arquivo de índice → posição dela entre os recentes.
    moved: HashMap<u32, u32>,
    /// O contrário de `moved`, só nos discos em que as mudanças chegam pelo nome.
    was: HashMap<u32, u32>,
    pub(crate) recent: Vec<Recent>,
    free: Vec<u32>,
    by_record: BTreeSet<(u8, u32, u32)>,
    renamed: HashMap<u32, Before>,
    /// Itens do arquivo de índice que voltaram depois de apagados, e quando. Quem voltou pode ser outro arquivo com o mesmo nome.
    revived: HashMap<u32, u64>,
    /// Número da pasta no arquivo de índice → quando ela foi apagada do disco pela última vez. O registro dela pode já ser de outra pasta.
    buried: HashMap<u32, u64>,
    /// Registros que ainda não têm onde ficar: a pasta deles não chegou, ou ainda está dentro deles.
    waiting: BTreeMap<(u8, u32), u32>,
    version: u64,
    /// Muda quando uma pasta entra, sai, troca de lugar ou passa a ser aberta a outras pessoas.
    fences: u64,
}

/// Um nome do disco e um escrito por alguém. O do disco pode nem ser um texto válido, e aí não é igual a nenhum.
fn is_same_name(raw: &[u8], name: &str) -> bool {
    let lower = |text: &str| {
        text.chars()
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    raw == name.as_bytes() || std::str::from_utf8(raw).is_ok_and(|raw| lower(raw) == lower(name))
}

fn bit(words: &[u64], i: u32) -> bool {
    words[i as usize >> 6] >> (i & 63) & 1 == 1
}

impl Catalog {
    pub fn open(path: &Path) -> io::Result<Self> {
        let index = Index::open(path)?;
        let words = index.view().items / 64 + 1;
        Ok(Self {
            volumes: index.view().volumes.to_vec(),
            index,
            removed: vec![0; words],
            touched: vec![0; words],
            changed: HashMap::new(),
            reborn: HashMap::new(),
            moved: HashMap::new(),
            was: HashMap::new(),
            recent: Vec::new(),
            free: Vec::new(),
            by_record: BTreeSet::new(),
            renamed: HashMap::new(),
            revived: HashMap::new(),
            buried: HashMap::new(),
            waiting: BTreeMap::new(),
            version: 0,
            fences: 0,
        })
    }

    pub fn view(&self) -> View<'_> {
        self.index.view()
    }

    pub fn volumes(&self) -> &[VolumeInfo] {
        &self.volumes
    }

    /// Mudanças acumuladas em memória. Quando fica grande, vale chamar [`Catalog::merge`].
    pub fn pending(&self) -> usize {
        self.recent.len() + self.changed.len() + self.moved.len()
    }

    /// Tira da busca as pastas com registro daqui em diante. O caminho de quem está dentro delas continua o mesmo.
    pub fn hide(&mut self, from: u32) {
        let v = self.index.view();
        for (at, record) in v.record.iter().enumerate() {
            if *record >= from {
                let item = v.folder_item(v.record_folder.get(at) as usize);
                self.removed[item >> 6] |= 1 << (item & 63);
            }
        }
        self.version += 1;
    }

    /// Muda sempre que algo na lista muda. Igual ao de antes, uma busca já feita continua valendo.
    pub fn version(&self) -> u64 {
        self.version
    }

    fn recent_at(&self, item: u32) -> Option<&Recent> {
        (item & RECENT != 0).then(|| &self.recent[(item & !RECENT) as usize])
    }

    pub(crate) fn recent_ref(at: usize) -> u32 {
        at as u32 | RECENT
    }

    pub(crate) fn as_recent(item: u32) -> Option<usize> {
        (item & RECENT != 0).then_some((item & !RECENT) as usize)
    }

    fn is_alive(&self, item: u32) -> bool {
        self.recent_at(item)
            .map_or_else(|| !bit(&self.removed, item), |r| r.alive)
    }

    /// Se a referência tirada de uma lista feita em `version` ainda é do mesmo item.
    pub fn is_same(&self, item: u32, version: u64) -> bool {
        self.is_alive(item)
            && match self.recent_at(item) {
                Some(r) => r.born <= version,
                // Quem voltou com o mesmo nome na mesma pasta ocupa o lugar do que saiu, como quando um editor salva. Numa pasta que só herdou o registro da outra, não.
                None => !(self.came_back(item, version) && self.is_in_heir(item, version)),
            }
    }

    /// Se a pasta em que este item do arquivo de índice estava foi apagada do disco depois de `version`.
    fn is_in_heir(&self, item: u32, version: u64) -> bool {
        let folder = self.view().parent.get(item as usize) as u32;
        self.buried.get(&folder).is_some_and(|at| *at > version)
    }

    /// Se o item sumiu e voltou depois de `version`. Quem voltou pode ser outro arquivo com o mesmo nome.
    pub(crate) fn came_back(&self, item: u32, version: u64) -> bool {
        self.revived.get(&item).is_some_and(|at| *at > version)
    }

    /// Os itens que uma lista feita em `version` conhece por outra referência, porque trocaram de nome ou de pasta depois dela: a de antes e a de agora. Se outro arquivo já ocupou o nome antigo, é ele que vale para [`Catalog::is_same`], e o par não aparece aqui.
    pub(crate) fn renamed_since(&self, version: u64) -> impl Iterator<Item = (u32, u32)> {
        self.renamed
            .iter()
            .filter(move |(_, b)| b.since <= version && version < b.until)
            .filter(move |(_, b)| !self.is_same(b.item, version))
            .map(|(now, b)| (b.item, *now))
    }

    /// Posição do item numa numeração única: primeiro os do arquivo de índice, depois os recentes.
    pub(crate) fn number(&self, item: u32) -> usize {
        Self::as_recent(item).map_or(item as usize, |at| self.view().items + at)
    }

    /// Quantos números [`Catalog::number`] pode dar.
    pub(crate) fn numbers(&self) -> usize {
        self.view().items + self.recent.len()
    }

    pub fn is_dir(&self, item: u32) -> bool {
        self.recent_at(item)
            .map_or_else(|| self.view().folder.get(item as usize), |r| r.is_dir)
    }

    pub fn read_name(&self, item: u32, buf: &mut Vec<u8>) {
        match self.recent_at(item) {
            Some(r) => {
                buf.clear();
                buf.extend_from_slice(&r.name);
            }
            None => self.view().read_name(item as usize, buf),
        }
    }

    /// Tamanho em bytes e data de modificação em segundos desde 1970.
    pub fn data(&self, item: u32) -> (u64, u32) {
        if let Some(r) = self.recent_at(item) {
            return (r.data.size, r.data.modified);
        }
        if bit(&self.touched, item) {
            let changed = &self.changed[&item];
            return (changed.size, changed.modified);
        }
        let v = self.view();
        (
            v.size.get(item as usize),
            v.modified.get(item as usize) as u32,
        )
    }

    pub fn size(&self, item: u32) -> u64 {
        if item & RECENT != 0 || bit(&self.touched, item) {
            self.data(item).0
        } else {
            self.view().size.get(item as usize)
        }
    }

    /// Tudo o que se sabe do item além do nome e do lugar.
    pub fn facts(&self, item: u32) -> Data {
        if let Some(r) = self.recent_at(item) {
            return r.data;
        }
        let v = self.view();
        if !bit(&self.touched, item) {
            return v.data(item as usize);
        }
        let new = self.changed[&item];
        let created = self.reborn.get(&item).copied();
        Data {
            size: new.size,
            modified: new.modified,
            created: created.unwrap_or_else(|| v.created.get(item as usize) as u32),
            accessed: new.accessed,
            seen: new.seen,
            attributes: new.attributes,
        }
    }

    pub fn moment(&self, item: u32, moment: Moment) -> u32 {
        if item & RECENT != 0 || bit(&self.touched, item) {
            self.facts(item).at(moment)
        } else {
            self.view().moment(item as usize, moment)
        }
    }

    /// Só os que uma pessoa pode ver.
    pub fn attributes(&self, item: u32) -> u32 {
        self.marks_of(item) & KEPT
    }

    /// Os atributos com as anotações que são só do índice.
    fn marks_of(&self, item: u32) -> u32 {
        if item & RECENT != 0 || bit(&self.touched, item) {
            self.facts(item).attributes
        } else {
            self.view().attributes(item as usize)
        }
    }

    fn store(&mut self, item: u32, data: Data) {
        let before = self.facts(item);
        if before == data {
            return;
        }
        self.version += 1;
        self.fences += ((before.attributes ^ data.attributes) & SHUT != 0) as u64;
        if item & RECENT != 0 {
            self.recent[(item & !RECENT) as usize].data = data;
            return;
        }
        // Quem voltou a ser como está no índice não precisa pesar aqui.
        if self.view().data(item as usize) == data {
            self.touched[item as usize >> 6] &= !(1 << (item & 63));
            self.changed.remove(&item);
            self.reborn.remove(&item);
            return;
        }
        self.touched[item as usize >> 6] |= 1 << (item & 63);
        let new = Changed {
            size: data.size,
            modified: data.modified,
            accessed: data.accessed,
            seen: data.seen,
            attributes: data.attributes,
        };
        self.changed.insert(item, new);
        if self.view().created.get(item as usize) as u32 == data.created {
            self.reborn.remove(&item);
        } else {
            self.reborn.insert(item, data.created);
        }
    }

    /// O que o disco diz de uma pasta, com o tamanho que já se sabia dela.
    fn store_folder(&mut self, folder: u32, data: Data) {
        let size = self.data(folder).0;
        self.store(folder, Data { size, ..data });
    }

    /// Posição de uma pasta numa numeração única: primeiro as do arquivo de índice, depois os recentes.
    pub(crate) fn slot(&self, folder: u32) -> usize {
        let v = self.view();
        if folder & RECENT != 0 {
            return v.folders + (folder & !RECENT) as usize;
        }
        self.settle(v.folder.rank(folder as usize))
    }

    fn settle(&self, number: usize) -> usize {
        if self.moved.is_empty() {
            return number;
        }
        self.moved
            .get(&(number as u32))
            .map_or(number, |at| self.view().folders + *at as usize)
    }

    /// Pasta em que o item está, na numeração de [`Catalog::slot`]. A raiz está em si mesma.
    pub(crate) fn parent_slot(&self, item: u32) -> usize {
        match self.recent_at(item) {
            Some(r) => self.slot(r.parent),
            None => self.settle(self.view().parent.get(item as usize) as usize),
        }
    }

    pub(crate) fn slot_ref(&self, slot: usize) -> u32 {
        let v = self.view();
        match slot.checked_sub(v.folders) {
            Some(at) => Self::recent_ref(at),
            None => v.folder_item(slot) as u32,
        }
    }

    pub fn parent(&self, item: u32) -> u32 {
        self.slot_ref(self.parent_slot(item))
    }

    /// Caminho completo, como `C:\Pasta\arquivo.txt` ou `/pasta/arquivo.txt`. O da raiz do Linux fica vazio.
    pub fn path(&self, mut item: u32) -> Vec<u8> {
        let mut parts = Vec::new();
        loop {
            let mut name = Vec::new();
            self.read_name(item, &mut name);
            parts.push(name);
            let up = self.parent(item);
            if up == item {
                break;
            }
            item = up;
        }
        parts.reverse();
        parts.join(&slash::BYTE)
    }

    /// As pastas que estão nestes caminhos, na numeração de [`Catalog::slot`]. Como no Windows, maiúsculas não importam e acentos sim. O que não existir é pulado.
    pub(crate) fn folders_at(&self, paths: &[String]) -> Vec<usize> {
        if paths.is_empty() {
            return Vec::new();
        }
        let recent = self.recent.iter().enumerate();
        let recent: Vec<usize> = recent
            .filter(|(_, r)| r.alive && r.is_dir)
            .map(|(at, _)| at)
            .collect();
        let find = |path: &String| {
            let mut parts = listing::parts(path.trim_end_matches(SLASH));
            let disk = parts.next().unwrap_or_default();
            let names: Vec<&str> = parts.collect();
            let down = |root: usize| {
                let mut names = names.iter();
                names.try_fold(root, |up, name| self.folder_in(up, name, &recent))
            };
            self.roots_named(disk).filter_map(down).collect::<Vec<_>>()
        };
        paths.iter().flat_map(find).collect()
    }

    /// Duas pastas do mesmo servidor são dois volumes, e a raiz dos dois tem o nome dele.
    fn roots_named(&self, disk: &str) -> impl Iterator<Item = usize> {
        let v = self.view();
        let roots = v.volumes.iter().map(|r| r.root as usize);
        roots.filter(move |root| {
            let mut name = Vec::new();
            v.read_name(v.folder_item(*root), &mut name);
            is_same_name(&name, disk)
        })
    }

    /// A pasta com este nome dentro da `up`. `recent` são as que não estão no arquivo de índice.
    fn folder_in(&self, up: usize, name: &str, recent: &[usize]) -> Option<usize> {
        let v = self.view();
        let among_recent = |is_it: &dyn Fn(&[u8]) -> bool| {
            let at = recent.iter().find(|at| {
                let r = &self.recent[**at];
                is_it(&r.name) && self.slot(r.parent) == up
            })?;
            Some(v.folders + at)
        };
        let indexed = |id: usize| {
            let item = v.items_named(id).find(|item| {
                let (at, item) = (*item, *item as u32);
                v.folder.get(at)
                    && self.is_alive(item)
                    && self.parent_slot(item) == up
                    && v.folder.rank(at) != up
            })?;
            Some(v.folder.rank(item))
        };
        // Numa pasta usada pelo Linux podem estar duas que só diferem nas maiúsculas, e aí vale a que foi escrita igual.
        let exact = among_recent(&|raw| raw == name.as_bytes())
            .or_else(|| v.names.find(name.as_bytes()).and_then(indexed));
        if exact.is_some() {
            return exact;
        }
        let is_alike = |raw: &[u8]| is_same_name(raw, name);
        among_recent(&is_alike).or_else(|| {
            // As grafias de um nome são vizinhas na tabela, dos dois lados desta.
            let (here, fold) = (v.names.upper(name.as_bytes()), folded(name.as_bytes()));
            let read = |id: usize| {
                let mut raw = Vec::new();
                v.names.read(id, &mut raw);
                (id, raw)
            };
            let is_near = |(_, raw): &(usize, Vec<u8>)| folded(raw) == fold;
            let before = (0..here).rev().map(read).take_while(is_near);
            let after = (here..v.names.len).map(read).take_while(is_near);
            let mut near = before.chain(after).filter(|(_, raw)| is_alike(raw));
            near.find_map(|(id, _)| indexed(id))
        })
    }
    /// Percorre os nomes do arquivo de índice em ordem, com os itens que têm cada um.
    pub(crate) fn each_raw_name(
        &self,
        blocks: Range<usize>,
        mut f: impl FnMut(usize, &[u8], Range<usize>),
    ) {
        let v = self.view();
        if blocks.is_empty() {
            return;
        }
        let mut buf = Vec::new();
        let mut start = v.name_start.select(blocks.start * crate::names::BLOCK);
        for block in blocks {
            v.names.each_in_block(block, &mut buf, |_, shared, name| {
                let end = v.name_start.next_one(start + 1, v.items);
                f(shared, name, start..end);
                start = end;
                true
            });
        }
    }

    fn recents(&self, volume: u8, record: u32) -> Vec<u32> {
        self.by_record
            .range((volume, record, 0)..=(volume, record, u32::MAX))
            .map(|r| r.2 | RECENT)
            .collect()
    }

    fn folder(&self, volume: u8, record: u32) -> Option<u32> {
        if let Some(item) = self
            .recents(volume, record)
            .into_iter()
            .find(|r| self.is_dir(*r))
        {
            return Some(item);
        }
        let v = self.view();
        let item = v.folder_item(v.folder_by_record(volume as usize, record)?) as u32;
        self.is_alive(item).then_some(item)
    }

    /// O caminho da pasta que tem este registro agora.
    pub fn folder_path(&self, volume: u8, record: u32) -> Option<Vec<u8>> {
        self.folder(volume, record).map(|folder| self.path(folder))
    }

    /// Se a pasta é a deste registro, mesmo que já esteja marcada como apagada.
    fn is_record(&self, folder: u32, volume: u8, record: u32) -> bool {
        if let Some(r) = self.recent_at(folder) {
            return (r.volume, r.record) == (volume, record);
        }
        let v = self.view();
        let indexed = v.folder_by_record(volume as usize, record);
        indexed.is_some_and(|f| v.folder_item(f) as u32 == folder)
    }

    /// Arquivo com este nome no arquivo de índice, mesmo que já esteja marcado como apagado.
    ///
    /// A pasta é procurada pelo registro, viva ou não: ela pode ter sido apagada antes de as linhas sobre os arquivos dela serem lidas.
    fn indexed_file(&self, volume: u8, folder: u32, name: &[u8]) -> Option<u32> {
        let v = self.view();
        let item = v.child(v.folder_by_record(volume as usize, folder)?, name)?;
        (!v.folder.get(item)).then_some(item as u32)
    }

    /// Soma `delta` no tamanho da pasta e de todas acima dela. Pasta apagada segura a conta: o tamanho dela não está nas de cima.
    fn grow(&mut self, mut folder: u32, delta: i64) {
        if delta == 0 {
            return;
        }
        loop {
            let mut data = self.facts(folder);
            data.size = data.size.saturating_add_signed(delta);
            self.store(folder, data);
            let up = self.parent(folder);
            if up == folder || !self.is_alive(folder) {
                return;
            }
            folder = up;
        }
    }

    fn remove(&mut self, item: u32) {
        if !self.is_alive(item) {
            return;
        }
        self.version += 1;
        self.fences += self.is_dir(item) as u64;
        self.renamed.remove(&item);
        self.grow(self.parent(item), -(self.data(item).0 as i64));
        if item & RECENT == 0 {
            self.removed[item as usize >> 6] |= 1 << (item & 63);
            return;
        }
        let at = item & !RECENT;
        let r = &mut self.recent[at as usize];
        r.alive = false;
        r.name = Box::default();
        self.by_record.remove(&(r.volume, r.record, at));
        // O lugar de uma pasta não é reaproveitado, porque algum item atrasado ainda pode apontar para ela.
        if !r.is_dir {
            self.free.push(at);
        }
    }

    /// Devolve `false` se o item não estava apagado.
    fn revive(&mut self, item: u32) -> bool {
        if self.is_alive(item) {
            return false;
        }
        self.version += 1;
        self.fences += self.is_dir(item) as u64;
        self.revived.insert(item, self.version);
        self.removed[item as usize >> 6] &= !(1 << (item & 63));
        self.grow(self.parent(item), self.data(item).0 as i64);
        true
    }

    /// O item que ainda está com o nome da linha do diário, quando o arquivo já não o tem mais, e desde quando ele é este arquivo.
    fn leaving(&self, volume: u8, c: &Change, s: &State) -> Option<(u32, u64)> {
        if s.has(c.parent, &c.name) {
            return None;
        }
        let has_old_name = |item: &u32| {
            let mut name = Vec::new();
            self.read_name(*item, &mut name);
            name == c.name && self.is_record(self.parent(*item), volume, c.parent)
        };
        let item = if s.is_dir {
            self.folder(volume, c.record).filter(has_old_name)
        } else {
            let indexed = self.indexed_file(volume, c.parent, &c.name);
            let mut recents = self.recents(volume, c.record).into_iter();
            indexed
                .filter(|i| self.is_alive(*i))
                .or_else(|| recents.find(has_old_name))
        }?;
        let since = self
            .recent_at(item)
            .map_or_else(|| self.revived.get(&item).copied().unwrap_or(0), |r| r.born);
        Some((item, since))
    }

    fn insert(&mut self, mut new: Recent) -> u32 {
        self.version += 1;
        self.fences += new.is_dir as u64;
        new.born = self.version;
        let (parent, size) = (new.parent, new.data.size as i64);
        let key = (new.volume, new.record);
        let at = match self.free.pop() {
            Some(at) => {
                self.recent[at as usize] = new;
                at
            }
            None => {
                self.recent.push(new);
                self.recent.len() as u32 - 1
            }
        };
        self.by_record.insert((key.0, key.1, at));
        self.grow(parent, size);
        at | RECENT
    }

    /// Aplica um bloco de mudanças. `state` diz como um registro está agora, ou `None` se estiver livre.
    pub fn apply(
        &mut self,
        volume: u8,
        changes: &[Change],
        mut state: impl FnMut(u32) -> io::Result<Option<State>>,
    ) -> io::Result<()> {
        // Gravar um arquivo gera várias linhas iguais. Só a última conta, porque todas levam ao mesmo estado.
        let mut last = HashMap::new();
        for (i, c) in changes.iter().enumerate() {
            last.insert((c.record, c.sequence, c.parent, &c.name), i);
        }
        let mut leaving = HashMap::new();
        for (i, c) in changes.iter().enumerate() {
            let repeated = last[&(c.record, c.sequence, c.parent, &c.name)] != i;
            if repeated || is_internal(c.record as u64) {
                continue;
            }
            match state(c.record)?.filter(|s| s.sequence == c.sequence) {
                Some(mut s) => {
                    s.data.seen = c.time;
                    let old = self.leaving(volume, c, &s);
                    if let Some(old) = old {
                        leaving.insert((c.record, c.sequence), old);
                    }
                    // Arquivo do índice não guarda o registro, então só esta linha sabe que o nome antigo era dele.
                    if let Some((item, _)) = old
                        && !s.is_dir
                        && Self::as_recent(item).is_none()
                    {
                        self.remove(item);
                    }
                    self.sync(volume, c.record, &s, &mut leaving);
                }
                None => self.forget(volume, c),
            }
        }
        // O estado lido pode estar à frente do que já foi aplicado, e aí a pasta de destino ainda não existe aqui. Cada item colocado pode abrir lugar para outro.
        loop {
            let before = self.waiting.len();
            let all = self.waiting.clone();
            for ((_, record), seen) in all.range((volume, 0)..=(volume, u32::MAX)) {
                match state(*record)? {
                    Some(mut s) => {
                        s.data.seen = *seen;
                        self.sync(volume, *record, &s, &mut leaving);
                    }
                    None => _ = self.waiting.remove(&(volume, *record)),
                }
            }
            if self.waiting.len() == before {
                break;
            }
        }
        // Criar, renomear ou apagar muda a data da pasta, e o diário não traz linha nenhuma sobre ela.
        let entries = changes.iter().filter(|c| c.reason & ENTRY_CHANGE != 0);
        for parent in entries.map(|c| c.parent).collect::<BTreeSet<_>>() {
            if let Some(folder) = self.folder(volume, parent)
                && let Some(s) = state(parent)?
            {
                // Não foi ela que mudou, e sim o que há nela.
                let seen = self.moment(folder, Moment::Seen);
                self.store_folder(folder, Data { seen, ..s.data });
            }
        }
        Ok(())
    }

    /// Deixa o registro como ele está no disco. `leaving` tem os itens que perderam o nome neste bloco e ainda não apareceram com outro, por registro e sequência: a pasta para onde um deles foi pode só chegar algumas linhas depois.
    fn sync(&mut self, volume: u8, record: u32, s: &State, leaving: &mut Leaving) {
        let mut new = Vec::new();
        let placed = if s.is_dir {
            self.sync_folder(volume, record, s, &mut new)
        } else {
            self.sync_file(volume, record, s, &mut new)
        };
        for item in &new {
            self.renamed.remove(item);
        }
        // Saiu um nome e entrou um só: é o mesmo arquivo com outro nome.
        if let [new] = new[..]
            && let Some((item, since)) = leaving.remove(&(record, s.sequence))
        {
            let until = self.version;
            self.renamed.insert(new, Before { item, since, until });
        }
        if placed {
            self.waiting.remove(&(volume, record));
        } else {
            self.waiting.insert((volume, record), s.data.seen);
        }
    }

    fn forget(&mut self, volume: u8, c: &Change) {
        self.waiting.remove(&(volume, c.record));
        for item in self.recents(volume, c.record) {
            self.remove(item);
        }
        let v = self.view();
        let folder = c
            .is_dir
            .then(|| v.folder_by_record(volume as usize, c.record))
            .flatten();
        let item = if c.is_dir {
            folder.map(|f| v.folder_item(f) as u32)
        } else {
            self.indexed_file(volume, c.parent, &c.name)
        };
        if let Some(item) = item {
            self.remove(item);
        }
        if let Some(folder) = folder {
            self.buried.insert(folder as u32, self.version);
        }
    }

    /// Devolve `false` se algum dos nomes ficou sem lugar.
    fn sync_file(&mut self, volume: u8, record: u32, s: &State, new: &mut Vec<u32>) -> bool {
        let mut known = Vec::new();
        for item in self.recents(volume, record) {
            if self.is_dir(item) {
                self.remove(item);
            } else {
                known.push(item);
            }
        }
        let mut placed = true;
        let mut kept = Vec::new();
        for (parent, name) in &s.links {
            let Some(folder) = self.folder(volume, *parent) else {
                placed = false;
                continue;
            };
            let item = self.indexed_file(volume, *parent, name).or_else(|| {
                known.iter().copied().find(|i| {
                    self.parent(*i) == folder && *self.recent[(i & !RECENT) as usize].name == **name
                })
            });
            match item {
                Some(item) => {
                    if self.revive(item) {
                        new.push(item);
                    }
                    let delta = s.data.size as i64 - self.data(item).0 as i64;
                    self.store(item, s.data);
                    self.grow(folder, delta);
                    kept.push(item);
                }
                None => {
                    let item = self.insert(Recent {
                        name: name.as_slice().into(),
                        parent: folder,
                        data: s.data,
                        record,
                        volume,
                        is_dir: false,
                        alive: true,
                        born: 0,
                    });
                    new.push(item);
                }
            }
        }
        for item in known.into_iter().filter(|i| !kept.contains(i)) {
            self.remove(item);
        }
        placed
    }

    /// Devolve `false` se a pasta ficou sem lugar.
    fn sync_folder(&mut self, volume: u8, record: u32, s: &State, new: &mut Vec<u32>) -> bool {
        let v = self.view();
        let indexed = v.folder_by_record(volume as usize, record);
        // Uma pasta nova pode ter o registro de outra já apagada. Ela ocupa o mesmo lugar, para herdar também o que ainda falta tirar de lá.
        let place = indexed.map(|f| self.slot_ref(self.settle(f)));
        if record as u64 == ROOT {
            if let Some(root) = place {
                self.store_folder(root, s.data);
            }
            return true;
        }
        let Some((parent, name)) = s.links.first() else {
            return true;
        };
        let recents = self.recents(volume, record);
        for item in recents
            .iter()
            .filter(|i| !self.is_dir(**i))
            .copied()
            .collect::<Vec<_>>()
        {
            self.remove(item);
        }
        let current = recents.into_iter().find(|i| self.is_dir(*i)).or(place);
        let Some(parent) = self.folder(volume, *parent) else {
            // Quase sempre é uma pasta apagada com alguém ainda usando, que o NTFS guarda numa área interna. Se for só o destino que ainda não chegou, ela volta logo; mas uma pasta que só existe entre os recentes não reencontraria o que tem dentro.
            let is_needed = indexed.is_none()
                && current.is_some_and(|f| self.recent.iter().any(|r| r.alive && r.parent == f));
            if let Some(item) = current.filter(|_| !is_needed) {
                self.remove(item);
            }
            return false;
        };
        if let Some(item) = current {
            let mut old = Vec::new();
            self.read_name(item, &mut old);
            if self.parent(item) == parent && old == *name {
                if self.revive(item) {
                    new.push(item);
                }
                self.store_folder(item, s.data);
                return true;
            }
            if self.is_inside(parent, item) {
                return false;
            }
        }
        let size = current.map_or(0, |item| self.data(item).0);
        let data = Data { size, ..s.data };
        match current {
            Some(item) if item & RECENT != 0 => {
                if self.is_alive(item) {
                    self.grow(self.parent(item), -(size as i64));
                }
                let r = &mut self.recent[(item & !RECENT) as usize];
                r.parent = parent;
                r.name = name.as_slice().into();
                r.data = data;
                r.alive = true;
                self.version += 1;
                r.born = self.version;
                self.by_record.insert((volume, record, item & !RECENT));
                self.grow(parent, size as i64);
                new.push(item);
            }
            _ => {
                if let Some(item) = current {
                    self.remove(item);
                }
                let item = self.insert(Recent {
                    name: name.as_slice().into(),
                    parent,
                    data,
                    record,
                    volume,
                    is_dir: true,
                    alive: true,
                    born: 0,
                });
                if let Some(folder) = indexed {
                    self.moved.insert(folder as u32, item & !RECENT);
                }
                new.push(item);
            }
        }
        true
    }

    fn is_inside(&self, mut folder: u32, of: u32) -> bool {
        loop {
            if folder == of {
                return true;
            }
            let up = self.parent(folder);
            if up == folder {
                return false;
            }
            folder = up;
        }
    }

    /// Referências de todos os itens vivos: primeiro os do arquivo de índice, em ordem de nome.
    fn all_items(&self) -> impl Iterator<Item = u32> {
        let recents = (0..self.recent.len()).map(Self::recent_ref);
        (0..self.view().items as u32)
            .chain(recents)
            .filter(|i| self.is_alive(*i))
    }

    /// Grava um índice novo com as mudanças incorporadas e passa a usá-lo.
    pub fn merge(self, path: &Path) -> io::Result<Self> {
        let all: Vec<usize> = (0..self.volumes.len()).collect();
        self.join(&all, None, path)
    }

    /// O mesmo, só com os volumes `kept` deste catálogo e, depois deles, os de `more`. É assim que um disco entra ou sai sem que os outros precisem ser lidos de novo.
    pub fn join(self, kept: &[usize], more: Option<&Catalog>, path: &Path) -> io::Result<Self> {
        let count = kept.len() + more.map_or(0, |more| more.volumes.len());
        if count > u8::MAX as usize {
            return Err(io::Error::other("too many disks and folders"));
        }
        let mut builder = Builder::default();
        let numbers = self.pour(&mut builder, kept, 0);
        if let Some(more) = more {
            let all: Vec<usize> = (0..more.volumes.len()).collect();
            more.pour(&mut builder, &all, kept.len());
        }
        let next = path.with_extension("merge");
        builder.finish(&next)?;
        let waiting = self.waiting.iter();
        let waiting = waiting
            .filter_map(|((volume, record), seen)| {
                Some(((numbers[*volume as usize]?, *record), *seen))
            })
            .collect();
        // O Windows não troca um arquivo que ainda está mapeado.
        drop(self);
        std::fs::rename(&next, path)?;
        Ok(Self {
            waiting,
            ..Self::open(path)?
        })
    }

    /// Copia estes volumes para um índice em montagem, numerados a partir de `first`. Devolve o número novo de cada um.
    fn pour(&self, builder: &mut Builder, kept: &[usize], first: usize) -> Vec<Option<u8>> {
        let v = self.view();
        let mut numbers = vec![None; v.volumes.len()];
        for (at, volume) in kept.iter().enumerate() {
            numbers[*volume] = Some((first + at) as u8);
        }
        let mut records = vec![(0u8, 0u32); v.folders];
        for (volume, info) in v.volumes.iter().enumerate() {
            for at in info.first_record..info.first_record + info.records {
                records[v.record_folder.get(at as usize) as usize] =
                    (volume as u8, v.record[at as usize]);
            }
        }
        let is_all = numbers.iter().all(Option::is_some);
        let is_kept = |item: u32| {
            let up = || self.parent_slot(item);
            let volume = |slot: usize| match slot.checked_sub(v.folders) {
                Some(at) => self.recent[at].volume,
                None => records[slot].0,
            };
            self.is_alive(item) && (is_all || numbers[volume(up()) as usize].is_some())
        };
        let start = builder.len();
        let mut place = vec![NONE; v.folders + self.recent.len()];
        let mut number = 0;
        self.each_raw_name(0..v.names.blocks.len(), |_, name, items| {
            for item in items {
                let is_dir = v.folder.get(item);
                let (volume, record) = if is_dir { records[number] } else { (0, 0) };
                if is_kept(item as u32) {
                    let volume = numbers[volume as usize].unwrap_or(0);
                    let at = self.copy(builder, name, item as u32, volume, record);
                    if is_dir {
                        place[number] = at;
                    }
                }
                number += is_dir as usize;
            }
        });
        let recents = (0..self.recent.len()).map(|i| (i, Self::recent_ref(i)));
        for (i, item) in recents.filter(|(_, item)| is_kept(*item)) {
            let r = &self.recent[i];
            let volume = numbers[r.volume as usize].unwrap_or(0);
            place[v.folders + i] = self.copy(builder, &r.name, item, volume, r.record);
        }
        for (at, item) in self.all_items().filter(|item| is_kept(*item)).enumerate() {
            builder.set_parent((start + at) as u32, place[self.parent_slot(item)]);
        }
        for volume in kept {
            let info = self.volumes[*volume];
            builder.volume(VolumeInfo {
                root: place[info.root as usize],
                ..info
            });
        }
        numbers
    }

    /// Deixa o volume como ele está na lista, que traz tudo o que há nele. Serve para os que não têm diário.
    ///
    /// Aqui um arquivo que trocou de nome é um que sumiu e outro que apareceu: sem o registro da MFT não há como saber que é o mesmo. `now` fica como a data em que o Snout viu cada mudança, em segundos desde 1970.
    pub fn refresh(&mut self, volume: u8, listing: &Listing, now: u32) {
        let root = self.volumes[volume as usize].root;
        let mut known = self.inside(volume);
        let mut place: Vec<u32> = Vec::with_capacity(listing.len() as usize);
        for item in listing.items() {
            if place.is_empty() {
                let root = self.slot_ref(root as usize);
                let seen = self.moment(root, Moment::Seen);
                self.store_folder(root, Data { seen, ..item.data });
                place.push(root);
                continue;
            }
            let parent = place[item.parent as usize];
            let key = (self.slot(parent) as u32, hash(item.name));
            let old = known.get(&key).copied();
            let this = match old.filter(|old| self.is_dir(*old) == item.is_dir) {
                Some(old) => {
                    known.remove(&key);
                    self.renew(old, item.data(), now);
                    old
                }
                None => self.insert(Recent {
                    name: item.name.into(),
                    parent,
                    data: Data {
                        seen: now,
                        ..item.data()
                    },
                    record: 0,
                    volume,
                    is_dir: item.is_dir,
                    alive: true,
                    born: 0,
                }),
            };
            place.push(this);
        }
        for item in known.into_values() {
            self.remove(item);
        }
    }

    /// Põe em dia um item que continua com o mesmo nome no mesmo lugar.
    fn renew(&mut self, item: u32, mut data: Data, now: u32) {
        let before = self.facts(item);
        let mut is_new = (data.created, data.attributes) != (before.created, before.attributes);
        if self.is_dir(item) {
            // A data dela muda com o que entra e sai, e isso não é uma mudança dela.
            data.size = before.size;
        } else {
            is_new |= (data.size, data.modified) != (before.size, before.modified);
        }
        data.seen = if is_new { now } else { before.seen };
        self.doubt_fence(item);
        self.store(item, data);
        self.grow(self.parent(item), data.size as i64 - before.size as i64);
    }

    /// Tudo o que há num volume além da raiz, pela pasta e pelo nome. O nome inteiro não é guardado, porque um número de 64 bits já separa os que estão numa pasta.
    fn inside(&self, volume: u8) -> HashMap<(u32, u64), u32> {
        let v = self.view();
        let info = &v.volumes[volume as usize];
        let mut is_inside = vec![false; v.folders + self.recent.len()];
        for at in info.first_record..info.first_record + info.records {
            is_inside[v.record_folder.get(at as usize) as usize] = true;
        }
        for (i, r) in self.recent.iter().enumerate() {
            is_inside[v.folders + i] = r.alive && r.is_dir && r.volume == volume;
        }
        let mut out = HashMap::new();
        let root = v.folder_item(info.root as usize);
        self.each_raw_name(0..v.names.blocks.len(), |_, name, items| {
            let mut code = None;
            for item in items.filter(|item| *item != root) {
                let slot = self.parent_slot(item as u32);
                if is_inside[slot] && self.is_alive(item as u32) {
                    let code = *code.get_or_insert_with(|| hash(name));
                    out.insert((slot as u32, code), item as u32);
                }
            }
        });
        for (i, r) in self.recent.iter().enumerate() {
            if r.alive && r.volume == volume {
                let slot = self.slot(r.parent) as u32;
                out.insert((slot, hash(&r.name)), Self::recent_ref(i));
            }
        }
        out
    }
    fn copy(&self, builder: &mut Builder, name: &[u8], item: u32, volume: u8, record: u32) -> u32 {
        let mut data = self.facts(item);
        let is_dir = self.is_dir(item);
        if is_dir {
            data.size = 0;
        }
        let entry = Entry {
            parent: NONE,
            is_dir,
            data,
            volume,
            record,
        };
        builder.push(name, entry)
    }

    /// Traz as mudanças do volume até agora. Devolve `false` se o diário foi recriado ou já descartou parte do que faltava, caso em que só uma leitura completa resolve.
    #[cfg(windows)]
    pub fn follow(&mut self, volume: usize, disk: &crate::volume::Volume) -> io::Result<bool> {
        let journal = disk.journal()?;
        let info = self.volumes[volume];
        if info.journal != journal.id || info.next_usn < journal.first || info.serial != disk.serial
        {
            return Ok(false);
        }
        while self.volumes[volume].next_usn < journal.next {
            let from = self.volumes[volume].next_usn;
            let (next, changes) = disk.changes(journal.id, from, crate::journal::RELEVANT)?;
            self.apply(volume as u8, &changes, |record| disk.state(record))?;
            self.volumes[volume].next_usn = next;
            if next == from {
                break;
            }
        }
        Ok(true)
    }
}

/// Um índice à parte, só com o que acabou de chegar. Serve para ser somado ao outro, e o arquivo dele some junto.
pub struct Fresh {
    catalog: Option<Catalog>,
    path: PathBuf,
}

impl Fresh {
    pub fn open(path: PathBuf) -> io::Result<Self> {
        Ok(Self {
            catalog: Some(Catalog::open(&path)?),
            path,
        })
    }

    pub fn of(listing: &Listing, path: PathBuf, info: VolumeInfo) -> io::Result<Self> {
        listing.build(&path, info)?;
        Self::open(path)
    }

    pub fn catalog(&self) -> Option<&Catalog> {
        self.catalog.as_ref()
    }
}

impl Drop for Fresh {
    fn drop(&mut self) {
        // Nesta ordem, porque o Windows não apaga um arquivo mapeado.
        self.catalog = None;
        _ = std::fs::remove_file(&self.path);
    }
}
