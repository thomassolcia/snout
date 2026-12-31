//! Direct access to an NTFS volume. It needs administrator, because it goes over each file's permissions.

use crate::build::Builder;
use crate::catalog::State;
use crate::index::VolumeInfo;
use crate::journal::{Change, RELEVANT, changes};
use crate::mft::{List, Record, Run, data_runs, listed_records};
use crate::scan::Scanner;
use crate::server::{Hear, Sound};
use std::fs::File;
use std::io;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::thread::JoinHandle;
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    ERROR_HANDLE_EOF, ERROR_INVALID_PARAMETER, ERROR_JOURNAL_NOT_ACTIVE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_NO_BUFFERING, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
};
use windows_sys::Win32::System::IO::{CancelSynchronousIo, DeviceIoControl};
use windows_sys::Win32::System::Ioctl::{
    CREATE_USN_JOURNAL_DATA, FSCTL_CREATE_USN_JOURNAL, FSCTL_GET_NTFS_FILE_RECORD,
    FSCTL_GET_NTFS_VOLUME_DATA, FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL,
    IOCTL_STORAGE_GET_HOTPLUG_INFO, NTFS_VOLUME_DATA_BUFFER, READ_USN_JOURNAL_DATA_V0,
    USN_JOURNAL_DATA_V0,
};

