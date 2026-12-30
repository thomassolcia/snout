//! A saved list, answering as if it were the service.
//!
//! What opens the list is a program of the user's own, with an engine just like the service's and a pipe only that user gets into. So the search, the filters, the sort orders and the selection are the same as always, and the service reads no one's files. The index goes to a temporary file, which goes away with it.
//!
//! That program is always `snout-cli`. The window asks it, instead of doing it itself, because the engine would make a program that would almost never use it a third bigger.

use crate::catalog::Catalog;
use crate::efu;
use crate::pipe::Listener;
use crate::process::{Process, Talk};
use crate::protocol::{MAX_REPLY, read_message, write_message};
use crate::server::{Engine, Source};
use crate::text::text;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

/// What makes `snout-cli` serve a list to the window, instead of searching.
pub const SERVE: &str = "--list";

const NAME: &str = "snout-lista-";
const DAY: Duration = Duration::from_secs(86_400);

struct Shelf {
    path: PathBuf,
    is_fresh: bool,
}

impl Source for Shelf {
    fn scan(&mut self, index: &Path) -> io::Result<()> {
        let base = self.path.parent().unwrap_or(Path::new(""));
        efu::index(&efu::read(&self.path)?, &base.to_string_lossy(), index)?;
        self.is_fresh = true;
        // The list's text and the building of the index went whole through memory.
        crate::memory::give_back();
        Ok(())
    }

    fn follow(&mut self, catalog: &mut Catalog, _: bool) -> io::Result<bool> {
        if std::mem::take(&mut self.is_fresh) {
            catalog.hide(efu::HIDDEN);
        }
        Ok(true)
    }
}

pub struct Saved {
    engine: &'static Engine<Shelf>,
    index: PathBuf,
    pipe: String,
}

/// What a program that crashed could not delete. Only what is old, because another may be writing its own right now, and never that of one still open.
fn sweep(folder: &Path) {
    let Ok(all) = std::fs::read_dir(folder) else {
        return;
    };
    for item in all.flatten() {
        let name = item.file_name();
        let name = name.to_string_lossy();
        let Some(rest) = name.strip_prefix(NAME) else {
            continue;
        };
        let changed = item.metadata().and_then(|data| data.modified());
        let age = |at| SystemTime::now().duration_since(at).unwrap_or_default();
        let owner = rest.split('-').next().unwrap_or_default();
        if changed.is_ok_and(|at| age(at) > DAY) && !system::is_running(owner) {
            _ = std::fs::remove_file(item.path());
        }
    }
}

/// Why the list did not open.
pub fn explain(path: &Path, error: &io::Error) -> String {
    if error.kind() != io::ErrorKind::InvalidData {
        let mut line = error.to_string();
        line.truncate(line.find(" (os error ").unwrap_or(line.len()));
        return line;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    text().list_wrong.replace('*', &name)
}

impl Saved {
    /// Checks that the file is a list and starts serving. Its reading continues afterwards, and until then whoever asked is told that the index is being built.
    pub fn open(path: &Path) -> io::Result<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let path = std::path::absolute(path)?;
        efu::check(&path)?;
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("{NAME}{}-{count}", std::process::id());
        let folder = system::folder()?;
        sweep(&folder);
        let index = folder.join(format!("{name}.snout"));
        // An old process may have had this same number.
        match std::fs::remove_file(&index) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let pipe = system::pipe(&name);
        let mut listener = Listener::private(&pipe)?;
        let shelf = Shelf {
            path,
            is_fresh: false,
        };
        let engine: &'static Engine<Shelf> =
            Box::leak(Box::new(Engine::new(index.clone(), shelf, |_| {})));
        std::thread::spawn(|| engine.run());
        std::thread::spawn(move || {
            while let Ok(mut stream) = listener.accept() {
                std::thread::spawn(move || engine.serve(&mut stream));
            }
        });
        Ok(Self {
            engine,
            index,
            pipe,
        })
    }

    pub fn pipe(&self) -> &str {
        &self.pipe
    }
}

impl Drop for Saved {
    fn drop(&mut self) {
        self.engine.close();
        _ = std::fs::remove_file(&self.index);
        system::shut(&self.pipe);
    }
}

/// A list served by another process, which ends when this is dropped, even if the asker crashes.
pub struct Lent {
    pipe: String,
    talk: Option<Talk>,
}

