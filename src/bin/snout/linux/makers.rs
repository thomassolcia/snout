//! Who makes the thumbnails: the programs the system already has for this, the same ones the file manager calls. Each one says, in a file under `share/thumbnailers`, which types it knows and how to call it.
//!
//! It runs in the [box](snout::linux::cage), which holds only the file and the folder for the answer.

use snout::linux::cage;
use std::collections::HashMap;
use std::ffi::{CString, OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// A file that takes longer than this is not worth the wait.
const PATIENCE: i32 = 10_000;
/// A thumbnail does not come close to this.
const MOST: u64 = 16 << 20;

pub struct Makers {
    /// The words of each command.
    all: Vec<Vec<String>>,
    /// Who takes care of each extension.
    of: HashMap<Vec<u8>, usize>,
}

/// A line of a thumbnailer's file.
fn value<'a>(entry: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = entry.lines();
    lines.find_map(|line| {
        line.trim()
            .strip_prefix(name)?
            .trim_start()
            .strip_prefix('=')
    })
}

/// The command in words. Quotes join those that have spaces.
fn words(line: &str) -> Vec<String> {
    let (mut out, mut word, mut is_in, mut has_word) = (Vec::new(), String::new(), false, false);
    for letter in line.chars() {
        match letter {
            '"' => (is_in, has_word) = (!is_in, true),
            ' ' | '\t' if !is_in => {
                if std::mem::take(&mut has_word) {
                    out.push(std::mem::take(&mut word));
                }
            }
            _ => {
                word.push(letter);
                has_word = true;
            }
        }
    }
    if has_word {
        out.push(word);
    }
    out
}

