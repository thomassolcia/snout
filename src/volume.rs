//! Acesso direto a um volume NTFS. Precisa de administrador, porque passa por cima das permissões de cada arquivo.

use crate::build::Builder;
use crate::catalog::State;
use crate::index::VolumeInfo;
use crate::journal::{Change, RELEVANT, changes};
use crate::mft::{List, Record, Run, data_runs, listed_records};
use crate::scan::Scanner;
use std::fs::File;
use std::io;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use windows_sys::Win32::Foundation::{
    ERROR_HANDLE_EOF, ERROR_INVALID_PARAMETER, ERROR_JOURNAL_NOT_ACTIVE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_NO_BUFFERING, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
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
/// Quanto do diário entra na lista do que mudou por último.
const TAIL: i64 = 16 << 20;
/// Tamanho do diário criado em um volume que ainda não tem, e quanto ele cresce de cada vez. O Windows usa o mesmo no disco do sistema.
const JOURNAL_SIZE: u64 = 32 << 20;
const JOURNAL_STEP: u64 = 8 << 20;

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
        self.back(OVERLAP)
    }

    /// Um ponto do diário a `bytes` do fim.
    fn back(&self, bytes: i64) -> i64 {
        // Uma linha nunca atravessa duas páginas do diário, então o começo de uma página é sempre um ponto válido.
        let page = PAGE as i64;
        ((self.next - bytes) / page * page).max(self.first)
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
    pub fn ensure_journal(&self) -> io::Result<()> {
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

    /// Entrega o fim do diário, um pedaço de cada vez.
    pub fn recent(&self, mask: u32, read: &mut dyn FnMut(&[Change])) -> io::Result<()> {
        let journal = self.journal()?;
        self.each_change(&journal, journal.back(TAIL), mask, read)
    }

    fn each_change(
        &self,
        journal: &Journal,
        mut from: i64,
        mask: u32,
        read: &mut dyn FnMut(&[Change]),
    ) -> io::Result<()> {
        while from < journal.next {
            let (next, changes) = self.changes(journal.id, from, mask)?;
            if next <= from {
                break;
            }
            read(&changes);
            from = next;
        }
        Ok(())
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
        // Só adianta o que vai voltar pelo diário de qualquer jeito, então um erro aqui não perde nada.
        _ = disk.each_change(&journal, journal.rewind(), RELEVANT, &mut |changes| {
            scanner.note(changes)
        });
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
