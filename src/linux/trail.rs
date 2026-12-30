//! O caminho dos avisos do Linux até o catálogo.
//!
//! O sistema conta em que pasta e com que nome algo mudou, e a resposta chega atrasada: quando ela é lida, a pasta pode já ter outro nome ou nem existir. Por isso um aviso só diz para onde olhar, e o que vai para o catálogo é o que o disco responde na hora. Uma pasta que acabou de aparecer é lida inteira, porque o que foi posto nela antes disso não deu aviso nenhum.

#[cfg(test)]
pub(in crate::linux) mod tests;

use super::diary::{self, Diary};
use crate::build::{Builder, Data, Entry, Moment};
use crate::catalog::{Catalog, Children, Fact};
use crate::index::VolumeInfo;
use crate::listing::Listing;
use crate::slash::BYTE;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::time::Instant;

/// O nome com que o sistema fala da própria pasta.
const ITSELF: &[u8] = b".";
/// Quantas vezes procurar de novo uma pasta que muda de lugar enquanto se olha para ela.
const TRIES: usize = 4;

/// A pasta de um aviso, como o sistema a conhece. Ela continua a mesma depois de trocar de nome.
pub type Key = usize;

/// Um nome numa pasta.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub folder: Key,
    pub name: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// Algo mudou. Com `is_other`, quem está ali pode ser outro com o mesmo nome.
    Touched {
        spot: Spot,
        is_other: bool,
    },
    Renamed {
        from: Spot,
        to: Spot,
    },
}

/// O disco, como ele está agora.
pub trait Disk {
    /// Onde está a pasta de um aviso. `None` se ela não existe mais.
    fn path(&mut self, folder: Key) -> Option<Vec<u8>>;

    /// `None` se não há ninguém com este caminho. Um erro quer dizer que não deu para saber.
    fn stat(&mut self, path: &[u8]) -> io::Result<Option<Fact>>;

    /// Como está uma pasta e o que há nela, as duas coisas da mesma pasta mesmo que o nome passe para outra no meio. Uma que ficou de fora da busca não tem nada.
    fn list(&mut self, path: &[u8]) -> io::Result<(Fact, Listing)>;

    /// Uma pasta e os nomes que há nela, como estão escritos, se para o disco dela `foto` e `Foto` são o mesmo. `None` nos outros, em que [`Disk::stat`] já responde só por este nome.
    fn spelled(&mut self, path: &[u8]) -> io::Result<Option<(Fact, HashSet<Vec<u8>>)>>;

    /// Se este caminho está dentro de um lugar que fica de fora da busca.
    fn is_left_out(&self, path: &[u8]) -> bool;
}

/// Uma pasta lida por quem percorre o disco. As pastas que há nela ganham números seguidos, a partir de `first`, e cada uma chega depois daquela em que está.
#[derive(Debug, PartialEq)]
pub struct Chunk {
    pub number: u32,
    pub first: u32,
    pub path: Vec<u8>,
    /// `None` se não deu para ler.
    pub read: Option<(Fact, Listing)>,
}

impl Chunk {
    fn folders(&self) -> usize {
        let items = self.read.iter().flat_map(|read| read.1.items());
        items.filter(|item| item.is_dir).count()
    }
}

/// Onde está a pasta de um aviso.
enum Place {
    /// Não existe mais.
    Gone,
    /// O disco diz que ela está onde o catálogo tem outra, ou não tem nenhuma. Outro aviso vai explicar isso.
    Elsewhere,
    Here(Vec<u8>, u32),
}

/// O caminho como o sistema o entende. No catálogo o da raiz é vazio.
fn whole(path: Vec<u8>) -> Vec<u8> {
    if path.is_empty() { vec![BYTE] } else { path }
}

/// Uma leitura do disco sendo comparada com o índice.
struct Audit {
    known: Children,
    /// O número que cada pasta tem na leitura → qual é a do catálogo.
    places: Vec<Option<u32>>,
}

/// As pastas novas que ainda não foram lidas, na ordem em que chegaram.
#[derive(Default)]
struct Todo {
    stack: Vec<u32>,
    all: HashSet<u32>,
    /// As que já estavam no disco, e só agora entraram no catálogo. O que há nelas não é novidade.
    old: HashSet<u32>,
}

impl Todo {
    fn push(&mut self, folder: u32) {
        if self.all.insert(folder) {
            self.stack.push(folder);
        }
    }

