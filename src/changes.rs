//! O que mudou por último no computador: o que foi criado, renomeado, movido, mandado para a Lixeira ou apagado.
//!
//! Nada disto fica guardado. O NTFS já anota tudo no diário dele, e o fim do diário só é lido quando alguém abre a lista. Assim ela não custa memória nem disco, e também mostra o que aconteceu com o serviço parado.
//!
//! O Linux não tem um diário desses. Lá quem anota é o serviço, enquanto está ligado, e o `linux::diary` guarda só o fim da história.
//!
//! Um arquivo apagado não tem mais permissões que digam quem podia vê-lo. Quem responde por ele é a pasta em que estava: só aparece o que aconteceu dentro de uma pasta que ainda existe e que a pessoa pode abrir.

use crate::catalog::Catalog;
use crate::fold::folded;
use crate::index::VolumeInfo;
use crate::journal::{CLOSE, Change, FILE_CREATE, FILE_DELETE, RENAME_NEW_NAME, RENAME_OLD_NAME};
use crate::slash;
use crate::text::Text;
use std::collections::HashMap;
use std::io;
use std::rc::Rc;

/// Os motivos que interessam aqui.
pub const REASONS: u32 = FILE_CREATE | FILE_DELETE | RENAME_OLD_NAME | RENAME_NEW_NAME;
/// Quem viveu menos que isto, em segundos, era um temporário de algum programa. Eles são tantos que esconderiam o resto.
pub const SHORT_LIFE: u32 = 60;
/// Muitos programas salvam gravando ao lado e trocando de lugar com o original. Quando o nome volta a existir dentro deste tempo, o arquivo foi só salvo.
pub const SAVE_GAP: u32 = 5;
/// De quantas pastas se pergunta, em cada lista, se a pessoa pode ver. Cada uma é aberta para isso.
const MAX_LOOKS: usize = 2000;
/// Quanto a lista pode pesar, em bytes.
const MAX_BYTES: usize = 8 << 20;
/// Uma pasta que não existe mais.
const LOST: u32 = u32::MAX;
const TRASH: &str = "$recycle.bin";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Created,
    Renamed,
    Moved,
    Trashed,
    Restored,
    Deleted,
}

impl Event {
    /// Cada um na posição do número que vai pelo canal.
    pub const ALL: [Self; 6] = [
        Self::Created,
        Self::Renamed,
        Self::Moved,
        Self::Trashed,
        Self::Restored,
        Self::Deleted,
    ];
}

/// Uma linha da lista.
#[derive(Clone, Debug, PartialEq)]
pub struct News {
    pub event: Event,
    pub is_dir: bool,
    /// Segundos desde 1970.
    pub time: u32,
    pub name: Vec<u8>,
    /// Onde o item está ou, se ele se foi, onde estava.
    pub folder: Vec<u8>,
    /// O nome e a pasta de antes, para quem trocou de um dos dois.
    pub before: Option<(Vec<u8>, Vec<u8>)>,
}

impl News {
    /// Quanto ela ocupa, em bytes.
    pub fn weight(&self) -> usize {
        let old = self
            .before
            .as_ref()
            .map_or(0, |old| old.0.len() + old.1.len());
        size_of::<Self>() + self.name.len() + self.folder.len() + old
    }

    /// Onde foi e, para quem mudou de nome ou de lugar, como era antes.
    pub fn place(&self, t: &Text) -> String {
        let shown = |folder: &[u8]| match folder {
            // No Linux a raiz não tem nome.
            [] => slash::SLASH.to_string(),
            folder => String::from_utf8_lossy(folder).into_owned(),
        };
        let now = shown(&self.folder);
        let fill = |line: &str, old: &str| {
            // Um pedaço de cada vez, porque um nome pode ter o `#`.
            let (before, after) = line.split_once('#').unwrap_or((line, ""));
            before.replace('*', old) + &now + &after.replace('*', old)
        };
        match &self.before {
            None => now,
            Some((name, _)) if self.event == Event::Renamed => {
                fill(t.latest_renamed, &String::from_utf8_lossy(name))
            }
            Some((name, folder)) if *name == self.name => fill(t.latest_moved, &shown(folder)),
            Some((name, folder)) => {
                let old = [&folder[..], &[slash::BYTE], name].concat();
                fill(t.latest_moved, &String::from_utf8_lossy(&old))
            }
        }
    }
}

