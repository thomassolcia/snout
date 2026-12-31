//! The whole of Snout on Linux, with real files: what reads the folders, the service, the socket and `snout-cli`.
//!
//! The disk notices only reach the administrator. That is why the test that depends on them stays out of the ordinary suite and runs with `sudo` and `--ignored`.

#![cfg(all(unix, debug_assertions))]

use snout::catalog::Fact;
use snout::changes::{Event, News};
use snout::client;
use snout::linux::files::{Reader, stat};
use snout::linux::mounts::Mounts;
use snout::linux::service;
use snout::linux::trail::{Disk, Key, Note};
use snout::linux::tree::{Mail, System, Tree};
use snout::linux::walk::Walk;
use snout::listing::Listing;
use snout::pipe::{Listener, connect};
use snout::protocol::{
    Alter, Ask, MAX_REPLY, MAX_ROWS, Reply, Request, Search, Standing, read_message, write_message,
};
use snout::saved::Lent;
use snout::seek::seek;
use snout::server::Engine;
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, chown, symlink};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const PROGRAM: &str = env!("CARGO_BIN_EXE_snout-cli");

/// A Linux that only has the test folder and reports nothing.
struct Quiet {
    mounts: Arc<Mounts>,
    reader: Reader,
    is_new: bool,
}

impl Quiet {
    /// Pretends that each folder of the root is one of those the system makes up, and that the test one is a disk mounted inside one of them.
    fn new(folder: &Path) -> Self {
        let mut table = "1 0 8:1 / / rw - ext4 /dev/a rw\n".to_owned();
        let above = fs::read_dir("/")
            .unwrap()
            .map(|entry| entry.unwrap().path());
        for (at, path) in above.enumerate() {
            let id = at + 2;
            table += &format!("{id} 1 0:{id} / {} rw - proc proc rw\n", path.display());
            if folder.starts_with(&path) {
                let disk = folder.display();
                table += &format!("999 {id} 8:2 / {disk} rw - ext4 /dev/b rw\n");
            }
        }
        let mounts = Arc::new(Mounts::read(table.as_bytes()));
        Self {
            reader: Reader::new(mounts.clone()),
            mounts,
            is_new: true,
        }
    }
}

impl Disk for Quiet {
    fn path(&mut self, _: Key) -> Option<Vec<u8>> {
        None
    }

    fn stat(&mut self, path: &[u8]) -> io::Result<Option<Fact>> {
        stat(path)
    }

    fn list(&mut self, path: &[u8]) -> io::Result<(Fact, Listing)> {
        self.reader.list(path)
    }

    fn spelled(&mut self, _: &[u8]) -> io::Result<Option<(Fact, HashSet<Vec<u8>>)>> {
        Ok(None)
    }

    fn is_left_out(&self, path: &[u8]) -> bool {
        self.mounts.is_left_out(path)
    }
}

impl System for Quiet {
    fn turned(&mut self) -> io::Result<Vec<Vec<u8>>> {
        let is_new = std::mem::take(&mut self.is_new);
        let points = self.mounts.used.iter().map(|mount| mount.point.clone());
        Ok(points.filter(|_| is_new).collect())
    }

    fn silent(&self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    fn disks(&self) -> Vec<(Vec<u8>, bool)> {
        let used = self.mounts.used.iter();
        used.map(|mount| (mount.point.clone(), true)).collect()
    }

    fn leave_out(&mut self, _: &[Vec<u8>]) {}

    fn mail(&mut self, _: &mut Vec<Note>) -> io::Result<Mail> {
        Ok(Mail::Empty)
    }

    fn walk(&mut self, path: Vec<u8>, _: bool) -> io::Result<Walk> {
        let mounts = self.mounts.clone();
        Walk::start(path, 4, move || {
            let mut reader = Reader::new(mounts.clone());
            move |path: &[u8]| reader.list(path)
        })
    }
}

/// The path, whether it is a folder and, for files, the size and the date.
type Seen = BTreeMap<Vec<u8>, (bool, u64, u32)>;

struct Place {
    folder: PathBuf,
    /// Where the index and the socket are, outside what the service reads.
    own: PathBuf,
}

impl Place {
    fn new(name: &str) -> Self {
        let make = |name: String| {
            let path = std::env::temp_dir().join(name);
            _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            path.canonicalize().unwrap()
        };
        let id = std::process::id();
        Self {
            folder: make(format!("snout-linux-{name}-{id}")),
            own: make(format!("snout-linux-{name}-{id}-indice")),
        }
    }