    /// A próxima, e se ela já estava no disco.
    fn pop(&mut self) -> Option<(u32, bool)> {
        let folder = self.stack.pop()?;
        self.all.remove(&folder);
        Some((folder, self.old.remove(&folder)))
    }

    fn contains(&self, folder: u32) -> bool {
        self.all.contains(&folder)
    }

    /// Fica só com as `first` primeiras e com as outras que passarem.
    fn keep(&mut self, first: usize, is_kept: impl Fn(u32) -> bool) {
        for folder in self.stack.split_off(first) {
            if is_kept(folder) {
                self.stack.push(folder);
            } else {
                self.all.remove(&folder);
                self.old.remove(&folder);
            }
        }
    }
}

/// O que ainda falta fazer entre uma consulta e outra.
#[derive(Default)]
pub struct Trail {
    todo: Todo,
    audit: Option<Audit>,
    /// Pastas que não deu para ler ou comparar. Quase sempre é porque já trocaram de nome e o aviso disso ainda não chegou.
    doubtful: Vec<u32>,
    /// As que precisam ser comparadas com o disco, com tudo o que há nelas.
    wanted: Vec<u32>,
    /// O que mudou por último. Ele só fala de caminhos, e continua valendo quando a numeração muda.
    pub diary: Diary,
}

pub fn join(folder: &[u8], name: &[u8]) -> Vec<u8> {
    let mut path = folder.strip_suffix(&[BYTE]).unwrap_or(folder).to_vec();
    path.push(BYTE);
    path.extend_from_slice(name);
    path
}

/// Se um disco que não separa maiúsculas de minúsculas vê estes dois como o mesmo nome.
fn is_same(a: &[u8], b: &[u8]) -> bool {
    let lower = |raw| {
        let text = std::str::from_utf8(raw).ok()?;
        Some(text.chars().flat_map(char::to_lowercase))
    };
    let (a, b) = (lower(a), lower(b));
    a.zip(b).is_some_and(|(a, b)| a.eq(b))
}

/// Quem está com um nome numa pasta do disco.
struct Found {
    now: Option<Fact>,
    /// O disco respondeu por outro, que só difere nas maiúsculas. É dele que o aviso fala.
    twin: Option<(Vec<u8>, Fact)>,
}

/// O que dura só uma leva de avisos.
struct Batch<'a, D> {
    catalog: &'a mut Catalog,
    disk: &'a mut D,
    now: u32,
    /// Pastas lidas, ou que ainda vão ser, depois de a leva ter chegado. O que ela disser sobre elas já foi visto.
    fresh: HashSet<u32>,
    /// Pastas que saíram.
    gone: Vec<u32>,
    /// Aquelas em que alguém entrou ou saiu, o que muda a data delas.
    changed: HashSet<u32>,
    todo: &'a mut Todo,
    doubtful: &'a mut Vec<u32>,
    wanted: &'a mut Vec<u32>,
    /// Os nomes que há em cada pasta, só para os discos que não separam maiúsculas de minúsculas. Vale para a leva inteira: o que mudar depois da leitura ainda vai dar aviso.
    spelled: HashMap<u32, Option<HashSet<Vec<u8>>>>,
    is_auditing: bool,
    diary: &'a mut Diary,
    /// O que se achar agora mudou não se sabe quando, ou veio com um disco que acabou de ser montado. O catálogo precisa saber, e o diário não.
    is_quiet: bool,
}

