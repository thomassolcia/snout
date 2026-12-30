//! The process that serves the browser on Linux, opened and closed as the window does: the saved choice, the port, the lock and starting with the session.
//!
//! What the user chose is in folders given by variables of the whole process. So each test calls itself with those of a made-up person, and the real ones are not touched.

#![cfg(target_os = "linux")]

#[path = "common/folder.rs"]
mod folder;

use snout::web::{self, Config, Secret};
use std::fs;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const PROGRAM: &str = env!("CARGO_BIN_EXE_snout");
/// Tells the test that it already is the made-up person, and which folder is theirs.
const PERSON: &str = "SNOUT_TEST_PERSON";

/// The folder of the made-up person. `None` for whoever only created it, and then the test has already been done by the other process.
fn person(test: &str) -> Option<PathBuf> {
    if let Some(folder) = std::env::var_os(PERSON) {
        return Some(folder.into());
    }
    let folder = std::env::temp_dir().join(format!("snout-acesso-{test}-{}", std::process::id()));
    fs::create_dir_all(folder.join("sessao")).unwrap();
    let done = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--include-ignored", "--nocapture"])
        .env(PERSON, &folder)
        .env("XDG_CONFIG_HOME", folder.join("config"))
        .env("XDG_RUNTIME_DIR", folder.join("sessao"))
        .env("SNOUT_PIPE", folder.join("canal"))
        .env("TMPDIR", &folder)
        .output()
        .unwrap();
    _ = fs::remove_dir_all(&folder);
    let said = [done.stdout, done.stderr].map(|text| String::from_utf8_lossy(&text).into_owned());
    assert!(done.status.success(), "{}", said.concat());
    None
}

/// Leaves nobody serving after the test, not even when it fails.
struct Quiet;

impl Drop for Quiet {
    fn drop(&mut self) {
        web::stop();
    }
}

fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.local_addr().unwrap().port()
}

fn get(port: u16, target: &str) -> io::Result<String> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_read_timeout(Some(Duration::from_secs(20)))?;
    write!(
        stream,
        "GET {target} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"
    )?;
    let mut out = String::new();
    stream.read_to_string(&mut out)?;
    Ok(out)
}

/// Waits for the search to find the test file. The service may still be reading the folder.
fn finds(port: u16) -> bool {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if get(port, "/?q=contrato&j=1").is_ok_and(|answer| answer.contains("contrato.txt")) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Who is serving, by the processes this one opened.
fn servers() -> Vec<String> {
    let all = fs::read_dir("/proc/self/task").unwrap();
    let children =
        all.filter_map(|task| fs::read_to_string(task.ok()?.path().join("children")).ok());
    let all: String = children.collect();
    all.split_whitespace().map(str::to_owned).collect()
}

#[test]
fn user_choice_applies_at_once_and_in_the_next_session() {
    let Some(own) = person("user_choice_applies_at_once_and_in_the_next_session") else {
        return;
    };
    let _quiet = Quiet;
    let folder = own.join("arquivos");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("contrato.txt"), "um segredo").unwrap();
    let pipe = own.join("canal").to_str().unwrap().to_owned();
    std::thread::spawn(move || folder::serve(folder, &pipe, |_| {}));

    let program = Path::new(PROGRAM);
    let load = || web::load(&snout::prefs::home());
    let start_file = own.join("config/autostart/io.github.thomassolcia.Snout.Web.desktop");
    web::start(program).unwrap();
    assert!(servers().is_empty(), "nobody turned anything on");
    // Turning off what is already off is not an error.
    web::change_with(program, &Config::default()).unwrap();
    assert_eq!(
        Command::new(PROGRAM)
            .arg(web::ARGUMENT)
            .status()
            .unwrap()
            .code(),
        Some(255)
    );

    let first = Config {
        is_on: true,
        port: free_port(),
        ..Config::default()
    };
    web::change_with(program, &first).unwrap();
    assert!(finds(first.port));
    assert_eq!(load(), first);
    let stored = fs::metadata(own.join("config/snout/web")).unwrap();
    assert_eq!(stored.permissions().mode() & 0o777, 0o600);
    let start = fs::read_to_string(&start_file).unwrap();
    assert!(
        start.contains(&format!("Exec=\"{PROGRAM}\" --web\n")),
        "{start}"
    );

    // Only one serves. Whoever arrives later leaves saying the port has an owner, and whoever asks if there is someone doesn't open another.
    let before = servers();
    assert_eq!(before.len(), 1);
    web::start(program).unwrap();
    assert_eq!(servers(), before);
    let late = Command::new(PROGRAM).arg(web::ARGUMENT).output().unwrap();
    assert_eq!(late.status.code(), Some(libc::EADDRINUSE));

    let second = Config {
        port: free_port(),
        ..first.clone()
    };
    web::change_with(program, &second).unwrap();
    assert!(finds(second.port) && get(first.port, "/").is_err());

    // A choice that doesn't work out leaves the previous one in effect.
    let other = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let taken = Config {
        port: other.local_addr().unwrap().port(),
        ..first.clone()
    };
    let error = web::change_with(program, &taken).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
    assert_eq!(load(), second);
    assert!(finds(second.port) && start_file.exists());

    // Whoever crashed leaves nothing that stands in the way of the next one.
    let fallen = servers();
    // SAFETY: the process is one this test opened.
    unsafe { libc::kill(fallen[0].parse().unwrap(), libc::SIGKILL) };
    let end = Instant::now() + Duration::from_secs(5);
    while !servers().is_empty() {
        assert!(Instant::now() < end, "the dead process stayed in the list");
        std::thread::sleep(Duration::from_millis(10));
    }
    web::start(program).unwrap();
    assert!(finds(second.port));

    let locked = Config {
        is_open: true,
        secret: Some(Secret::new("praia-2024").unwrap()),
        ..second.clone()
    };
    web::change_with(program, &locked).unwrap();
    assert!(
        get(locked.port, "/?j=1")
            .unwrap()
            .starts_with("HTTP/1.1 401 ")
    );

    let off = Config {
        is_on: false,
        ..second
    };
    web::change_with(program, &off).unwrap();
    assert!(get(off.port, "/").is_err() && !start_file.exists());
    assert_eq!(load(), off);
}