/// O que se diz embaixo da lista: quantas são, já escrito em `count`, e o que se faz com elas. `is_full` quer dizer que há mais do que coube.
pub fn foot(t: &Text, many: usize, is_full: bool, count: &str) -> String {
    let line = match many {
        0 => return String::new(),
        1 => t.latest_one.to_owned(),
        _ if is_full => t.latest_most.replace('*', count),
        _ => t.latest_many.replace('*', count),
    };
    format!("{line} · {}", t.latest_keys)
}

type Place = (u32, Vec<u8>);

/// Uma mudança com as pastas ainda pelo registro delas.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub time: u32,
    is_dir: bool,
    from: Option<Place>,
    to: Option<Place>,
}

/// O que se sabe de um arquivo até agora.
#[derive(Default)]
struct Life {
    born: Option<u32>,
    /// Os motivos já anotados desde que ele foi aberto. O diário repete todos em cada linha até ele fechar.
    reasons: u32,
    place: Option<Place>,
    steps: Vec<usize>,
    /// Outro arquivo ficou no lugar dele, que era o original de algo salvo.
    is_replaced: bool,
}

/// Junta as linhas do diário, da mais antiga para a mais nova.
#[derive(Default)]
pub struct Tracker {
    steps: Vec<Option<Step>>,
    lives: HashMap<(u32, u16), Life>,
    /// Os lugares que ficaram vagos: quando, em que passo e quem estava lá.
    vacant: HashMap<Place, (u32, usize, (u32, u16))>,
    /// Até que passo o registro de uma pasta era dela. Depois de apagada, ele pode passar a ser de outra.
    ended: HashMap<u32, usize>,
}

impl Tracker {
    pub fn read(&mut self, changes: &[Change]) {
        changes.iter().for_each(|c| self.line(c));
    }

    fn line(&mut self, c: &Change) {
        let id = (c.record, c.sequence);
        let here: Place = (c.parent, c.name.clone());
        let life = self.lives.entry(id).or_default();
        let new = c.reason & !life.reasons;
        life.reasons = if c.reason & CLOSE != 0 { 0 } else { c.reason };
        let old = life.place.replace(here.clone());
        if new & FILE_CREATE != 0 {
            life.born = Some(c.time);
            self.arrive(c, id, None, here.clone());
        } else if c.reason & RENAME_NEW_NAME != 0
            && let Some(old) = old.filter(|old| *old != here)
        {
            self.arrive(c, id, Some(old), here.clone());
        }
        if new & FILE_DELETE != 0 {
            self.leave(c, id, here);
        }
    }

    /// Um arquivo aparece neste lugar, vindo de outro ou do nada.
    fn arrive(&mut self, c: &Change, id: (u32, u16), from: Option<Place>, to: Place) {
        let vacant = self.vacant.remove(&to);
        let vacant =
            vacant.filter(|(time, _, who)| c.time.saturating_sub(*time) <= SAVE_GAP && *who != id);
        let life = self.lives.entry(id).or_default();
        let is_young = life
            .born
            .is_some_and(|born| c.time.saturating_sub(born) <= SHORT_LIFE);
        if let Some((_, at, who)) = vacant.filter(|_| is_young) {
            // Daqui em diante ele é o original.
            life.born = None;
            for step in life.steps.drain(..).chain([at]) {
                self.steps[step] = None;
            }
            self.lives.entry(who).or_default().is_replaced = true;
            return;
        }
        life.steps.push(self.steps.len());
        if let Some(from) = &from {
            let left = (c.time, self.steps.len(), id);
            self.vacant.insert(from.clone(), left);
        }
        self.add(c, from, Some(to));
    }

