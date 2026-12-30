//! De onde o serviço do Linux tira os itens: uma árvore só, com todos os discos montados dentro dela.
//!
//! Com o serviço parado ninguém guarda os avisos. Por isso, quando ele volta, o índice antigo já responde às buscas enquanto o disco inteiro é comparado com ele. O mesmo vale para uma pasta em que um disco acabou de ser montado e para os sistemas de arquivos que não dão avisos, que são comparados de tempos em tempos.

use super::diary::Diary;
use super::mounts::{escaped, is_within, lines, number};
use super::trail::{Disk, Note, Trail, build};
use super::walk::{Over, Walk};
use crate::calendar;
use crate::catalog::Catalog;
use crate::changes::Latest;
use crate::index::VolumeInfo;
use crate::protocol::{Alter, DiskInfo, Standing};
use crate::server::{Reading, Source};
use crate::slash::BYTE;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Quanto uma consulta pode durar. Quem está digitando espera por ela, e o que sobrar fica para a próxima.
const SHORT: Duration = Duration::from_millis(15);
const LONG: Duration = Duration::from_millis(50);
/// Intervalo entre duas consultas quando ainda há o que fazer. É nele que as buscas entram.
const BREATH: Duration = Duration::from_millis(5);
/// Com alguma janela aberta e sem nenhuma. Até serem lidos, os avisos ocupam a memória do sistema.
const WATCHED: Duration = Duration::from_secs(1);
const IDLE: Duration = Duration::from_secs(5);
/// Descanso dos discos que não dão avisos.
const REST: Duration = Duration::from_secs(45);

/// Os números que o sistema dá para um disco que não está aqui e para um que não pode sair agora.
pub const NOT_HERE: i32 = 19;
pub const IN_USE: i32 = 16;

/// Os avisos que o sistema tinha guardados.
#[derive(Debug, PartialEq)]
pub enum Mail {
    Empty,
    Some,
    /// Alguns se perderam, e ninguém sabe o que mudou.
    Lost,
}

/// Quando esta pasta foi criada, se ela estiver no disco.
fn created(disk: &mut impl Disk, folder: &[u8]) -> Option<u32> {
    let fact = disk.stat(folder).ok().flatten();
    fact.filter(|fact| fact.is_dir)
        .map(|fact| fact.data.created)
}

/// O que se pergunta ao sistema além de olhar arquivos.
pub trait System: Disk + Send {
    /// As pastas em que algo foi montado ou desmontado desde a última pergunta.
    fn turned(&mut self) -> io::Result<Vec<Vec<u8>>>;

    /// Os discos que não avisam quando algo muda neles.
    fn silent(&self) -> Vec<Vec<u8>>;

    /// Onde cada disco está montado, e se ele entra na busca.
    fn disks(&self) -> Vec<(Vec<u8>, bool)>;

    /// Os discos destas pastas não entram mais. O que isso muda vem na próxima pergunta.
    fn leave_out(&mut self, points: &[Vec<u8>]);

    /// Traz uma parte dos avisos, na ordem em que foram dados. Eles valem até a próxima chamada.
    fn mail(&mut self, notes: &mut Vec<Note>) -> io::Result<Mail>;

    /// Começa a ler tudo o que há a partir de uma pasta. Com `is_quiet`, só quando ninguém mais precisar do disco.
    fn walk(&mut self, path: Vec<u8>, is_quiet: bool) -> io::Result<Walk>;

    /// Solta o que ficou aberto. Um disco com alguma pasta aberta não pode ser ejetado.
    fn let_go(&mut self) {}
}

pub struct Tree<S> {
    system: S,
    trail: Trail,
    walk: Option<(Walk, Vec<u8>)>,
    /// Quando cada disco que não dá avisos foi lido.
    readings: HashMap<Vec<u8>, Reading>,
    /// O índice é de antes de este serviço começar, ou se perderam avisos.
    is_stale: bool,
    /// O que comparar no catálogo que vem, porque a numeração mudou no meio.
    left: Vec<Vec<u8>>,
    /// Pastas que a primeira leitura não conseguiu ler.
    unread: Vec<Vec<u8>>,
    is_behind: bool,
    /// Onde o diário espera o serviço voltar.
    diary: Option<PathBuf>,
    /// Os discos que o administrador tirou, também os que não estão montados agora, e onde isso fica guardado.
    out: Vec<Vec<u8>>,
    out_path: Option<PathBuf>,
    /// Os discos que chegaram e ainda não foram lidos.
    fresh: Vec<Vec<u8>>,
    /// O índice inteiro está sendo comparado com os discos.
    is_checking: bool,
    log: fn(&str),
}

impl<S: System> Tree<S> {
    pub fn new(system: S, log: fn(&str)) -> Self {
        Self {
            system,
            trail: Trail::default(),
            walk: None,
            readings: HashMap::new(),
            is_stale: true,
            left: Vec::new(),
            unread: Vec::new(),
            is_behind: true,
            diary: None,
            out: Vec::new(),
            out_path: None,
            fresh: Vec::new(),
            is_checking: false,
            log,
        }
    }

