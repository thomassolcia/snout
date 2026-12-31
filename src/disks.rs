//! The disks of this machine and how each one is followed.
//!
//! An NTFS disk is read through the MFT and followed through the change journal. The others, such as a USB stick in FAT32 or a hard disk in exFAT, have neither of the two: they are read folder by folder, and again from time to time while there is a window open.
//!
//! No external disk stays open between one query and another. It usually presents itself as a fixed disk, and with it open all the time Windows would not let it be removed safely. The ones inside the computer are open while there is some window, waiting for the next change.

use crate::build::Builder;
use crate::catalog::{Catalog, Fresh};
use crate::changes::REASONS;
use crate::index::VolumeInfo;
use crate::journal::Change;
use crate::listing::Listing;
use crate::pipe::wide;
use crate::protocol::{Alter, DiskInfo, Standing};
use crate::server::{Hear, Reading, Source, Turn};
use crate::volume::{Ear, Volume, index_volumes, is_built_in};
use std::fs::File;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_NO_MEDIA_IN_DRIVE, ERROR_NOT_READY, ERROR_NOT_SUPPORTED,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetErrorMode};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::IOCTL_STORAGE_CHECK_VERIFY2;
use windows_sys::Win32::System::SystemServices::FILE_PERSISTENT_ACLS;

/// Where what is left out of the search is stored, next to the index.
const LEFT_OUT: &str = "left-out.txt";
/// How often to look at each letter again. A letter that appears or vanishes is noticed right away; this is for a card swapped inside the same reader.
const LOOK_AROUND: Duration = Duration::from_secs(30);
/// How often to ask a USB stick or card reader whether there is still media in it.
const MEDIA_REST: Duration = Duration::from_secs(2);
/// Rest of a disk without a journal when nothing indicates that it changed.
const WALK_REST: Duration = Duration::from_secs(15);
/// How long to wait before trying again a disk that could not be read, such as one locked by BitLocker.
const REFUSED_REST: Duration = Duration::from_secs(300);
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// Through the MFT and the journal.
    Journal,
    /// Folder by folder.
    Walk,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Disk {
    letter: char,
    /// The number the disk gets when it is formatted. NTFS uses a larger one, and this is its lower half.
    serial: u32,
    way: Way,
    /// It never leaves the computer, so it can stay open.
    is_built_in: bool,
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

    /// Whether this volume of the index is this disk, read the same way.
    fn is(self, info: &VolumeInfo) -> bool {
        let has_journal = info.journal != 0;
        self.letter as u32 == info.letter
            && self.serial == info.serial as u32
            && has_journal == (self.way == Way::Journal)
    }

    fn can_be_heard(&self) -> bool {
        self.way == Way::Journal && self.is_built_in
    }

    fn free(self) -> Option<u64> {
        let mut free = 0;
        let none = std::ptr::null_mut();
        // SAFETY: the path ends in zero, and what is of no interest goes null.
        let ok = unsafe { GetDiskFreeSpaceExW(self.root().as_ptr(), none, none, &mut free) };
        (ok != 0).then_some(free)
    }

    /// Reads the whole disk into an index of its own, at `path`.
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
        let path = format!("{}:", self.letter);
        if has_permissions(self.letter) {
            Listing::read_guarded(&path)
        } else {
            Listing::read(&path)
        }
    }

    fn explain(self, e: &io::Error) -> io::Error {
        io::Error::new(e.kind(), format!("{}: {e}", self.letter))
    }
}

/// The number and the file system of the disk at this letter.
fn look_at(letter: char) -> Option<(u32, String)> {
    let root = wide(&format!("{letter}:\\"));
    let (mut serial, mut system) = (0, [0u16; 16]);
    let none = std::ptr::null_mut();
    // SAFETY: the path ends in zero, and the size given is that of the buffer. The rest is of no interest and goes null.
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

/// Whether each folder of this disk can say who opens it. FAT32 and exFAT don't have where to write that. A disk that doesn't answer counts as having it.
fn has_permissions(letter: char) -> bool {
    let root = wide(&format!("{letter}:\\"));
    let (mut flags, none) = (0, std::ptr::null_mut());
    // SAFETY: the path ends in zero, and what is of no interest goes null.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            none,
            0,
            none.cast(),
            none.cast(),
            &mut flags,
            none,
            0,
        )
    };
    ok == 0 || flags & FILE_PERSISTENT_ACLS != 0
}