    fn leave(&mut self, c: &Change, id: (u32, u16), from: Place) {
        if c.is_dir {
            self.ended.insert(c.record, self.steps.len());
        }
        let life = self.lives.remove(&id).unwrap_or_default();
        let is_young = life
            .born
            .is_some_and(|born| c.time.saturating_sub(born) <= SHORT_LIFE);
        if is_young {
            life.steps
                .into_iter()
                .for_each(|step| self.steps[step] = None);
        }
        if is_young || life.is_replaced {
            return;
        }
        let left = (c.time, self.steps.len(), id);
        self.vacant.insert(from.clone(), left);
        self.add(c, Some(from), None);
    }

    fn add(&mut self, c: &Change, from: Option<Place>, to: Option<Place>) {
        self.steps.push(Some(Step {
            time: c.time,
            is_dir: c.is_dir,
            from,
            to,
        }));
    }

    /// Os passos que valem, do mais antigo ao mais novo.
    pub fn done(self) -> Vec<Step> {
        let ended = self.ended;
        let all = self.steps.into_iter().enumerate();
        let check = |at: usize, place: Option<Place>| {
            place.map(|(folder, name)| {
                let is_lost = ended.get(&folder).is_some_and(|end| at < *end);
                (if is_lost { LOST } else { folder }, name)
            })
        };
        let step = |(at, step): (usize, Option<Step>)| {
            step.map(|step| Step {
                from: check(at, step.from),
                to: check(at, step.to),
                ..step
            })
        };
        all.filter_map(step).collect()
    }
}

/// O caminho de uma pasta, para quem pode abri-la.
#[derive(Clone)]
pub enum Folder {
    Seen(Rc<[u8]>),
    /// A Lixeira, que muda o nome de tudo o que entra nela.
    Trash,
    Unseen,
}

/// As pastas do Linux em que o sistema e os programas mexem o tempo todo sem ninguém pedir.
pub const SYSTEM: [&str; 7] = ["boot", "etc", "opt", "snap", "tmp", "usr", "var"];
/// O que se põe entre as pastas que ficam de fora da lista para deixar de fora também as escondidas do Linux, que são as que têm o nome começado por um ponto.
pub const HIDDEN: &str = ".";

/// Se este item, ou alguma pasta em que ele está, é dos escondidos.
fn is_hidden(path: &[u8]) -> bool {
    path.windows(2).any(|pair| pair == [slash::BYTE, b'.'])
}

/// Se quem mexe neste lugar costuma ser um programa.
pub fn is_busy(path: &[u8]) -> bool {
    let first = path.split(|b| *b == slash::BYTE).nth(1);
    is_hidden(path) || first.is_some_and(|first| SYSTEM.iter().any(|s| s.as_bytes() == first))
}

/// Se esta pasta é a Lixeira de algum disco, ou está nela.
pub fn is_trash(folder: &[u8]) -> bool {
    if slash::IS_UNIX {
        return is_in_unix_trash(folder);
    }
    let mut parts = folder.split(|b| *b == slash::BYTE).skip(1);
    parts
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case(TRASH.as_bytes()))
}

/// A de cada conta se chama `Trash`, e as dos outros discos ficam em `.Trash-1000` ou em `.Trash/1000`. Dentro delas os arquivos e os bilhetes têm cada um a sua pasta.
fn is_in_unix_trash(folder: &[u8]) -> bool {
    let parts: Vec<&[u8]> = folder.split(|b| *b == slash::BYTE).collect();
    parts.windows(2).any(|pair| {
        let is_part = pair[1] == b"files" || pair[1] == b"info";
        let is_own = pair[0] == b"Trash" || pair[0].starts_with(b".Trash-");
        is_part && is_own || pair[0] == b".Trash"
    })
}

impl Step {
    /// Os registros das pastas de que este passo fala.
    pub fn folders(&self) -> impl Iterator<Item = u32> {
        let places = [&self.from, &self.to].into_iter().flatten();
        places.map(|place| place.0).filter(|folder| *folder != LOST)
    }

