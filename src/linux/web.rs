//! What serving the browser needs from Linux: the file with the choice, the password and the lock that tells who is serving.
//!
//! Only one process serves per user, and the one that knows which it is is the system: the process holds the lock on an empty file, which is released when it ends, however it ends. This way no one has to sit listening for orders, and an old number never passes for that of whoever is running.

use super::ARGUMENT;
use super::stretch;
use crate::linux::start;
use crate::protocol::PIPE;
use crate::{lists, process, shelf};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;

const NAME: &str = "Web";
const LOCK: &str = "snout-web.lock";
/// The name of the file that makes the desktop environment start serving when the user logs in.
const START: &str = "io.github.thomassolcia.Snout.Web";
/// The number the process exits with when the reason is not a system error.
const UNKNOWN: i32 = 255;

/// Where this user's preferences are.
pub fn key() -> String {
    shelf::home()
}

/// How the service is reached. A test build only talks to a service of its own.
pub fn pipe() -> String {
    std::env::var("SNOUT_PIPE").unwrap_or_else(|_| PIPE.to_owned())
}

/// The program that takes over serving.
pub fn program() -> io::Result<PathBuf> {
    process::myself().ok_or(io::ErrorKind::NotFound.into())
}

/// The name of this computer on the network.
pub fn name() -> Option<String> {
    let mut raw = [0u8; 256];
    // SAFETY: the size passed leaves out the last byte, so there is always a zero at the end.
    let ok = unsafe { libc::gethostname(raw.as_mut_ptr().cast(), raw.len() - 1) };
    let end = raw.iter().position(|byte| *byte == 0)?;
    let name = str::from_utf8(&raw[..end]).ok()?;
    (ok == 0 && !name.is_empty()).then(|| name.to_owned())
}

/// What was saved, if anything. It is the same thing Windows puts in the registry, written as letters.
pub fn read(key: &str) -> Option<Vec<u8>> {
    let lines = lists::load(key, NAME).ok()?;
    let text = lines.first()?.as_bytes();
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let pairs = text.as_chunks::<2>();
    let bytes = pairs.0.iter();
    let bytes = bytes.map(|[high, low]| Some((digit(*high)? * 16 + digit(*low)?) as u8));
    bytes.collect::<Option<_>>().filter(|_| pairs.1.is_empty())
}

/// Saves or, with nothing, deletes.
pub fn write(key: &str, raw: Option<&[u8]>) -> io::Result<()> {
    let line = |raw: &[u8]| raw.iter().map(|byte| format!("{byte:02x}")).collect();
    lists::save(key, NAME, raw.map(line).as_slice())
}

/// Makes the desktop environment start serving when the user logs in, or stop doing that.
pub fn save_start(program: Option<&Path>) -> io::Result<()> {
    let program = program.map(|program| program.to_string_lossy());
    start::save(START, program.as_deref(), ARGUMENT)
}

pub fn listen(place: Ipv4Addr, port: u16) -> io::Result<TcpListener> {
    TcpListener::bind((place, port))
}

/// The lock is kept where other accounts cannot get in.
fn place() -> PathBuf {
    shelf::runtime().join(LOCK)
}

/// Asks for the lock or asks about it. The system returns who holds it.
fn lock(file: &File, what: libc::c_int) -> io::Result<libc::flock> {
    // SAFETY: the structure only has numbers, and zero in them means the whole file.
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = libc::F_WRLCK as _;
    // SAFETY: the file is open, and the structure lives for the duration of the call.
    match unsafe { libc::fcntl(file.as_raw_fd(), what, &mut lock) } {
        -1 => Err(io::Error::last_os_error()),
        _ => Ok(lock),
    }
}

/// The process that is serving.
fn holder() -> Option<libc::pid_t> {
    let file = File::open(place()).ok()?;
    let lock = lock(&file, libc::F_GETLK).ok()?;
    (lock.l_type != libc::F_UNLCK as libc::c_short).then_some(lock.l_pid)
}

/// Whether anyone is serving.
pub fn is_up() -> bool {
    holder().is_some()
}