impl Lent {
    /// `program` is `snout-cli`. The error is the same one it got when opening the list.
    pub fn open(program: &Path, path: &Path) -> io::Result<Self> {
        let mut talk = Process::talk(program, SERVE, false)?;
        // If it has already crashed, the reply that does not come says the same as this error.
        _ = write_message(&mut talk.to, &system::spell(path));
        let answer = read_message(&mut talk.from, MAX_REPLY)?.unwrap_or_default();
        let (kind, rest) = answer.split_first().ok_or(io::ErrorKind::BrokenPipe)?;
        let wrong = || io::Error::from(io::ErrorKind::InvalidData);
        if *kind != 0 {
            let code = rest.try_into().map_or(0, i32::from_le_bytes);
            return Err(if code == 0 {
                wrong()
            } else {
                io::Error::from_raw_os_error(code)
            });
        }
        Ok(Self {
            pipe: String::from_utf8(rest.to_vec()).map_err(|_| wrong())?,
            talk: Some(talk),
        })
    }

    pub fn pipe(&self) -> &str {
        &self.pipe
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        self.talk = None;
        system::clean(&self.pipe);
    }
}

/// The other side of [`Lent`]: serves until the asker lets go of the input.
pub fn serve() -> io::Result<()> {
    let (mut from, mut to) = (io::stdin().lock(), io::stdout().lock());
    let path = read_message(&mut from, MAX_REPLY)?.ok_or(io::ErrorKind::InvalidInput)?;
    match Saved::open(&system::read(&path)) {
        Ok(saved) => {
            write_message(&mut to, &[&[0], saved.pipe().as_bytes()].concat())?;
            to.flush()?;
            // Nothing else arrives here. What is awaited is the end.
            from.read_to_end(&mut Vec::new())?;
        }
        Err(error) => {
            let code = error.raw_os_error().unwrap_or(0).to_le_bytes();
            write_message(&mut to, &[&[1], &code[..]].concat())?;
        }
    }
    Ok(())
}

/// What changes from one system to another.
#[cfg(windows)]
mod system {
    use std::ffi::OsString;
    use std::io;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};

    pub fn folder() -> io::Result<PathBuf> {
        Ok(std::env::temp_dir())
    }

    pub fn pipe(name: &str) -> String {
        format!(r"\\.\pipe\{name}")
    }

    /// Windows does not delete a file someone still has open, so there is no need to know.
    pub fn is_running(_: &str) -> bool {
        false
    }

    /// The pipe goes away with whoever opened it.
    pub fn shut(_: &str) {}

    /// Whoever was serving sees the input close and deletes what is theirs.
    pub fn clean(_: &str) {}

    pub fn spell(path: &Path) -> Vec<u8> {
        let units = path.as_os_str().encode_wide();
        units.flat_map(u16::to_le_bytes).collect()
    }

    pub fn read(raw: &[u8]) -> PathBuf {
        let pairs = raw.as_chunks().0.iter();
        let units: Vec<u16> = pairs.map(|pair| u16::from_le_bytes(*pair)).collect();
        OsString::from_wide(&units).into()
    }
}

/// What changes from one system to another.
#[cfg(unix)]
mod system {
    use crate::shelf;
    use std::ffi::OsStr;
    use std::fs::{self, DirBuilder};
    use std::io;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::DirBuilderExt;
    use std::path::{Path, PathBuf};