/// The numbers of the disks that are left out, one per line.
fn numbers(text: &str) -> Vec<u32> {
    let read = |line: &str| u32::from_str_radix(line.trim(), 16).ok();
    text.lines().filter_map(read).collect()
}

fn letters() -> u32 {
    // SAFETY: the call takes nothing.
    unsafe { GetLogicalDrives() }
}

fn each(letters: u32) -> impl Iterator<Item = (u32, char)> {
    let all = ('A'..='Z')
        .enumerate()
        .map(|(at, letter)| (1 << at, letter));
    all.filter(move |(bit, _)| letters & bit != 0)
}

fn kind_of(letter: char) -> u32 {
    // SAFETY: the path ends in zero.
    unsafe { GetDriveTypeW(wide(&format!("{letter}:\\")).as_ptr()) }
}

fn removable(letters: u32) -> u32 {
    let ours = each(letters).filter(|(_, letter)| kind_of(*letter) == DRIVE_REMOVABLE);
    ours.fold(0, |all, (bit, _)| all | bit)
}

/// Which of these letters have no media.
///
/// A USB stick ejected and still plugged in keeps the letter, and Windows keeps answering from memory the volume number, the free space and even what is in the folders. This question goes all the way to the device.
fn without_media(letters: u32) -> u32 {
    let empty = each(letters).filter(|(_, letter)| is_empty(*letter));
    empty.fold(0, |all, (bit, _)| all | bit)
}