    fn socket(&self) -> String {
        self.own.join("canal").to_str().unwrap().to_owned()
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    fn serve(&self) {
        let source = Tree::new(Quiet::new(&self.folder), |line| eprintln!("{line}"));
        let index = self.own.join("index.snout");
        let engine = Engine::new(index, source, |line| eprintln!("{line}"));
        let engine: &'static Engine<Tree<Quiet>> = Box::leak(Box::new(engine));
        let mut listener = Listener::new(&self.socket()).unwrap();
        std::thread::spawn(|| engine.run());
        std::thread::spawn(move || {
            while let Ok(mut stream) = listener.accept() {
                std::thread::spawn(move || engine.serve(&mut stream));
            }
        });
    }

    fn ask(&self, words: &[&str]) -> (i32, Vec<u8>) {
        self.ask_as(None, words)
    }

    /// The same question, asked by an account with its groups.
    fn ask_as(&self, who: Option<(u32, &[u32])>, words: &[&str]) -> (i32, Vec<u8>) {
        let mut command = Command::new(PROGRAM);
        command
            .args(words)
            .env("SNOUT_TEST_PIPE", self.socket())
            .env("XDG_CONFIG_HOME", &self.own)
            .env("XDG_CACHE_HOME", self.own.join("cache"))
            .env("LC_ALL", "pt_BR.UTF-8");
        if let Some((user, groups)) = who {
            let groups = groups.to_vec();
            let check = |ok: i32| (ok == 0).then_some(()).ok_or_else(io::Error::last_os_error);
            // SAFETY: between the copy of the process and the new program there are only these system calls, and the list of groups is already prepared.
            unsafe {
                command.pre_exec(move || {
                    check(libc::setgroups(groups.len(), groups.as_ptr()))?;
                    check(libc::setgid(user))?;
                    check(libc::setuid(user))
                });
            }
        }
        let done = command.output().unwrap();
        let said = if done.stdout.is_empty() {
            done.stderr
        } else {
            done.stdout
        };
        (done.status.code().unwrap(), said)
    }

    /// What changed last in the test folder, from oldest to newest, as the service tells an account.
    fn news_as(&self, who: Option<(u32, &[u32])>, words: &str) -> Vec<(Event, String)> {
        let (socket, words) = (self.socket(), words.to_owned());
        let who = who.map(|(user, groups)| (user, groups.to_vec()));
        let news = acting_as(who, move || {
            snout::client::news(&socket, &words, &[]).unwrap()
        });
        let here =
            |news: &News| Path::new(OsStr::from_bytes(&news.folder)).starts_with(&self.folder);
        let line = |news: News| (news.event, String::from_utf8(news.name).unwrap());
        news.into_iter().rev().filter(here).map(line).collect()
    }

    fn lines(&self, words: &[&str]) -> Vec<String> {
        let (code, text) = self.ask(words);
        let text = String::from_utf8(text).unwrap();
        assert_eq!(code, 0, "{words:?}: {text}");
        text.lines().map(str::to_owned).collect()
    }

    /// What the service says there is inside the test folder.
    fn told(&self) -> Seen {
        let search = Search {
            text: format!("\"{}/\"", self.folder.display()),
            ..Default::default()
        };
        let mut found = seek(&self.socket(), Path::new(PROGRAM), search, None).unwrap();
        let mut out = Seen::new();
        for first in (0..found.total).step_by(MAX_ROWS as usize) {
            for row in found.page(first, MAX_ROWS).unwrap() {
                let about = if row.is_dir {
                    (true, 0, 0)
                } else {
                    (false, row.size, row.modified)
                };
                assert!(out.insert(row.path(), about).is_none());
            }
        }
        out
    }

    /// What there really is in it.
    fn real(&self) -> Seen {
        fn see(folder: &Path, out: &mut Seen) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let data = fs::symlink_metadata(&path).unwrap();
                let about = if data.is_dir() {
                    (true, 0, 0)
                } else {
                    let at = std::os::unix::fs::MetadataExt::mtime(&data);
                    (false, data.len(), at as u32)
                };
                out.insert(path.as_os_str().as_bytes().to_vec(), about);
                if data.is_dir() {
                    see(&path, out);
                }
            }
        }
        let mut out = Seen::new();
        see(&self.folder, &mut out);
        out
    }

    /// Waits for the service to reach what the disk has now.
    fn agree(&self, context: &str) {
        self.agree_except(context, &[]);
    }

    /// The same, without looking at the names in `left_out`.
    fn agree_except(&self, context: &str, left_out: &[&str]) {
        let left_out: Vec<_> = left_out.iter().map(|name| self.at(name)).collect();
        let seen = |mut all: Seen| {
            all.retain(|path, _| {
                !left_out
                    .iter()
                    .any(|out| out.as_os_str().as_bytes() == path)
            });
            all
        };
        let deadline = Instant::now() + Duration::from_secs(20);
        let real = seen(self.real());
        loop {
            let told = seen(self.told());
            if told == real {
                return;
            }
            if Instant::now() > deadline {
                let show = |all: &Seen, other: &Seen| {
                    let odd = all
                        .iter()
                        .filter(|(path, about)| other.get(*path) != Some(about));
                    odd.map(|(path, about)| format!("{} {about:?}", String::from_utf8_lossy(path)))
                        .collect::<Vec<_>>()
                };
                let (missing, extra) = (show(&real, &told), show(&told, &real));
                panic!("{context}: missing {missing:#?} and extra {extra:#?}");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.folder);
        _ = fs::remove_dir_all(&self.own);
    }
}

/// The real service reads the whole computer: it would hold the disk another test takes out, and fill the list of changes another test looks at. That is why each one has its turn, in a process of its own that takes the service away when it ends. Returns whether this is that process.
fn is_alone(test: &str) -> bool {
    const ALONE: &str = "SNOUT_TEST_ALONE";
    static TURN: Mutex<()> = Mutex::new(());
    if std::env::var_os(ALONE).is_some() {
        return true;
    }
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let done = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "--nocapture", test])
        .env(ALONE, "1")
        .status();
    assert!(done.unwrap().success(), "{test}");
    false
}