/// Kills whoever is serving and waits for it to end, so the port is already free.
pub fn stop() {
    const PATIENCE: i32 = 2000;
    // The number of one that is out of our reach, as on another machine that shares the same folder, is not positive.
    let Some(pid) = holder().filter(|pid| *pid > 0) else {
        return;
    };
    // SAFETY: the call only takes numbers, and what it opens gets a single owner.
    let handle = unsafe {
        match libc::syscall(libc::SYS_pidfd_open, pid, 0) {
            -1 => return,
            handle => OwnedFd::from_raw_fd(handle as i32),
        }
    };
    // If it still holds the lock, it is the one we opened, and not another that inherited the number.
    if holder() != Some(pid) {
        return;
    }
    let handle = handle.as_raw_fd();
    let mut wait = libc::pollfd {
        fd: handle,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: the process is open, the null address means an ordinary signal, and the structure lives for the duration of the wait.
    unsafe {
        let none = std::ptr::null::<libc::siginfo_t>();
        libc::syscall(libc::SYS_pidfd_send_signal, handle, libc::SIGTERM, none, 0);
        libc::poll(&mut wait, 1, PATIENCE);
    }
}

/// The number the serving process exits with, so whoever opened it knows why it did not work. System errors fit in it.
pub fn code(error: &io::Error) -> i32 {
    error.raw_os_error().unwrap_or(UNKNOWN)
}

fn reason(status: io::Result<ExitStatus>) -> io::Error {
    let code = status.ok().and_then(|status| status.code());
    match code.filter(|code| ![0, UNKNOWN].contains(code)) {
        Some(code) => io::Error::from_raw_os_error(code),
        None => io::ErrorKind::Other.into(),
    }
}

/// Opens the serving process. What comes back says why it ended, if it did.
pub fn launch(program: &Path) -> io::Result<impl FnMut() -> Option<io::Error>> {
    let mut command = Command::new(program);
    command.arg(ARGUMENT).process_group(0).stdin(Stdio::null());
    command.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.env_remove("XDG_ACTIVATION_TOKEN").spawn()?;
    let (tell, told) = mpsc::channel();
    // Someone has to wait for it while the window is open, otherwise the dead process stays in the system's list.
    let wait = move || _ = tell.send(child.wait());
    std::thread::Builder::new()
        .stack_size(64 << 10)
        .spawn(wait)?;
    Ok(move || told.try_recv().ok().map(reason))
}

/// Announces that the port is ours, with the lock, and serves until someone kills the process.
pub fn stay(serve: impl FnOnce()) -> io::Result<()> {
    crate::memory::share_one_heap();
    let place = place();
    if let Some(folder) = place.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false).mode(0o600);
    let file = options.open(place)?;
    lock(&file, libc::F_SETLK)?;
    // In the folder it was opened from, it would not let the USB stick that folder is on be ejected.
    std::env::set_current_dir("/")?;
    crate::memory::give_back();
    serve();
    Ok(())
}

pub fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut out = [0; N];
    // SAFETY: the destination has the size passed.
    let len = unsafe { libc::getrandom(out.as_mut_ptr().cast(), N, 0) };
    if usize::try_from(len) != Ok(N) {
        return Err(io::Error::last_os_error());
    }
    Ok(out)
}

/// The slow password computation, PBKDF2 with SHA-256.
pub fn stretch(password: &str, salt: &[u8], rounds: u32) -> io::Result<[u8; 32]> {
    Ok(stretch::stretch(password.as_bytes(), salt, rounds))
}

/// How the system's connection tables write an address: the numbers from memory, four bytes at a time.
fn written(address: &[u8], port: u16) -> String {
    let words = address.as_chunks::<4>().0.iter();
    let words = words.map(|word| format!("{:08X}", u32::from_ne_bytes(*word)));
    format!("{}:{port:04X}", words.collect::<String>())
}

/// The account that owns the `from` end of a connection to `to`, in one of these tables.
fn owner(table: impl BufRead, from: &str, to: &str) -> Option<u32> {
    table.lines().map_while(Result::ok).find_map(|line| {
        let mut words = line.split_whitespace().skip(1);
        if (words.next()?, words.next()?) != (from, to) {
            return None;
        }
        words.nth(4)?.parse().ok()
    })
}

