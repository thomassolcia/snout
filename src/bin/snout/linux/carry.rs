//! Copiar e mover para outra pasta.
//!
//! Nada aqui passa por cima de um arquivo: o que já existe no destino vai para a Lixeira, se a pessoa mandar trocar, ou o que chega ganha um número no nome. Entre dois discos, mover é copiar e só depois apagar, e o original só sai quando a cópia dele ficou inteira e o disco já a gravou.

use super::actions::path_of;
use super::screen::{News, Post};
use super::trash::{self, Fault, LONGEST, fitted, number, shift};
use super::work;
use snout::linux::mounts::Mounts;
use snout::protocol::Row;
use std::collections::HashSet;
use std::ffi::{CStr, OsStr};
use std::fs::{self, DirBuilder, File, FileTimes, Metadata, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Quanto copiar entre uma olhada e outra no pedido de parar.
const PART: u64 = 4 << 20;
/// De quanto em quanto tempo a janela fica sabendo quanto falta.
const EACH: Duration = Duration::from_millis(200);
/// Quantos dos que não foram guardam o nome.
const NAMED: usize = 5;

/// O que fazer com o que já existe no destino com o mesmo nome.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Clash {
    Ask,
    /// O que chega ganha um número.
    Both,
    /// O que está lá vai para a Lixeira.
    Replace,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    /// Sem os que estão dentro de uma pasta também escolhida.
    pub rows: Vec<Row>,
    pub to: PathBuf,
    pub is_move: bool,
    pub clash: Clash,
}

/// Quanto já foi, e se é para parar. A janela e quem copia olham para o mesmo.
#[derive(Debug, Default)]
pub struct Meter {
    done: AtomicU64,
    whole: u64,
    is_over: AtomicBool,
}

impl PartialEq for Meter {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Meter {
    pub fn new(rows: &[Row]) -> Self {
        Self {
            whole: rows.iter().map(|row| row.size).sum(),
            ..Self::default()
        }
    }

    /// De zero a cem. O tamanho vem do índice, e um arquivo pode ter crescido depois.
    pub fn percent(&self) -> u64 {
        let done = self.done.load(Ordering::Relaxed);
        (done.saturating_mul(100) / self.whole.max(1)).min(100)
    }

    pub fn whole(&self) -> u64 {
        self.whole
    }

    pub fn stop(&self) {
        self.is_over.store(true, Ordering::Relaxed);
    }
}

/// Por que um item não foi.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// A pasta iria para dentro dela mesma.
    Inside,
    /// Esta conta não pode abrir o original.
    Unread,
    /// Não é arquivo, pasta nem atalho.
    Special,
    /// O que está no lugar não tem uma Lixeira para onde ir.
    NoTrash,
    HasDisk,
    Full,
    /// O número que o sistema dá ao motivo.
    Other(i32),
}

impl From<io::Error> for Why {
    fn from(error: io::Error) -> Self {
        match number(&error) {
            libc::ENOSPC | libc::EDQUOT => Self::Full,
            number => Self::Other(number),
        }
    }
}

/// Como terminou.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub is_move: bool,
    /// Quantos dos escolhidos foram inteiros.
    pub done: usize,
    /// O caminho e o motivo dos primeiros que não foram, e quantos são ao todo.
    pub left: Vec<(Vec<u8>, Why)>,
    pub missed: usize,
    pub is_stopped: bool,
    /// Tudo o que se mandou mover já estava lá.
    pub is_nothing: bool,
    pub to: PathBuf,
}

/// O que impede um item de seguir.
#[derive(Debug, PartialEq)]
enum Halt {
    /// Já há alguém com este nome no destino.
    Taken,
    /// Parte do que há na pasta não foi, e já está anotado.
    Partly,
    Stopped,
    Failed(Why),
}

impl From<io::Error> for Halt {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            ErrorKind::AlreadyExists => Self::Taken,
            _ => Self::Failed(error.into()),
        }
    }
}

/// Um erro ao ler o original, que não diz nada sobre o destino.
fn unread(error: io::Error) -> Halt {
    match error.kind() {
        ErrorKind::PermissionDenied => Halt::Failed(Why::Unread),
        _ => Halt::Failed(error.into()),
    }
}