fn wait_for(socket: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while connect(socket).is_err() {
        assert!(Instant::now() < deadline, "the service did not show up");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn terminal_answers_with_what_is_in_the_folder() {
    let place = Place::new("terminal");
    assert_eq!(place.ask(&["foto"]).0, 8, "no service at all");
    fs::write(place.at("ação.txt"), "a nota fiscal da ação").unwrap();
    fs::write(place.at("PRAIA.jpg"), "x".repeat(5000)).unwrap();
    fs::write(place.at(".escondido"), "").unwrap();
    fs::create_dir_all(place.at("sub pasta/mais fundo")).unwrap();
    fs::write(place.at("sub pasta/nota.txt"), "x".repeat(300)).unwrap();
    symlink("sub pasta", place.at("atalho")).unwrap();
    fs::write(place.at("a\\b:c.txt"), "").unwrap();
    let odd = place.folder.join(OsStr::from_bytes(b"latin-\xE9.txt"));
    fs::write(&odd, "").unwrap();
    place.serve();
    place.agree("first read");

    let folder = place.folder.to_str().unwrap();
    let path = |name: &str| format!("{folder}/{name}");
    let here = ["-path", folder];
    let ask = |words: &[&str]| place.lines(&[&here, words].concat());
    assert_eq!(ask(&["acao"]), [path("ação.txt")]);
    assert_eq!(ask(&["praia"]), [path("PRAIA.jpg")]);
    assert_eq!(ask(&["-i", "praia"]), [""; 0]);
    assert_eq!(
        ask(&["-ad"]),
        [
            path("mais fundo").replace("mais", "sub pasta/mais"),
            path("sub pasta")
        ]
    );
    assert_eq!(
        ask(&["-parent", &path("sub pasta"), "-a-d"]),
        [path("sub pasta/nota.txt")]
    );
    assert_eq!(
        ask(&["ext:txt", "-sort", "size", "-n", "1", "-name", "-csv"]),
        ["name", "nota.txt"]
    );
    assert_eq!(ask(&["-get-total-size", "ext:jpg"]), ["5000"]);
    assert_eq!(
        ask(&["-get-result-count"]),
        [place.real().len().to_string()]
    );
    assert_eq!(ask(&["b:c"]), [path("a\\b:c.txt")]);
    let link = place.lines(&["-path", &path("atalho"), "nota"]);
    assert_eq!(
        link,
        [path("sub pasta/nota.txt")],
        "the link leads to the folder"
    );

    // A name that isn't text comes out with its bytes, or nobody would find the file anymore.
    let (code, raw) = place.ask(&["-path", folder, "latin"]);
    assert_eq!(
        (code, raw),
        (0, [odd.as_os_str().as_bytes(), b"\n"].concat())
    );

    let sheet = place.own.join("lista.csv");
    let sheet = sheet.to_str().unwrap();
    assert_eq!(ask(&["-export-csv", sheet, "-name", "nota"]), [""; 0]);
    assert_eq!(fs::read_to_string(sheet).unwrap(), "name\nnota.txt\n");

    // The folders the user took out of the search in the window don't show here either, unless they ask for everything.
    let config = place.own.join("snout");
    fs::create_dir(&config).unwrap();
    let inside = place.at("sub pasta/mais fundo");
    assert_eq!(ask(&["-path", folder, "fundo"]).len(), 1);
    fs::write(
        config.join("excluded"),
        place.at("sub pasta").as_os_str().as_bytes(),
    )
    .unwrap();
    assert_eq!(ask(&["-path", folder, "fundo"]), [""; 0]);
    let whole = ask(&["-all", "-path", folder, "fundo"]);
    assert_eq!(whole, [inside.to_str().unwrap()]);

    // The open counts the window recorded work as a search, a column and an order.
    let run = |count: u32, path: &str| format!("{count} 1735000000 {path}\0");
    let opened = [run(3, &path("PRAIA.jpg")), run(1, &path("ação.txt"))];
    fs::write(config.join("opened"), opened.concat()).unwrap();
    assert_eq!(ask(&["aberturas:3"]), [path("PRAIA.jpg")]);
    assert_eq!(ask(&["aberto:hoje"]), [""; 0]);
    let most = ["-sort", "run-count-descending", "-n", "3"];
    let columns = ["-name", "-run-count", "-csv", "-no-header"];
    let lines = ask(&[&most[..], &columns, &["ext:jpg;txt"]].concat());
    assert_eq!(lines[..2], ["PRAIA.jpg,3", "ação.txt,1"]);
    assert!(lines[2].ends_with(",0"), "never opened: {}", lines[2]);
    assert_eq!(place.ask(&["não existe", "-no-result-error"]).0, 9);
}

/// The window only knows why a disk didn't leave by the number this program ends with.
#[test]
fn failed_request_gives_the_reason_in_the_number() {
    let place = Place::new("motivo");
    let ask = |words: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_snout-service"));
        command.args(words).env("SNOUT_TEST_PIPE", place.socket());
        command.output().unwrap().status.code().unwrap()
    };
    let wrong = ["leave-out", "/pasta que não existe"];
    assert_eq!(ask(&wrong), libc::ENOENT, "there is no service");
    place.serve();
    place.agree("first read");
    // SAFETY: the call receives nothing.
    let is_admin = unsafe { libc::geteuid() } == 0;
    let denied = if is_admin { libc::ENODEV } else { libc::EACCES };
    assert_eq!(ask(&wrong), denied);
    assert_eq!(ask(&["disks"]), 0);
}

/// A list made here comes back the same, without the service and without the files.
#[test]
fn saved_list_opens_in_terminal_and_for_the_window() {
    let place = Place::new("lista");
    for name in ["Praia.jpg", "praia.jpg", "ação, a\\b.txt"] {
        fs::write(place.at(name), [0; 7]).unwrap();
    }
    fs::create_dir(place.at("vazia")).unwrap();
    place.serve();
    place.agree("first read");
    let folder = place.folder.to_str().unwrap();
    let list = place.own.join("HD antigo.efu");
    let list = list.to_str().unwrap();
    assert_eq!(
        place.lines(&["-path", folder, "-export-efu", list]),
        [""; 0]
    );
    let sheet = ["-csv", "-name", "-folder", "-size", "-date"];
    let before = place.lines(&[&["-path", folder], &sheet[..]].concat());
    assert_eq!(before.len(), 5);
    for name in ["Praia.jpg", "praia.jpg"] {
        fs::remove_file(place.at(name)).unwrap();
    }

    let nowhere = |words: &[&str]| {
        let done = Command::new(PROGRAM)
            .args(["-filelist", list])
            .args(words)
            .env("SNOUT_TEST_PIPE", "/nada")
            .env("XDG_CACHE_HOME", place.own.join("cache"))
            .output()
            .unwrap();
        let text = String::from_utf8([done.stdout, done.stderr].concat()).unwrap();
        (done.status.code().unwrap(), text)
    };
    let (code, text) = nowhere(&sheet);
    assert_eq!(
        (code, text.lines().collect::<Vec<_>>()),
        (0, {
            let all = before.iter().map(|line| &**line);
            all.collect()
        })
    );
    assert_eq!(nowhere(&["-get-result-count", "-i", "Praia"]).1, "1\n");
    let left = fs::read_dir(place.own.join("cache/snout")).unwrap();
    assert_eq!(left.count(), 0, "the index of the list was left behind");
    let mode = fs::metadata(place.own.join("cache/snout")).unwrap();
    assert_eq!(mode.permissions().mode() & 0o777, 0o700);

    // The window doesn't have the search engine, and asks `snout-cli` to serve its list.
    let lent = Lent::open(Path::new(PROGRAM), Path::new(list)).unwrap();
    let search = Search {
        text: "ext:jpg".to_owned(),
        ..Search::default()
    };
    let found = seek(lent.pipe(), Path::new(""), search, None).ok().unwrap();
    assert_eq!((found.total, found.space), (2, 14));
    let socket = PathBuf::from(lent.pipe());
    let mode = fs::metadata(&socket).unwrap().permissions().mode();
    assert_eq!(
        mode & 0o777,
        0o600,
        "another account could get into this socket"
    );
    let name = socket.file_name().unwrap().to_owned();
    let index = snout::prefs::cache().join(name).with_extension("snout");
    assert!(index.exists());
    drop(lent);
    assert!(!index.exists() && !socket.exists());

    fs::write(list, "qualquer coisa").unwrap();
    let (code, text) = nowhere(&[]);
    assert!(code == 1 && text.contains("HD antigo.efu"), "{text}");
    let open = |path: &str| Lent::open(Path::new(PROGRAM), Path::new(path)).err();
    let kind = |path: &str| open(path).unwrap().kind();
    assert_eq!(kind(list), io::ErrorKind::InvalidData);
    assert_eq!(kind("/nada.efu"), io::ErrorKind::NotFound);
}

/// What is only known by opening each file, from the search to the column, with the real helpers.
#[test]
fn terminal_searches_inside_the_files() {
    let place = Place::new("dentro");
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    for name in ["photo.jpg", "sound.wav", "letter.docx", "text.pdf"] {
        fs::copy(samples.join(name), place.at(name)).unwrap();
    }
    fs::write(place.at("ação.txt"), "a nota fiscal da ação").unwrap();
    fs::write(place.at("outra.txt"), "nada disso").unwrap();
    fs::write(place.at("falsa.jpg"), "isto não é uma foto").unwrap();
    let odd = place.folder.join(OsStr::from_bytes(b"latin-\xE9.txt"));
    fs::write(&odd, "outra nota fiscal").unwrap();
    symlink("ação.txt", place.at("atalho.txt")).unwrap();
    let pipe = std::ffi::CString::new(place.at("cano.txt").as_os_str().as_bytes()).unwrap();
    // SAFETY: the path ends in zero.
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    place.serve();
    place.agree("first read");

    let folder = place.folder.to_str().unwrap();
    let path = |name: &str| format!("{folder}/{name}");
    let ask = |words: &[&str]| place.lines(&[&["-path", folder], words].concat());
    // The symbolic link and the pipe are left out, and a name that isn't text doesn't get in the way.
    assert_eq!(
        ask(&["conteúdo:\"nota fiscal\"", "-get-result-count"]),
        ["2"]
    );
    assert_eq!(
        ask(&["ação", "conteúdo:\"NOTA fiscal\""]),
        [path("ação.txt")]
    );
    assert_eq!(
        ask(&["ext:txt", "!conteúdo:nota", "ação|outra"]),
        [path("outra.txt")]
    );
    assert_eq!(ask(&["ext:docx", "conteúdo:zzz"]), [""; 0]);

    assert_eq!(ask(&["largura:48", "altura:<40"]), [path("photo.jpg")]);
    assert_eq!(ask(&["câmera:focinho"]), [path("photo.jpg")]);
    let columns = [
        "-name",
        "-width",
        "-dimensions",
        "-csv",
        "-no-header",
        "photo|sound",
    ];
    assert_eq!(ask(&columns), ["photo.jpg,48,48 x 32", "sound.wav,,"]);
    let sum = "21cbd33a6b3cfdb0fc4f2e9ec1f8b9d5";
    assert_eq!(ask(&[&format!("md5:{sum}")]), [""; 0]);
    let sums = ask(&["-md5", "-no-header", "-csv", "ação"]);
    assert_eq!(
        ask(&[&format!("md5:{}", &sums[0][..32])]),
        [path("ação.txt")]
    );
    // What doesn't have the property goes to the end, whatever the direction.
    for way in ["-ascending", "-descending"] {
        let all = ask(&["-sort", "width", way, "-name", "!latin"]);
        assert_eq!(all[0], "photo.jpg", "{way}");
        assert_eq!(all.len(), place.real().len() - 1);
    }

    // What couldn't be read is said, instead of passing for a file without the property.
    let done = place.ask(&["-path", folder, "ext:jpg", "largura:>100"]);
    let said = String::from_utf8(done.1).unwrap();
    assert_eq!((done.0, said.trim()), (0, "1 não pôde ser lido"));
}

#[test]
#[ignore = "needs an administrator"]
fn real_service_follows_the_disk() {
    if !is_alone("real_service_follows_the_disk") {
        return;
    }
    let place = Place::new("servico");
    fs::create_dir_all(place.at("antes/dentro")).unwrap();
    fs::write(place.at("antes/dentro/1.txt"), "um").unwrap();
    let (own, socket) = (place.own.clone(), place.socket());
    std::thread::spawn(move || service::attend(&own, &socket).unwrap());
    wait_for(&place.socket());
    place.agree("first read");

    fs::write(place.at("novo.txt"), "novo").unwrap();
    place.agree("file created");
    fs::write(place.at("novo.txt"), "bem maior do que era").unwrap();
    place.agree("file that grew");
    fs::rename(place.at("antes"), place.at("depois")).unwrap();
    fs::write(place.at("depois/dentro/2.txt"), "dois").unwrap();
    place.agree("folder with another name");
    fs::hard_link(place.at("novo.txt"), place.at("depois/copia.txt")).unwrap();
    place.agree("two names of the same file");
    fs::write(place.at("depois/copia.txt"), "muda nos dois nomes").unwrap();
    // The system only tells of the name through which the file changed. The other waits for someone to touch it, or for the service to compare everything again.
    place.agree_except("file changed through one of its names", &["novo.txt"]);
    let mode = fs::metadata(place.at("novo.txt")).unwrap().permissions();
    fs::set_permissions(place.at("novo.txt"), mode).unwrap();
    place.agree("someone touched the other name");
    fs::write(place.at(".rascunho"), "salvo por cima").unwrap();
    fs::rename(place.at(".rascunho"), place.at("novo.txt")).unwrap();
    place.agree("file saved over");
    fs::write(place.folder.join(OsStr::from_bytes(b"latin-\xE9")), "").unwrap();
    place.agree("name that is not text");
    // Whoever opened the folder can also know what happened in it, and saving over is not a change.
    let story = [
        (Event::Created, "novo.txt"),
        (Event::Renamed, "depois"),
        (Event::Created, "2.txt"),
        (Event::Created, "copia.txt"),
    ];
    let news = place.news_as(None, "!latin");
    assert_eq!(news, story.map(|(event, name)| (event, name.to_owned())));
    for at in 0..2000 {
        fs::create_dir_all(place.at(&format!("muitos/{at}/a/b"))).unwrap();
        fs::write(place.at(&format!("muitos/{at}/a/b/{at}.txt")), "x").unwrap();
    }
    place.agree("thousands of folders at once");
    fs::rename(place.at("muitos"), place.at("depois/muitos")).unwrap();
    fs::remove_dir_all(place.at("depois/muitos/7")).unwrap();
    place.agree("many things that moved");
    fs::remove_dir_all(place.at("depois")).unwrap();
    place.agree("folder deleted");
}

/// A disk inside a file, mounted for as long as this exists.
struct Image(PathBuf);

impl Image {
    fn mount(file: &Path, point: &Path) -> Self {
        fs::create_dir_all(point).unwrap();
        let run = |program: &str, words: &[&OsStr]| {
            let done = Command::new(program).args(words).status().unwrap();
            assert!(done.success(), "{program}");
        };
        if !file.exists() {
            fs::File::create(file).unwrap().set_len(8 << 20).unwrap();
            run("mkfs.ext4", &["-q".as_ref(), file.as_ref()]);
        }
        let how = ["-o", "loop"].map(OsStr::new);
        run("mount", &[how[0], how[1], file.as_ref(), point.as_ref()]);
        Self(point.to_owned())
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        // It only comes out if nobody has anything open in it, and that is under test too.
        let done = Command::new("umount").arg(&self.0).status();
        if !std::thread::panicking() {
            assert!(done.unwrap().success(), "someone still holds the disk");
        }
    }
}

/// Taking out and putting back a real disk, and the computer's root, with the real service.
/// A list on screen with this search, which passes on each warning that something may have changed in it. The first one only says that it is listening.
fn listen(socket: &str, text: &str, mut warned: impl FnMut()) {
    let talk = |stream: &mut snout::pipe::Stream, ask: Ask, list: u64| {
        let request = Request {
            ask,
            list,
            first: 0,
            count: 10,
        };
        write_message(stream, &request.encode()).unwrap();
        Reply::decode(&read_message(stream, MAX_REPLY).unwrap().unwrap()).unwrap()
    };
    let (mut window, mut ear) = (connect(socket).unwrap(), connect(socket).unwrap());
    let search = Search {
        text: text.into(),
        ..Search::default()
    };
    let Reply::Results(found) = talk(&mut window, Ask::Search(search), 0) else {
        panic!("expected results");
    };
    assert_eq!(talk(&mut ear, Ask::Listen, found.list), Reply::Done);
    warned();
    while let Ok(Some(_)) = read_message(&mut ear, MAX_REPLY) {
        warned();
        let again = talk(&mut window, Ask::Refresh(Default::default()), found.list);
        assert!(
            matches!(again, Reply::Results(_) | Reply::Same),
            "{again:?}"
        );
    }
}

#[test]
#[ignore = "needs an administrator"]
fn window_shows_a_new_file_at_once() {
    if !is_alone("window_shows_a_new_file_at_once") {
        return;
    }
    let place = Place::new("aviso");
    let (open, shut) = (place.at("aberta"), place.at("fechada"));
    for (folder, mode) in [(&open, 0o755), (&shut, 0o700)] {
        fs::create_dir(folder).unwrap();
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    }
    let (own, socket) = (place.own.clone(), place.socket());
    std::thread::spawn(move || service::attend(&own, &socket).unwrap());
    wait_for(&place.socket());
    place.agree("first read");

    let window = client::Client::start(place.socket(), || ());
    let search = |text: &str| Search {
        text: text.into(),
        ..Search::default()
    };
    window.search(search("snout-aviso"));
    let took = |total: u32| {
        let began = Instant::now();
        while window.view().total != total {
            assert!(
                began.elapsed() < Duration::from_secs(20),
                "{total} never came"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        began.elapsed()
    };
    let mut times = Vec::new();
    for at in 1..=6 {
        std::thread::sleep(Duration::from_millis(330));
        fs::write(shut.join(format!("snout-aviso-{at}.txt")), "").unwrap();
        times.push(took(at));
    }
    for at in (0..6).rev() {
        std::thread::sleep(Duration::from_millis(330));
        fs::remove_file(shut.join(format!("snout-aviso-{}.txt", at + 1))).unwrap();
        times.push(took(at));
    }
    println!("{times:?}");
    times.sort();
    // Asking once a second, as before, takes half a second on average.
    assert!(times[8] < Duration::from_millis(150), "{times:?}");

    // Another account, with its own list on screen.
    let ((tell, told), socket) = (channel(), place.socket());
    let other = Some((61_002, vec![61_002]));
    std::thread::spawn(move || {
        acting_as(other, move || {
            listen(&socket, "praia", || tell.send(()).unwrap())
        })
    });
    let is_warned = |patience| told.recv_timeout(Duration::from_millis(patience)).is_ok();
    assert!(is_warned(10_000), "it is not listening");
    fs::write(shut.join("praia.txt"), "").unwrap();
    assert!(!is_warned(700), "it was told of a file it can't see");
    fs::write(open.join("praia.txt"), "").unwrap();
    assert!(is_warned(10_000), "it was not told");
    fs::remove_file(shut.join("praia.txt")).unwrap();
    assert!(!is_warned(700), "it was told of a file it couldn't see");
}

#[test]
#[ignore = "needs an administrator"]
fn real_disk_leaves_and_returns() {
    if !is_alone("real_disk_leaves_and_returns") {
        return;
    }
    let place = Place::new("discos");
    let (file, point) = (place.own.join("disco.img"), place.at("disco"));
    let disk = Image::mount(&file, &point);
    fs::write(point.join("snout-dentro.txt"), "um").unwrap();
    fs::write(place.at("snout-fora.txt"), "dois").unwrap();
    let (own, socket) = (place.own.clone(), place.socket());
    std::thread::spawn(move || service::attend(&own, &socket).unwrap());
    wait_for(&place.socket());
    place.agree("first read");
    let pipe = place.socket();
    let number = |path: &Path| snout::linux::mounts::number(path.as_os_str().as_bytes());
    let (this, root) = (number(&point), number(Path::new("/")));
    let standing = |serial: u32| {
        let disks = client::disks(&pipe).unwrap();
        let disk = disks.iter().find(|disk| disk.serial == serial);
        disk.map(|disk| (disk.standing, disk.has_journal))
    };
    let until = |context: &str, is_done: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !is_done() {
            assert!(Instant::now() < deadline, "{context}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let find = |words: &[&str]| place.lines(&[&["-name"], words].concat());
    let both = ["snout-dentro.txt", "snout-fora.txt"];
    let inside = ["-path", place.folder.to_str().unwrap(), "ext:txt"];
    assert_eq!(standing(this), Some((Standing::Ready, true)));

    let asked = pipe.clone();
    let denied = acting_as(Some((61_001, vec![61_001])), move || {
        client::alter(&asked, Alter::LeaveOut(this)).unwrap_err()
    });
    assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);

    client::alter(&pipe, Alter::LeaveOut(this)).unwrap();
    until("the disk leaves", &|| find(&inside) == both[1..]);
    assert_eq!(standing(this).unwrap().0, Standing::Out);
    fs::write(point.join("snout-novo.txt"), "três").unwrap();
    fs::write(place.at("snout-outro.txt"), "quatro").unwrap();
    until("changes outside it keep arriving", &|| {
        find(&inside) == ["snout-fora.txt", "snout-outro.txt"]
    });
    let kept = fs::read_to_string(place.own.join("left-out")).unwrap();
    assert_eq!(Path::new(&kept), point);
    drop(disk);
    until("no disk there", &|| standing(this).is_none());
    let disk = Image::mount(&file, &point);
    until("the same disk again", &|| standing(this).is_some());
    assert_eq!(standing(this).unwrap().0, Standing::Out, "it stays out");

    client::alter(&pipe, Alter::TakeIn(this)).unwrap();
    until("the disk comes back", &|| find(&inside).len() == 4);
    // The files show up a little before the reading is over.
    until("it is ready", &|| {
        standing(this) == Some((Standing::Ready, true))
    });
    fs::remove_file(point.join("snout-novo.txt")).unwrap();
    until("its notices too", &|| find(&inside).len() == 3);

    // Without the root only the folders that lead to the other disks remain.
    let is_apart = standing(number(Path::new("/tmp"))).is_some();
    let has_etc = || !find(&["-path", "/etc", "hostname"]).is_empty();
    if is_apart {
        assert!(has_etc());
        client::alter(&pipe, Alter::LeaveOut(root)).unwrap();
        until("the root leaves", &|| {
            !has_etc() && standing(root).unwrap().0 == Standing::Out
        });
        assert_eq!(find(&inside).len(), 3);
        client::alter(&pipe, Alter::TakeIn(root)).unwrap();
        until("the root comes back", &|| {
            has_etc() && standing(root).unwrap().0 == Standing::Ready
        });
        place.agree("everything back");
    }
    drop(disk);
}

/// Does this as an account with its groups.
fn acting_as<T: Send + 'static>(
    who: Option<(u32, Vec<u32>)>,
    act: impl FnOnce() -> T + Send + 'static,
) -> T {
    let run = move || {
        if let Some((user, groups)) = who {
            // SAFETY: the calls go straight to the system, so only this thread, which ends here, switches account.
            let done = unsafe {
                let list = groups.as_ptr();
                [
                    libc::syscall(libc::SYS_setgroups, groups.len(), list),
                    libc::syscall(libc::SYS_setresgid, user, user, user),
                    libc::syscall(libc::SYS_setresuid, user, user, user),
                ]
            };
            assert_eq!(done, [0; 3], "{}", io::Error::last_os_error());
        }
        act()
    };
    std::thread::spawn(run).join().unwrap()
}

/// Permissions granted or denied to a single account, in the format the system stores them.
fn allow(folder: &Path, user: u32, can: u16, group: u16, others: u16) {
    let mut rules = 2u32.to_le_bytes().to_vec();
    let none = u32::MAX;
    for (who, can, id) in [
        (1u16, 7, none),
        (2, can, user),
        (4, group, none),
        (16, 5, none),
        (32, others, none),
    ] {
        rules.extend(who.to_le_bytes());
        rules.extend(can.to_le_bytes());
        rules.extend(id.to_le_bytes());
    }
    let path = std::ffi::CString::new(folder.as_os_str().as_bytes()).unwrap();
    let name = c"system.posix_acl_access".as_ptr();
    // SAFETY: the texts end in zero, and the stated size is that of the rules.
    let ok = unsafe { libc::setxattr(path.as_ptr(), name, rules.as_ptr().cast(), rules.len(), 0) };
    assert_eq!(ok, 0, "{}", io::Error::last_os_error());
}

/// What says what each account can open is the system, with the owner, the groups and the permissions given to a single user.
#[test]
#[ignore = "needs an administrator"]
fn each_account_only_finds_what_it_can_open() {
    if !is_alone("each_account_only_finds_what_it_can_open") {
        return;
    }
    const ANA: u32 = 61_001;
    const BIA: u32 = 61_002;
    const FAMILY: u32 = 61_500;
    let place = Place::new("contas");
    // The service of the other test changes, for this whole process, the permission folders are created with.
    let allow_all = |path: &Path| {
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    allow_all(&place.folder);
    let folder = |name: &str, owner: u32, group: u32, mode: u32| {
        let path = place.at(name);
        fs::create_dir_all(path.join("fundo")).unwrap();
        allow_all(&path.join("fundo"));
        fs::write(path.join("fundo").join(format!("segredo {name}")), "").unwrap();
        chown(&path, Some(owner), Some(group)).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        path
    };
    folder("1 da ana", ANA, ANA, 0o700);
    folder("2 da família", 0, FAMILY, 0o750);
    allow(&folder("3 menos a bia", 0, 0, 0o755), BIA, 0, 5, 5);
    allow(&folder("4 da ana e da bia", ANA, ANA, 0o700), BIA, 5, 0, 0);
    folder("5 só de passagem", 0, 0, 0o711);
    let open = folder("6 de todos", 0, 0, 0o755);
    let secret = open.join("fundo/segredo 6 de todos");
    fs::set_permissions(secret, fs::Permissions::from_mode(0o600)).unwrap();
    let (own, socket) = (place.own.clone(), place.socket());
    // The index belongs only to the administrator, and the socket is beside it.
    allow_all(&own);
    std::thread::spawn(move || service::attend(&own, &socket).unwrap());
    wait_for(&place.socket());
    place.agree("first read");

    let here = place.folder.to_str().unwrap();
    let seen = |who: Option<(u32, &[u32])>| -> String {
        let (code, text) = place.ask_as(who, &["-path", here, "-name", "segredo"]);
        let text = String::from_utf8(text).unwrap();
        assert_eq!(code, 0, "{text}");
        let mut all: Vec<_> = text
            .lines()
            .filter_map(|line| line.split(' ').nth(1))
            .collect();
        all.sort_unstable();
        all.concat()
    };
    let expect = |context: &str, ana: &str, bia: &str, sister: &str| {
        let deadline = Instant::now() + Duration::from_secs(10);
        let wanted = [ana, bia, sister, "123456"].map(str::to_owned);
        loop {
            let groups = [[ANA], [BIA]];
            let family = [BIA, FAMILY];
            let found = [
                seen(Some((ANA, &groups[0]))),
                seen(Some((BIA, &groups[1]))),
                seen(Some((BIA, &family))),
                seen(None),
            ];
            if found == wanted {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{context}: {found:?} instead of {wanted:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    expect("como estavam", "1346", "46", "246");
    for at in fs::read_dir(&place.folder).unwrap() {
        let folder = at.unwrap().path();
        let digit = &folder.file_name().unwrap().to_str().unwrap()[..1];
        fs::write(folder.join(format!("fundo/mudou {digit}")), "").unwrap();
    }
    let told = |who: Option<(u32, &[u32])>| -> String {
        let news = place.news_as(who, "mudou");
        assert!(news.iter().all(|(event, _)| *event == Event::Created));
        let mut all: Vec<_> = news.iter().map(|(_, name)| &name[6..]).collect();
        all.sort_unstable();
        all.concat()
    };
    assert_eq!(told(None), "123456");
    assert_eq!(told(Some((ANA, &[ANA]))), "1346");
    assert_eq!(told(Some((BIA, &[BIA]))), "46");
    assert_eq!(told(Some((BIA, &[BIA, FAMILY]))), "246");
    let names = place.ask_as(Some((BIA, &[])), &["-path", here, "-name", "-ad", "da ana"]);
    let names = String::from_utf8(names.1).unwrap();
    assert_eq!(
        names, "1 da ana\n4 da ana e da bia\n",
        "the name of the folder is in plain sight"
    );
    chown(place.at("1 da ana"), Some(BIA), None).unwrap();
    expect("trocou de dono", "346", "146", "1246");
    let mode = |name: &str, mode| {
        fs::set_permissions(place.at(name), fs::Permissions::from_mode(mode)).unwrap();
    };
    mode("6 de todos", 0o700);
    expect("fechou", "34", "14", "124");
    mode("5 só de passagem", 0o755);
    expect("abriu", "345", "145", "1245");
    fs::rename(
        place.at("1 da ana/fundo"),
        place.at("5 só de passagem/outra"),
    )
    .unwrap();
    expect("saiu da pasta fechada", "1345", "145", "1245");
}

/// A process the test opened, and that doesn't stay when the test ends.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        _ = self.0.kill();
        _ = self.0.wait();
    }
}

/// The service knows who owns the search, and not who is on the other side of the connection. Without a password, only the owner can be there.
#[test]
#[ignore = "needs an administrator"]
fn browser_only_shows_closed_folders_to_their_owner() {
    if !is_alone("browser_only_shows_closed_folders_to_their_owner") {
        return;
    }
    const ANA: u32 = 61_001;
    const BIA: u32 = 61_002;
    let place = Place::new("navegador");
    let shut = |path: &Path, owner: u32| {
        fs::create_dir_all(path).unwrap();
        chown(path, Some(owner), Some(owner)).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    };
    for (name, owner) in [("da ana", ANA), ("da bia", BIA)] {
        shut(&place.at(name), owner);
        fs::write(place.at(name).join(format!("segredo {name}")), "").unwrap();
    }
    for path in [&place.folder, &place.own] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let (own, socket) = (place.own.clone(), place.socket());
    std::thread::spawn(move || service::attend(&own, &socket).unwrap());
    wait_for(&place.socket());
    place.agree("first read");

    let port = {
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        free.local_addr().unwrap().port()
    };
    let home = place.own.join("casa da ana");
    shut(&home, ANA);
    let stored = home.join("snout");
    // A password nobody knows, because here all that matters is that it exists.
    let secret = [&[7; 16][..], &1000u32.to_le_bytes(), &[7; 32]].concat();
    let serve = |marks: u8, secret: &[u8]| {
        let [low, high] = port.to_le_bytes();
        let raw = [&[1, marks, low, high], secret].concat();
        let line: String = raw.iter().map(|byte| format!("{byte:02x}")).collect();
        shut(&stored, ANA);
        fs::write(stored.join("web"), line + "\n").unwrap();
        chown(stored.join("web"), Some(ANA), Some(ANA)).unwrap();
        let server = Command::new(env!("CARGO_BIN_EXE_snout"))
            .arg(snout::web::ARGUMENT)
            .env("XDG_CONFIG_HOME", &home)
            .env("XDG_RUNTIME_DIR", &home)
            .env("SNOUT_PIPE", place.socket())
            .env("LC_ALL", "pt_BR.UTF-8")
            .uid(ANA)
            .gid(ANA)
            .spawn();
        let server = Server(server.unwrap());
        let deadline = Instant::now() + Duration::from_secs(10);
        while TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err() {
            assert!(Instant::now() < deadline, "nobody answered");
            std::thread::sleep(Duration::from_millis(20));
        }
        server
    };
    let get = |who: Option<u32>| {
        acting_as(who.map(|user| (user, vec![user])), move || {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            let host = format!("Host: localhost:{port}\r\n\r\n");
            write!(stream, "GET /?q=segredo&j=1 HTTP/1.1\r\n{host}").unwrap();
            let mut out = String::new();
            stream.read_to_string(&mut out).unwrap();
            out
        })
    };

    let server = serve(1, &[]);
    let hers = get(Some(ANA));
    assert!(hers.starts_with("HTTP/1.1 200 "), "{hers}");
    assert!(hers.contains("segredo da ana") && !hers.contains("segredo da bia"));
    for who in [Some(BIA), None] {
        let theirs = get(who);
        assert!(theirs.starts_with("HTTP/1.1 403 "), "{theirs}");
        assert!(!theirs.contains("segredo da"), "{theirs}");
    }
    drop(server);

    // Open to the network it has a password, which is what decides, and the question reaches anyone.
    let _server = serve(3, &secret);
    for who in [Some(ANA), Some(BIA), None] {
        let answer = get(who);
        assert!(answer.starts_with("HTTP/1.1 401 "), "{answer}");
        assert!(!answer.contains("segredo da"), "{answer}");
    }
}
