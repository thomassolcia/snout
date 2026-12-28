//! Acesso direto a um volume NTFS. Precisa de administrador, porque passa por cima das permissões de cada arquivo.

use crate::build::Builder;
use crate::catalog::{Catalog, State};
use crate::index::VolumeInfo;
use crate::journal::{Change, changes};
use crate::mft::{List, Record, Run, data_runs, listed_records};
use crate::pipe::wide;
use crate::scan::Scanner;
use crate::server::Source;
use std::fs::File;
use std::io;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_HANDLE_EOF, ERROR_INVALID_PARAMETER, ERROR_JOURNAL_NOT_ACTIVE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_NO_BUFFERING, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW,
    GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    CREATE_USN_JOURNAL_DATA, FSCTL_CREATE_USN_JOURNAL, FSCTL_GET_NTFS_FILE_RECORD,
    FSCTL_GET_NTFS_VOLUME_DATA, FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL,
    NTFS_VOLUME_DATA_BUFFER, READ_USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V0,
};

const CHUNK: usize = 1 << 20;
const PAGE: usize = 4096;
/// Quanto do diário anterior à varredura é relido depois dela.
const OVERLAP: i64 = 8 << 20;
/// Tamanho do diário criado em um volume que ainda não tem, e quanto ele cresce de cada vez. O Windows usa o mesmo no disco do sistema.
const JOURNAL_SIZE: u64 = 32 << 20;
const JOURNAL_STEP: u64 = 8 << 20;
/// De quanto em quanto tempo procurar discos que apareceram ou sumiram.
const LOOK_AROUND: Duration = Duration::from_secs(30);
const DRIVE_FIXED: u32 = 3;

pub struct Volume {
    file: File,
    pub serial: u64,
    cluster: usize,
    record: usize,
    records: u64,
}

pub struct Journal {
    pub id: u64,
    pub first: i64,
    pub next: i64,
}