/// `foto.jpg`, `foto (2).jpg`, `foto (3).jpg`. Numa pasta o que vem depois do ponto também é nome.
pub fn numbered(name: &[u8], count: usize, is_dir: bool) -> Vec<u8> {
    if count < 2 {
        return name.to_vec();
    }
    let dot = name.iter().rposition(|b| *b == b'.');
    let dot = dot.filter(|at| *at > 0 && !is_dir);
    let (stem, end) = name.split_at(dot.unwrap_or(name.len()));
    fitted(stem, &format!(" ({count})"), end, LONGEST)
}

/// Cria um item na pasta com o primeiro nome livre a partir do dele. `make` diz se o nome já é de outro.
pub fn beside<E>(
    folder: &Path,
    (name, is_dir): (&[u8], bool),
    is_taken: impl Fn(&E) -> bool,
    mut make: impl FnMut(&Path) -> Result<(), E>,
) -> Result<(), E> {
    let mut count = 1;
    loop {
        let name = numbered(name, count, is_dir);
        match make(&folder.join(OsStr::from_bytes(&name))) {
            Err(error) if is_taken(&error) => count += 1,
            done => return done,
        }
    }
}

struct Carrier<'a> {
    meter: &'a Meter,
    tell: &'a dyn Fn(),
    told: Instant,
    mounts: Mounts,
    out: Outcome,
}

impl Carrier<'_> {
    fn check(&self) -> Result<(), Halt> {
        let is_over = self.meter.is_over.load(Ordering::Relaxed);
        if is_over { Err(Halt::Stopped) } else { Ok(()) }
    }

    fn passed(&mut self, bytes: u64) {
        self.meter.done.fetch_add(bytes, Ordering::Relaxed);
        if self.told.elapsed() >= EACH {
            self.told = Instant::now();
            (self.tell)();
        }
    }

    fn miss(&mut self, path: &Path, why: Why) {
        self.out.missed += 1;
        if self.out.left.len() < NAMED {
            self.out
                .left
                .push((path.as_os_str().as_bytes().to_vec(), why));
        }
    }

    /// Copia um item para um nome que ainda não existe, com tudo o que há nele.
    fn copy(&mut self, from: &Path, to: &Path) -> Result<(), Halt> {
        self.check()?;
        let now = fs::symlink_metadata(from).map_err(unread)?;
        let kind = now.file_type();
        if kind.is_dir() {
            self.copy_folder(from, to, &now)
        } else if kind.is_symlink() {
            Ok(symlink(fs::read_link(from).map_err(unread)?, to)?)
        } else if kind.is_file() {
            self.copy_file(from, to, &now)
        } else {
            Err(Halt::Failed(Why::Special))
        }
    }

    fn copy_folder(&mut self, from: &Path, to: &Path, now: &Metadata) -> Result<(), Halt> {
        let inside = fs::read_dir(from).map_err(unread)?;
        DirBuilder::new().mode(0o700).create(to)?;
        let before = self.out.missed;
        for entry in inside {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    self.miss(from, error.into());
                    break;
                }
            };
            let path = entry.path();
            match self.copy(&path, &to.join(entry.file_name())) {
                Ok(()) | Err(Halt::Partly) => {}
                Err(Halt::Taken) => self.miss(&path, Why::Other(libc::EEXIST)),
                // Com o disco cheio, os próximos também não caberiam.
                Err(Halt::Failed(why)) if why != Why::Full => self.miss(&path, why),
                Err(halt) => return Err(halt),
            }
        }
        // A data da pasta muda com tudo o que entra nela.
        if let (Ok(old), Ok(new)) = (File::open(from), File::open(to)) {
            dress(&old, &new, now);
        }
        if self.out.missed > before {
            return Err(Halt::Partly);
        }
        Ok(())
    }

    fn copy_file(&mut self, from: &Path, to: &Path, now: &Metadata) -> Result<(), Halt> {
        let mut options = OpenOptions::new();
        let old = options.read(true).custom_flags(libc::O_NOFOLLOW);
        let old = old.open(from).map_err(unread)?;
        let mut options = OpenOptions::new();
        let new = options.write(true).create_new(true).mode(0o600).open(to)?;
        let poured = self.pour(&old, &new);
        if poured.is_err() {
            // Foi este `create_new` que o criou, e pela metade ele engana.
            _ = fs::remove_file(to);
            return poured;
        }
        dress(&old, &new, now);
        Ok(())
    }

    fn pour(&mut self, old: &File, mut new: &File) -> Result<(), Halt> {
        loop {
            self.check()?;
            // O sistema copia sem trazer nada para cá, e num disco que sabe fazer isso nem copia.
            let len = io::copy(&mut old.take(PART), &mut new)
                .map_err(|error| Halt::Failed(error.into()))?;
            if len == 0 {
                return Ok(());
            }
            self.passed(len);
        }
    }

    /// Leva um item até este caminho, que não pode existir.
    fn bring(&mut self, row: &Row, from: &Path, to: &Path) -> Result<(), Halt> {
        if self.out.is_move {
            match shift(from, to) {
                Ok(()) => {
                    self.passed(row.size);
                    return Ok(());
                }
                Err(error) if error.kind() == ErrorKind::CrossesDevices => {}
                Err(error) => return Err(error.into()),
            }
        }
        self.copy(from, to)?;
        if self.out.is_move {
            settle(to)?;
            trash::erase(from).map_err(|error| Halt::Failed(error.into()))?;
        }
        Ok(())
    }

    fn carry(&mut self, row: &Row, taken: &HashSet<PathBuf>) -> Result<(), Halt> {
        let from = path_of(row);
        let folder = self.out.to.clone();
        if folder.starts_with(&from) {
            return Err(Halt::Failed(Why::Inside));
        }
        if self.out.is_move && self.mounts.is_holding(from.as_os_str().as_bytes()) {
            return Err(Halt::Failed(Why::HasDisk));
        }
        let old = folder.join(OsStr::from_bytes(&row.name));
        // Quem sai de dentro do que seria trocado iria junto para a Lixeira.
        if taken.contains(&old) && !from.starts_with(&old) {
            trash::toss(&old, &self.mounts).map_err(|fault| {
                Halt::Failed(match fault {
                    Fault::NoTrash | Fault::InTrash => Why::NoTrash,
                    Fault::HasDisk => Why::HasDisk,
                    Fault::Other(number) => Why::Other(number),
                })
            })?;
        }
        let is_taken = |halt: &Halt| *halt == Halt::Taken;
        beside(&folder, (&row.name, row.is_dir), is_taken, |to| {
            self.bring(row, &from, to)
        })
    }
}

