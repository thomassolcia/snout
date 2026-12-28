//! Os discos desta máquina e como cada um é acompanhado.
//!
//! Um disco em NTFS é lido pela MFT e seguido pelo diário. Os outros, como um pendrive em FAT32 ou um HD em exFAT, não têm nenhum dos dois: são lidos pasta por pasta, e de novo de tempos em tempos enquanto houver uma janela aberta.
//!
//! Nenhum disco fica aberto entre uma consulta e outra. Um HD externo costuma se apresentar como disco fixo, e com ele aberto o tempo todo o Windows não deixaria removê-lo com segurança.

use crate::catalog::{Catalog, Fresh};
use crate::index::VolumeInfo;
use crate::listing::Listing;
use crate::pipe::wide;
use crate::server::{Reading, Source, Turn};
use crate::volume::{Volume, index_volumes};
use std::io;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetErrorMode};

/// De quanto em quanto tempo olhar de novo cada letra. Uma letra que aparece ou some é notada na hora; isto é para o cartão trocado dentro do mesmo leitor.
const LOOK_AROUND: Duration = Duration::from_secs(30);
/// Descanso de um disco sem diário quando nada indica que ele mudou.
const WALK_REST: Duration = Duration::from_secs(15);
/// Quanto esperar para tentar de novo um disco que não deu para ler, como um bloqueado pelo BitLocker.
const REFUSED_REST: Duration = Duration::from_secs(300);
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// Pela MFT e pelo diário.
    Journal,
    /// Pasta por pasta.
    Walk,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Disk {
    letter: char,
    /// O número que o disco ganha ao ser formatado. O NTFS usa um maior, e esta é a metade de baixo dele.
    serial: u32,
    way: Way,
}

impl Disk {
    fn root(self) -> Vec<u16> {
        wide(&format!("{}:\\", self.letter))
    }

    fn info(self) -> VolumeInfo {
        VolumeInfo {
            serial: self.serial as u64,
            letter: self.letter as u32,
            ..Default::default()
        }
    }

    /// Se este volume do índice é este disco, lido do mesmo jeito.
    fn is(self, info: &VolumeInfo) -> bool {
        let has_journal = info.journal != 0;
        self.letter as u32 == info.letter
            && self.serial == info.serial as u32
            && has_journal == (self.way == Way::Journal)
    }

    fn free(self) -> Option<u64> {
        let mut free = 0;
        let none = std::ptr::null_mut();
        // SAFETY: o caminho termina em zero, e o que não interessa vai nulo.
        let ok = unsafe { GetDiskFreeSpaceExW(self.root().as_ptr(), none, none, &mut free) };
        (ok != 0).then_some(free)
    }

    /// Lê o disco inteiro para um índice só dele, em `path`.
    fn index(self, path: PathBuf) -> io::Result<Fresh> {
        match self.way {
            Way::Journal => {
                Volume::open(self.letter)?.ensure_journal()?;
                index_volumes(&path, &[self.letter])?;
                Fresh::open(path)
            }
            Way::Walk => Fresh::of(&self.list()?, path, self.info()),
        }
    }

    fn list(self) -> io::Result<Listing> {
        Listing::read(&format!("{}:", self.letter))
    }

    fn explain(self, e: &io::Error) -> io::Error {
        io::Error::new(e.kind(), format!("{}: {e}", self.letter))
    }
}

/// O número e o sistema de arquivos do disco nesta letra.
fn look_at(letter: char) -> Option<(u32, String)> {
    let root = wide(&format!("{letter}:\\"));
    let (mut serial, mut system) = (0, [0u16; 16]);
    let none = std::ptr::null_mut();
    // SAFETY: o caminho termina em zero, e o tamanho informado é o do buffer. O resto não interessa e vai nulo.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            none,
            0,
            &mut serial,
            none.cast(),
            none.cast(),
            system.as_mut_ptr(),
            system.len() as u32,
        )
    };
    let end = system.iter().position(|u| *u == 0)?;
    (ok != 0).then(|| (serial, String::from_utf16_lossy(&system[..end])))
}