impl<D: Disk> Batch<'_, D> {
    fn drop_out(&mut self, item: u32) {
        let gone = self.known(item, self.catalog.facts(item).created);
        if gone.is_dir {
            self.gone.push(item);
        }
        self.catalog.drop_out(item);
        if !self.is_quiet {
            self.diary.gone(gone, self.now);
        } else if gone.is_dir {
            self.diary.forget(&gone.path);
        }
    }

    /// Este item, como o diário fala dele.
    fn known(&self, item: u32, created: u32) -> diary::Item {
        diary::Item {
            path: self.catalog.path(item),
            is_dir: self.catalog.is_dir(item),
            created,
        }
    }

    fn add(&mut self, folder: u32, name: &[u8], fact: Fact) -> u32 {
        let item = self.catalog.add(folder, name, fact, self.now);
        if fact.is_dir {
            self.todo.push(item);
            self.fresh.insert(item);
            if self.is_quiet {
                self.todo.old.insert(item);
            }
        }
        if !self.is_quiet {
            let born = self.known(item, fact.data.created);
            if !self.diary.born(born, self.now) && fact.is_dir {
                self.todo.old.insert(item);
            }
        }
        item
    }

    /// Deixa um nome como o disco diz que ele está. Devolve quem ficou com ele.
    fn settle(
        &mut self,
        folder: u32,
        name: &[u8],
        now: Option<Fact>,
        is_other: bool,
    ) -> Option<u32> {
        let old = self.catalog.child(folder, name);
        let Some(fact) = now else {
            let old = old?;
            self.changed.insert(folder);
            self.drop_out(old);
            return None;
        };
        if let Some(old) = old {
            // Um arquivo que ocupou o nome de outro só muda de tamanho e data. Numa pasta, o que havia dentro da outra não está nesta.
            let is_it = self.catalog.is_dir(old) == fact.is_dir
                && (!fact.is_dir
                    || self.is_it(old, fact) && (!is_other || self.fresh.contains(&old)));
            if is_it {
                self.catalog.update(old, fact, self.now);
                return Some(old);
            }
            self.drop_out(old);
        }
        self.changed.insert(folder);
        Some(self.add(folder, name, fact))
    }

    /// Se quem está no disco é este item. A data de criação vai junto com ele: se não é a mesma, quem está lá agora é outro.
    fn is_same_item(&self, item: u32, fact: Fact) -> bool {
        fact.is_dir == self.catalog.is_dir(item)
            && self.catalog.facts(item).created == fact.data.created
    }

    /// Se a pasta que está no disco é a mesma do catálogo. A data em que ela foi criada vai junto quando ela troca de nome, e duas que trocam de lugar entre si no mesmo instante em que nasceram são raras o bastante.
    fn is_it(&self, item: u32, fact: Fact) -> bool {
        self.is_same_item(item, fact) || fact.is_dir && item == self.catalog.root()
    }

    /// Como o disco está neste caminho. Para a busca, o que ficou de fora não existe.
    fn look(&mut self, path: &[u8]) -> io::Result<Option<Fact>> {
        if self.disk.is_left_out(path) {
            Ok(None)
        } else {
            self.disk.stat(path)
        }
    }

    /// Como os nomes desta pasta estão escritos. `None` se o disco responde só pelo nome exato, ou se não deu para ler. `there` é um nome que o disco acabou de dizer que existe: se não está na lista guardada, ela é de antes dele.
    fn names(
        &mut self,
        folder: u32,
        path: &[u8],
        there: Option<&[u8]>,
    ) -> Option<&HashSet<Vec<u8>>> {
        let is_good = self.spelled.get(&folder).is_some_and(|names| {
            let (Some(names), Some(there)) = (names, there) else {
                return true;
            };
            names.contains(there)
        });
        if !is_good {
            let names = match self.disk.spelled(path) {
                Ok(None) => None,
                Ok(Some((own, names))) if self.is_it(folder, own) => Some(names),
                // Ela saiu do lugar no meio, e a resposta é sobre outra.
                _ => {
                    self.spelled.remove(&folder);
                    self.doubtful.push(folder);
                    return None;
                }
            };
            self.spelled.insert(folder, names);
        }
        self.spelled[&folder].as_ref()
    }

    /// Procura um nome no disco, escrito exatamente assim. Num pendrive a pergunta por `Foto` também é respondida por `foto`, e acreditar nela deixaria os dois no catálogo.
    fn find(&mut self, folder: u32, path: &[u8], name: &[u8]) -> io::Result<Found> {
        let now = self.look(&join(path, name))?;
        let names = self.names(folder, path, now.map(|_| name));
        let Some(names) = names.filter(|names| !names.contains(name)) else {
            return Ok(Found { now, twin: None });
        };
        let twin = now.and_then(|fact| {
            let twin = names.iter().find(|other| is_same(other, name))?;
            Some((twin.clone(), fact))
        });
        Ok(Found { now: None, twin })
    }

    /// Tira quem só difere deste nome nas maiúsculas e já não está no disco. Quem apagou `foto` pode ter digitado `FOTO`, e é esse o nome que vem no aviso.
    fn drop_alike(&mut self, folder: u32, name: &[u8]) {
        let Some(Some(names)) = self.spelled.get(&folder) else {
            return;
        };
        let mut all = self.catalog.alike(folder, name);
        all.retain(|(_, other)| other != name && is_same(other, name) && !names.contains(other));
        for (item, _) in all {
            self.changed.insert(folder);
            self.drop_out(item);
        }
    }

    /// O caminho com os nomes como estão no disco, até a primeira pasta que o catálogo não tem. O sistema guarda o de uma pasta como a primeira pessoa o digitou.
    fn proper(&mut self, path: &[u8]) -> Vec<u8> {
        if self.catalog.folder_of(path).is_some() {
            return path.to_vec();
        }
        let mut folder = Some(self.catalog.root());
        let mut here = Vec::new();
        for name in path.split(|b| *b == BYTE).filter(|p| !p.is_empty()) {
            let mut name = name.to_vec();
            if let Some(above) = folder
                && self.catalog.folder_named(above, &name).is_none()
                && let Some(names) = self.names(above, &whole(here.clone()), Some(&name))
                && !names.contains(&name)
                && let Some(twin) = names.iter().find(|other| is_same(other, &name))
            {
                name.clone_from(twin);
            }
            folder = folder.and_then(|above| self.catalog.folder_named(above, &name));
            here.push(BYTE);
            here.extend_from_slice(&name);
        }
        whole(here)
    }

    /// Acerta no catálogo a primeira pasta deste caminho que faltar nele, que for outra ou que não existir mais. O resto vem com a leitura dela. Com `is_other`, a do fim do caminho é outra mesmo que pareça a mesma.
    fn bring(&mut self, path: &[u8], is_other: bool) -> io::Result<()> {
        let path = self.proper(path);
        let mut folder = self.catalog.root();
        let mut here = Vec::new();
        for name in path.split(|b| *b == BYTE).filter(|p| !p.is_empty()) {
            if self.fresh.contains(&folder) {
                return Ok(());
            }
            let now = self.find(folder, &whole(here.clone()), name)?.now;
            here.push(BYTE);
            here.extend_from_slice(name);
            let is_other = is_other && here.len() == path.len();
            let known = self.catalog.folder_named(folder, name);
            let known = known.filter(|known| now.is_some_and(|now| self.is_it(*known, now)));
            match known.filter(|_| !is_other) {
                Some(known) => folder = known,
                None => {
                    self.settle(folder, name, now, is_other);
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn locate(&mut self, folder: Key) -> io::Result<Place> {
        let Some(path) = self.disk.path(folder) else {
            return Ok(Place::Gone);
        };
        let proper = self.proper(&path);
        let Some(known) = self.catalog.folder_of(&proper) else {
            return Ok(Place::Elsewhere);
        };
        let fact = self.disk.stat(&path)?;
        Ok(match fact.filter(|fact| self.is_it(known, *fact)) {
            Some(_) => Place::Here(path, known),
            None => Place::Elsewhere,
        })
    }

    /// Olha um nome no disco e acerta o catálogo. Devolve `false` se a pasta não está no catálogo onde o disco diz que ela está.
    fn touch(&mut self, spot: &Spot, is_other: bool) -> io::Result<bool> {
        for _ in 0..TRIES {
            let (path, folder) = match self.locate(spot.folder)? {
                // Quem apagou a pasta deu um aviso sobre ela também.
                Place::Gone => return Ok(true),
                Place::Elsewhere => return Ok(false),
                Place::Here(path, folder) => (path, folder),
            };
            if self.fresh.contains(&folder) {
                return Ok(true);
            }
            if spot.name == ITSELF {
                self.changed.insert(folder);
                return Ok(true);
            }
            let place = join(&path, &spot.name);
            if self.disk.is_left_out(&place) {
                return Ok(true);
            }
            let found = match self.catalog.child(folder, &spot.name) {
                Some(old) if !is_other => {
                    let now = self.disk.stat(&place)?;
                    // Quem só cresceu continua com o mesmo nome, e não é preciso ler a pasta para saber.
                    if now.is_some_and(|now| self.is_same_item(old, now)) {
                        Found { now, twin: None }
                    } else {
                        self.find(folder, &path, &spot.name)?
                    }
                }
                _ => self.find(folder, &path, &spot.name)?,
            };
            // A pasta pode ter trocado de nome depois de o caminho ter sido lido, e aí a resposta é sobre outra.
            if self.disk.path(spot.folder).as_ref() != Some(&path) {
                continue;
            }
            self.settle(folder, &spot.name, found.now, is_other);
            self.drop_alike(folder, &spot.name);
            if let Some((twin, fact)) = found.twin {
                self.settle(folder, &twin, Some(fact), is_other);
            }
            if is_other {
                // Quem entrou e já saiu também mudou a data dela.
                self.changed.insert(folder);
            }
            return Ok(true);
        }
        Ok(false)
    }

    /// Passa um item para o nome novo sem reler o que há nele. `None` se o disco já não está como o aviso diz.
    fn carry(&mut self, from: &Spot, to: &Spot) -> io::Result<Option<bool>> {
        let places = (self.locate(from.folder)?, self.locate(to.folder)?);
        let ((from_path, from_folder), (to_path, to_folder)) = match places {
            (Place::Here(a, b), Place::Here(c, d)) => ((a, b), (c, d)),
            (Place::Gone, _) | (_, Place::Gone) => return Ok(None),
            _ => return Ok(Some(false)),
        };
        let Some(item) = self.catalog.child(from_folder, &from.name) else {
            return Ok(None);
        };
        let place = join(&to_path, &to.name);
        let is_free = self.catalog.child(to_folder, &to.name).is_none();
        if !is_free || self.fresh.contains(&to_folder) || self.disk.is_left_out(&place) {
            return Ok(None);
        }
        let old = self.find(from_folder, &from_path, &from.name)?.now;
        let new = self.find(to_folder, &to_path, &to.name)?.now;
        let (None, Some(fact)) = (old, new) else {
            return Ok(None);
        };
        if !self.is_same_item(item, fact) {
            return Ok(None);
        }
        let before = self.catalog.path(item);
        let renamed = self
            .catalog
            .rename(item, to_folder, &to.name, fact, self.now);
        let Some(new) = renamed else {
            return Ok(None);
        };
        let after = self.catalog.path(new);
        self.diary.moved(&before, &after, fact.is_dir, self.now);
        self.changed.extend([from_folder, to_folder]);
        if self.changed.remove(&item) {
            self.changed.insert(new);
        }
        if fact.is_dir {
            if self.fresh.remove(&item) {
                self.fresh.insert(new);
            }
            if let Some(names) = self.spelled.remove(&item) {
                self.spelled.insert(new, names);
            }
            if self.is_auditing {
                // A leitura pode ter passado antes por um lado e depois pelo outro, sem ver a pasta em nenhum.
                self.wanted.push(new);
            }
            // O que faltava saber para achar as pastas em dúvida pode ter sido isto.
            self.wanted.append(self.doubtful);
            for folder in self.wanted.iter_mut().filter(|folder| **folder == item) {
                *folder = new;
            }
        }
        Ok(Some(true))
    }

    /// Devolve `false` se a pasta de algum dos lados ainda não está onde o disco diz.
    fn follow(&mut self, note: &Note) -> io::Result<bool> {
        match note {
            Note::Touched { spot, is_other } => self.touch(spot, *is_other),
            Note::Renamed { from, to } => match self.carry(from, to)? {
                Some(is_done) => Ok(is_done),
                None => {
                    self.diary.start_pair();
                    let is_done = self.touch_both(from, to);
                    let there = self.diary.is_half().then(|| self.place(to)).flatten();
                    let moved = self.diary.end_pair(there, self.now);
                    let moved = moved.and_then(|path| self.catalog.folder_of(&path));
                    if let Some(folder) = moved.filter(|folder| self.todo.contains(*folder)) {
                        self.todo.old.insert(folder);
                    }
                    is_done
                }
            },
        }
    }

    fn touch_both(&mut self, from: &Spot, to: &Spot) -> io::Result<bool> {
        let is_done = self.touch(from, true)?;
        self.diary.turn_pair();
        Ok(self.touch(to, true)? && is_done)
    }

    /// Quem está neste lugar, com o nome escrito como no catálogo, se houver alguém e ele não ficar de fora.
    fn place(&mut self, spot: &Spot) -> Option<diary::Item> {
        let path = self.disk.path(spot.folder)?;
        let proper = self.proper(&path);
        let folder = self.catalog.folder_of(&proper)?;
        let found = self.find(folder, &path, &spot.name).ok()?;
        let (name, fact) = match (found.now, found.twin) {
            (Some(fact), _) => (spot.name.clone(), fact),
            (None, twin) => twin?,
        };
        Some(diary::Item {
            path: join(&self.catalog.path(folder), &name),
            is_dir: fact.is_dir,
            created: fact.data.created,
        })
    }

    fn follow_late(&mut self, note: &Note) -> io::Result<()> {
        let spots = match note {
            Note::Touched { spot, is_other } => vec![(spot, *is_other)],
            Note::Renamed { from, to } => vec![(from, true), (to, true)],
        };
        for (spot, is_other) in spots {
            if !self.touch(spot, is_other)?
                && let Some(path) = self.disk.path(spot.folder)
            {
                self.bring(&path, false)?;
            }
        }
        Ok(())
    }

    /// Compara uma pasta lida com a do índice. `places` recebe quem é cada pasta que há nela.
    fn check(
        mut self,
        folder: Option<u32>,
        known: &Children,
        chunk: &Chunk,
        places: &mut [Option<u32>],
    ) -> io::Result<()> {
        let Some(folder) = folder.filter(|folder| self.catalog.is_here(*folder)) else {
            return Ok(());
        };
        if self.todo.contains(folder) {
            // Os avisos sobre ela estão sendo deixados de lado, e esta leitura pode ser mais antiga do que eles.
            return Ok(());
        }
        let read = chunk.read.as_ref();
        let Some((fact, read)) = read.filter(|read| self.is_it(folder, read.0)) else {
            self.doubtful.push(folder);
            return Ok(());
        };
        if self.catalog.moment(folder, Moment::Modified) != fact.data.modified {
            self.changed.insert(folder);
        }
        // Aqui se chega quando algum aviso pode ter se perdido, e o dela pode ter sido um deles.
        self.catalog.doubt_fence(folder);
        let found = self.catalog.compare(folder, known, read);
        places.copy_from_slice(&found.folders);
        if found.names.is_empty() {
            return self.end();
        }
        // A leitura pode ser de antes de uma mudança que o catálogo já tem.
        let path = whole(self.catalog.path(folder));
        let mut now = Vec::with_capacity(found.names.len());
        for name in &found.names {
            now.push(self.find(folder, &path, name).map(|found| found.now));
        }
        let here = self.disk.stat(&path)?;
        if !here.is_some_and(|here| self.is_it(folder, here)) {
            self.doubtful.push(folder);
            return Ok(());
        }
        // Um arquivo que não deu para olhar não segura os outros.
        let mut result = Ok(());
        for (name, now) in found.names.iter().zip(now) {
            match now {
                Ok(now) => _ = self.settle(folder, name, now, false),
                Err(e) => result = Err(e),
            }
        }
        let folders = read.items().filter(|item| item.is_dir);
        for (place, item) in places.iter_mut().zip(folders) {
            if !place.is_some_and(|place| self.catalog.is_here(place)) {
                *place = self.catalog.folder_named(folder, item.name);
            }
        }
        self.end().and(result)
    }

    /// O que só vale a pena fazer uma vez para a leva inteira.
    fn end(mut self) -> io::Result<()> {
        if !self.gone.is_empty() {
            self.catalog.sweep(&self.gone);
        }
        for folder in std::mem::take(&mut self.changed) {
            if !self.catalog.is_here(folder) {
                continue;
            }
            let path = whole(self.catalog.path(folder));
            let now = self.disk.stat(&path).ok().flatten();
            match now.filter(|now| self.is_it(folder, *now)) {
                Some(now) => self.catalog.update(folder, now, self.now),
                None => self.doubtful.push(folder),
            }
        }
        Ok(())
    }
}

/// Um índice novo com tudo o que foi lido a partir da raiz. Devolve as pastas que ficaram vazias por não terem sido lidas.
pub fn build(
    chunks: impl IntoIterator<Item = Chunk>,
    info: VolumeInfo,
    index: &Path,
) -> io::Result<Vec<Vec<u8>>> {
    let entry = |parent: u32, fact: Fact| Entry {
        parent,
        is_dir: fact.is_dir,
        data: Data {
            size: if fact.is_dir { 0 } else { fact.data.size },
            ..fact.data
        },
        volume: 0,
        record: 0,
    };
    let mut builder = Builder::default();
    let mut unread = Vec::new();
    // Em que posição está cada pasta e quando ela foi criada.
    let mut places: Vec<Option<(u32, u32)>> = Vec::new();
    for chunk in chunks {
        if let (0, Some((root, _))) = (chunk.number, &chunk.read) {
            builder.push(b"", entry(0, *root));
            places.push(Some((0, root.data.created)));
        }
        let place = places.get(chunk.number as usize).copied().flatten();
        let Some((folder, created)) = place else {
            continue;
        };
        // Entre a leitura da pasta de cima e a desta, o nome pode ter passado para outra.
        let read = chunk.read.filter(|read| read.0.data.created == created);
        let Some((_, read)) = read else {
            unread.push(chunk.path);
            continue;
        };
        let mut next = chunk.first as usize;
        for item in read.items() {
            let at = builder.push(item.name, entry(folder, item.into()));
            if item.is_dir {
                places.resize(places.len().max(next + 1), None);
                places[next] = Some((at, item.data.created));
                next += 1;
            }
        }
    }
    if places.is_empty() {
        return Err(io::Error::other("could not read the root folder"));
    }
    builder.volume(VolumeInfo { root: 0, ..info });
    builder.finish(index)?;
    Ok(unread)
}

/// Acima disso vale mais comparar o disco inteiro de uma vez.
const MANY: usize = 16;

impl Trail {
    fn batch<'a, D: Disk>(
        &'a mut self,
        catalog: &'a mut Catalog,
        disk: &'a mut D,
        now: u32,
    ) -> Batch<'a, D> {
        Batch {
            catalog,
            disk,
            now,
            fresh: HashSet::new(),
            gone: Vec::new(),
            changed: HashSet::new(),
            todo: &mut self.todo,
            diary: &mut self.diary,
            is_quiet: false,
            doubtful: &mut self.doubtful,
            wanted: &mut self.wanted,
            is_auditing: self.audit.is_some(),
            spelled: HashMap::new(),
        }
    }

    /// Alguém pediu uma comparação que ainda não começou.
    pub fn is_waiting(&self) -> bool {
        !self.wanted.is_empty()
    }

    /// Ainda há pastas novas para ler.
    pub fn is_behind(&self) -> bool {
        !self.todo.stack.is_empty()
    }

    /// Aplica uma leva de avisos, na ordem em que o sistema os deu.
    pub fn take<D: Disk>(
        &mut self,
        catalog: &mut Catalog,
        disk: &mut D,
        notes: &[Note],
        now: u32,
    ) -> io::Result<()> {
        let waiting = self.todo.all.clone();
        let mut batch = self.batch(catalog, disk, now);
        batch.fresh = waiting;
        let mut result = Ok(());
        // Um disco com defeito não pode segurar os avisos dos outros.
        let mut keep = |it: io::Result<()>| {
            if result.is_ok() {
                result = it;
            }
        };
        // A pasta que ainda não está onde o disco diz pode ter trocado de nome num aviso mais adiante.
        let mut late = Vec::new();
        for note in notes {
            match batch.follow(note) {
                Ok(true) => {}
                Ok(false) => late.push(note),
                Err(e) => keep(Err(e)),
            }
        }
        for note in late {
            keep(batch.follow_late(note));
        }
        keep(batch.end());
        result
    }

    /// Um disco foi montado nesta pasta, ou saiu dela. O que havia no catálogo dali para baixo não serve mais.
    pub fn visit<D: Disk>(
        &mut self,
        catalog: &mut Catalog,
        disk: &mut D,
        path: &[u8],
        now: u32,
    ) -> io::Result<()> {
        let waiting = self.todo.all.clone();
        if path == [BYTE] {
            self.diary = Diary::default();
        }
        self.diary.forget(path);
        let mut batch = self.batch(catalog, disk, now);
        batch.fresh = waiting;
        batch.is_quiet = true;
        let result = batch.bring(path, true);
        batch.end().and(result)
    }

    /// Lê as pastas novas até acabarem ou chegar a hora de parar.
    pub fn read_new<D: Disk>(
        &mut self,
        catalog: &mut Catalog,
        disk: &mut D,
        until: Instant,
        now: u32,
    ) {
        while let Some((folder, is_old)) = self.todo.pop() {
            if !catalog.is_here(folder) {
                continue;
            }
            let read = disk.list(&whole(catalog.path(folder)));
            let mut batch = self.batch(catalog, disk, now);
            batch.is_quiet = is_old;
            let Some((_, read)) = read.ok().filter(|read| batch.is_it(folder, read.0)) else {
                batch.doubtful.push(folder);
                continue;
            };
            for item in read.items() {
                batch.settle(folder, item.name, Some(item.into()), false);
            }
            // Os avisos sobre uma pasta que esperava a vez foram deixados de lado, e a data dela pode ser outra.
            batch.changed = HashSet::from([folder]);
            _ = batch.end();
            if Instant::now() >= until {
                break;
            }
        }
    }

    /// Pede que uma pasta do catálogo seja comparada com o disco, com tudo o que há nela. `false` se ela não estiver no catálogo.
    pub fn want(&mut self, catalog: &Catalog, path: &[u8]) -> bool {
        let folder = catalog.folder_of(path);
        self.wanted.extend(folder);
        folder.is_some()
    }

    /// Começa a próxima comparação que foi pedida, se não houver outra em andamento. Devolve de onde o disco precisa ser lido.
    pub fn start_audit<D: Disk>(
        &mut self,
        catalog: &mut Catalog,
        disk: &mut D,
        now: u32,
    ) -> Option<Vec<u8>> {
        if self.audit.is_some() {
            return None;
        }
        self.wanted.retain(|folder| catalog.is_here(*folder));
        let folder = self.wanted.pop()?;
        self.wanted.retain(|other| *other != folder);
        let mut batch = self.batch(catalog, disk, now);
        // As outras são comparadas com a pasta em que estão.
        batch.changed.insert(folder);
        _ = batch.end();
        self.audit = Some(Audit {
            known: catalog.children(),
            places: vec![Some(folder)],
        });
        Some(whole(catalog.path(folder)))
    }

    pub fn is_auditing(&self) -> bool {
        self.audit.is_some()
    }

    /// Acabou a leitura.
    pub fn end_audit(&mut self) {
        self.audit = None;
    }

    /// Estas pastas do índice estão nele sem o que há dentro delas.
    pub fn doubt(&mut self, catalog: &Catalog, paths: &[Vec<u8>]) {
        let folders = paths.iter().filter_map(|path| catalog.folder_of(path));
        self.doubtful.extend(folders);
    }

    /// Larga tudo o que estava pela metade.
    pub fn forget(&mut self) {
        *self = Self {
            diary: std::mem::take(&mut self.diary),
            ..Self::default()
        };
    }

    /// Larga tudo porque a numeração do catálogo vai mudar. Devolve o que depois disso precisa ser pedido de novo em [`Trail::want`].
    pub fn leave(&mut self, catalog: &Catalog) -> Vec<Vec<u8>> {
        let mut left = std::mem::take(self);
        self.diary = std::mem::take(&mut left.diary);
        let audited = left.audit.and_then(|audit| audit.places[0]);
        let mut all = left.todo.stack;
        all.extend(left.doubtful.into_iter().chain(left.wanted).chain(audited));
        all.retain(|folder| catalog.is_here(*folder));
        let paths = all.into_iter().map(|folder| whole(catalog.path(folder)));
        let mut paths: Vec<Vec<u8>> = paths.collect();
        paths.sort_unstable();
        paths.dedup();
        if paths.len() > MANY {
            return vec![vec![BYTE]];
        }
        paths
    }

    /// Compara mais uma pasta lida com a do índice.
    pub fn check<D: Disk>(
        &mut self,
        catalog: &mut Catalog,
        disk: &mut D,
        chunk: &Chunk,
        now: u32,
    ) -> io::Result<()> {
        let Some(mut audit) = self.audit.take() else {
            return Ok(());
        };
        let folder = audit.places.get(chunk.number as usize).copied().flatten();
        let all = chunk.first as usize..chunk.first as usize + chunk.folders();
        if audit.places.len() < all.end {
            audit.places.resize(all.end, None);
        }
        let places = &mut audit.places[all];
        let waiting = self.todo.stack.len();
        let mut batch = self.batch(catalog, disk, now);
        batch.is_auditing = true;
        batch.is_quiet = true;
        let result = batch.check(folder, &audit.known, chunk, places);
        // Quem percorre o disco também passa pelas pastas que entraram agora. As que já esperavam a vez continuam esperando: ele pode ter passado por elas antes dos avisos que foram deixados de lado.
        let places: HashSet<u32> = places.iter().flatten().copied().collect();
        self.todo.keep(waiting, |item| !places.contains(&item));
        self.audit = Some(audit);
        result
    }
}