/// Espera o disco gravar, para o original nunca sair antes da cópia estar segura.
fn settle(to: &Path) -> Result<(), Halt> {
    let folder = File::open(to.parent().unwrap_or(to)).map_err(|e| Halt::Failed(e.into()))?;
    // SAFETY: a pasta fica aberta durante a chamada.
    if unsafe { libc::syncfs(folder.as_raw_fd()) } != 0 {
        return Err(Halt::Failed(io::Error::last_os_error().into()));
    }
    Ok(())
}

/// Passa a permissão, as datas e as etiquetas. Um pendrive em FAT não guarda nem metade disso, e a cópia vale assim mesmo.
fn dress(old: &File, new: &File, now: &Metadata) {
    copy_marks(old, new);
    _ = new.set_permissions(Permissions::from_mode(now.permissions().mode() & 0o777));
    if let (Ok(read), Ok(changed)) = (now.accessed(), now.modified()) {
        _ = new.set_times(FileTimes::new().set_accessed(read).set_modified(changed));
    }
}

/// As etiquetas e os comentários que os gerenciadores de arquivos penduram num arquivo.
fn copy_marks(old: &File, new: &File) {
    const LARGEST: usize = 64 << 10;
    let (old, new) = (old.as_raw_fd(), new.as_raw_fd());
    let mut names = vec![0u8; LARGEST];
    // SAFETY: as chamadas recebem o tamanho de cada espaço, e os nomes terminam em zero.
    unsafe {
        let len = libc::flistxattr(old, names.as_mut_ptr().cast(), names.len());
        let Ok(len) = usize::try_from(len) else {
            return;
        };
        let mut value = Vec::new();
        for name in names[..len].split_inclusive(|b| *b == 0) {
            let Ok(name) = CStr::from_bytes_with_nul(name) else {
                continue;
            };
            // As outras são do sistema, e quem copia não manda nelas.
            if !name.to_bytes().starts_with(b"user.") {
                continue;
            }
            value.resize(LARGEST, 0u8);
            let len = libc::fgetxattr(old, name.as_ptr(), value.as_mut_ptr().cast(), LARGEST);
            if let Ok(len) = usize::try_from(len) {
                libc::fsetxattr(new, name.as_ptr(), value.as_ptr().cast(), len, 0);
            }
        }
    }
}

