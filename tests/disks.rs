//! Real disks coming in, changing and leaving. It needs administrator and disks that can be handled freely, so it doesn't run on its own.
//!
//! `virtual-disk.ps1`, beside it, creates a virtual disk with one piece in exFAT, one in FAT32 and one in NTFS, calls this test with their letters and deletes everything at the end.

#![cfg(windows)]

use snout::disks::Disks;
use snout::protocol::{Ask, MAX_REPLY, Reply, Request, Row, Search, read_message, write_message};
use snout::server::{Caller, Engine, Sight};
use std::fs::File;
use std::io::{self, Cursor, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::FSCTL_LOCK_VOLUME;

struct Talk(Cursor<Vec<u8>>, Vec<u8>);

impl Read for Talk {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Talk {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.1.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Caller for Talk {
    fn owner(&self) -> Option<u64> {
        None
    }

    fn is_admin(&self) -> bool {
        true
    }

    fn sight(&self) -> Option<Sight> {
        None
    }
}

static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Locking a disk to see whether it is free takes it down for an instant, and the service would complain if it looked at it right then, at the request of someone working on another.
static BUSY: RwLock<()> = RwLock::new(());

fn log(line: &str) {
    println!("  service: {line}");
    LOG.lock().unwrap().push(line.to_owned());
}

fn search(engine: &Engine<Disks>, text: &str) -> Option<(u32, Vec<Row>)> {
    let request = Request {
        ask: Ask::Search(Search {
            text: text.into(),
            ..Default::default()
        }),
        list: 0,
        first: 0,
        count: 200,
    };
    let mut asked = Vec::new();
    write_message(&mut asked, &request.encode()).unwrap();
    let mut talk = Talk(Cursor::new(asked), Vec::new());
    engine.serve(&mut talk).unwrap();
    let raw = read_message(&mut &talk.1[..], MAX_REPLY).unwrap().unwrap();
    match Reply::decode(&raw) {
        Some(Reply::Results(found)) => Some((found.total, found.rows)),
        _ => None,
    }
}

/// Asks as an open window would, until the search finds this amount.
fn wait(engine: &Engine<Disks>, text: &str, count: u32) -> Vec<Row> {
    let start = Instant::now();
    loop {
        let busy = BUSY.read().unwrap();
        engine.tick();
        let found = search(engine, text);
        drop(busy);
        if let Some((total, rows)) = &found
            && *total == count
        {
            println!("{text}: {count} in {:.1?}", start.elapsed());
            return rows.clone();
        }
        assert!(
            start.elapsed() < Duration::from_secs(40),
            "{text}: expected {count} and got {:?}",
            found.map(|f| f.0)
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Only works if nobody else has the disk open, which is what Windows asks before letting it be removed.
fn is_free(disk: &str) -> bool {
    let _alone = BUSY.write().unwrap();
    let file = File::options()
        .read(true)
        .write(true)
        .share_mode(7)
        .open(format!(r"\\.\{disk}"))
        .unwrap();
    let (none, mut returned) = (std::ptr::null_mut(), 0);
    // SAFETY: the handle is valid, and the call neither receives nor returns data.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_LOCK_VOLUME,
            none,
            0,
            none,
            0,
            &mut returned,
            none.cast(),
        )
    };
    ok != 0
}

fn change(engine: &Engine<Disks>, disk: &str) {
    let base = PathBuf::from(format!("{disk}\\"));
    let mine = |text: &str| format!(r"{disk}\ {text}");
    let deep = base.join("Viagem").join("São João");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("fogueira.jpg"), vec![7; 5000]).unwrap();
    std::fs::write(base.join("lista de compras.txt"), "pão").unwrap();
    let rows = wait(engine, &mine("fogueira"), 1);
    assert_eq!(rows[0].size, 5000);
    assert!(rows[0].modified > 1_700_000_000);
    let path = String::from_utf8(rows[0].path()).unwrap();
    assert_eq!(Path::new(&path), deep.join("fogueira.jpg"));

    std::fs::rename(&deep, base.join("Viagem").join("Festa")).unwrap();
    wait(engine, &format!(r"{disk}\viagem\festa\fogueira"), 1);
    wait(engine, &mine("joão"), 0);
    std::fs::write(base.join("lista de compras.txt"), "pão e leite").unwrap();
    wait(engine, &mine("compras tamanho:12"), 1);
    std::fs::remove_dir_all(base.join("Viagem")).unwrap();
    wait(engine, &mine("fogueira"), 0);

    let many = base.join("muitos");
    std::fs::create_dir(&many).unwrap();
    for i in 0..1500 {
        File::create(many.join(format!("arquivo {i}.dat"))).unwrap();
    }
    // Windows also keeps a `.dat` of its own on each disk.
    wait(engine, &mine("arquivo .dat"), 1500);
    // Stopped, the service doesn't hold the disk.
    let mut tries = (0..20).inspect(|_| std::thread::sleep(Duration::from_millis(200)));
    assert!(tries.any(|_| is_free(disk)), "{disk} was left open");
}

#[test]
#[ignore = "needs an administrator and the disks of virtual-disk.ps1"]
fn disks_come_in_change_and_leave() {
    let disks = std::env::var("SNOUT_DISKS").expect("SNOUT_DISKS with the letters, such as V:,W:");
    let disks: Vec<&str> = disks.split(',').collect();
    let folder = std::env::temp_dir().join(format!("snout-discos-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let engine = Engine::new(folder.join("index.snout"), Disks::new(&folder), log);
    engine.tick();
    let system = std::env::var("SystemDrive").unwrap();
    assert_eq!(
        search(&engine, &format!(r"{system}\windows\explorer.exe"))
            .unwrap()
            .0,
        1
    );
    std::thread::scope(|s| {
        for disk in &disks {
            s.spawn(|| change(&engine, disk));
        }
    });
    for disk in &disks {
        let done = Command::new("mountvol")
            .args([disk, "/D"])
            .status()
            .unwrap();
        assert!(done.success());
        wait(&engine, &format!("{disk}\\"), 0);
    }
    assert_eq!(
        search(&engine, &format!(r"{system}\windows\explorer.exe"))
            .unwrap()
            .0,
        1
    );
    let log = LOG.lock().unwrap();
    let scans = log.iter().filter(|line| line.contains("index built"));
    assert_eq!(scans.count(), 1, "read everything again: {log:?}");
    assert_eq!(log.len(), 1, "the service complained: {log:?}");
    drop(engine);
    let left: Vec<_> = std::fs::read_dir(&folder).unwrap().collect();
    assert_eq!(left.len(), 1, "a file was left: {left:?}");
    std::fs::remove_dir_all(folder).unwrap();
}