impl Journal {
    /// De onde seguir o diário depois de uma varredura que começa agora.
    ///
    /// A varredura lê o disco, e o Windows demora alguns segundos para gravar nele as mudanças da MFT. Um arquivo criado logo antes pode não estar lá, embora o diário já tenha passado por ele. Reler um trecho resolve, porque cada linha é conferida pelo estado atual do arquivo.
    fn rewind(&self) -> i64 {
        // Uma linha nunca atravessa duas páginas do diário, então o começo de uma página é sempre um ponto válido.
        let page = PAGE as i64;
        ((self.next - OVERLAP) / page * page).max(self.first)
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

impl Volume {
    pub fn open(letter: char) -> io::Result<Self> {
        let file = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_NO_BUFFERING)
            .open(format!(r"\\.\{letter}:"))?;
        let mut out = [0u64; size_of::<NTFS_VOLUME_DATA_BUFFER>().div_ceil(8)];
        control(&file, FSCTL_GET_NTFS_VOLUME_DATA, &[], bytes_mut(&mut out))?;
        // SAFETY: a estrutura só tem inteiros e o buffer tem o tamanho e o alinhamento dela.
        let data = unsafe { &*out.as_ptr().cast::<NTFS_VOLUME_DATA_BUFFER>() };
        let record = data.BytesPerFileRecordSegment as usize;
        if record == 0 || data.BytesPerCluster == 0 {
            return Err(invalid("the volume did not report its MFT format"));
        }
        Ok(Self {
            serial: data.VolumeSerialNumber as u64,
            cluster: data.BytesPerCluster as usize,
            record,
            records: data.MftValidDataLength as u64 / record as u64,
            file,
        })
    }

    pub fn records(&self) -> usize {
        self.records as usize
    }

    /// Um registro da MFT como está agora, inclusive o que o Windows ainda não gravou. `None` se estiver livre.
    pub fn record(&self, number: u64) -> io::Result<Option<Vec<u8>>> {
        let mut out = vec![0u8; self.record + 16];
        let len = match control(
            &self.file,
            FSCTL_GET_NTFS_FILE_RECORD,
            &number.to_le_bytes(),
            &mut out,
        ) {
            Ok(len) => len,
            Err(e) if e.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => return Ok(None),
            Err(e) => return Err(e),
        };
        // Para um registro livre o Windows devolve o anterior em uso.
        let found = u64::from_le_bytes(out[..8].try_into().unwrap()) & crate::mft::RECORD_MASK;
        if len < 12 || found != number {
            return Ok(None);
        }
        out.drain(..12);
        out.truncate(self.record);
        Ok(Some(out))
    }

    /// Como o arquivo deste registro está agora.
    pub fn state(&self, number: u32) -> io::Result<Option<State>> {
        let Some(raw) = self.record(number as u64)? else {
            return Ok(None);
        };
        let Some(record) = Record::parse(&raw).filter(|r| r.base.is_none()) else {
            return Ok(None);
        };
        Ok(Some(State::read(
            &record,
            &self.continuations(number as u64, &record)?,
        )))
    }

    /// Os outros registros em que `record` continua.
    pub fn continuations(&self, number: u64, record: &Record) -> io::Result<Vec<Vec<u8>>> {
        let list = match &record.list {
            None => return Ok(Vec::new()),
            Some(List::Here(bytes)) => bytes.to_vec(),
            Some(List::OnDisk { runs, size }) => {
                let mut bytes = Vec::new();
                self.read_runs(runs, *size, |part| bytes.extend_from_slice(part))?;
                bytes
            }
        };
        let mut out = Vec::new();
        for other in listed_records(&list).into_iter().filter(|n| *n != number) {
            out.extend(self.record(other)?);
        }
        Ok(out)
    }

    fn read_runs(
        &self,
        runs: &[Run],
        mut left: u64,
        mut f: impl FnMut(&mut [u8]),
    ) -> io::Result<()> {
        let mut space = vec![0u8; CHUNK + PAGE];
        let start = space.as_ptr().align_offset(PAGE);
        let buf = &mut space[start..start + CHUNK];
        for run in runs {
            let mut len = run.clusters.saturating_mul(self.cluster as u64);
            let mut at = run.cluster.map(|c| c.saturating_mul(self.cluster as u64));
            while len > 0 && left > 0 {
                let part = len.min(CHUNK as u64) as usize;
                match &mut at {
                    Some(at) => {
                        self.read_exact(&mut buf[..part], *at)?;
                        *at += part as u64;
                    }
                    None => buf[..part].fill(0),
                }
                let useful = left.min(part as u64);
                f(&mut buf[..useful as usize]);
                len -= part as u64;
                left -= useful;
            }
        }
        Ok(())
    }

    fn read_exact(&self, buf: &mut [u8], at: u64) -> io::Result<()> {
        let mut done = 0;
        while done < buf.len() {
            match self.file.seek_read(&mut buf[done..], at + done as u64)? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                n => done += n,
            }
        }
        Ok(())
    }

    /// Lê a MFT inteira em ordem e entrega um registro por vez, ainda com os setores protegidos.
    pub fn each_record(&self, mut f: impl FnMut(u64, &mut [u8])) -> io::Result<()> {
        let raw = self
            .record(0)?
            .ok_or_else(|| invalid("the MFT has no record zero"))?;
        let first = Record::parse(&raw).ok_or_else(|| invalid("record zero is unreadable"))?;
        // Uma MFT muito fragmentada também pode continuar em outros registros.
        let mut pieces = data_runs(&raw);
        for other in self.continuations(0, &first)? {
            pieces.extend(data_runs(&other));
        }
        pieces.sort_unstable_by_key(|p| p.0);
        let runs: Vec<Run> = pieces.into_iter().flat_map(|p| p.1).collect();

        let mut number = 0;
        let mut partial: Vec<u8> = Vec::new();
        self.read_runs(&runs, self.records * self.record as u64, |mut part| {
            // Só acontece com clusters menores que um registro: ele começa num trecho e acaba em outro.
            if !partial.is_empty() {
                let (head, rest) = part.split_at_mut((self.record - partial.len()).min(part.len()));
                partial.extend_from_slice(head);
                part = rest;
                if partial.len() < self.record {
                    return;
                }
                f(number, &mut partial);
                number += 1;
                partial.clear();
            }
            let mut records = part.chunks_exact_mut(self.record);
            for record in &mut records {
                f(number, record);
                number += 1;
            }
            partial.extend_from_slice(records.into_remainder());
        })
    }

