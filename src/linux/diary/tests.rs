use super::*;
use crate::slash::SLASH;

fn way(path: &str) -> Vec<u8> {
    path.replace('/', &SLASH.to_string()).into_bytes()
}

/// The changes, from the oldest to the newest, as someone who sees everything receives them.
fn told(diary: &Diary) -> Vec<String> {
    let text = |raw: &[u8]| String::from_utf8(raw.to_vec()).unwrap().replace(SLASH, "/");
    let news = diary.latest().tell("", &[], usize::MAX, |_| true);
    let line = |news: &crate::changes::News| {
        let old = news.before.iter();
        let old = old.map(|(name, folder)| format!(" < {}:{}", text(folder), text(name)));
        let now = format!(
            "{:?} {}:{}",
            news.event,
            text(&news.folder),
            text(&news.name)
        );
        now + &old.collect::<String>()
    };
    news.iter().rev().map(line).collect()
}

/// Writes what happens like someone telling a story.
#[derive(Default)]
struct Story {
    diary: Diary,
    now: u32,
}

impl Story {
    fn new() -> Self {
        Self {
            diary: Diary::default(),
            now: 1_000,
        }
    }

    fn wait(&mut self, seconds: u32) -> &mut Self {
        self.now += seconds;
        self
    }

    fn born(&mut self, path: &str) -> &mut Self {
        self.diary.born(item(path, self.now), self.now);
        self
    }

    fn gone(&mut self, path: &str) -> &mut Self {
        self.diary.gone(item(path, self.now), self.now);
        self
    }

    fn moved(&mut self, from: &str, to: &str) -> &mut Self {
        let ((from, is_dir), (to, _)) = (split(from), split(to));
        self.diary.moved(&from, &to, is_dir, self.now);
        self
    }

    fn is(&mut self, wanted: &[&str]) -> &mut Self {
        assert_eq!(told(&self.diary), wanted);
        self
    }
}

/// A path ending in a slash is that of a folder.
fn split(path: &str) -> (Vec<u8>, bool) {
    let bare = path.strip_suffix('/');
    (way(bare.unwrap_or(path)), bare.is_some())
}

fn item(path: &str, created: u32) -> Item {
    let (path, is_dir) = split(path);
    Item {
        path,
        is_dir,
        created,
    }
}

#[test]
fn each_change_is_told_as_it_was() {
    Story::new()
        .born("/casa/nota.txt")
        .wait(100)
        .moved("/casa/nota.txt", "/casa/carta.txt")
        .wait(100)
        .moved("/casa/carta.txt", "/casa/velhas/carta.txt")
        .wait(100)
        .gone("/casa/velhas/carta.txt")
        .born("/na-raiz")
        .is(&[
            "Created /casa:nota.txt",
            "Renamed /casa:carta.txt < /casa:nota.txt",
            "Moved /casa/velhas:carta.txt < /casa:carta.txt",
            "Deleted /casa/velhas:carta.txt",
            "Created /:na-raiz",
        ]);
}

#[test]
fn temporary_leaves_nothing() {
    Story::new()
        .born("/casa/~$nota")
        .wait(59)
        .gone("/casa/~$nota")
        .is(&[]);
    Story::new()
        .born("/casa/nota")
        .wait(61)
        .gone("/casa/nota")
        .is(&["Created /casa:nota", "Deleted /casa:nota"]);
    // A download only has its name when it finishes.
    Story::new()
        .born("/casa/.pedaco")
        .wait(3)
        .moved("/casa/.pedaco", "/casa/foto.jpg.part")
        .wait(20)
        .moved("/casa/foto.jpg.part", "/casa/foto.jpg")
        .is(&["Created /casa:foto.jpg"])
        .wait(20)
        .gone("/casa/foto.jpg")
        .is(&[]);
}