fn letters() -> u32 {
    // SAFETY: a chamada não recebe nada.
    unsafe { GetLogicalDrives() }
}

/// Os discos em `letters`, um bit para cada letra. `before` são os que já se conheciam.
fn look(letters: u32, before: &[Disk]) -> Vec<Disk> {
    let all = ('A'..='Z').enumerate();
    let here = all.filter(|(at, _)| letters >> at & 1 == 1);
    here.filter_map(|(_, letter)| {
        // SAFETY: o caminho termina em zero.
        let kind = unsafe { GetDriveTypeW(wide(&format!("{letter}:\\")).as_ptr()) };
        if ![DRIVE_FIXED, DRIVE_REMOVABLE].contains(&kind) {
            return None;
        }
        let old = before.iter().find(|disk| disk.letter == letter);
        let Some((serial, system)) = look_at(letter) else {
            // Um leitor de cartão sem cartão não tem disco. Um disco fixo que não respondeu continua lá, só está ocupado.
            return old.filter(|_| kind == DRIVE_FIXED).copied();
        };
        let known = old.filter(|old| old.serial == serial);
        let way = match (system.as_str(), kind, known) {
            ("NTFS", _, Some(old)) => old.way,
            ("NTFS", DRIVE_FIXED, None) => Way::Journal,
            // Num pendrive em NTFS o diário só é usado se já existir. Criar um gravaria no pendrive de alguém sem ninguém ter pedido.
            ("NTFS", _, None) => match Volume::open(letter).and_then(|volume| volume.journal()) {
                Ok(_) => Way::Journal,
                Err(_) => Way::Walk,
            },
            _ => Way::Walk,
        };
        Some(Disk {
            letter,
            serial,
            way,
        })
    })
    .collect()
}

/// O que uma leitura em andamento vai trazer.
enum News {
    Index(Box<Fresh>),
    Listing(Listing),
}

struct Job {
    disk: Disk,
    start: Instant,
    free: Option<u64>,
    thread: JoinHandle<io::Result<News>>,
}

/// Como um disco sem diário estava na última leitura.
struct Walked {
    disk: Disk,
    read: Reading,
    free: Option<u64>,
}

pub struct Disks {
    /// Onde fica o índice de um disco que está chegando.
    apart: PathBuf,
    letters: u32,
    looked: Instant,
    here: Vec<Disk>,
    /// A leitura em andamento. Uma de cada vez, e nunca segurando as buscas.
    job: Option<Job>,
    /// O disco que acabou de ser lido e ainda não está no catálogo.
    ready: Option<(Disk, Fresh)>,
    walked: Vec<Walked>,
    /// Discos cujo diário já não cobre o que falta. O índice antigo deles vale até o novo ficar pronto.
    stale: Vec<Disk>,
    refused: Vec<(Disk, Instant)>,
    /// Discos sem diário em que a janela pode ter acabado de mexer.
    hurried: Vec<Disk>,
}

impl Disks {
    /// `folder` é a pasta do índice.
    pub fn new(folder: &Path) -> Self {
        // SAFETY: a chamada só muda como o Windows avisa este processo. Sem ela, um leitor vazio abriria uma pergunta na tela.
        unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
        let letters = letters();
        Self {
            apart: folder.join("disk.snout"),
            letters,
            looked: Instant::now(),
            here: look(letters, &[]),
            job: None,
            ready: None,
            walked: Vec::new(),
            stale: Vec::new(),
            refused: Vec::new(),
            hurried: Vec::new(),
        }
    }

    fn look(&mut self, is_forced: bool) {
        let letters = letters();
        if letters == self.letters && !is_forced && self.looked.elapsed() < LOOK_AROUND {
            return;
        }
        (self.letters, self.looked) = (letters, Instant::now());
        self.here = look(letters, &self.here);
        let here = &self.here;
        self.stale.retain(|disk| here.contains(disk));
        self.hurried.retain(|disk| here.contains(disk));
        self.walked.retain(|walked| here.contains(&walked.disk));
        // Um disco que saiu e voltou merece outra chance.
        self.refused
            .retain(|(disk, at)| here.contains(disk) && at.elapsed() < REFUSED_REST);
    }