/// O que veio de um pedido: feito, ou uma pergunta antes, com os nomes que já existem lá.
#[derive(Debug, PartialEq)]
pub enum Reply {
    Done(Outcome),
    Clash(Job, Vec<Vec<u8>>),
}

fn work_on(job: Job, meter: &Meter, tell: &dyn Fn(), mounts: Mounts) -> Reply {
    let mut carrier = Carrier {
        meter,
        tell,
        told: Instant::now(),
        mounts,
        out: Outcome {
            is_move: job.is_move,
            ..Outcome::default()
        },
    };
    // O índice guarda o caminho de verdade, e a pessoa pode ter chegado à pasta por um atalho.
    match fs::canonicalize(&job.to) {
        Ok(to) => carrier.out.to = to,
        Err(error) => {
            carrier.miss(&job.to, error.into());
            return Reply::Done(carrier.out);
        }
    }
    let to = carrier.out.to.clone();
    let is_here = |row: &&Row| Path::new(OsStr::from_bytes(&row.folder)) == to;
    let rows: Vec<&Row> = if job.is_move {
        job.rows.iter().filter(|row| !is_here(row)).collect()
    } else {
        job.rows.iter().collect()
    };
    if rows.is_empty() {
        carrier.out.is_nothing = true;
        return Reply::Done(carrier.out);
    }
    let mut taken = HashSet::new();
    if job.clash != Clash::Both {
        // Uma cópia na mesma pasta só pode ser outra ao lado.
        for row in rows.iter().filter(|row| !is_here(row)) {
            let place = to.join(OsStr::from_bytes(&row.name));
            if fs::symlink_metadata(&place).is_ok() {
                taken.insert(place);
            }
        }
    }
    if job.clash == Clash::Ask && !taken.is_empty() {
        let name = |path: PathBuf| Some(path.file_name()?.as_bytes().to_vec());
        let mut names: Vec<_> = taken.into_iter().filter_map(name).collect();
        names.sort();
        return Reply::Clash(job, names);
    }
    for row in rows {
        match carrier.carry(row, &taken) {
            Ok(()) => carrier.out.done += 1,
            Err(Halt::Stopped) => {
                carrier.out.is_stopped = true;
                break;
            }
            Err(Halt::Partly) => {}
            Err(Halt::Taken) => carrier.miss(&path_of(row), Why::Other(libc::EEXIST)),
            Err(Halt::Failed(why)) => {
                carrier.miss(&path_of(row), why);
                if why == Why::Full {
                    break;
                }
            }
        }
    }
    Reply::Done(carrier.out)
}

/// Começa numa thread à parte, e conta pelo `post` quanto falta e como foi.
pub fn start(job: Job, meter: Arc<Meter>, post: &Post) {
    let post = post.clone();
    work::begin(move || {
        let tell = || post.send(News::Carrying);
        let reply = work_on(job, &meter, &tell, trash::mounts());
        post.send(News::Carried(reply));
    });
}

#[cfg(test)]
mod tests {
    use super::super::trash::tests::{Room, row};
    use super::*;
    use std::os::unix::fs::MetadataExt;

    fn go(room: &Room, names: &[&str], to: &Path, is_move: bool, clash: Clash) -> Reply {
        let rows = names.iter().map(|name| row(&room.0.join(name)));
        let job = Job {
            rows: rows.collect(),
            to: to.to_owned(),
            is_move,
            clash,
        };
        let meter = Meter::new(&job.rows);
        work_on(job, &meter, &|| (), Mounts::read(b""))
    }

    fn done(reply: Reply) -> Outcome {
        match reply {
            Reply::Done(out) => out,
            clash => panic!("{clash:?}"),
        }
    }

    fn read(path: PathBuf) -> String {
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"))
    }

    fn mark(path: &Path, value: &str) -> bool {
        let file = File::open(path).unwrap();
        let (name, len) = (c"user.xdg.tags".as_ptr(), value.len());
        // SAFETY: o nome termina em zero, e o valor vai com o tamanho dele.
        unsafe { libc::fsetxattr(file.as_raw_fd(), name, value.as_ptr().cast(), len, 0) == 0 }
    }

