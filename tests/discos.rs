//! Discos de verdade entrando, mudando e saindo. Precisa de administrador e de discos que possam ser mexidos à vontade, então não roda sozinho.
//!
//! O `disco-virtual.ps1`, ao lado, cria um disco virtual com um pedaço em exFAT, um em FAT32 e um em NTFS, chama este teste com as letras deles e apaga tudo no fim.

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
/// Trancar um disco para ver se ele está livre o derruba por um instante, e o serviço reclamaria se o olhasse bem nessa hora, a pedido de quem está mexendo em outro.
static BUSY: RwLock<()> = RwLock::new(());

fn log(line: &str) {
    println!("  serviço: {line}");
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

/// Pergunta como uma janela aberta faria, até a busca achar esta quantidade.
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
            println!("{text}: {count} em {:.1?}", start.elapsed());
            return rows.clone();
        }
        assert!(
            start.elapsed() < Duration::from_secs(40),
            "{text}: esperava {count} e veio {:?}",
            found.map(|f| f.0)
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Só dá certo se mais ninguém estiver com o disco aberto, que é o que o Windows pergunta antes de deixar removê-lo.
fn is_free(disk: &str) -> bool {
    let _alone = BUSY.write().unwrap();
    let file = File::options()
        .read(true)
        .write(true)
        .share_mode(7)
        .open(format!(r"\\.\{disk}"))
        .unwrap();
    let (none, mut returned) = (std::ptr::null_mut(), 0);
    // SAFETY: o identificador é válido, e a chamada não recebe nem devolve dados.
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
    // O Windows também guarda um `.dat` dele em cada disco.
    wait(engine, &mine("arquivo .dat"), 1500);
    // Parado, o serviço não segura o disco.
    let mut tries = (0..20).inspect(|_| std::thread::sleep(Duration::from_millis(200)));
    assert!(tries.any(|_| is_free(disk)), "{disk} ficou aberto");
}

#[test]
#[ignore = "precisa de administrador e dos discos do disco-virtual.ps1"]
fn discos_entram_mudam_e_saem() {
    let disks = std::env::var("SNOUT_DISCOS").expect("SNOUT_DISCOS com as letras, como V:,W:");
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
    assert_eq!(scans.count(), 1, "releu tudo: {log:?}");
    assert_eq!(log.len(), 1, "o serviço reclamou: {log:?}");
    drop(engine);
    let left: Vec<_> = std::fs::read_dir(&folder).unwrap().collect();
    assert_eq!(left.len(), 1, "sobrou arquivo: {left:?}");
    std::fs::remove_dir_all(folder).unwrap();
}