/// Where programs leave what is for everyone, from the folder that counts most to the one that counts least. The first is the user's.
pub fn data_folders() -> Vec<PathBuf> {
    let of = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    let own = of("XDG_DATA_HOME").map(PathBuf::from);
    let own = own.or_else(|| Some(std::env::home_dir()?.join(".local/share")));
    let shared = of("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    own.into_iter()
        .chain(shared.split(':').map(PathBuf::from))
        .collect()
}

impl Makers {
    /// Looks for the ones on the system.
    pub fn find() -> Self {
        let (mut entries, mut globs) = (Vec::new(), String::new());
        for folder in data_folders() {
            let found = fs::read_dir(folder.join("thumbnailers"));
            let mut paths: Vec<PathBuf> = found
                .into_iter()
                .flatten()
                .flatten()
                .map(|f| f.path())
                .collect();
            paths.sort();
            entries.extend(
                paths
                    .iter()
                    .filter_map(|path| fs::read_to_string(path).ok()),
            );
            globs += &fs::read_to_string(folder.join("mime/globs2")).unwrap_or_default();
        }
        if !cage::is_here() {
            entries.clear();
        }
        Self::read(&entries, &globs, cage::program)
    }

    /// `globs` says what type each extension is, from the one that counts most to the one that counts least.
    fn read(entries: &[String], globs: &str, program: impl Fn(&str) -> Option<String>) -> Self {
        let mut all = Vec::new();
        let mut kinds: HashMap<&str, usize> = HashMap::new();
        for entry in entries {
            let line = value(entry, "Exec").map(words).unwrap_or_default();
            let Some((first, rest)) = line.split_first() else {
                continue;
            };
            let Some(first) = program(first) else {
                continue;
            };
            let line: Vec<String> = [first].into_iter().chain(rest.iter().cloned()).collect();
            all.push(line);
            for kind in value(entry, "MimeType").unwrap_or_default().split(';') {
                if !kind.is_empty() {
                    kinds.entry(kind.trim()).or_insert(all.len() - 1);
                }
            }
        }
        let mut of = HashMap::new();
        for line in globs.lines() {
            let mut parts = line.split(':').skip(1);
            let (Some(kind), Some(ending)) = (parts.next(), parts.next()) else {
                continue;
            };
            let ending = ending
                .strip_prefix("*.")
                .filter(|e| !e.contains(['*', '[', '.']));
            if let (Some(maker), Some(ending)) = (kinds.get(kind), ending) {
                let ending = ending.to_ascii_lowercase().into_bytes();
                of.entry(ending).or_insert(*maker);
            }
        }
        Self { all, of }
    }

    /// Makes one of up to `side` pixels and returns its file.
    pub fn make(&self, path: &[u8], ending: &[u8], side: i32) -> Option<Vec<u8>> {
        let bench = Bench::new()?;
        let line = &self.all[*self.of.get(ending)?];
        // Apart from the extension, the real name is of no interest to whoever is in the box.
        let inside = format!("/tmp/in.{}", String::from_utf8_lossy(ending));
        let mut call = walls();
        call.args([
            OsStr::new("--ro-bind"),
            OsStr::from_bytes(path),
            inside.as_ref(),
        ])
        .args([
            OsStr::new("--bind"),
            bench.0.as_os_str(),
            "/tmp/out".as_ref(),
        ])
        .arg("--")
        .args(line.iter().map(|word| filled(word, &inside, side)))
        .stdout(Stdio::null());
        let is_done = run(call).unwrap_or(false);
        is_done.then(|| read(&bench.0.join(OUT)).ok()).flatten()
    }
}

const OUT: &str = "thumb.png";

/// The folder the program writes the answer into. What it left in it goes away with it.
struct Bench(PathBuf);

impl Bench {
    fn new() -> Option<Self> {
        let mask = std::env::temp_dir().join("snout-XXXXXX");
        let mask = CString::new(mask.into_os_string().into_vec()).ok()?;
        let raw = mask.into_raw();
        // SAFETY: the text is zero-terminated, the call only changes the letters at its end, and it goes back to whoever frees it.
        let (is_made, name) = unsafe { (!libc::mkdtemp(raw).is_null(), CString::from_raw(raw)) };
        is_made.then(|| Self(OsString::from_vec(name.into_bytes()).into()))
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

fn filled(word: &str, inside: &str, side: i32) -> String {
    let mut out = String::with_capacity(word.len());
    let mut letters = word.chars();
    while let Some(letter) = letters.next() {
        if letter != '%' {
            out.push(letter);
            continue;
        }
        match letters.next() {
            Some('u') => out.push_str(&format!("file://{inside}")),
            Some('i') => out.push_str(inside),
            Some('o') => out.push_str(&format!("/tmp/out/{OUT}")),
            Some('s') => out.push_str(&side.to_string()),
            Some('%') => out.push('%'),
            _ => {}
        }
    }
    out
}

/// The box, with what only matters to thumbnailers.
fn walls() -> Command {
    let mut call = cage::new();
    // The list of video formats, which GStreamer would take seconds to rebuild for each file.
    if let Some(home) = std::env::home_dir() {
        let list = home.join(".cache/gstreamer-1.0");
        call.args([
            OsStr::new("--ro-bind-try"),
            list.as_os_str(),
            "/tmp/.cache/gstreamer-1.0".as_ref(),
        ]);
    }
    call.args(["--setenv", "GIO_USE_VFS", "local"]);
    call
}

/// Calls and waits, up to the limit. Says whether it worked.
fn run(mut call: Command) -> io::Result<bool> {
    let mut child = call.spawn()?;
    let is_over = wait(&child).unwrap_or(false);
    if !is_over {
        // Whoever is inside the box goes down with it.
        child.kill()?;
    }
    Ok(child.wait()?.success() && is_over)
}

/// Whether it finished before patience ran out.
fn wait(child: &Child) -> io::Result<bool> {
    // SAFETY: the process is a child of this one and has not been reaped yet, so the number is its own. The descriptor is new and only ours.
    unsafe {
        let raw = libc::syscall(libc::SYS_pidfd_open, child.id() as libc::pid_t, 0);
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let watch = OwnedFd::from_raw_fd(raw as i32);
        let mut one = libc::pollfd {
            fd: watch.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        Ok(libc::poll(&mut one, 1, PATIENCE) > 0)
    }
}

/// Reads the answer. Whoever wrote it may have been taken over by the file it opened, so a symbolic link or a file that never ends will not do.
fn read(path: &Path) -> io::Result<Vec<u8>> {
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)?;
    let about = file.metadata()?;
    if !about.is_file() || about.len() > MOST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut raw = Vec::with_capacity(about.len() as usize);
    file.take(MOST).read_to_end(&mut raw)?;
    Ok(raw)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const GLOBS: &str = "# comentário\n50:image/jpeg:*.jpg\n50:image/jpeg:*.jpeg\n50:video/mp2t:*.ts\n50:text/x-c:*.C:cs\n50:application/pdf:*.pdf\n50:image/png:*.png\n50:text/plain:readme*\n";

    fn entry(exec: &str, kinds: &str) -> String {
        format!("[Thumbnailer Entry]\nTryExec=x\nExec={exec}\nMimeType={kinds}\n")
    }

    #[test]
    fn each_extension_goes_to_who_knows_it() {
        let entries = [
            entry("fotos -s %s %u %o", "image/jpeg;image/png;"),
            entry("sumido %u %o", "application/pdf;"),
            entry("outro %u %o", "image/png;video/mp2t"),
            "[Thumbnailer Entry]\nMimeType=application/pdf\n".to_owned(),
        ];
        let program = |name: &str| (name != "sumido").then(|| format!("/usr/bin/{name}"));
        let makers = Makers::read(&entries, GLOBS, program);
        let who = |ending: &[u8]| makers.of.get(ending).map(|at| makers.all[*at][0].as_str());
        assert_eq!(who(b"jpg"), Some("/usr/bin/fotos"));
        assert_eq!(who(b"jpeg"), Some("/usr/bin/fotos"));
        // With two that will do, the first one wins.
        assert_eq!(who(b"png"), Some("/usr/bin/fotos"));
        assert_eq!(who(b"ts"), Some("/usr/bin/outro"));
        assert_eq!(who(b"pdf"), None);
        assert_eq!(who(b"txt"), None);
    }

    #[test]
    fn command_gets_the_file_and_the_answer_path() {
        let line = words(r#"fazer  --nome="a b" -s %s %u %i %o 100%% %x"#);
        assert_eq!(line[1], "--nome=a b");
        let line: Vec<_> = line
            .iter()
            .map(|word| filled(word, "/tmp/in.jpg", 256))
            .collect();
        let wanted =
            "fazer|--nome=a b|-s|256|file:///tmp/in.jpg|/tmp/in.jpg|/tmp/out/thumb.png|100%|";
        assert_eq!(line.join("|"), wanted);
    }

    /// Whoever calls a program by its path, so the tests do not depend on what is installed.
    pub fn only(ending: &str, line: &str) -> Makers {
        Makers {
            all: vec![words(line)],
            of: HashMap::from([(ending.as_bytes().to_vec(), 0)]),
        }
    }

    /// An empty folder just for this test.
    fn place(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    /// Only with the real box can one know whether it isolates.
    fn has_box() -> bool {
        let can = walls().args(["--", "/usr/bin/true"]).status();
        let can = can.is_ok_and(|status| status.success());
        if !can {
            eprintln!("no bubblewrap on this computer, so the test said nothing");
        }
        can
    }

    #[test]
    fn inside_the_box_there_is_only_the_file_and_the_system() {
        if !has_box() {
            return;
        }
        let folder = place("caixa");
        fs::write(folder.join("segredo.txt"), "não é para ver").unwrap();
        let file = folder.join("foto de teste.jpg");
        fs::write(&file, "conteúdo").unwrap();
        // The program tells what it sees, and tries to change what it received.
        let line = r#"/usr/bin/sh -c "{ cat %i; echo; ls /tmp /home; echo mudou > %i; cat /etc/passwd; ls /sys /proc/1/root/home; grep -c : /proc/net/dev; } > %o 2>/dev/null; true""#;
        let raw = only("jpg", line).make(file.as_os_str().as_bytes(), b"jpg", 256);
        let said = String::from_utf8(raw.unwrap()).unwrap();
        assert_eq!(said, "conteúdo\n/tmp:\nin.jpg\nout\n1\n");
        assert_eq!(fs::read_to_string(&file).unwrap(), "conteúdo");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn answer_that_is_not_a_file_is_refused() {
        if !has_box() {
            return;
        }
        let folder = place("resposta");
        let file = folder.join("a.jpg");
        fs::write(&file, "x").unwrap();
        let path = file.as_os_str().as_bytes();
        for line in [
            r#"/usr/bin/sh -c "ln -s /etc/passwd %o""#,
            r#"/usr/bin/sh -c "mkfifo %o""#,
            r#"/usr/bin/sh -c "mkdir -p %o/a""#,
            r#"/usr/bin/sh -c "echo meio > %o; exit 1""#,
            "/usr/bin/true",
            "/usr/bin/nao-existe-mesmo",
        ] {
            assert_eq!(only("jpg", line).make(path, b"jpg", 256), None, "{line}");
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