    /// Continua o diário guardado neste arquivo, e o guarda de novo quando o serviço parar.
    pub fn with_diary(mut self, path: PathBuf) -> Self {
        let raw = std::fs::read(&path).unwrap_or_default();
        let diary = Diary::read(&raw, |folder| created(&mut self.system, folder));
        self.trail.diary = diary.unwrap_or_default();
        self.diary = Some(path);
        self
    }

    /// Deixa de fora os discos escritos neste arquivo, e guarda nele os que o administrador tirar.
    pub fn with_left_out(mut self, path: PathBuf) -> Self {
        self.out = lines(&std::fs::read(&path).unwrap_or_default());
        self.system.leave_out(&self.out);
        self.out_path = Some(path);
        self
    }

    fn keep_out(&mut self, out: Vec<Vec<u8>>) -> io::Result<()> {
        if let Some(path) = &self.out_path {
            let text: Vec<Vec<u8>> = out.iter().map(|point| escaped(point)).collect();
            let new = path.with_extension("new");
            std::fs::write(&new, text.join(&b'\n'))?;
            std::fs::rename(new, path)?;
        }
        self.system.leave_out(&out);
        self.out = out;
        self.is_behind = true;
        Ok(())
    }

    fn drop_all(&mut self) {
        self.trail.forget();
        self.fresh.clear();
        self.is_checking = false;
        (self.walk, self.is_stale) = (None, false);
        self.left.clear();
        self.unread.clear();
    }

    fn note_reading(&mut self, path: &[u8], cost: Duration) {
        for point in self.system.silent() {
            if is_within(&point, path) {
                self.readings.insert(point, Reading::done(cost));
            }
        }
    }

    /// Aplica os avisos que esperavam. Devolve `true` se sobrou algum.
    fn read_mail(&mut self, catalog: &mut Catalog, until: Instant, now: u32) -> io::Result<bool> {
        let mut result = Ok(());
        let mut notes = Vec::new();
        loop {
            notes.clear();
            match self.system.mail(&mut notes)? {
                Mail::Empty => return result.map(|()| false),
                Mail::Lost => {
                    (self.log)("some notices were lost, comparing everything again");
                    self.is_stale = true;
                    return result.map(|()| true);
                }
                Mail::Some => {}
            }
            let it = self.trail.take(catalog, &mut self.system, &notes, now);
            result = result.and(it);
            if Instant::now() >= until {
                return result.map(|()| true);
            }
        }
    }

    /// Compara com o índice o que já foi lido do disco, e começa outra leitura se for preciso.
    fn audit(&mut self, catalog: &mut Catalog, until: Instant, now: u32) -> io::Result<()> {
        if self.walk.is_none() {
            let Some(path) = self.trail.start_audit(catalog, &mut self.system, now) else {
                return Ok(());
            };
            match self.system.walk(path.clone(), true) {
                Ok(walk) => self.walk = Some((walk, path)),
                Err(e) => {
                    self.trail.end_audit();
                    self.trail.want(catalog, &path);
                    return Err(e);
                }
            }
        }
        let mut result = Ok(());
        while let Some((walk, path)) = &self.walk {
            match walk.try_next() {
                Ok(Some(chunk)) => {
                    let it = self.trail.check(catalog, &mut self.system, &chunk, now);
                    result = result.and(it);
                }
                Ok(None) => break,
                Err(Over) => {
                    let (path, cost) = (path.clone(), walk.started().elapsed());
                    if path == [BYTE] {
                        (self.log)(&format!("index compared with the disks in {cost:.1?}"));
                        self.is_checking = false;
                    }
                    self.walk = None;
                    self.trail.end_audit();
                    self.note_reading(&path, cost);
                }
            }
            if Instant::now() >= until {
                break;
            }
        }
        result
    }