    fn marked(path: &Path) -> String {
        let file = File::open(path).unwrap();
        let mut value = [0u8; 100];
        let name = c"user.xdg.tags".as_ptr();
        // SAFETY: a chamada recebe o tamanho do espaço.
        let len = unsafe {
            let place = value.as_mut_ptr().cast();
            libc::fgetxattr(file.as_raw_fd(), name, place, value.len())
        };
        String::from_utf8_lossy(&value[..len.max(0) as usize]).into_owned()
    }

    /// Um conjunto com tudo o que uma pasta pode ter.
    fn fill(room: &Room) -> bool {
        room.put("de/viagem/praia/foto.jpg", "foto");
        let run = room.put("de/viagem/roda.sh", "#!/bin/sh");
        fs::set_permissions(&run, Permissions::from_mode(0o750)).unwrap();
        symlink("praia/foto.jpg", room.0.join("de/viagem/atalho")).unwrap();
        symlink("/lugar/nenhum", room.0.join("de/viagem/quebrado")).unwrap();
        fs::create_dir(room.0.join("de/viagem/vazia")).unwrap();
        let has_marks = mark(&run, "férias");
        let old = io::Result::Ok(std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000));
        for name in ["de/viagem/roda.sh", "de/viagem/praia", "de/viagem"] {
            let file = File::open(room.0.join(name)).unwrap();
            file.set_times(FileTimes::new().set_modified(*old.as_ref().unwrap()))
                .unwrap();
        }
        fs::create_dir_all(room.0.join("para")).unwrap();
        has_marks
    }

    fn check(folder: &Path, has_marks: bool) {
        assert_eq!(read(folder.join("praia/foto.jpg")), "foto");
        let run = folder.join("roda.sh");
        let now = fs::metadata(&run).unwrap();
        assert_eq!(now.mode() & 0o777, 0o750);
        for name in ["roda.sh", "praia", "."] {
            let now = fs::metadata(folder.join(name)).unwrap();
            assert_eq!(now.mtime(), 1_000_000_000, "{name}");
        }
        for (name, to) in [("atalho", "praia/foto.jpg"), ("quebrado", "/lugar/nenhum")] {
            let link = fs::read_link(folder.join(name)).unwrap();
            assert_eq!(link, Path::new(to));
        }
        assert!(folder.join("vazia").is_dir());
        if has_marks {
            assert_eq!(marked(&run), "férias");
        }
    }

    #[test]
    fn copia_leva_tudo_e_o_original_fica() {
        let room = Room::new("copiar");
        let has_marks = fill(&room);
        let to = room.0.join("para");
        let out = done(go(&room, &["de/viagem"], &to, false, Clash::Ask));
        assert_eq!((out.done, out.missed), (1, 0), "{:?}", out.left);
        check(&to.join("viagem"), has_marks);
        check(&room.0.join("de/viagem"), has_marks);
    }

    #[test]
    fn mover_troca_de_pasta_no_mesmo_disco() {
        let room = Room::new("mudar");
        let has_marks = fill(&room);
        let to = room.0.join("para");
        let number = |path: PathBuf| fs::metadata(path).unwrap().ino();
        let before = number(room.0.join("de/viagem/roda.sh"));
        let out = done(go(&room, &["de/viagem"], &to, true, Clash::Ask));
        assert_eq!((out.done, out.missed), (1, 0), "{:?}", out.left);
        assert_eq!(number(to.join("viagem/roda.sh")), before, "foi copiado");
        check(&to.join("viagem"), has_marks);
        assert!(!room.0.join("de/viagem").exists());
        // Mover para onde já está não é nada, nem vira pergunta sobre nome repetido.
        let out = done(go(&room, &["para/viagem"], &to, true, Clash::Ask));
        assert!(out.is_nothing && out.done == 0);
        assert!(to.join("viagem/roda.sh").exists());
    }

    /// O `/dev/shm` é um disco à parte, na memória.
    #[test]
    fn mover_para_outro_disco_copia_e_so_entao_apaga() {
        let (room, other) = (Room::new("sair"), Room::on("/dev/shm", "chegar"));
        let disk = |path: &Path| fs::metadata(path).unwrap().dev();
        assert_ne!(disk(&room.0), disk(&other.0), "é o mesmo disco");
        fill(&room);
        room.put("de/solto.txt", "solto");
        let names = ["de/viagem", "de/solto.txt"];
        let out = done(go(&room, &names, &other.0, true, Clash::Ask));
        assert_eq!((out.done, out.missed), (2, 0), "{:?}", out.left);
        check(&other.0.join("viagem"), false);
        assert_eq!(read(other.0.join("solto.txt")), "solto");
        assert_eq!(fs::read_dir(room.0.join("de")).unwrap().count(), 0);
    }

    /// Se uma parte não pode ser lida, apagar o original perderia essa parte para sempre.
    #[test]
    fn mudanca_que_falha_no_meio_nao_apaga_nada() {
        // SAFETY: a chamada não recebe nada e nunca falha.
        if unsafe { libc::geteuid() } == 0 {
            // O administrador lê qualquer arquivo, e com ele nada falharia.
            return;
        }
        let (room, other) = (Room::new("falha"), Room::on("/dev/shm", "falha"));
        fill(&room);
        let shut = room.put("de/viagem/fechado.txt", "x");
        fs::set_permissions(&shut, Permissions::from_mode(0o000)).unwrap();
        let out = done(go(&room, &["de/viagem"], &other.0, true, Clash::Ask));
        assert_eq!((out.done, out.missed), (0, 1));
        assert!(out.left[0].0.ends_with(b"/de/viagem/fechado.txt"));
        assert_eq!(out.left[0].1, Why::Unread);
        assert!(shut.exists() && room.0.join("de/viagem/roda.sh").exists());
        // O que dava para copiar foi.
        assert_eq!(read(other.0.join("viagem/praia/foto.jpg")), "foto");
    }

    #[test]
    fn nome_que_ja_existe_vira_pergunta_e_nada_se_mexe() {
        let room = Room::new("pergunta");
        room.put("de/a.txt", "novo");
        room.put("de/b.txt", "novo");
        room.put("para/a.txt", "velho");
        let to = room.0.join("para");
        for is_move in [false, true] {
            let reply = go(&room, &["de/b.txt", "de/a.txt"], &to, is_move, Clash::Ask);
            let Reply::Clash(job, names) = reply else {
                panic!("{reply:?}");
            };
            assert_eq!((names, job.rows.len()), (vec![b"a.txt".to_vec()], 2));
            assert_eq!(read(to.join("a.txt")), "velho");
            assert!(!to.join("b.txt").exists());
        }
    }

    #[test]
    fn manter_os_dois_da_um_numero_ao_que_chega() {
        let room = Room::new("dois");
        room.put("de/a.txt", "novo");
        room.put("de/v1.0/x", "novo");
        room.put("outra/a.txt", "outro");
        room.put("para/a.txt", "velho");
        room.put("para/v1.0/x", "velho");
        let to = room.0.join("para");
        let names = ["de/a.txt", "outra/a.txt", "de/v1.0"];
        let out = done(go(&room, &names, &to, true, Clash::Both));
        assert_eq!(out.done, 3, "{:?}", out.left);
        let all = [
            ("a.txt", "velho"),
            ("a (2).txt", "novo"),
            ("a (3).txt", "outro"),
            ("v1.0/x", "velho"),
            ("v1.0 (2)/x", "novo"),
        ];
        for (name, text) in all {
            assert_eq!(read(to.join(name)), text, "{name}");
        }
    }

    #[test]
    fn copiar_para_a_propria_pasta_faz_outra_ao_lado() {
        let room = Room::new("ao-lado");
        room.put("de/a.txt", "a");
        let to = room.0.join("de");
        // Trocar o arquivo por ele mesmo o mandaria para a Lixeira.
        for (clash, name) in [(Clash::Ask, "a (2).txt"), (Clash::Replace, "a (3).txt")] {
            let out = done(go(&room, &["de/a.txt"], &to, false, clash));
            assert_eq!((out.done, out.missed), (1, 0));
            assert_eq!(read(to.join(name)), "a");
            assert_eq!(read(to.join("a.txt")), "a");
        }
    }

    #[test]
    fn pasta_nao_vai_para_dentro_dela_mesma() {
        let room = Room::new("si-mesma");
        room.put("a/b/c.txt", "c");
        for to in ["a", "a/b"] {
            for is_move in [true, false] {
                let out = done(go(&room, &["a"], &room.0.join(to), is_move, Clash::Ask));
                assert_eq!((out.done, out.missed), (0, 1));
                assert_eq!(out.left[0].1, Why::Inside);
            }
        }
        assert_eq!(read(room.0.join("a/b/c.txt")), "c");
        assert_eq!(fs::read_dir(room.0.join("a/b")).unwrap().count(), 1);
        // Uma que só começa com o mesmo nome é outra pasta.
        fs::create_dir(room.0.join("ab")).unwrap();
        let out = done(go(&room, &["a"], &room.0.join("ab"), true, Clash::Ask));
        assert_eq!(out.done, 1);
    }

    /// Tirar `x/x` de dentro de `x` para o lugar de `x`: mandar o que está lá para a Lixeira levaria junto o que se move.
    #[test]
    fn quem_sai_de_dentro_do_que_seria_trocado_nao_se_perde() {
        let room = Room::new("dentro-de-si");
        room.put("x/x/a.txt", "a");
        let out = done(go(&room, &["x/x"], &room.0, true, Clash::Replace));
        assert_eq!((out.done, out.missed), (1, 0));
        assert_eq!(read(room.0.join("x (2)/a.txt")), "a");
        assert!(room.0.join("x").exists());
    }

    #[test]
    fn parar_nao_deixa_arquivo_pela_metade() {
        let room = Room::new("parar");
        let big = room.put("de/grande", "");
        File::create(&big).unwrap().set_len(PART * 3).unwrap();
        fs::create_dir(room.0.join("para")).unwrap();
        let mut rows = vec![row(&big)];
        rows[0].size = PART * 3;
        let meter = Meter::new(&rows);
        assert_eq!(meter.percent(), 0);
        let job = |clash| Job {
            rows: rows.clone(),
            to: room.0.join("para"),
            is_move: false,
            clash,
        };
        meter.stop();
        // Mesmo com um arquivo de outra pessoa no lugar, parar não o apaga.
        let other = room.put("para/grande", "de outro");
        let out = done(work_on(job(Clash::Both), &meter, &|| (), Mounts::read(b"")));
        assert!(out.is_stopped && out.done == 0 && out.missed == 0);
        assert_eq!(read(other), "de outro");
        assert_eq!(fs::read_dir(room.0.join("para")).unwrap().count(), 1);

        let mut carrier = Carrier {
            meter: &meter,
            tell: &|| (),
            told: Instant::now(),
            mounts: Mounts::read(b""),
            out: Outcome::default(),
        };
        let (old, now) = (File::open(&big).unwrap(), fs::metadata(&big).unwrap());
        assert_eq!(carrier.pour(&old, &old), Err(Halt::Stopped));
        let to = room.0.join("para/novo");
        assert_eq!(carrier.copy_file(&big, &to, &now), Err(Halt::Stopped));
        assert!(!to.exists());

        let meter = Meter::new(&rows);
        let out = done(work_on(job(Clash::Both), &meter, &|| (), Mounts::read(b"")));
        assert_eq!((out.done, meter.percent()), (1, 100));
        let len = fs::metadata(room.0.join("para/grande (2)")).unwrap().len();
        assert_eq!(len, PART * 3);
    }

    #[test]
    fn destino_que_sumiu_e_contado() {
        let room = Room::new("sem-destino");
        room.put("a", "a");
        let out = done(go(&room, &["a"], &room.0.join("nada"), true, Clash::Ask));
        assert_eq!((out.done, out.missed), (0, 1));
        assert_eq!(out.left[0].1, Why::Other(libc::ENOENT));
        assert!(room.0.join("a").exists());
    }

    #[test]
    fn numero_entra_antes_da_extensao_e_o_nome_cabe() {
        let name = |name: &str, count, is_dir| {
            String::from_utf8(numbered(name.as_bytes(), count, is_dir)).unwrap()
        };
        assert_eq!(name("foto.jpg", 1, false), "foto.jpg");
        assert_eq!(name("foto.jpg", 2, false), "foto (2).jpg");
        assert_eq!(name("v1.0", 3, true), "v1.0 (3)");
        assert_eq!(name(".bashrc", 2, false), ".bashrc (2)");
        let long = format!("{}.txt", "ç".repeat(125));
        let new = name(&long, 12, false);
        assert!(new.len() <= LONGEST && new.ends_with(" (12).txt"), "{new}");
    }

    #[test]
    fn disco_cheio_e_diferente_dos_outros_erros() {
        let why = |number| Why::from(io::Error::from_raw_os_error(number));
        assert_eq!(why(libc::ENOSPC), Why::Full);
        assert_eq!(why(libc::EDQUOT), Why::Full);
        assert_eq!(why(libc::EACCES), Why::Other(libc::EACCES));
    }
}
