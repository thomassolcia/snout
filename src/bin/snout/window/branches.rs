//! What is in each level of the folder tree. The window is what reads it, with the user's permissions and off the drawing thread, because a sleeping disk or a server that is down takes a while to answer.

use crate::branches::{Branch, GLANCE, MOST, PEEKS};
use snout::pipe::wide;
use snout::text::text;
use std::cmp::Ordering;
use std::fs::{self, DirEntry, Metadata};
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use windows_sys::Win32::Globalization::{
    CSTR_GREATER_THAN, CSTR_LESS_THAN, CompareStringEx, LINGUISTIC_IGNORECASE, SORT_DIGITSASNUMBERS,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_SYSTEM, GetDriveTypeW, GetLogicalDrives,
    GetVolumeInformationW, QueryDosDeviceW,
};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

/// Where the tree starts from: a disk or a network folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Root {
    /// Always with the slash at the end.
    pub path: String,
    pub label: String,
    pub is_far: bool,
}

/// Whether the folder shows in the tree. One that points somewhere else would show the same things twice, and the ones Windows hides from everyone are its own.
fn is_shown(about: &Metadata) -> bool {
    let hidden = FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
    about.is_dir() && !about.is_symlink() && about.file_attributes() & hidden != hidden
}

fn shown(entry: &DirEntry) -> Option<Metadata> {
    // Here Windows has already brought the attributes along with the name, and nothing is opened.
    entry.metadata().ok().filter(is_shown)
}

/// Whether there is any folder inside this one.
fn has_folders(path: &Path) -> bool {
    let Ok(inside) = fs::read_dir(path) else {
        return false;
    };
    let mut seen = 0;
    for entry in inside.flatten() {
        seen += 1;
        if seen > GLANCE || shown(&entry).is_some() {
            return true;
        }
    }
    false
}