    /// O que isto foi para quem só enxerga estas pastas. Uma metade escondida é como se não existisse: o que saiu para ela se foi, e o que veio dela acabou de aparecer.
    pub fn tell(&self, mut folder: impl FnMut(u32) -> Folder) -> Option<News> {
        let mut see = |place: &Option<Place>| match place {
            Some((record, name)) if *record != LOST => (folder(*record), name.clone()),
            _ => (Folder::Unseen, Vec::new()),
        };
        let (from, to) = (see(&self.from), see(&self.to));
        let news = |event, (path, name): (Rc<[u8]>, Vec<u8>), before| {
            Some(News {
                event,
                is_dir: self.is_dir,
                time: self.time,
                name,
                folder: path.to_vec(),
                before,
            })
        };
        match ((from.0, from.1), (to.0, to.1)) {
            ((Folder::Seen(old), old_name), (Folder::Seen(new), new_name)) => {
                let event = if old == new {
                    Event::Renamed
                } else {
                    Event::Moved
                };
                news(event, (new, new_name), Some((old_name, old.to_vec())))
            }
            ((Folder::Seen(old), name), (Folder::Trash, _)) => {
                news(Event::Trashed, (old, name), None)
            }
            ((Folder::Seen(old), name), (Folder::Unseen, _)) => {
                news(Event::Deleted, (old, name), None)
            }
            ((Folder::Trash, _), (Folder::Seen(new), name)) => {
                news(Event::Restored, (new, name), None)
            }
            ((Folder::Unseen, _), (Folder::Seen(new), name)) => {
                news(Event::Created, (new, name), None)
            }
            _ => None,
        }
    }
}

/// Uma pasta e o nome que havia nela.
type Spot = (Vec<u8>, Vec<u8>);

/// Tudo o que mudou por último, ainda sem saber quem quer ver.
pub struct Latest {
    /// Do mais antigo ao mais novo, cada um com o disco em que foi.
    steps: Vec<(u8, Step)>,
    folders: HashMap<(u8, u32), Folder>,
}

impl Latest {
    /// O mesmo a partir de caminhos, na ordem em que as mudanças chegaram: quando foi, se era uma pasta, de onde saiu e aonde chegou.
    pub fn gather(told: impl IntoIterator<Item = (u32, bool, Option<Spot>, Option<Spot>)>) -> Self {
        let mut numbers: HashMap<Vec<u8>, u32> = HashMap::new();
        let mut number = |(folder, name): Spot| {
            let next = numbers.len() as u32;
            (*numbers.entry(folder).or_insert(next), name)
        };
        let step = |(time, is_dir, from, to): (u32, bool, Option<Spot>, Option<Spot>)| Step {
            time,
            is_dir,
            from: from.map(&mut number),
            to: to.map(&mut number),
        };
        let steps = told.into_iter().map(step).map(|step| (0, step)).collect();
        let folder = |(path, number): (Vec<u8>, u32)| {
            let folder = if is_trash(&path) {
                Folder::Trash
            } else {
                Folder::Seen(path.into())
            };
            ((0, number), folder)
        };
        let folders = numbers.into_iter().map(folder).collect();
        Self { steps, folders }
    }

    /// Junta o fim do diário de cada disco, que `recent` entrega em pedaços.
    pub fn read(
        catalog: &Catalog,
        mut recent: impl FnMut(&VolumeInfo, &mut dyn FnMut(&[Change])) -> io::Result<()>,
    ) -> Self {
        let mut steps = Vec::new();
        for (volume, info) in catalog.volumes().iter().enumerate() {
            let mut tracker = Tracker::default();
            // Um disco que saiu nesta hora não impede de contar o que houve nos outros.
            if recent(info, &mut |part| tracker.read(part)).is_ok() {
                let done = tracker.done().into_iter();
                steps.extend(done.map(|step| (volume as u8, step)));
            }
        }
        steps.sort_by_key(|(_, step)| step.time);
        let find = |(volume, record)| match catalog.folder_path(volume, record) {
            None => Folder::Unseen,
            Some(path) if is_trash(&path) => Folder::Trash,
            Some(path) => Folder::Seen(path.into()),
        };
        let mut folders = HashMap::new();
        for (volume, step) in &steps {
            for record in step.folders() {
                let key = (*volume, record);
                folders.entry(key).or_insert_with(|| find(key));
            }
        }
        Self { steps, folders }
    }