    pub fn journal(&self) -> io::Result<Journal> {
        let mut out = [0u64; size_of::<USN_JOURNAL_DATA_V0>().div_ceil(8)];
        control(
            &self.file,
            FSCTL_QUERY_USN_JOURNAL,
            &[],
            bytes_mut(&mut out),
        )?;
        // SAFETY: a estrutura só tem inteiros e o buffer tem o tamanho e o alinhamento dela.
        let data = unsafe { &*out.as_ptr().cast::<USN_JOURNAL_DATA_V0>() };
        Ok(Journal {
            id: data.UsnJournalID,
            first: data.FirstUsn,
            next: data.NextUsn,
        })
    }

    /// Liga o diário se o volume ainda não tiver um.
    fn ensure_journal(&self) -> io::Result<()> {
        match self.journal() {
            Err(e) if e.raw_os_error() == Some(ERROR_JOURNAL_NOT_ACTIVE as i32) => {
                let ask = CREATE_USN_JOURNAL_DATA {
                    MaximumSize: JOURNAL_SIZE,
                    AllocationDelta: JOURNAL_STEP,
                };
                // SAFETY: a estrutura só tem inteiros, sem espaço vazio entre eles.
                let input = unsafe {
                    std::slice::from_raw_parts((&raw const ask).cast::<u8>(), size_of_val(&ask))
                };
                control(&self.file, FSCTL_CREATE_USN_JOURNAL, input, &mut []).map(|_| ())
            }
            other => other.map(|_| ()),
        }
    }

    /// Lê as mudanças a partir de `from`. Devolve também de onde continuar.
    pub fn changes(&self, journal: u64, from: i64, mask: u32) -> io::Result<(i64, Vec<Change>)> {
        let ask = READ_USN_JOURNAL_DATA_V0 {
            StartUsn: from,
            ReasonMask: mask,
            ReturnOnlyOnClose: 0,
            Timeout: 0,
            BytesToWaitFor: 0,
            UsnJournalID: journal,
        };
        // SAFETY: a estrutura só tem inteiros, sem espaço vazio entre eles.
        let input =
            unsafe { std::slice::from_raw_parts((&raw const ask).cast::<u8>(), size_of_val(&ask)) };
        let mut out = vec![0u64; 8192];
        let bytes = bytes_mut(&mut out);
        let len = match control(&self.file, FSCTL_READ_USN_JOURNAL, input, bytes) {
            Ok(len) => len,
            Err(e) if e.raw_os_error() == Some(ERROR_HANDLE_EOF as i32) => {
                return Ok((from, Vec::new()));
            }
            Err(e) => return Err(e),
        };
        if len < 8 {
            return Err(invalid("short reply from the journal"));
        }
        let next = i64::from_le_bytes(bytes[..8].try_into().unwrap());
        Ok((next, changes(&bytes[8..len])))
    }
}

/// Lê os volumes inteiros e grava o índice deles em `path`.
pub fn index_volumes(path: &Path, letters: &[char]) -> io::Result<()> {
    let mut builder = Builder::default();
    for (i, letter) in letters.iter().enumerate() {
        let explain = |e: io::Error| io::Error::new(e.kind(), format!("{letter}: {e}"));
        let disk = Volume::open(*letter).map_err(explain)?;
        // O ponto do diário é anotado antes da leitura: o que mudar durante ela volta por ele.
        let journal = disk.journal().map_err(explain)?;
        let mut scanner =
            Scanner::new(&mut builder, i as u8, &format!("{letter}:"), disk.records());
        disk.each_record(|number, raw| scanner.record(number, raw))
            .map_err(explain)?;
        let info = VolumeInfo {
            serial: disk.serial,
            journal: journal.id,
            next_usn: journal.rewind(),
            letter: *letter as u32,
            ..Default::default()
        };
        if !scanner.finish(info) {
            return Err(explain(invalid("the root folder is missing from the MFT")));
        }
    }
    builder.finish(path)
}

