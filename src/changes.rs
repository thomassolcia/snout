//! What changed last on the computer: what was created, renamed, moved, sent to the Trash or deleted.
//!
//! None of this is stored. NTFS already notes everything in its journal, and the end of the journal is only read when someone opens the list. So it costs neither memory nor disk, and it also shows what happened while the service was stopped.
//!
//! Linux doesn't have such a journal. There the service does the noting, while it is running, and `linux::diary` keeps only the end of the story.
//!
//! A deleted file no longer has permissions that say who could see it. The folder it was in answers for it: only what happened inside a folder that still exists and that the user can open shows up.

use crate::catalog::Catalog;
use crate::fold::folded;
use crate::index::VolumeInfo;
use crate::journal::{CLOSE, Change, FILE_CREATE, FILE_DELETE, RENAME_NEW_NAME, RENAME_OLD_NAME};
use crate::slash;
use crate::text::Text;
use std::collections::HashMap;
use std::io;
use std::rc::Rc;

/// The reasons that matter here.
pub const REASONS: u32 = FILE_CREATE | FILE_DELETE | RENAME_OLD_NAME | RENAME_NEW_NAME;
/// Whatever lived less than this, in seconds, was a temporary file of some program. There are so many that they would hide the rest.
pub const SHORT_LIFE: u32 = 60;
/// Many programs save by writing alongside and swapping places with the original. When the name exists again within this time, the file was only saved.
pub const SAVE_GAP: u32 = 5;
/// How many folders are asked about, in each list, whether the user can see them. Each one is opened for that.
const MAX_LOOKS: usize = 2000;
/// How much the list can weigh, in bytes.
const MAX_BYTES: usize = 8 << 20;
/// A folder that no longer exists.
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
    /// Each one at the position of the number that goes through the channel.
    pub const ALL: [Self; 6] = [
        Self::Created,
        Self::Renamed,
        Self::Moved,
        Self::Trashed,
        Self::Restored,
        Self::Deleted,
    ];
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct News {
    pub event: Event,
    pub is_dir: bool,
    /// Seconds since 1970.
    pub time: u32,
    pub name: Vec<u8>,
    /// Where the item is or, if it is gone, where it was.
    pub folder: Vec<u8>,
    /// The name and the folder from before, for those that changed either of the two.
    pub before: Option<(Vec<u8>, Vec<u8>)>,
}

impl News {
    /// How much it takes up, in bytes.
    pub fn weight(&self) -> usize {
        let old = self
            .before
            .as_ref()
            .map_or(0, |old| old.0.len() + old.1.len());
        size_of::<Self>() + self.name.len() + self.folder.len() + old
    }