    /// As `most` mudanças mais novas que têm estas palavras, só com o que `sees` deixa ver e sem o que aconteceu dentro das pastas `without`.
    pub fn tell(
        &self,
        words: &str,
        without: &[String],
        most: usize,
        sees: impl Fn(&str) -> bool,
    ) -> Vec<News> {
        let words = Words::new(words);
        let no_hidden = slash::IS_UNIX && without.iter().any(|folder| folder == HIDDEN);
        let without: Vec<Vec<u8>> = without.iter().map(|f| start(f.as_bytes())).collect();
        let is_out = |name: &[u8], folder: &[u8]| {
            without.iter().any(|out| start(folder).starts_with(out))
                || no_hidden && is_hidden(&[folder, &[slash::BYTE], name].concat())
        };
        let mut known: HashMap<(u8, u32), bool> = HashMap::new();
        let mut may_see = |key, path: &[u8]| {
            let looks = known.len();
            *known
                .entry(key)
                .or_insert_with(|| looks < MAX_LOOKS && std::str::from_utf8(path).is_ok_and(&sees))
        };
        let (mut out, mut size) = (Vec::new(), 0);
        for (volume, step) in self.steps.iter().rev() {
            let news = step.tell(|record| {
                let key = (*volume, record);
                match &self.folders[&key] {
                    Folder::Seen(path) if !may_see(key, path) => Folder::Unseen,
                    other => other.clone(),
                }
            });
            // As palavras só olham o que a pessoa vai ver. Achar pelo que ficou escondido já contaria o que era.
            let Some(news) = news.filter(|news| words.fit(news)) else {
                continue;
            };
            let old = news.before.as_ref();
            if is_out(&news.name, &news.folder)
                && old.is_none_or(|(name, folder)| is_out(name, folder))
            {
                continue;
            }
            size += news.weight();
            if out.len() == most || size > MAX_BYTES {
                break;
            }
            out.push(news);
        }
        out
    }
}

/// Como começa o caminho do que está nesta pasta. As maiúsculas não importam.
fn start(folder: &[u8]) -> Vec<u8> {
    let mut start = folded(folder.strip_suffix(&[slash::BYTE]).unwrap_or(folder));
    start.push(slash::BYTE);
    start
}

/// As palavras com que se procura na lista. Cada uma pode estar no nome ou na pasta, de agora ou de antes, e com `!` na frente não pode estar em nenhum deles.
pub struct Words(Vec<(bool, Vec<u8>)>);

impl Words {
    pub fn new(text: &str) -> Self {
        let split = |word: &str| {
            let bare = word.strip_prefix('!');
            (bare.is_none(), folded(bare.unwrap_or(word).as_bytes()))
        };
        let words = text.split_whitespace().map(split);
        // Um `!` sozinho é de quem ainda está escrevendo.
        Self(words.filter(|(_, word)| !word.is_empty()).collect())
    }