/// Explorer's order, in which 2 comes before 10.
fn compare(a: &str, b: &str) -> Ordering {
    let (a, b): (Vec<u16>, Vec<u16>) = (a.encode_utf16().collect(), b.encode_utf16().collect());
    // SAFETY: the texts have the size given. The null name is that of the user's language.
    let order = unsafe {
        CompareStringEx(
            std::ptr::null(),
            LINGUISTIC_IGNORECASE | SORT_DIGITSASNUMBERS,
            a.as_ptr(),
            a.len() as i32,
            b.as_ptr(),
            b.len() as i32,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    match order {
        CSTR_LESS_THAN => Ordering::Less,
        CSTR_GREATER_THAN => Ordering::Greater,
        _ => a.cmp(&b),
    }
}

/// The folders inside `path`, in order, and how many were left out. A folder that cannot be opened has none.
pub fn read(path: &str) -> (Vec<Branch>, usize) {
    let Ok(inside) = fs::read_dir(path) else {
        return (Vec::new(), 0);
    };
    let mut all: Vec<(String, u32)> = inside
        .flatten()
        .filter_map(|entry| {
            let about = shown(&entry)?;
            Some((
                entry.file_name().into_string().ok()?,
                about.file_attributes(),
            ))
        })
        .collect();
    all.sort_by(|a, b| compare(&a.0, &b.0));
    let left = all.len().saturating_sub(MOST);
    all.truncate(MOST);
    // On a server each question is a round trip, and opening a folder that is only in the cloud could download it.
    let is_costly = path.starts_with(r"\\") || all.len() > PEEKS;
    let away = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    let branches = all.into_iter().map(|(name, attributes)| Branch {
        opens: is_costly || attributes & away != 0 || has_folders(&Path::new(path).join(&name)),
        name,
    });
    (branches.collect(), left)
}

/// The name the user gave the disk. `None` if there is no disk there, as in an empty card reader.
fn volume_name(root: &str) -> Option<String> {
    let mut name = [0u16; 64];
    // SAFETY: the path ends in zero, and the size given is that of the buffer. The rest does not matter and goes in null.
    let ok = unsafe {
        GetVolumeInformationW(
            wide(root).as_ptr(),
            name.as_mut_ptr(),
            name.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    let len = name.iter().position(|unit| *unit == 0)?;
    (ok != 0).then(|| String::from_utf16_lossy(&name[..len]))
}

/// A letter created with `subst` is just another name for a folder, and the service does not know it.
fn is_alias(letter: char) -> bool {
    let mut target = [0u16; 300];
    // SAFETY: the name ends in zero, and the size given is that of the buffer.
    let len = unsafe {
        let name = wide(&format!("{letter}:"));
        QueryDosDeviceW(name.as_ptr(), target.as_mut_ptr(), target.len() as u32)
    };
    len > 0 && target.starts_with(&br"\??\".map(u16::from))
}

/// The disks the service indexes and the network folders the user included.
pub fn roots(network: &[String]) -> Vec<Root> {
    // SAFETY: the call takes nothing.
    let letters = unsafe { GetLogicalDrives() };
    let disks = ('A'..='Z').enumerate().filter_map(|(at, letter)| {
        let path = format!("{letter}:\\");
        // SAFETY: the path ends in zero.
        let is_disk = letters >> at & 1 == 1
            && [DRIVE_FIXED, DRIVE_REMOVABLE]
                .contains(&unsafe { GetDriveTypeW(wide(&path).as_ptr()) })
            && !is_alias(letter);
        let name = is_disk.then(|| volume_name(&path))??;
        let name = if name.is_empty() { text().disk } else { &name };
        Some(Root {
            label: format!("{name} ({letter}:)"),
            path,
            is_far: false,
        })
    });
    let far = network.iter().map(|folder| {
        let folder = folder.trim_end_matches('\\');
        Root {
            path: format!("{folder}\\"),
            label: folder.to_owned(),
            is_far: true,
        }
    });
    disks.chain(far).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    struct Temp(std::path::PathBuf);

    impl Temp {
        fn new(what: &str) -> Self {
            let name = format!("snout-ramos-{what}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn folder(&self, name: &str) {
            fs::create_dir_all(self.0.join(name)).unwrap();
        }

        fn read(&self) -> (Vec<Branch>, usize) {
            read(&format!("{}\\", self.0.display()))
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn level_brings_only_the_folders_in_explorer_order() {
        let temp = Temp::new("ordem");
        for name in ["foto 10", "Foto 2", "árvore", "Zebra", r"cheia\dentro"] {
            temp.folder(name);
        }
        fs::write(temp.0.join("arquivo.txt"), "x").unwrap();
        fs::write(temp.0.join(r"Zebra\so-arquivo.txt"), "x").unwrap();
        let (all, left) = temp.read();
        let names: Vec<&str> = all.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["árvore", "cheia", "Foto 2", "foto 10", "Zebra"]);
        assert_eq!(left, 0);
        let opens: Vec<&str> = all
            .iter()
            .filter(|b| b.opens)
            .map(|b| b.name.as_str())
            .collect();
        assert_eq!(opens, ["cheia"]);
    }

    #[test]
    fn folder_link_and_system_folder_are_left_out() {
        let temp = Temp::new("escondidas");
        for name in ["comum", "escondida", "sistema"] {
            temp.folder(name);
        }
        let run = |args: &[&str]| {
            let mut line = Command::new("cmd");
            line.arg("/c").args(args).current_dir(&temp.0);
            assert!(line.output().unwrap().status.success(), "{args:?}");
        };
        run(&["mklink", "/J", "outra", "comum"]);
        run(&["attrib", "+h", "escondida"]);
        run(&["attrib", "+h", "+s", "sistema"]);
        let names: Vec<String> = temp.read().0.into_iter().map(|b| b.name).collect();
        assert_eq!(names, ["comum", "escondida"]);
    }

    #[test]
    fn folder_that_does_not_exist_has_nothing_inside() {
        assert_eq!(read(r"C:\esta-pasta-nao-existe-mesmo\"), (Vec::new(), 0));
    }

    #[test]
    fn disks_and_network_folders_are_the_start_of_everything() {
        let all = roots(&[r"\\nas\fotos".into(), r"\\nas\videos\".into()]);
        let system = all.iter().find(|root| root.path == r"C:\").unwrap();
        assert!(system.label.ends_with(" (C:)") && !system.is_far);
        let far: Vec<(&str, &str)> = all
            .iter()
            .filter(|root| root.is_far)
            .map(|root| (root.path.as_str(), root.label.as_str()))
            .collect();
        assert_eq!(
            far,
            [
                (r"\\nas\fotos\", r"\\nas\fotos"),
                (r"\\nas\videos\", r"\\nas\videos")
            ]
        );
    }
}