    /// O que uma consulta faz. O que der errado num disco não impede o resto.
    fn catch_up(
        &mut self,
        catalog: &mut Catalog,
        is_watched: bool,
        until: Instant,
    ) -> io::Result<()> {
        let now = calendar::now() as u32;
        // Perguntar também pede os avisos dos discos que chegaram, e isso vem antes de qualquer leitura deles.
        let mut turned = self.system.turned().inspect_err(|_| self.is_stale = true)?;
        if self.is_stale {
            self.drop_all();
            self.trail.want(catalog, &[BYTE]);
            self.is_checking = true;
            // A comparação passa por todos os discos, e os que já estavam no índice não precisam ser lidos do zero.
            turned.clear();
        }
        self.trail.doubt(catalog, &std::mem::take(&mut self.unread));
        for path in std::mem::take(&mut self.left) {
            self.trail.want(catalog, &path);
        }
        let mut result = Ok(());
        for path in &turned {
            if path == &[BYTE] {
                // A raiz não é uma pasta de outra, e o que mudou nela só aparece comparando tudo.
                self.trail.want(catalog, path);
                self.is_checking = true;
            }
            let it = self.trail.visit(catalog, &mut self.system, path, now);
            result = result.and(it);
        }
        self.fresh.append(&mut turned);
        if is_watched && self.walk.is_none() && !self.trail.is_waiting() {
            let is_due = |point: &Vec<u8>| {
                let read = self.readings.get(point);
                read.is_none_or(|read| read.is_old(REST, false))
            };
            if let Some(point) = self.system.silent().into_iter().find(is_due) {
                self.trail.want(catalog, &point);
            }
        }
        self.trail.read_new(catalog, &mut self.system, until, now);
        let mail = self.read_mail(catalog, until, now);
        self.is_behind = *mail.as_ref().unwrap_or(&false);
        // Os avisos podem ter trazido pastas novas. Deixá-las para a próxima consulta faria a busca que pediu esta responder sem o que há nelas.
        if !self.is_behind {
            self.trail.read_new(catalog, &mut self.system, until, now);
        }
        if !self.trail.is_behind() {
            self.fresh.clear();
        }
        let audit = self.audit(catalog, until, now);
        self.is_behind |= self.is_stale
            || self.walk.is_some()
            || self.trail.is_behind()
            || (self.trail.is_waiting() && audit.is_ok());
        result.and(mail.map(drop)).and(audit)
    }
}

impl<S: System> Source for Tree<S> {
    fn scan(&mut self, index: &Path) -> io::Result<()> {
        self.drop_all();
        // Os avisos já estão sendo guardados, e contam o que mudar durante a leitura.
        self.system.turned()?;
        let mut walk = self.system.walk(vec![BYTE], false)?;
        self.unread = build(&mut walk, VolumeInfo::default(), index)?;
        self.note_reading(&[BYTE], walk.started().elapsed());
        self.is_behind = true;
        Ok(())
    }

    fn follow(&mut self, catalog: &mut Catalog, is_watched: bool) -> io::Result<bool> {
        let volumes = catalog.volumes();
        if volumes.len() != 1 || volumes[0].letter != 0 {
            return Ok(false);
        }
        let until = Instant::now() + if is_watched { SHORT } else { LONG };
        let result = self.catch_up(catalog, is_watched, until);
        self.system.let_go();
        result.map(|()| true)
    }

    fn pause(&self, is_idle: bool) -> Duration {
        match (self.is_behind, is_idle) {
            (true, _) => BREATH,
            (false, true) => IDLE,
            (false, false) => WATCHED,
        }
    }

    fn is_reading(&self) -> bool {
        self.walk.is_some()
    }

    fn leave(&mut self, catalog: &Catalog) {
        self.walk = None;
        self.left.extend(self.trail.leave(catalog));
        self.is_behind = true;
    }

    fn disks(&self, catalog: Option<&Catalog>) -> Vec<DiskInfo> {
        let silent = self.system.silent();
        let standing = |point: &Vec<u8>, is_in| match catalog {
            _ if !is_in => Standing::Out,
            Some(catalog) if !self.is_checking && !self.fresh.contains(point) => {
                match catalog.folder_of(point) {
                    Some(_) => Standing::Ready,
                    None => Standing::Closed,
                }
            }
            _ => Standing::Reading,
        };
        let mut disks = self.system.disks();
        disks.sort_unstable();
        let about = |(point, is_in): &(Vec<u8>, bool)| DiskInfo {
            letter: '\0',
            serial: number(point),
            has_journal: !silent.contains(point),
            standing: standing(point, *is_in),
        };
        disks.iter().map(about).collect()
    }

    fn alter(&mut self, alter: Alter) -> io::Result<()> {
        let mut out = self.out.clone();
        match alter {
            Alter::LeaveOut(serial) => {
                let refuse = |code| Err(io::Error::from_raw_os_error(code));
                let mut disks = self.system.disks();
                disks.retain(|(_, is_in)| *is_in);
                let this = disks.iter().find(|(point, _)| number(point) == serial);
                let Some((point, _)) = this else {
                    return refuse(NOT_HERE);
                };
                // Sem disco nenhum não sobraria nada para buscar.
                if disks.len() == 1 {
                    return refuse(IN_USE);
                }
                out.push(point.clone());
            }
            Alter::TakeIn(serial) => out.retain(|point| number(point) != serial),
            Alter::Again => {
                self.is_stale = true;
                self.is_checking = true;
                self.is_behind = true;
                return Ok(());
            }
        }
        self.keep_out(out)
    }

    fn latest(&mut self, _: &Catalog) -> Latest {
        self.trail.diary.latest()
    }

    fn end(&mut self) {
        let Some(path) = &self.diary else { return };
        let diary = &self.trail.diary;
        let raw = diary.write(|folder| created(&mut self.system, folder));
        if let Err(e) = std::fs::write(path, raw) {
            (self.log)(&format!("could not keep the latest changes: {e}"));
        }
    }

    fn lose(&mut self) {
        self.is_stale = true;
        self.is_behind = true;
    }
}

#[cfg(test)]
mod tests;