const CHUNK: usize = 1 << 20;
const PAGE: usize = 4096;
/// How much of the journal from before the scan is read again after it.
const OVERLAP: i64 = 8 << 20;
/// How much of the journal goes into the list of what changed last.
const TAIL: i64 = 16 << 20;
/// Size of the journal created on a volume that doesn't have one yet, and how much it grows at a time. Windows uses the same on the system disk.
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
    /// From where to follow the journal after a scan that starts now.
    ///
    /// The scan reads the disk, and Windows takes a few seconds to write the MFT changes to it. A file created just before may not be there, although the journal has already gone past it. Reading a stretch again solves it, because each line is checked against the file's current state.
    fn rewind(&self) -> i64 {
        self.back(OVERLAP)
    }

    /// A point of the journal `bytes` from the end.
    fn back(&self, bytes: i64) -> i64 {
        // A line never crosses two pages of the journal, so the start of a page is always a valid point.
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
        // SAFETY: the structure has only integers and the buffer has its size and alignment.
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

    /// An MFT record as it is now, including what Windows hasn't written yet. `None` if it is free.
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
        // For a free record Windows returns the previous one in use.
        let found = u64::from_le_bytes(out[..8].try_into().unwrap()) & crate::mft::RECORD_MASK;
        if len < 12 || found != number {
            return Ok(None);
        }
        out.drain(..12);
        out.truncate(self.record);
        Ok(Some(out))
    }

    /// How the file of this record is now.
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

    /// The other records in which `record` continues.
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

    /// Reads the whole MFT in order and hands over one record at a time, still with the sectors protected.
    pub fn each_record(&self, mut f: impl FnMut(u64, &mut [u8])) -> io::Result<()> {
        let raw = self
            .record(0)?
            .ok_or_else(|| invalid("the MFT has no record zero"))?;
        let first = Record::parse(&raw).ok_or_else(|| invalid("record zero is unreadable"))?;
        // A very fragmented MFT may also continue in other records.
        let mut pieces = data_runs(&raw);
        for other in self.continuations(0, &first)? {
            pieces.extend(data_runs(&other));
        }
        pieces.sort_unstable_by_key(|p| p.0);
        let runs: Vec<Run> = pieces.into_iter().flat_map(|p| p.1).collect();

        let mut number = 0;
        let mut partial: Vec<u8> = Vec::new();
        self.read_runs(&runs, self.records * self.record as u64, |mut part| {
            // Only happens with clusters smaller than a record: it starts in one run and ends in another.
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
        // SAFETY: the structure has only integers and the buffer has its size and alignment.
        let data = unsafe { &*out.as_ptr().cast::<USN_JOURNAL_DATA_V0>() };
        Ok(Journal {
            id: data.UsnJournalID,
            first: data.FirstUsn,
            next: data.NextUsn,
        })
    }

    /// Turns on the journal if the volume doesn't have one yet.
    pub fn ensure_journal(&self) -> io::Result<()> {
        match self.journal() {
            Err(e) if e.raw_os_error() == Some(ERROR_JOURNAL_NOT_ACTIVE as i32) => {
                let ask = CREATE_USN_JOURNAL_DATA {
                    MaximumSize: JOURNAL_SIZE,
                    AllocationDelta: JOURNAL_STEP,
                };
                // SAFETY: the structure has only integers, with no padding between them.
                let input = unsafe {
                    std::slice::from_raw_parts((&raw const ask).cast::<u8>(), size_of_val(&ask))
                };
                control(&self.file, FSCTL_CREATE_USN_JOURNAL, input, &mut []).map(|_| ())
            }
            other => other.map(|_| ()),
        }
    }

    /// Hands over the end of the journal, one piece at a time.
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

    /// Reads the changes starting at `from`. Also returns from where to continue.
    pub fn changes(&self, journal: u64, from: i64, mask: u32) -> io::Result<(i64, Vec<Change>)> {
        self.read_journal(journal, from, mask, 0, &mut vec![0; 8192])
    }

    /// With `least` above zero, and nothing new since `from`, the call only comes back when the journal has grown that many bytes.
    fn read_journal(
        &self,
        journal: u64,
        from: i64,
        mask: u32,
        least: u64,
        out: &mut [u64],
    ) -> io::Result<(i64, Vec<Change>)> {
        let ask = READ_USN_JOURNAL_DATA_V0 {
            StartUsn: from,
            ReasonMask: mask,
            ReturnOnlyOnClose: 0,
            Timeout: 0,
            BytesToWaitFor: least,
            UsnJournalID: journal,
        };
        // SAFETY: the structure has only integers, with no padding between them.
        let input =
            unsafe { std::slice::from_raw_parts((&raw const ask).cast::<u8>(), size_of_val(&ask)) };
        let bytes = bytes_mut(out);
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

/// How much of the journal an [`Ear`] takes at a time, in bytes.
const EARFUL: usize = 8 << 10;
/// Rest between hearing the disk and hearing it again. The first change is told at once, and in the middle of many this gathers them instead of waking up for each one.
const BREATH: Duration = Duration::from_millis(20);

/// Waits for what changes on a volume, instead of asking from time to time. The disk stays open all the while, and because of that it only serves one that never leaves the computer.
pub struct Ear {
    volume: Volume,
    journal: u64,
    from: i64,
    /// The last read did not take everything there was.
    is_behind: bool,
}

impl Ear {
    pub fn open(letter: char) -> io::Result<Self> {
        let volume = Volume::open(letter)?;
        let journal = volume.journal()?;
        Ok(Self {
            volume,
            journal: journal.id,
            from: journal.next,
            is_behind: true,
        })
    }
}

impl Hear for Ear {
    fn hear(&mut self) -> io::Result<Sound> {
        let mut out = [0u64; EARFUL / 8];
        loop {
            if !self.is_behind {
                std::thread::sleep(BREATH);
            }
            let from = self.from;
            let (next, mut changes) =
                self.volume
                    .read_journal(self.journal, from, RELEVANT, 1, &mut out)?;
            // The name of the folder says nothing of what is going to show up or vanish with it.
            changes.retain(|change| !change.is_guard());
            self.from = next;
            self.is_behind = next - from > EARFUL as i64 / 2;
            if !changes.is_empty() {
                return Ok(Sound::Changes(changes));
            }
        }
    }
}

/// Takes a thread out of the call it is stuck in, such as that of [`Ear::hear`].
pub fn interrupt<T>(thread: &JoinHandle<T>) {
    // SAFETY: the handle is valid while the `JoinHandle` exists. If the thread is not waiting for anything, nothing happens.
    unsafe { CancelSynchronousIo(thread.as_raw_handle()) };
}

/// Whether the disk of this letter is there to stay. An external one also presents itself as fixed, and the difference is that Windows lets it be unplugged with the computer on. If it does not say, better not to count on it.
pub fn is_built_in(letter: char) -> bool {
    // Without asking for any access, Windows does not even wake up the disk.
    let path = format!(r"\\.\{letter}:");
    let asked = File::options().access_mode(0).share_mode(7).open(path);
    // The size, and then a yes or no in each byte: the media comes out, the media is swapped and the disk is unplugged with everything on.
    let mut out = [0u8; 8];
    let answer =
        asked.and_then(|file| control(&file, IOCTL_STORAGE_GET_HOTPLUG_INFO, &[], &mut out));
    answer.is_ok_and(|len| len >= 7) && out[4..7] == [0; 3]
}

/// Reads the whole volumes and writes their index to `path`.
pub fn index_volumes(path: &Path, letters: &[char]) -> io::Result<()> {
    let mut builder = Builder::default();
    for (i, letter) in letters.iter().enumerate() {
        let explain = |e: io::Error| io::Error::new(e.kind(), format!("{letter}: {e}"));
        let disk = Volume::open(*letter).map_err(explain)?;
        // The journal point is noted before the read: what changes during it comes back through the journal.
        let journal = disk.journal().map_err(explain)?;
        let mut scanner =
            Scanner::new(&mut builder, i as u8, &format!("{letter}:"), disk.records());
        // It only brings forward what will come back through the journal anyway, so an error here loses nothing.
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
    // SAFETY: any `u64` is made of valid bytes.
    unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr().cast(), size_of_val(words)) }
}

pub(crate) fn control(
    file: &File,
    code: u32,
    input: &[u8],
    output: &mut [u8],
) -> io::Result<usize> {
    let mut returned = 0;
    // SAFETY: the pointers and sizes come from slices that are valid during the call, which is synchronous.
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