    /// The index says everything there is in the list, and the temporary folder belongs to all accounts. It also tends to live in memory, which is what the index exists to spare.
    pub fn folder() -> io::Result<PathBuf> {
        let folder = shelf::cache();
        let made = DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder);
        // The folder for what can be made again may belong to another account, or be on a disk that cannot be written to.
        Ok(match made {
            Ok(()) if shelf::is_mine(&folder) => folder,
            _ => shelf::runtime(),
        })
    }

    /// A socket's name cannot go past about a hundred bytes, and this folder's is always short.
    pub fn pipe(name: &str) -> String {
        shelf::runtime().join(name).to_string_lossy().into_owned()
    }

    pub fn is_running(owner: &str) -> bool {
        Path::new("/proc").join(owner).exists()
    }

    /// The socket's name stays on disk after it closes.
    pub fn shut(pipe: &str) {
        _ = fs::remove_file(pipe);
    }

    /// Letting go of the process here is killing it on the spot, and whoever stays is the one that deletes what was its own.
    pub fn clean(pipe: &str) {
        shut(pipe);
        if let (Some(name), Ok(folder)) = (Path::new(pipe).file_name(), folder()) {
            _ = fs::remove_file(folder.join(name).with_extension("snout"));
        }
    }

    pub fn spell(path: &Path) -> Vec<u8> {
        path.as_os_str().as_bytes().to_owned()
    }

    pub fn read(raw: &[u8]) -> PathBuf {
        OsStr::from_bytes(raw).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Search;
    use crate::search::Order;
    use crate::seek::seek;
    use crate::slash::test::back;

    /// Everything's format brings the creation date and the attributes, and questions about them work on a list as on the computer.
    #[test]
    fn saved_list_answers_about_creation_and_attributes() {
        let path = std::env::temp_dir().join(format!("snout-datas-{}.efu", std::process::id()));
        // 01/01/2020, 15/06/2024 and nothing, in hundreds of nanoseconds since 1601.
        let rows = "Filename,Size,Date Modified,Date Created,Attributes\r\n\
                    X:\\a.txt,1,,132223536000000000,2\r\n\
                    X:\\b.txt,2,,133629120000000000,1\r\n\
                    X:\\c.txt,3,,,32\r\n";
        std::fs::write(&path, rows).unwrap();
        let saved = Saved::open(&path).unwrap();
        let find = |text: &str, order| {
            let search = Search {
                text: text.to_owned(),
                order,
                ..Default::default()
            };
            let mut found = seek(saved.pipe(), Path::new(""), search, None).unwrap();
            let names = found.page(0, 10).unwrap().into_iter();
            let names = names.map(|row| String::from_utf8(row.name).unwrap());
            names.collect::<Vec<_>>().join(" ")
        };
        for (text, wanted) in [
            ("dc:2020", "a.txt"),
            ("criado:2024-06", "b.txt"),
            ("criado:>2019", "a.txt b.txt"),
            ("criado:desconhecida", "c.txt"),
            ("attrib:h", "a.txt"),
            ("atributos:somenteleitura", "b.txt"),
            ("!attrib:h !attrib:r", "c.txt"),
            ("<dc:2020|attrib:r> !a", "b.txt"),
        ] {
            assert_eq!(find(text, Order::Name), wanted, "{text}");
        }
        assert_eq!(find("", Order::Created), "c.txt a.txt b.txt");
        drop(saved);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn saved_list_answers_like_the_service_and_goes_at_the_end() {
        let folder = std::env::temp_dir();
        let path = folder.join(format!("snout-guardada-{}.efu", std::process::id()));
        std::fs::write(&path, "nome\r\n").unwrap();
        assert!(Saved::open(&path).is_err());
        let rows = "Filename,Size\r\nX:\\Fotos\\praia.jpg,10\r\nX:\\Fotos\\serra.jpg,5\r\n";
        std::fs::write(&path, rows).unwrap();
        let saved = Saved::open(&path).unwrap();
        // Nothing here opens files, and the disk does not even exist.
        let find = |text: &str| {
            let search = Search {
                text: text.to_owned(),
                ..Default::default()
            };
            let mut found = seek(saved.pipe(), Path::new(""), search, None).unwrap();
            let names = found.page(0, 10).unwrap().into_iter();
            let names = names.map(|row| back(row.path()));
            (names.collect::<Vec<_>>(), found.space)
        };
        let all = [r"X:\Fotos\praia.jpg", r"X:\Fotos\serra.jpg"];
        assert_eq!(find(""), (all.map(str::to_owned).into(), 15));
        assert_eq!(find("serra"), (vec![all[1].to_owned()], 5));
        let index = saved.index.clone();
        assert!(index.exists());
        let pipe = saved.pipe.clone();
        drop(saved);
        assert!(!index.exists());
        assert!(cfg!(windows) || !Path::new(&pipe).exists());
        std::fs::remove_file(&path).unwrap();
    }

    /// A day later no one is waiting for these anymore, except whoever still has the list open.
    #[cfg(unix)]
    #[test]
    fn crashed_leftovers_go_and_open_ones_stay() {
        let folder = std::env::temp_dir().join(format!("snout-sobras-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let old = SystemTime::now() - DAY * 2;
        let me = std::process::id();
        // The system never gives zero to anyone.
        let names = [
            (format!("{NAME}0-0.snout"), old, false),
            (format!("{NAME}0-1.snout"), SystemTime::now(), true),
            (format!("{NAME}{me}-0.snout"), old, true),
            ("outra coisa".to_owned(), old, true),
        ];
        for (name, at, _) in &names {
            let file = std::fs::File::create(folder.join(name)).unwrap();
            file.set_modified(*at).unwrap();
        }
        sweep(&folder);
        for (name, _, stays) in &names {
            assert_eq!(folder.join(name).exists(), *stays, "{name}");
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