/// The three ways a program saves without ruining the original if the power goes out halfway.
#[test]
fn saving_is_not_a_change() {
    // The original leaves its place, the new one comes in and the old one is deleted.
    Story::new()
        .moved("/casa/nota", "/casa/nota~")
        .born("/casa/nota")
        .is(&[])
        .wait(1)
        .gone("/casa/nota~")
        .is(&[])
        // From here on the new one is the original.
        .wait(1)
        .gone("/casa/nota")
        .is(&["Deleted /casa:nota"]);
    // The new one is written alongside, the original is deleted and the new one moves into its place.
    Story::new()
        .born("/casa/nota.tmp")
        .gone("/casa/nota")
        .moved("/casa/nota.tmp", "/casa/nota")
        .is(&[]);
    // The new one is put on top.
    let mut story = Story::new();
    story.born("/casa/nota.tmp");
    story.diary.start_pair();
    story.gone("/casa/nota.tmp");
    story.diary.turn_pair();
    assert!(story.diary.is_half());
    let there = item("/casa/nota", story.now);
    story.diary.end_pair(Some(there), story.now);
    story.is(&[]);
    // Someone who deletes and only then makes another with the same name is not saving.
    Story::new()
        .gone("/casa/nota")
        .wait(6)
        .born("/casa/nota")
        .is(&["Deleted /casa:nota", "Created /casa:nota"]);
}

/// Sometimes the disk has already changed again when the notification is read, and the two sides show up apart.
#[test]
fn two_separate_sides_are_a_single_change() {
    let mut story = Story::new();
    let mut pair = |from: Option<&str>, to: Option<&str>, there: Option<&str>| {
        story.diary = Diary::default();
        story.diary.start_pair();
        from.into_iter().for_each(|path| _ = story.gone(path));
        story.diary.turn_pair();
        to.into_iter().for_each(|path| _ = story.born(path));
        let there = there.map(|path| item(path, story.now));
        story.diary.end_pair(there, story.now);
        told(&story.diary)
    };
    let (a, b) = (Some("/casa/a"), Some("/casa/b"));
    let renamed = "Renamed /casa:b < /casa:a";
    assert_eq!(pair(a, b, None), [renamed]);
    // Took the place of another.
    assert_eq!(pair(a, None, b), [renamed]);
    assert_eq!(pair(a, None, None), ["Deleted /casa:a"]);
    assert_eq!(pair(None, b, None), ["Created /casa:b"]);
    assert_eq!(pair(None, None, None), [""; 0]);
    // Another has already taken the name that became vacant, and what is at the destination is a third one.
    let mut story = Story::new();
    story.diary.start_pair();
    story.gone("/casa/a").wait(1).born("/casa/a");
    story.diary.turn_pair();
    story.born("/casa/b/");
    assert!(story.diary.is_half());
    story.diary.end_pair(None, story.now);
    story.is(&["Created /casa:b"]);
    let mut story = Story::new();
    story.diary.start_pair();
    story.gone("/casa/a").born("/casa/a");
    story.diary.turn_pair();
    story.born("/casa/b");
    story.diary.end_pair(None, story.now);
    // It is the same as saving with a copy of the original alongside.
    story.is(&[]);
    // The destination folder has just been born and is only read later. What was in it has already been counted.
    let mut story = Story::new();
    story
        .moved("/casa/a", "/casa/nova/a")
        .wait(2)
        .born("/casa/nova/a")
        .is(&["Moved /casa/nova:a < /casa:a"]);
}

#[test]
fn folder_that_moves_takes_what_is_known_about_it() {
    let mut story = Story::new();
    story
        .born("/casa/2024/junho.txt")
        .born("/casa/20/outro.txt")
        .wait(100)
        .moved("/casa/2024/", "/arquivo/2024/")
        .is(&[
            "Created /arquivo/2024:junho.txt",
            "Created /casa/20:outro.txt",
            "Moved /arquivo:2024 < /casa:2024",
        ])
        .wait(100)
        .moved("/arquivo/2024/junho.txt", "/casa/junho.txt")
        .wait(100)
        .gone("/arquivo/2024/")
        // What left it in time stays, without saying where it came from.
        .is(&[
            "Created /casa/20:outro.txt",
            "Moved /arquivo:2024 < /casa:2024",
            "Created /casa:junho.txt",
            "Deleted /arquivo:2024",
        ]);
}

