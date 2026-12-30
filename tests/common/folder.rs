//! A pretend service over an ordinary folder, for whoever wants the window or the terminal working without reading anyone's disks. It reads the folder only once and doesn't follow changes.

use snout::build::{Builder, Data, Entry};
use snout::catalog::Catalog;
use snout::index::VolumeInfo;
use snout::journal::{CLOSE, Change, FILE_CREATE, FILE_DELETE, RENAME_NEW_NAME, RENAME_OLD_NAME};
use snout::pipe::Listener;
use snout::protocol::{Alter, DiskInfo, Standing};
use snout::server::{Engine, Source};
use std::fs::Metadata;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

struct Folder {
    path: PathBuf,
    past: Vec<Change>,
    disks: Vec<DiskInfo>,
}

/// Made-up disks, one of each kind.
fn invented() -> Vec<DiskInfo> {
    let letters = ['C', 'D', 'E', 'F'].into_iter().zip(Standing::ALL);
    let about = |(letter, standing)| DiskInfo {
        letter,
        serial: letter as u32,
        has_journal: true,
        standing,
    };
    letters.map(about).collect()
}

#[cfg(windows)]
fn about(data: &Metadata) -> Data {
    data.into()
}

#[cfg(unix)]
fn about(data: &Metadata) -> Data {
    use std::os::unix::fs::MetadataExt;
    Data {
        size: if data.is_dir() { 0 } else { data.len() },
        modified: data.mtime() as u32,
        accessed: data.atime() as u32,
        ..Data::default()
    }
}

struct Walk {
    builder: Builder,
    next: u32,
    past: Vec<Change>,
}

impl Walk {
    /// A null `parent` means the root, which is its own folder.
    fn push(&mut self, name: &str, parent: Option<u32>, data: &Metadata) -> u32 {
        self.next += 1;
        let at = self.builder.len() as u32;
        let entry = Entry {
            parent: parent.unwrap_or(at),
            is_dir: data.is_dir(),
            data: about(data),
            volume: 0,
            record: self.next,
        };
        self.builder.push(name.as_bytes(), entry)
    }

    /// An ordinary folder has no journal, so each file's past is made up: one was created, another got this name, another came from the folder above and the last one deleted a copy.
    fn invent(&mut self, name: &str, parent: u32, above: u32, time: u32) {
        let old = format!("Cópia de {name}");
        let record = self.next;
        let mut add = |parent, name: &str, reason| {
            self.past.push(Change {
                record,
                sequence: 1,
                parent,
                reason: reason | CLOSE,
                time,
                is_dir: false,
                name: name.into(),
            });
        };
        let (from, was) = match record % 4 {
            0 => return add(parent, name, FILE_CREATE),
            1 => return add(parent, &old, FILE_DELETE),
            2 => (parent, &old[..]),
            _ => (above, name),
        };
        add(from, was, RENAME_OLD_NAME);
        add(parent, name, RENAME_NEW_NAME);
    }

    /// `at` is the position of the folder in the list, and `records` are its record and that of the folder above.
    fn enter(&mut self, folder: &Path, at: u32, records: [u32; 2]) -> io::Result<()> {
        for item in std::fs::read_dir(folder)? {
            let item = item?;
            let data = item.metadata()?;
            let name = item.file_name().to_string_lossy().into_owned();
            let child = self.push(&name, Some(at), &data);
            if data.is_dir() && !data.is_symlink() {
                self.enter(&item.path(), child, [self.next, records[0]])?;
            } else {
                let since = data.modified()?.duration_since(UNIX_EPOCH);
                let time = since.map_or(0, |since| since.as_secs() as u32);
                self.invent(&name, records[0], records[1], time);
            }
        }
        Ok(())
    }
}

impl Source for Folder {
    fn scan(&mut self, index: &Path) -> io::Result<()> {
        let mut walk = Walk {
            builder: Builder::default(),
            next: 100,
            past: Vec::new(),
        };
        let mut path = PathBuf::new();
        let mut at = None;
        for part in self.path.components() {
            path.push(part);
            match part {
                // On Linux everything starts at a single root, with no name. On Windows this part comes after the disk's, which is already the root.
                Component::RootDir if cfg!(unix) => {
                    at = Some(walk.push("", None, &std::fs::metadata("/")?));
                }
                Component::Prefix(disk) => {
                    let disk = disk.as_os_str().to_string_lossy();
                    let data = std::fs::metadata(format!("{disk}\\"))?;
                    at = Some(walk.push(&disk, None, &data));
                }
                Component::Normal(name) => {
                    let data = std::fs::metadata(&path)?;
                    at = Some(walk.push(&name.to_string_lossy(), at, &data));
                }
                _ => {}
            }
        }
        let at = at.ok_or_else(|| io::Error::other("the full path of the folder is needed"))?;
        walk.enter(&self.path, at, [walk.next, walk.next - 1])?;
        self.past = walk.past;
        walk.builder.volume(VolumeInfo {
            letter: 'C' as u32,
            ..Default::default()
        });
        walk.builder.finish(index)
    }

    fn follow(&mut self, _: &mut Catalog, _: bool) -> io::Result<bool> {
        Ok(true)
    }

    fn disks(&self, _: Option<&Catalog>) -> Vec<DiskInfo> {
        self.disks.clone()
    }

    fn alter(&mut self, alter: Alter) -> io::Result<()> {
        for disk in &mut self.disks {
            disk.standing = match alter {
                Alter::LeaveOut(serial) if serial == disk.serial => Standing::Out,
                Alter::TakeIn(serial) if serial == disk.serial => Standing::Reading,
                Alter::Again if disk.standing != Standing::Out => Standing::Reading,
                _ => continue,
            };
        }
        Ok(())
    }

    fn recent(&mut self, _: &VolumeInfo, read: &mut dyn FnMut(&[Change])) -> io::Result<()> {
        read(&self.past);
        Ok(())
    }
}

/// Where the index of whoever serves on this channel is.
pub fn index(pipe: &str) -> PathBuf {
    let name = pipe.rsplit(['\\', '/']).next().unwrap_or_default();
    std::env::temp_dir().join(format!("{name}-{}.snout", std::process::id()))
}

/// Serves on this channel until the process ends.
pub fn serve(folder: PathBuf, pipe: &str, log: fn(&str)) -> io::Result<()> {
    let index = index(pipe);
    let mut listener = Listener::new(pipe)?;
    let source = Folder {
        path: folder,
        past: Vec::new(),
        disks: invented(),
    };
    let engine: &'static Engine<Folder> = Box::leak(Box::new(Engine::new(index, source, log)));
    std::thread::spawn(|| engine.run());
    loop {
        let mut stream = listener.accept()?;
        std::thread::spawn(move || engine.serve(&mut stream));
    }
}