    /// Where it was and, for those that changed name or place, how it was before.
    pub fn place(&self, t: &Text) -> String {
        let shown = |folder: &[u8]| match folder {
            // On Linux the root has no name.
            [] => slash::SLASH.to_string(),
            folder => String::from_utf8_lossy(folder).into_owned(),
        };
        let now = shown(&self.folder);
        let fill = |line: &str, old: &str| {
            // One piece at a time, because a name can have the `#`.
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

/// What is said below the list: how many there are, already written in `count`, and what can be done with them. `is_full` means there are more than fit.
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

/// A change with the folders still by their record.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub time: u32,
    is_dir: bool,
    from: Option<Place>,
    to: Option<Place>,
}

/// What is known about a file so far.
#[derive(Default)]
struct Life {
    born: Option<u32>,
    /// The reasons already noted since it was opened. The journal repeats all of them on each line until it is closed.
    reasons: u32,
    place: Option<Place>,
    steps: Vec<usize>,
    /// Another file took its place, which was the original of something saved.
    is_replaced: bool,
}

/// Puts together the journal lines, from the oldest to the newest.
#[derive(Default)]
pub struct Tracker {
    steps: Vec<Option<Step>>,
    lives: HashMap<(u32, u16), Life>,
    /// The places that became vacant: when, at which step and who was there.
    vacant: HashMap<Place, (u32, usize, (u32, u16))>,
    /// Up to which step the record of a folder was its own. After it is deleted, the record can come to belong to another.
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

    /// A file shows up at this place, coming from another or from nowhere.
    fn arrive(&mut self, c: &Change, id: (u32, u16), from: Option<Place>, to: Place) {
        let vacant = self.vacant.remove(&to);
        let vacant =
            vacant.filter(|(time, _, who)| c.time.saturating_sub(*time) <= SAVE_GAP && *who != id);
        let life = self.lives.entry(id).or_default();
        let is_young = life
            .born
            .is_some_and(|born| c.time.saturating_sub(born) <= SHORT_LIFE);
        if let Some((_, at, who)) = vacant.filter(|_| is_young) {
            // From here on it is the original.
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

    /// The steps that count, from the oldest to the newest.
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

/// The path of a folder, for those who can open it.
#[derive(Clone)]
pub enum Folder {
    Seen(Rc<[u8]>),
    /// The Trash, which changes the name of everything that goes into it.
    Trash,
    Unseen,
}

/// The Linux folders that the system and the programs touch all the time without anyone asking.
pub const SYSTEM: [&str; 7] = ["boot", "etc", "opt", "snap", "tmp", "usr", "var"];
/// What goes among the folders left out of the list to also leave out the hidden ones of Linux, which are those whose name starts with a dot.
pub const HIDDEN: &str = ".";

/// Whether this item, or some folder it is in, is one of the hidden ones.
fn is_hidden(path: &[u8]) -> bool {
    path.windows(2).any(|pair| pair == [slash::BYTE, b'.'])
}

/// Whether it is usually a program that changes things in this place.
pub fn is_busy(path: &[u8]) -> bool {
    let first = path.split(|b| *b == slash::BYTE).nth(1);
    is_hidden(path) || first.is_some_and(|first| SYSTEM.iter().any(|s| s.as_bytes() == first))
}

/// Whether this folder is the Trash of some disk, or is in it.
pub fn is_trash(folder: &[u8]) -> bool {
    if slash::IS_UNIX {
        return is_in_unix_trash(folder);
    }
    let mut parts = folder.split(|b| *b == slash::BYTE).skip(1);
    parts
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case(TRASH.as_bytes()))
}

/// That of each account is called `Trash`, and those of the other disks are in `.Trash-1000` or in `.Trash/1000`. Inside them the files and the info notes each have their own folder.
fn is_in_unix_trash(folder: &[u8]) -> bool {
    let parts: Vec<&[u8]> = folder.split(|b| *b == slash::BYTE).collect();
    parts.windows(2).any(|pair| {
        let is_part = pair[1] == b"files" || pair[1] == b"info";
        let is_own = pair[0] == b"Trash" || pair[0].starts_with(b".Trash-");
        is_part && is_own || pair[0] == b".Trash"
    })
}

impl Step {
    /// The records of the folders this step talks about.
    pub fn folders(&self) -> impl Iterator<Item = u32> {
        let places = [&self.from, &self.to].into_iter().flatten();
        places.map(|place| place.0).filter(|folder| *folder != LOST)
    }

    /// What this was for someone who only sees these folders. A hidden half is as if it didn't exist: what went out to it is gone, and what came from it has just appeared.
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

/// A folder and the name that was in it.
type Spot = (Vec<u8>, Vec<u8>);

/// Everything that changed last, without knowing yet who wants to see it.
pub struct Latest {
    /// From the oldest to the newest, each with the disk it was on.
    steps: Vec<(u8, Step)>,
    folders: HashMap<(u8, u32), Folder>,
}

impl Latest {
    /// The same from paths, in the order the changes arrived: when it was, whether it was a folder, where it left from and where it arrived.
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

    /// Puts together the end of the journal of each disk, which `recent` hands over in pieces.
    pub fn read(
        catalog: &Catalog,
        mut recent: impl FnMut(&VolumeInfo, &mut dyn FnMut(&[Change])) -> io::Result<()>,
    ) -> Self {
        let mut steps = Vec::new();
        for (volume, info) in catalog.volumes().iter().enumerate() {
            let mut tracker = Tracker::default();
            // A disk that was removed just then doesn't stop us from telling what happened on the others.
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

    /// The `most` newest changes that have these words, only with what `sees` lets be seen and without what happened inside the `without` folders.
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
            // The words only look at what the user is going to see. A match on what was hidden would already tell what it was.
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

/// How the path of what is in this folder starts. Case does not matter.
fn start(folder: &[u8]) -> Vec<u8> {
    let mut start = folded(folder.strip_suffix(&[slash::BYTE]).unwrap_or(folder));
    start.push(slash::BYTE);
    start
}

/// The words used to search the list. Each one can be in the name or in the folder, current or previous, and with `!` in front it cannot be in any of them.
pub struct Words(Vec<(bool, Vec<u8>)>);

impl Words {
    pub fn new(text: &str) -> Self {
        let split = |word: &str| {
            let bare = word.strip_prefix('!');
            (bare.is_none(), folded(bare.unwrap_or(word).as_bytes()))
        };
        let words = text.split_whitespace().map(split);
        // A lone `!` is from someone who is still typing.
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

        /// The way NTFS notes it: the reasons pile up until the file is closed.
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

        /// What each step says, with the folders by name: 10 and 11 in sight, 12 the Trash and 13 hidden.
        fn told(&self) -> Vec<String> {
            let mut tracker = Tracker::default();
            // The pieces the journal is read in must not change anything.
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
    fn each_change_becomes_a_line() {
        let mut log = Log::new();
        log.create(50, (10, "novo.txt"));
        log.wait(100);
        log.rename(50, (10, "novo.txt"), (10, "nota.txt"));
        log.rename(50, (10, "nota.txt"), (11, "nota.txt"));
        log.rename(50, (11, "nota.txt"), (12, "$R1.txt"));
        log.rename(50, (12, "$R1.txt"), (11, "nota.txt"));
        log.wait(100);
        log.delete(50, (11, "nota.txt"));
        // This one already existed before the stretch that was read.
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
    fn hidden_half_does_not_tell_what_was_in_it() {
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
    fn temporary_that_barely_existed_does_not_show_up() {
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
    fn saving_a_file_is_neither_creating_nor_deleting() {
        // Writing alongside and swapping.
        let mut log = Log::new();
        log.create(50, (10, "a.tmp"));
        log.delete(60, (10, "a.doc"));
        log.rename(50, (10, "a.tmp"), (10, "a.doc"));
        assert_eq!(log.told(), [""; 0]);
        // And after that it is a file like any other.
        log.wait(1);
        log.delete(50, (10, "a.doc"));
        assert_eq!(log.told(), [r"Deleted C:\a\a.doc"]);

        // Keeping the original, writing the new one and deleting the kept one.
        let mut log = Log::new();
        log.rename(60, (10, "a.doc"), (10, "a.bak"));
        log.create(50, (10, "a.doc"));
        log.delete(60, (10, "a.bak"));
        assert_eq!(log.told(), [""; 0]);

        // An old file in place of another is not that, and neither is a new one that took long.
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

    /// The record of a deleted folder is reused, and what was in it must not show up in the new folder.
    #[test]
    fn deleted_folder_takes_what_was_in_it() {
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
    fn words_search_the_name_and_the_folder() {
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

    /// The folder and the name of this path.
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
    fn paths_become_the_same_list() {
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
        // What came from a closed folder shows up as new, without saying where it came from.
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
    fn linux_hidden_ones_are_left_out_if_asked() {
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
        // Those that went from hidden to in sight are of interest.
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
    fn linux_trash_is_the_account_one_or_the_disk_one() {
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
    #[cfg_attr(
        any(unix, snout_unix),
        ignore = "the Linux one does not swap the names"
    )]
    fn recycle_bin_is_the_one_at_a_disk_root() {
        assert!(is_trash(br"C:\$Recycle.Bin\S-1-5-21"));
        assert!(is_trash(br"D:\$RECYCLE.BIN"));
        assert!(!is_trash(br"C:\copia\$Recycle.Bin"));
        assert!(!is_trash(b"C:"));
    }
}