    fn disk_of(&self, info: &VolumeInfo) -> Option<Disk> {
        self.here.iter().copied().find(|disk| disk.is(info))
    }

    /// Guarda o que uma leitura trouxe, se ela já acabou.
    fn collect(&mut self, catalog: &mut Catalog) -> io::Result<()> {
        let Some(job) = self.job.take_if(|job| job.thread.is_finished()) else {
            return Ok(());
        };
        let (disk, cost) = (job.disk, job.start.elapsed());
        let news = job.thread.join();
        let news = news.unwrap_or_else(|_| Err(io::Error::other("the reading stopped")));
        if disk.way == Way::Walk {
            self.walked.retain(|walked| walked.disk != disk);
            self.walked.push(Walked {
                disk,
                read: Reading::done(cost),
                free: job.free,
            });
        }
        match news {
            Ok(News::Index(new)) => self.ready = Some((disk, *new)),
            Ok(News::Listing(listing)) => {
                let at = catalog.volumes().iter().position(|info| disk.is(info));
                if let Some(at) = at {
                    catalog.refresh(at as u8, &listing);
                }
            }
            Err(e) => {
                self.look(true);
                // Tirar o disco no meio da leitura não é um problema.
                if self.here.contains(&disk) {
                    self.refused.push((disk, Instant::now()));
                    return Err(disk.explain(&e));
                }
            }
        }
        Ok(())
    }

    /// O próximo disco a ler: primeiro os que faltam no catálogo, depois os que podem ter mudado.
    fn next(&mut self, catalog: &Catalog, is_watched: bool) -> Option<(Disk, bool)> {
        let has = |disk: &Disk| catalog.volumes().iter().any(|info| disk.is(info));
        let is_refused = |disk: &Disk| self.refused.iter().any(|(other, _)| other == disk);
        let mut ready = self.here.iter().filter(|disk| !is_refused(disk));
        let missing = ready.find(|disk| !has(disk) || self.stale.contains(disk));
        if let Some(disk) = missing {
            return Some((*disk, true));
        }
        if !is_watched && self.hurried.is_empty() {
            return None;
        }
        let is_due = |disk: &&Disk| {
            let mut walked = self.walked.iter();
            let last = walked.find(|walked| walked.disk == **disk);
            last.is_none_or(|last| {
                let has_reason = self.hurried.contains(disk) || disk.free() != last.free;
                last.read.is_old(WALK_REST, has_reason)
            })
        };
        let walked = self.here.iter().filter(|disk| disk.way == Way::Walk);
        let old = walked
            .filter(|disk| !is_refused(disk))
            .find(is_due)
            .copied();
        old.map(|disk| (disk, false))
    }

    fn start(&mut self, disk: Disk, is_new: bool) -> io::Result<()> {
        self.hurried.retain(|other| *other != disk);
        let path = self.apart.clone();
        let read = move || {
            if is_new {
                disk.index(path).map(|new| News::Index(Box::new(new)))
            } else {
                disk.list().map(News::Listing)
            }
        };
        self.job = Some(Job {
            disk,
            start: Instant::now(),
            free: disk.free(),
            thread: std::thread::Builder::new().spawn(read)?,
        });
        Ok(())
    }
}

impl Source for Disks {
    fn scan(&mut self, index: &Path) -> io::Result<()> {
        self.look(true);
        (self.ready, self.stale) = (None, Vec::new());
        let mut problem = io::Error::other("no disk to read");
        let mut used = Vec::new();
        for disk in self.here.iter().filter(|disk| disk.way == Way::Journal) {
            match Volume::open(disk.letter).and_then(|volume| volume.ensure_journal()) {
                Ok(()) => used.push(disk.letter),
                Err(e) => problem = disk.explain(&e),
            }
        }
        // Os outros são lidos depois, sem ninguém esperar por eles.
        if !used.is_empty() {
            return index_volumes(index, &used);
        }
        for disk in self.here.iter().filter(|disk| disk.way == Way::Walk) {
            match disk.list().and_then(|list| list.build(index, disk.info())) {
                Ok(()) => return Ok(()),
                Err(e) => problem = disk.explain(&e),
            }
        }
        Err(problem)
    }