fn is_fixed_ntfs(letter: char) -> bool {
    let root = wide(&format!("{letter}:\\"));
    let mut system = [0u16; 16];
    // SAFETY: o caminho termina em zero, e o tamanho informado é o do buffer. O resto não interessa e vai nulo.
    unsafe {
        GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED
            && GetVolumeInformationW(
                root.as_ptr(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                system.as_mut_ptr(),
                system.len() as u32,
            ) != 0
            && system.starts_with(&wide("NTFS"))
    }
}

/// Letras dos discos fixos em NTFS.
pub fn fixed_ntfs() -> Vec<char> {
    // SAFETY: a chamada não recebe nada.
    let mask = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(i, letter)| mask >> i & 1 == 1 && is_fixed_ntfs(*letter))
        .map(|(_, letter)| letter)
        .collect()
}

/// Os discos desta máquina.
///
/// Cada volume é aberto só na hora de consultar. Um HD externo costuma se apresentar como disco fixo, e com o volume aberto o tempo todo o Windows não deixaria removê-lo com segurança.
pub struct Disks {
    seen: Vec<char>,
    /// Os que deram para ler. Um volume bloqueado pelo BitLocker, por exemplo, fica de fora até ser aberto.
    used: Vec<char>,
    looked: Instant,
}

impl Default for Disks {
    fn default() -> Self {
        Self::new()
    }
}

impl Disks {
    pub fn new() -> Self {
        let seen = fixed_ntfs();
        Self {
            used: seen.clone(),
            seen,
            looked: Instant::now(),
        }
    }

    fn changed(&mut self) -> bool {
        self.looked = Instant::now();
        fixed_ntfs() != self.seen
    }
}

impl Source for Disks {
    fn scan(&mut self, index: &Path) -> io::Result<()> {
        *self = Self::new();
        let mut problem = io::Error::other("no fixed NTFS disk");
        self.used.retain(|letter| {
            let ready = Volume::open(*letter).and_then(|disk| disk.ensure_journal());
            match ready {
                Ok(()) => true,
                Err(e) => {
                    problem = io::Error::new(e.kind(), format!("{letter}: {e}"));
                    false
                }
            }
        });
        if self.used.is_empty() {
            return Err(problem);
        }
        index_volumes(index, &self.used)
    }

    fn follow(&mut self, catalog: &mut Catalog) -> io::Result<bool> {
        if self.looked.elapsed() > LOOK_AROUND && self.changed() {
            return Ok(false);
        }
        let indexed = catalog
            .volumes()
            .iter()
            .filter_map(|v| char::from_u32(v.letter));
        if !indexed.eq(self.used.iter().copied()) {
            return Ok(false);
        }
        // Um disco com problema não impede os outros de seguir em dia.
        let mut problem = None;
        for (i, letter) in self.used.clone().into_iter().enumerate() {
            match Volume::open(letter).and_then(|disk| catalog.follow(i, &disk)) {
                Ok(true) => {}
                Ok(false) => return Ok(false),
                Err(_) if self.changed() => return Ok(false),
                Err(e) => problem = Some(io::Error::new(e.kind(), format!("{letter}: {e}"))),
            }
        }
        problem.map_or(Ok(true), Err)
    }
}

fn bytes_mut(words: &mut [u64]) -> &mut [u8] {
    // SAFETY: qualquer `u64` é formado por bytes válidos.
    unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr().cast(), size_of_val(words)) }
}

fn control(file: &File, code: u32, input: &[u8], output: &mut [u8]) -> io::Result<usize> {
    let mut returned = 0;
    // SAFETY: os ponteiros e tamanhos vêm de fatias válidas durante a chamada, que é síncrona.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            code,
            input.as_ptr().cast(),
            input.len() as u32,
            output.as_mut_ptr().cast(),
            output.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(returned as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconhece_o_disco_do_sistema() {
        let system = std::env::var("SystemDrive").unwrap();
        let letters = fixed_ntfs();
        assert!(letters.contains(&system.chars().next().unwrap()));
        assert!(letters.is_sorted());
        assert!(!is_fixed_ntfs('?'));
    }
}