    pub fn fit(&self, news: &News) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let path = |name: &[u8], folder: &[u8]| folded(&[folder, &[slash::BYTE], name].concat());
        let now = path(&news.name, &news.folder);
        let old = news
            .before
            .as_ref()
            .map(|(name, folder)| path(name, folder));
        let has = |path: &[u8], word: &[u8]| memchr::memmem::find(path, word).is_some();
        let mut words = self.0.iter();
        words.all(|(is_wanted, word)| {
            *is_wanted == (has(&now, word) || old.as_ref().is_some_and(|old| has(old, word)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slash::test::way;

    struct Log {
        lines: Vec<Change>,
        time: u32,
    }

    impl Log {
        fn new() -> Self {
            Self {
                lines: Vec::new(),
                time: 1000,
            }
        }

        fn line(&mut self, record: u32, (parent, name): (u32, &str), reason: u32) {
            self.lines.push(Change {
                record,
                sequence: 1,
                parent,
                reason,
                time: self.time,
                is_dir: record < 40,
                name: name.into(),
            });
        }

        /// Como o NTFS anota: os motivos se acumulam até o arquivo fechar.
        fn create(&mut self, record: u32, at: (u32, &str)) {
            self.line(record, at, FILE_CREATE);
            self.line(record, at, FILE_CREATE | 2);
            self.line(record, at, FILE_CREATE | 2 | CLOSE);
        }

        fn rename(&mut self, record: u32, from: (u32, &str), to: (u32, &str)) {
            self.line(record, from, RENAME_OLD_NAME);
            self.line(record, to, RENAME_NEW_NAME);
            self.line(record, to, RENAME_NEW_NAME | CLOSE);
        }

        fn delete(&mut self, record: u32, at: (u32, &str)) {
            self.line(record, at, FILE_DELETE | CLOSE);
        }

        fn wait(&mut self, seconds: u32) {
            self.time += seconds;
        }

        /// O que cada passo diz, com as pastas pelo nome: 10 e 11 à vista, 12 a Lixeira e 13 escondida.
        fn told(&self) -> Vec<String> {
            let mut tracker = Tracker::default();
            // Os pedaços em que o diário é lido não podem mudar nada.
            self.lines.chunks(2).for_each(|part| tracker.read(part));
            let folder = |record| match record {
                10 => Folder::Seen(Rc::from(&b"C:\\a"[..])),
                11 => Folder::Seen(Rc::from(&b"C:\\b"[..])),
                12 => Folder::Trash,
                _ => Folder::Unseen,
            };
            let news = tracker
                .done()
                .into_iter()
                .filter_map(|step| step.tell(folder));
            let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
            news.map(|n| {
                let now = format!("{:?} {}\\{}", n.event, text(&n.folder), text(&n.name));
                match &n.before {
                    Some((name, folder)) => format!("{now} de {}\\{}", text(folder), text(name)),
                    None => now,
                }
            })
            .collect()
        }
    }

    #[test]
    fn cada_mudanca_vira_uma_linha() {
        let mut log = Log::new();
        log.create(50, (10, "novo.txt"));
        log.wait(100);
        log.rename(50, (10, "novo.txt"), (10, "nota.txt"));
        log.rename(50, (10, "nota.txt"), (11, "nota.txt"));
        log.rename(50, (11, "nota.txt"), (12, "$R1.txt"));
        log.rename(50, (12, "$R1.txt"), (11, "nota.txt"));
        log.wait(100);
        log.delete(50, (11, "nota.txt"));
        // Este já existia antes do trecho lido.
        log.delete(51, (10, "velho.txt"));
        assert_eq!(
            log.told(),
            [
                r"Created C:\a\novo.txt",
                r"Renamed C:\a\nota.txt de C:\a\novo.txt",
                r"Moved C:\b\nota.txt de C:\a\nota.txt",
                r"Trashed C:\b\nota.txt",
                r"Restored C:\b\nota.txt",
                r"Deleted C:\b\nota.txt",
                r"Deleted C:\a\velho.txt",
            ]
        );
    }

    #[test]
    fn metade_escondida_nao_conta_o_que_havia_nela() {
        let mut log = Log::new();
        log.rename(50, (10, "a.txt"), (13, "segredo.txt"));
        log.rename(51, (13, "segredo.txt"), (11, "b.txt"));
        log.rename(52, (13, "x"), (13, "y"));
        log.create(53, (13, "z"));
        log.rename(54, (12, "$R1"), (12, "$R2"));
        log.delete(54, (12, "$R2"));
        assert_eq!(log.told(), [r"Deleted C:\a\a.txt", r"Created C:\b\b.txt"]);
    }

    #[test]
    fn temporario_que_mal_existiu_nao_aparece() {
        let mut log = Log::new();
        log.create(50, (10, "x.tmp"));
        log.rename(50, (10, "x.tmp"), (10, "y.tmp"));
        log.wait(SHORT_LIFE);
        log.delete(50, (10, "y.tmp"));
        assert_eq!(log.told(), [""; 0]);
        log.create(51, (10, "a.pdf"));
        log.wait(SHORT_LIFE + 1);
        log.delete(51, (10, "a.pdf"));
        assert_eq!(log.told(), [r"Created C:\a\a.pdf", r"Deleted C:\a\a.pdf"]);
    }

    #[test]
    fn salvar_um_arquivo_nao_e_criar_nem_apagar() {
        // Gravar ao lado e trocar.
        let mut log = Log::new();
        log.create(50, (10, "a.tmp"));
        log.delete(60, (10, "a.doc"));
        log.rename(50, (10, "a.tmp"), (10, "a.doc"));
        assert_eq!(log.told(), [""; 0]);
        // E depois disso ele é um arquivo como os outros.
        log.wait(1);
        log.delete(50, (10, "a.doc"));
        assert_eq!(log.told(), [r"Deleted C:\a\a.doc"]);

        // Guardar o original, gravar o novo e apagar o guardado.
        let mut log = Log::new();
        log.rename(60, (10, "a.doc"), (10, "a.bak"));
        log.create(50, (10, "a.doc"));
        log.delete(60, (10, "a.bak"));
        assert_eq!(log.told(), [""; 0]);

        // Um arquivo antigo no lugar de outro não é isso, nem um novo que demorou.
        let mut log = Log::new();
        log.delete(60, (10, "a.doc"));
        log.rename(50, (11, "b.doc"), (10, "a.doc"));
        log.delete(61, (10, "c.doc"));
        log.wait(SAVE_GAP + 1);
        log.create(62, (10, "c.doc"));
        assert_eq!(
            log.told(),
            [
                r"Deleted C:\a\a.doc",
                r"Moved C:\a\a.doc de C:\b\b.doc",
                r"Deleted C:\a\c.doc",
                r"Created C:\a\c.doc",
            ]
        );
    }

    /// O registro de uma pasta apagada é reaproveitado, e o que havia nela não pode aparecer na pasta nova.
    #[test]
    fn pasta_apagada_leva_o_que_havia_nela() {
        let mut log = Log::new();
        log.delete(50, (11, "segredo.txt"));
        log.rename(51, (10, "a"), (11, "b"));
        log.wait(100);
        log.delete(11, (10, "antiga"));
        log.create(11, (10, "nova"));
        log.create(52, (11, "c.txt"));
        assert_eq!(
            log.told(),
            [
                r"Deleted C:\a\a",
                r"Deleted C:\a\antiga",
                r"Created C:\a\nova",
                r"Created C:\b\c.txt",
            ]
        );
    }

    #[test]
    fn palavras_procuram_no_nome_e_na_pasta() {
        let news = News {
            event: Event::Moved,
            is_dir: false,
            time: 0,
            name: "Relatório final.doc".into(),
            folder: r"C:\Trabalho".into(),
            before: Some(("Rascunho.doc".into(), r"D:\Avulsos".into())),
        };
        for text in [
            "",
            "relatorio",
            "FINAL trabalho",
            &way(r"trabalho\rel"),
            "rascunho avulsos c:",
            "final !",
            "final !fotos",
        ] {
            assert!(Words::new(text).fit(&news), "{text}");
        }
        for text in [
            "outro",
            "final fotos",
            "!final",
            "!rascunho",
            "final !AVULSOS",
        ] {
            assert!(!Words::new(text).fit(&news), "{text}");
        }
    }

    /// A pasta e o nome deste caminho.
    fn spot(path: &str) -> Option<Spot> {
        let path = way(path);
        let at = path.rfind(slash::SLASH).unwrap();
        Some((path[..at].into(), path[at + 1..].into()))
    }

    fn lines(news: &[News]) -> Vec<String> {
        let line = |news: &News| {
            let name = String::from_utf8_lossy(&news.name);
            let folder = String::from_utf8_lossy(&news.folder);
            let path = format!("{folder}{}{name}", slash::SLASH);
            format!("{:?} {}", news.event, path.replace(slash::SLASH, r"\"))
        };
        news.iter().map(line).collect()
    }

    #[test]
    fn caminhos_viram_a_mesma_lista() {
        let latest = Latest::gather([
            (10, true, None, spot(r"C:\a\pasta")),
            (20, false, spot(r"C:\a\x"), spot(r"C:\a\pasta\x")),
            (30, false, spot(r"C:\a\velho"), None),
            (40, false, spot(r"C:\fechada\y"), spot(r"C:\a\z")),
        ]);
        let all = [
            r"Moved C:\a\z",
            r"Deleted C:\a\velho",
            r"Moved C:\a\pasta\x",
            r"Created C:\a\pasta",
        ];
        assert_eq!(lines(&latest.tell("", &[], 10, |_| true)), all);
        assert_eq!(lines(&latest.tell("", &[], 2, |_| true)), all[..2]);
        assert_eq!(lines(&latest.tell("velho", &[], 10, |_| true)), all[1..2]);
        // O que veio de uma pasta fechada aparece como novo, sem dizer de onde veio.
        let closed = way(r"C:\fechada");
        let news = latest.tell("", &[], 10, |folder| folder != closed);
        assert_eq!(lines(&news)[0], r"Created C:\a\z");
        assert_eq!(news[0].before, None);
        assert_eq!(
            latest.tell("fechada", &[], 10, |folder| folder != closed),
            []
        );
    }

    #[test]
    #[cfg(any(unix, snout_unix))]
    fn escondidos_do_linux_ficam_de_fora_se_pedido() {
        let latest = Latest::gather([
            (1, false, None, spot("/casa/ana/.config/app/x")),
            (2, false, None, spot("/casa/ana/.perfil")),
            (3, false, None, spot("/casa/ana/carta.txt")),
            (
                4,
                false,
                spot("/casa/ana/.rascunho"),
                spot("/casa/ana/final.txt"),
            ),
            (5, false, None, spot("/var/log/x")),
            (6, false, None, spot("/variados/x")),
            (7, false, None, spot("/solto")),
        ]);
        let tell = |without: &[&str]| {
            let without: Vec<String> = without.iter().map(|f| (*f).to_owned()).collect();
            let news = latest.tell("", &without, 10, |_| true);
            let mut times: Vec<u32> = news.iter().map(|news| news.time).collect();
            times.reverse();
            times
        };
        assert_eq!(tell(&[]), [1, 2, 3, 4, 5, 6, 7]);
        // Quem saiu de escondido para a vista interessa.
        assert_eq!(tell(&[HIDDEN]), [3, 4, 5, 6, 7]);
        assert_eq!(tell(&[HIDDEN, "/var"]), [3, 4, 6, 7]);
        assert_eq!(tell(&["/casa/ana/.config"]), [2, 3, 4, 5, 6, 7]);
        for path in ["/var/log", "/etc", "/casa/ana/.config/app", "/tmp/x"] {
            assert!(is_busy(path.as_bytes()), "{path}");
        }
        for path in ["/casa/ana", "/variados", "/casa/etc/x", "/solto", "/a.b/c"] {
            assert!(!is_busy(path.as_bytes()), "{path}");
        }
    }

    #[test]
    #[cfg(any(unix, snout_unix))]
    fn lixeira_do_linux_e_a_da_conta_ou_a_do_disco() {
        for path in [
            "/casa/ana/.local/share/Trash/files",
            "/casa/ana/.local/share/Trash/files/pasta",
            "/casa/ana/.local/share/Trash/info",
            "/midia/disco/.Trash-1000/files",
            "/midia/disco/.Trash/1000/files",
        ] {
            assert!(is_trash(path.as_bytes()), "{path}");
        }
        for path in ["/casa/ana/Trash", "/casa/Trash/fotos", "/files/x", ""] {
            assert!(!is_trash(path.as_bytes()), "{path}");
        }
    }

    #[test]
    #[cfg_attr(any(unix, snout_unix), ignore = "a do Linux não troca os nomes")]
    fn lixeira_e_a_da_raiz_de_um_disco() {
        assert!(is_trash(br"C:\$Recycle.Bin\S-1-5-21"));
        assert!(is_trash(br"D:\$RECYCLE.BIN"));
        assert!(!is_trash(br"C:\copia\$Recycle.Bin"));
        assert!(!is_trash(b"C:"));
    }
}