#[test]
fn programs_do_not_take_the_place_of_the_user() {
    let mut story = Story::new();
    story.born("/casa/ana/foto.jpg");
    for at in 0..5_000 {
        story.wait(1).born(&format!("/var/log/{at}"));
        story.born(&format!("/casa/ana/.cache/{at}"));
    }
    let diary = &story.diary;
    assert_eq!((diary.all.len(), diary.busy), (1 + MOST_BUSY, MOST_BUSY));
    assert_eq!(told(diary)[0], "Created /casa/ana:foto.jpg");
    for at in 0..5_000 {
        story.wait(1).born(&format!("/casa/ana/{at}"));
    }
    let diary = &story.diary;
    assert_eq!((diary.all.len(), diary.busy), (MOST, 0));
    assert_eq!(told(diary).last().unwrap(), "Created /casa/ana:4999");
}

/// When nobody asks anything the service sleeps a few seconds, and reads the notifications all together. The time of what was born comes from the disk, and that of what left is the time of the read.
#[test]
fn order_is_that_of_the_notifications_even_with_a_late_service() {
    let mut story = Story::new();
    let now = story.now;
    story.diary.gone(item("/casa/velho", 0), now);
    story.diary.born(item("/casa/novo", now - 4), now);
    story
        .diary
        .moved(&way("/casa/x"), &way("/casa/y"), false, now);
    story.is(&[
        "Deleted /casa:velho",
        "Created /casa:novo",
        "Renamed /casa:y < /casa:x",
    ]);
}

#[test]
#[cfg(any(unix, snout_unix))]
fn trash_has_its_own_words() {
    let trash = "/casa/ana/.local/share/Trash";
    let mut story = Story::new();
    story
        .moved("/casa/ana/nota", &format!("{trash}/files/nota"))
        .born(&format!("{trash}/info/nota.trashinfo"))
        .is(&["Trashed /casa/ana:nota"])
        .wait(100)
        .moved(&format!("{trash}/files/nota"), "/casa/ana/nota")
        .gone(&format!("{trash}/info/nota.trashinfo"))
        .is(&["Trashed /casa/ana:nota", "Restored /casa/ana:nota"]);
    assert_eq!(story.diary.all.len(), 2, "the note took up room");
}

#[test]
fn journal_goes_to_disk_and_back() {
    let mut story = Story::new();
    story
        .born("/casa/ação.txt")
        .born("/casa/pasta/")
        .born("/solto")
        .wait(100)
        .moved("/casa/ação.txt", "/outra/ação.txt")
        .moved("/casa/nota", "/casa/nota~")
        .born("/casa/nota")
        .gone("/outra/x");
    let created = |folder: &[u8]| Some(folder.len() as u32);
    let raw = story.diary.write(created);
    let back = Diary::read(&raw, created).unwrap();
    assert_eq!(back.all, story.diary.all);
    assert_eq!(back.busy, story.diary.busy);
    // One of the folders is now another, and what was in it is not told.
    let other = way("/outra");
    let changed = |folder: &[u8]| {
        Some(if folder == other {
            1
        } else {
            folder.len() as u32
        })
    };
    let part = Diary::read(&raw, changed).unwrap();
    assert_eq!(
        told(&part),
        [
            "Created /casa:ação.txt",
            "Created /casa:pasta",
            "Created /:solto",
            "Deleted /casa:ação.txt",
        ]
    );
    assert!(told(&Diary::read(&raw, |_| None).unwrap()).is_empty());
    // A cut or broken file does not crash the service.
    for end in 0..raw.len() {
        _ = Diary::read(&raw[..end], created);
    }
    for at in START.len()..raw.len() {
        let mut bad = raw.clone();
        bad[at] ^= 0xFF;
        _ = Diary::read(&bad, created);
    }
    assert!(Diary::read(b"", created).is_none());
}