fn is_empty(letter: char) -> bool {
    // Without asking for any access, Windows does not try to mount the disk.
    let path = format!(r"\\.\{letter}:");
    let asked = File::options().access_mode(0).share_mode(7).open(path);
    let answer = asked.and_then(|file| {
        let (none, mut returned) = (std::ptr::null_mut(), 0);
        // SAFETY: the handle is valid, and the call neither receives nor returns data.
        let ok = unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                IOCTL_STORAGE_CHECK_VERIFY2,
                none,
                0,
                none,
                0,
                &mut returned,
                none.cast(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    });
    // Not every disk knows the question, and one that doesn't understand it is not empty.
    let code = answer.err().and_then(|e| e.raw_os_error());
    code.is_some_and(|code| [ERROR_NOT_READY, ERROR_NO_MEDIA_IN_DRIVE].contains(&(code as u32)))
}

/// The disks in `letters`, one bit for each letter. `before` are those already known.
fn look(letters: u32, before: &[Disk]) -> Vec<Disk> {
    each(letters)
        .filter_map(|(_, letter)| {
            let kind = kind_of(letter);
            if ![DRIVE_FIXED, DRIVE_REMOVABLE].contains(&kind) {
                return None;
            }
            let old = before.iter().find(|disk| disk.letter == letter);
            let Some((serial, system)) = look_at(letter) else {
                // A card reader without a card has no disk. A fixed disk that did not answer is still there, it is just busy.
                return old.filter(|_| kind == DRIVE_FIXED).copied();
            };
            let known = old.filter(|old| old.serial == serial);
            let way = match (system.as_str(), kind, known) {
                ("NTFS", _, Some(old)) => old.way,
                ("NTFS", DRIVE_FIXED, None) => Way::Journal,
                // On a USB stick in NTFS the journal is only used if it already exists. Creating one would write to someone's USB stick without anyone having asked.
                ("NTFS", _, None) => match Volume::open(letter).and_then(|volume| volume.journal())
                {
                    Ok(_) => Way::Journal,
                    Err(_) => Way::Walk,
                },
                _ => Way::Walk,
            };
            Some(Disk {
                letter,
                serial,
                way,
                is_built_in: known.map_or_else(|| is_built_in(letter), |old| old.is_built_in),
            })
        })
        .collect()
}

/// What a read in progress is going to bring.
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

/// How a disk without a journal was at the last read.
struct Walked {
    disk: Disk,
    read: Reading,
    free: Option<u64>,
}

pub struct Disks {
    /// Where the index of an arriving disk is.
    apart: PathBuf,
    letters: u32,
    looked: Instant,
    /// The letters of USB sticks and card readers, and which of them had no media at the last answer.
    removable: u32,
    empty: u32,
    /// The question in progress. In the middle of a copy the device takes long to answer, and searches must not wait for it.
    asking: Option<JoinHandle<u32>>,
    asked: Instant,
    /// Who answers. In the tests, a fake device.
    media: fn(u32) -> u32,
    here: Vec<Disk>,
    /// Those that are in the computer and someone took out of the search.
    aside: Vec<Disk>,
    /// Which ones are left out, by number, and where that is stored. It also applies to a disk that is not connected now.
    out: Vec<u32>,
    out_path: PathBuf,
    /// The read in progress. One at a time, and never holding up searches.
    job: Option<Job>,
    /// The disk that has just been read and is not in the catalog yet.
    ready: Option<(Disk, Fresh)>,
    walked: Vec<Walked>,
    /// Disks whose journal no longer covers what is missing. Their old index counts until the new one is ready.
    stale: Vec<Disk>,
    refused: Vec<(Disk, Instant)>,
    /// Disks without a journal that the window may have just changed.
    hurried: Vec<Disk>,
}

impl Disks {
    /// `folder` is the folder of the index.
    pub fn new(folder: &Path) -> Self {
        // SAFETY: the call only changes how Windows warns this process. Without it, an empty reader would pop up a question on screen.
        unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
        let letters = letters();
        let removable = removable(letters);
        let empty = without_media(removable);
        let out_path = folder.join(LEFT_OUT);
        let out = std::fs::read_to_string(&out_path).map_or(Vec::new(), |text| numbers(&text));
        let all = look(letters & !empty, &[]);
        let (aside, here) = all.into_iter().partition(|disk| out.contains(&disk.serial));
        Self {
            apart: folder.join("disk.snout"),
            letters,
            looked: Instant::now(),
            removable,
            empty,
            asking: None,
            asked: Instant::now(),
            media: without_media,
            here,
            aside,
            out,
            out_path,
            job: None,
            ready: None,
            walked: Vec::new(),
            stale: Vec::new(),
            refused: Vec::new(),
            hurried: Vec::new(),
        }
    }

    fn look(&mut self, is_forced: bool) {
        let is_news = self.check_media();
        let letters = letters();
        let is_same = letters == self.letters && !is_news;
        if is_same && !is_forced && self.looked.elapsed() < LOOK_AROUND {
            return;
        }
        if letters != self.letters {
            self.removable = removable(letters);
        }
        (self.letters, self.looked) = (letters, Instant::now());
        self.empty &= letters;
        let before: Vec<Disk> = self.here.iter().chain(&self.aside).copied().collect();
        let all = look(letters & !self.empty, &before);
        let out = &self.out;
        (self.aside, self.here) = all.into_iter().partition(|disk| out.contains(&disk.serial));
        let here = &self.here;
        self.stale.retain(|disk| here.contains(disk));
        self.hurried.retain(|disk| here.contains(disk));
        self.walked.retain(|walked| here.contains(&walked.disk));
        // A disk that left and came back deserves another chance.
        self.refused
            .retain(|(disk, at)| here.contains(disk) && at.elapsed() < REFUSED_REST);
    }

    /// Asks the devices whether there is still media in them and keeps the previous answer. Returns whether it changed.
    fn check_media(&mut self) -> bool {
        let before = self.empty;
        if let Some(asking) = self.asking.take_if(|asking| asking.is_finished()) {
            self.asked = Instant::now();
            self.empty = asking.join().unwrap_or(before);
        }
        let is_due = self.removable != 0 && self.asked.elapsed() >= MEDIA_REST;
        if self.asking.is_none() && is_due {
            let (media, removable) = (self.media, self.removable);
            let ask = move || media(removable);
            self.asking = std::thread::Builder::new().spawn(ask).ok();
        }
        self.empty != before
    }

    fn disk_of(&self, info: &VolumeInfo) -> Option<Disk> {
        self.here.iter().copied().find(|disk| disk.is(info))
    }

    /// Stores what a read brought, if it has finished.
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
                    catalog.refresh(at as u8, &listing, crate::calendar::now() as u32);
                }
            }
            Err(e) => {
                self.look(true);
                // If the journal still covers what is missing, the previous index still serves.
                self.stale.retain(|other| *other != disk);
                // Removing the disk in the middle of the read is not a problem.
                if self.here.contains(&disk) {
                    self.refused.push((disk, Instant::now()));
                    return Err(disk.explain(&e));
                }
            }
        }
        Ok(())
    }

    /// The next disk to read: first those missing from the catalog, then those that may have changed.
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
        if self.here.is_empty() && !self.aside.is_empty() {
            // All those here were taken out of the search. An empty index says that, and the lack of it would leave the window waiting for a read that isn't coming.
            return Builder::default().finish(index);
        }
        let mut problem = io::Error::other("no disk to read");
        let mut used = Vec::new();
        for disk in self.here.iter().filter(|disk| disk.way == Way::Journal) {
            match Volume::open(disk.letter).and_then(|volume| volume.ensure_journal()) {
                Ok(()) => used.push(disk.letter),
                Err(e) => problem = disk.explain(&e),
            }
        }
        // The others are read later, with nobody waiting for them.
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
        // A disk with a problem does not stop the others from staying up to date.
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

    fn recent(&mut self, info: &VolumeInfo, read: &mut dyn FnMut(&[Change])) -> io::Result<()> {
        match self.disk_of(info) {
            Some(disk) if disk.way == Way::Journal => {
                Volume::open(disk.letter)?.recent(REASONS, read)
            }
            _ => Ok(()),
        }
    }

    fn can_hear(&self) -> bool {
        self.here.iter().any(Disk::can_be_heard)
    }

    fn ears(&self, heard: &[u32]) -> Vec<(u32, Box<dyn Hear>)> {
        let here = self.here.iter().filter(|disk| disk.can_be_heard());
        let new = here.filter(|disk| !heard.contains(&disk.serial));
        // One that does not open now is tried again on the next round.
        let open = new.filter_map(|disk| Some((disk.serial, Ear::open(disk.letter).ok()?)));
        open.map(|(serial, ear)| (serial, Box::new(ear) as Box<dyn Hear>))
            .collect()
    }

    fn disks(&self, catalog: Option<&Catalog>) -> Vec<DiskInfo> {
        let has = |disk: &Disk| {
            let volumes = catalog.map_or(&[][..], Catalog::volumes);
            volumes.iter().any(|info| disk.is(info))
        };
        let about = |disk: &Disk, standing| DiskInfo {
            letter: disk.letter,
            serial: disk.serial,
            has_journal: disk.way == Way::Journal,
            standing,
        };
        let here = self.here.iter().map(|disk| {
            let is_refused = self.refused.iter().any(|(other, _)| other == disk);
            let standing = match has(disk) {
                false if is_refused => Standing::Closed,
                true if !self.stale.contains(disk) => Standing::Ready,
                _ => Standing::Reading,
            };
            about(disk, standing)
        });
        let aside = self.aside.iter().map(|disk| about(disk, Standing::Out));
        let mut all: Vec<DiskInfo> = here.chain(aside).collect();
        all.sort_by_key(|disk| disk.letter);
        all
    }

    fn alter(&mut self, alter: Alter) -> io::Result<()> {
        let mut out = self.out.clone();
        match alter {
            Alter::LeaveOut(serial) => {
                let refuse = |code: u32| Err(io::Error::from_raw_os_error(code as i32));
                if !self.here.iter().any(|disk| disk.serial == serial) {
                    return refuse(ERROR_NOT_READY);
                }
                // With no disk at all there would be no index, and the window would wait for it forever.
                if self.here.iter().all(|disk| disk.serial == serial) {
                    return refuse(ERROR_NOT_SUPPORTED);
                }
                out.push(serial);
            }
            Alter::TakeIn(serial) => out.retain(|other| *other != serial),
            Alter::Again => {
                self.refused.clear();
                self.stale.clone_from(&self.here);
                return Ok(());
            }
        }
        let text: String = out.iter().map(|serial| format!("{serial:08X}\n")).collect();
        let new = self.out_path.with_extension("new");
        std::fs::write(&new, text)?;
        std::fs::rename(new, &self.out_path)?;
        self.out = out;
        self.look(true);
        Ok(())
    }

    fn hurry(&mut self) {
        let walked = self.here.iter().filter(|disk| disk.way == Way::Walk);
        self.hurried = walked.copied().collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listing::Item;

    /// The system disk plays the part of the USB stick: the letter stays, Windows still answers for it, and only the device says there is no media.
    #[test]
    fn ejected_usb_stick_leaves_even_with_the_letter_in_place() {
        let folder = std::env::temp_dir().join(format!("snout-ejetado-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut disks = Disks::new(&folder);
        let system = std::env::var("SystemDrive").unwrap();
        let letter = system.chars().next().unwrap();
        let disk = *disks
            .here
            .iter()
            .find(|disk| disk.letter == letter)
            .unwrap();
        let mut list = Listing::default();
        list.push(Item {
            parent: 0,
            is_dir: true,
            data: Default::default(),
            name: system.as_bytes(),
        });
        let info = VolumeInfo {
            journal: 9,
            ..disk.info()
        };
        let index = Fresh::of(&list, folder.join("index.snout"), info).unwrap();
        let catalog = index.catalog().unwrap();
        assert!(disks.turn(catalog).is_none());

        disks.removable = 1 << (letter as u32 - 'A' as u32);
        let mut until = |media: fn(u32) -> u32, is_here: bool| {
            disks.media = media;
            let start = Instant::now();
            while disks.here.contains(&disk) != is_here {
                assert!(start.elapsed() < MEDIA_REST * 4, "expected {is_here}");
                std::thread::sleep(Duration::from_millis(50));
                disks.look(false);
            }
            disks.turn(catalog).map(|turn| turn.gone)
        };
        assert_eq!(until(|asked| asked, false), Some(vec![0]));
        // The media came back, like a card put back in the reader.
        assert_eq!(until(|_| 0, true), None);
        drop(index);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The disk someone took out of the search leaves the index, stays out after the service restarts and comes back when asked for.
    #[test]
    fn removed_disk_stays_out_until_someone_puts_it_back() {
        let folder = std::env::temp_dir().join(format!("snout-de-fora-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut disks = Disks::new(&folder);
        let system = std::env::var("SystemDrive").unwrap();
        let letter = system.chars().next().unwrap();
        let disk = *disks
            .here
            .iter()
            .find(|disk| disk.letter == letter)
            .unwrap();
        let other = Disk {
            letter: '?',
            serial: !disk.serial,
            way: Way::Walk,
            is_built_in: false,
        };
        let state = |disks: &Disks, catalog| {
            let all = disks.disks(Some(catalog));
            all.iter()
                .find(|one| one.letter == letter)
                .unwrap()
                .standing
        };
        let mut list = Listing::default();
        list.push(Item {
            parent: 0,
            is_dir: true,
            data: Default::default(),
            name: system.as_bytes(),
        });
        let info = VolumeInfo {
            journal: 9,
            ..disk.info()
        };
        let index = Fresh::of(&list, folder.join("index.snout"), info).unwrap();
        let catalog = index.catalog().unwrap();
        assert_eq!(state(&disks, catalog), Standing::Ready);

        let code = |result: io::Result<()>| result.unwrap_err().raw_os_error().unwrap() as u32;
        disks.here = vec![disk];
        assert_eq!(
            code(disks.alter(Alter::LeaveOut(disk.serial))),
            ERROR_NOT_SUPPORTED
        );
        assert_eq!(
            code(disks.alter(Alter::LeaveOut(other.serial))),
            ERROR_NOT_READY
        );
        disks.here.push(other);
        disks.alter(Alter::LeaveOut(disk.serial)).unwrap();
        assert!(!disks.here.contains(&disk));
        assert_eq!(state(&disks, catalog), Standing::Out);
        assert_eq!(disks.turn(catalog).map(|turn| turn.gone), Some(vec![0]));

        let mut disks = Disks::new(&folder);
        assert_eq!(state(&disks, catalog), Standing::Out);
        disks.alter(Alter::TakeIn(disk.serial)).unwrap();
        assert!(disks.here.contains(&disk) && disks.aside.is_empty());
        assert!(disks.turn(catalog).is_none());
        assert_eq!(state(&Disks::new(&folder), catalog), Standing::Ready);

        // Reading again moves nothing until the new index is ready.
        disks.alter(Alter::Again).unwrap();
        assert!(disks.turn(catalog).is_none());
        assert_eq!(state(&disks, catalog), Standing::Reading);
        assert!(disks.next(catalog, false).is_some_and(|(_, is_new)| is_new));
        drop(index);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The only disk that was still in the search left the computer, and the index needs to be built again, as after an update.
    #[test]
    fn no_disk_leaves_the_index_empty_and_left_out_ones_can_return() {
        let folder = std::env::temp_dir().join(format!("snout-vazio-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut disks = Disks::new(&folder);
        let all = disks.here.clone();
        disks.out = all.iter().map(|disk| disk.serial).collect();
        let index = folder.join("index.snout");
        disks.scan(&index).unwrap();
        let mut catalog = Catalog::open(&index).unwrap();
        assert_eq!((catalog.view().items, catalog.volumes().len()), (0, 0));
        assert!(disks.follow(&mut catalog, true).unwrap());
        assert!(disks.turn(&catalog).is_none() && disks.job.is_none());

        let back = all[0];
        disks.alter(Alter::TakeIn(back.serial)).unwrap();
        assert_eq!(disks.next(&catalog, true), Some((back, true)));
        drop(catalog);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn broken_line_does_not_take_the_others() {
        assert_eq!(
            numbers("1A2B3C4D\r\n\n  ffffffff \nzz\n1\n"),
            [0x1A2B_3C4D, u32::MAX, 1]
        );
        assert_eq!(numbers(""), []);
    }

    #[test]
    fn system_disk_has_media() {
        let system = std::env::var("SystemDrive").unwrap();
        assert!(!is_empty(system.chars().next().unwrap()));
    }

    #[test]
    fn recognizes_the_system_disk() {
        let system = std::env::var("SystemDrive").unwrap();
        let letter = system.chars().next().unwrap();
        let here = look(letters(), &[]);
        let disk = here.iter().find(|disk| disk.letter == letter).unwrap();
        assert_eq!(look_at(letter).unwrap().1, "NTFS");
        assert_eq!(disk.way, Way::Journal);
        assert!(disk.is_built_in && disk.can_be_heard());
        assert!(!is_built_in('?'));
        assert!(disk.free().unwrap() > 0);
        assert!(here.is_sorted_by_key(|disk| disk.letter));
        assert_eq!(look(0, &here), []);
    }

    /// One that can be unplugged must not stay open, even when it has a journal to hear.
    #[test]
    fn only_a_built_in_disk_with_a_journal_is_heard() {
        for (way, is_built_in, wanted) in [
            (Way::Journal, true, true),
            (Way::Journal, false, false),
            (Way::Walk, true, false),
        ] {
            let disk = Disk {
                letter: 'E',
                serial: 1,
                way,
                is_built_in,
            };
            assert_eq!(disk.can_be_heard(), wanted);
        }
    }

    #[test]
    fn index_volume_is_the_disk_that_is_still_the_same() {
        let disk = Disk {
            letter: 'E',
            serial: 0x1234_5678,
            way: Way::Walk,
            is_built_in: false,
        };
        assert!(disk.is(&disk.info()));
        // Another USB stick at the same letter, or the same one at another.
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
        // The same disk after being converted to NTFS.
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