    fn follow(&mut self, catalog: &mut Catalog, is_watched: bool) -> io::Result<bool> {
        self.look(false);
        // Um disco com problema não impede os outros de seguir em dia.
        let mut problem = self.collect(catalog).err();
        for at in 0..catalog.volumes().len() {
            let Some(disk) = self.disk_of(&catalog.volumes()[at]) else {
                continue;
            };
            if disk.way == Way::Walk || self.stale.contains(&disk) {
                continue;
            }
            match Volume::open(disk.letter).and_then(|volume| catalog.follow(at, &volume)) {
                Ok(true) => {}
                Ok(false) => self.stale.push(disk),
                Err(e) => {
                    self.look(true);
                    if self.here.contains(&disk) {
                        problem = Some(disk.explain(&e));
                    }
                }
            }
        }
        if self.job.is_none()
            && self.ready.is_none()
            && let Some((disk, is_new)) = self.next(catalog, is_watched)
        {
            self.start(disk, is_new)?;
        }
        problem.map_or(Ok(true), Err)
    }

    fn turn(&mut self, catalog: &Catalog) -> Option<Turn> {
        let ready = self.ready.take();
        let ready = ready.filter(|(disk, _)| self.here.contains(disk));
        let new = ready.as_ref().map(|(disk, _)| *disk);
        self.stale.retain(|disk| Some(*disk) != new);
        let is_gone = |info: &VolumeInfo| {
            let disk = self.disk_of(info);
            info.sharing().is_none() && (disk.is_none() || disk == new)
        };
        let volumes = catalog.volumes().iter().enumerate();
        let gone: Vec<usize> = volumes.filter(|v| is_gone(v.1)).map(|v| v.0).collect();
        (new.is_some() || !gone.is_empty()).then(|| Turn {
            gone,
            new: ready.map(|(_, new)| new),
        })
    }

    fn hurry(&mut self) {
        let walked = self.here.iter().filter(|disk| disk.way == Way::Walk);
        self.hurried = walked.copied().collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconhece_o_disco_do_sistema() {
        let system = std::env::var("SystemDrive").unwrap();
        let letter = system.chars().next().unwrap();
        let here = look(letters(), &[]);
        let disk = here.iter().find(|disk| disk.letter == letter).unwrap();
        assert_eq!(look_at(letter).unwrap().1, "NTFS");
        assert_eq!(disk.way, Way::Journal);
        assert!(disk.free().unwrap() > 0);
        assert!(here.is_sorted_by_key(|disk| disk.letter));
        assert_eq!(look(0, &here), []);
    }

    #[test]
    fn volume_do_indice_e_o_disco_que_continua_igual() {
        let disk = Disk {
            letter: 'E',
            serial: 0x1234_5678,
            way: Way::Walk,
        };
        assert!(disk.is(&disk.info()));
        // Outro pendrive na mesma letra, ou o mesmo em outra.
        assert!(!disk.is(&VolumeInfo {
            serial: 7,
            ..disk.info()
        }));
        assert!(
            !Disk {
                letter: 'F',
                ..disk
            }
            .is(&disk.info())
        );
        // O mesmo disco depois de convertido para NTFS.
        let journal = Disk {
            way: Way::Journal,
            ..disk
        };
        assert!(!journal.is(&disk.info()));
        assert!(journal.is(&VolumeInfo {
            serial: 0xAAAA_BBBB_1234_5678,
            journal: 9,
            ..disk.info()
        }));
        assert!(!disk.is(&VolumeInfo::shared(0x1234_5678, 0)));
    }
}