/// Whether whoever asked is another account on this computer, or if it could not be found out.
///
/// The service shows each account only what it can open, and the one asking it here is this user. Answering someone else would show them this user's closed folders. Not even the administrator gets through: a program of theirs may just be passing on someone else's request.
pub fn is_stranger(stream: &TcpStream) -> bool {
    // The table may change while it is being read, and a line may be lost midway.
    const TRIES: usize = 3;
    let (Ok(SocketAddr::V4(from)), Ok(SocketAddr::V4(to))) =
        (stream.peer_addr(), stream.local_addr())
    else {
        return true;
    };
    let ends = [from, to];
    // A program that speaks both protocols shows up in the second one, with the old address written inside a new one.
    let old = ends.map(|end| written(&end.ip().octets(), end.port()));
    let new = ends.map(|end| written(&end.ip().to_ipv6_mapped().octets(), end.port()));
    let tables = [("/proc/net/tcp", old), ("/proc/net/tcp6", new)];
    let look = |(table, [from, to]): &(&str, [String; 2])| {
        owner(BufReader::new(File::open(table).ok()?), from, to)
    };
    let found = (0..TRIES).find_map(|_| tables.iter().find_map(look));
    // SAFETY: the call takes nothing.
    found != Some(unsafe { libc::getuid() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    #[test]
    fn broken_choice_is_not_read() {
        let key = TestKey::new("web-linux");
        write(&key.0, Some(&[1, 0xAB, 0])).unwrap();
        assert_eq!(read(&key.0), Some(vec![1, 0xAB, 0]));
        assert_eq!(lists::load(&key.0, NAME).unwrap(), ["01ab00"]);
        for text in ["01a", "01zz", "+1", "ção", "01 ab"] {
            lists::save(&key.0, NAME, &[text.to_owned()]).unwrap();
            assert_eq!(read(&key.0), None, "{text}");
        }
        write(&key.0, None).unwrap();
        assert_eq!(read(&key.0), None);
    }

    #[test]
    fn computer_name_comes_from_the_system() {
        let known = fs::read_to_string("/proc/sys/kernel/hostname").unwrap();
        assert_eq!(name().as_deref(), Some(known.trim()));
    }

    #[test]
    fn random_numbers_do_not_repeat() {
        assert_ne!(random::<32>().unwrap(), random::<32>().unwrap());
    }

    #[test]
    fn port_of_another_program_is_reported() {
        for (theirs, ours) in [
            (Ipv4Addr::LOCALHOST, Ipv4Addr::UNSPECIFIED),
            (Ipv4Addr::UNSPECIFIED, Ipv4Addr::LOCALHOST),
        ] {
            let other = TcpListener::bind((theirs, 0)).unwrap();
            let error = listen(ours, other.local_addr().unwrap().port()).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
            assert_eq!(code(&error), libc::EADDRINUSE);
        }
    }

    #[test]
    fn reason_round_trips_through_the_exit_code() {
        use std::os::unix::process::ExitStatusExt;
        let back = |error: &io::Error| reason(Ok(ExitStatus::from_raw(code(error) << 8)));
        let taken = io::Error::from_raw_os_error(libc::EADDRINUSE);
        assert_eq!(back(&taken).kind(), io::ErrorKind::AddrInUse);
        for error in [
            back(&io::ErrorKind::NotFound.into()),
            reason(Ok(ExitStatus::from_raw(libc::SIGKILL))),
            reason(Ok(ExitStatus::from_raw(0))),
        ] {
            assert_eq!(error.kind(), io::ErrorKind::Other);
        }
    }

    #[test]
    fn connection_owner_comes_from_the_system_table() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
            \x20  0: 0100007F:2081 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 23456 1 0 100 0 0 10 0\n\
            \x20  1: 0100007F:2081 0100007F:B2C4 01 00000000:00000000 00:00000000 00000000  1000        0 23458 1 0 20 4 0 10 -1\n\
            \x20  2: 0100007F:B2C4 0100007F:2081 01 00000000:00000000 00:00000000 00000000  1001        0 23457 1 0 20 4 0 10 -1\n";
        let find = |from, to| owner(table.as_bytes(), from, to);
        // Our end is there too, with our number, and cannot answer for the other one.
        assert_eq!(find("0100007F:B2C4", "0100007F:2081"), Some(1001));
        assert_eq!(find("0100007F:2081", "0100007F:B2C4"), Some(1000));
        assert_eq!(find("0100007F:B2C5", "0100007F:2081"), None);
        assert_eq!(owner(&b"lixo\n0: a"[..], "a", "b"), None);
    }

    #[test]
    fn own_account_is_not_a_stranger() {
        let listener = listen(Ipv4Addr::LOCALHOST, 0).unwrap();
        let port = listener.local_addr().unwrap().port();
        let new = Ipv4Addr::LOCALHOST.to_ipv6_mapped();
        for place in [
            SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            SocketAddr::from((new, port)),
        ] {
            let _client = TcpStream::connect(place).unwrap();
            let (stream, _) = listener.accept().unwrap();
            assert!(!is_stranger(&stream), "{place}");
        }
    }
}
