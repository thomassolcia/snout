//! What is mounted on this computer and which of it goes into the search.
//!
//! Real disks go in, USB sticks too. Left out are what the system makes up on the fly, such as `/proc`, network folders, where every read keeps the server busy, snap packages and whatever already shows up somewhere else because it is mounted twice.

use crate::build::hash;
use crate::slash::BYTE;
use std::collections::HashMap;

/// The filesystems that hold someone's files.
const DISKS: [&str; 24] = [
    "ext2", "ext3", "ext4", "xfs", "btrfs", "f2fs", "zfs", "bcachefs", "jfs", "reiserfs", "nilfs2",
    "vfat", "msdos", "exfat", "ntfs", "ntfs3", "fuseblk", "hfs", "hfsplus", "apfs", "udf",
    "iso9660", "ufs", "minix",
];

/// The ones that may treat `foto` and `Foto` as the same name. A Windows disk almost always keeps the two apart here, but that depends on how it was mounted.
const LOOSE: [&str; 8] = [
    "vfat", "msdos", "exfat", "ntfs3", "fuseblk", "hfs", "hfsplus", "apfs",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Mount {
    id: u32,
    /// The one it is mounted on top of.
    parent: u32,
    device: Vec<u8>,
    /// Which folder of the disk shows up here. It is almost always its root.
    root: Vec<u8>,
    pub point: Vec<u8>,
    pub kind: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mounts {
    /// The ones that go into the search, starting with the root.
    pub used: Vec<Mount>,
    /// The ones that would go in if the administrator had not taken them out.
    pub aside: Vec<Mount>,
    /// Every folder that has something mounted on it, which one it is and whether it goes in.
    points: HashMap<Vec<u8>, (u32, bool)>,
}

/// The system writes spaces and backslashes as three base-eight digits.
fn plain(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut left = raw;
    while let Some((first, rest)) = left.split_first() {
        let code = rest.get(..3).filter(|_| *first == b'\\');
        let code = code.and_then(|code| std::str::from_utf8(code).ok());
        match code.and_then(|code| u8::from_str_radix(code, 8).ok()) {
            Some(byte) => {
                out.push(byte);
                left = &rest[3..];
            }
            None => {
                out.push(*first);
                left = rest;
            }
        }
    }
    out
}

/// The reverse of [`plain`], so a path fits on one line whatever the folder is called.
pub fn escaped(path: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(path.len());
    for byte in path {
        match byte {
            b'\\' | b'\n' => out.extend(format!("\\{byte:03o}").bytes()),
            _ => out.push(*byte),
        }
    }
    out
}

/// The paths stored one per line.
pub fn lines(raw: &[u8]) -> Vec<Vec<u8>> {
    let lines = raw.split(|b| *b == b'\n').filter(|line| !line.is_empty());
    lines.map(plain).collect()
}

/// The number used to refer to the disk mounted on this folder. The disk's own number would not do: not every disk has one, and whoever takes it out of the search thinks of the place where it shows up.
pub fn number(point: &[u8]) -> u32 {
    let wide = hash(point);
    (wide ^ wide >> 32) as u32
}

/// Reads a line like `36 35 98:0 /pasta /mnt/disco rw,noatime master:1 - ext4 /dev/sdb1 rw`. The number of fields before the dash varies.
fn mount(line: &[u8]) -> Option<Mount> {
    let mut fields = line.split(|b| *b == b' ');
    let number = |raw: &[u8]| std::str::from_utf8(raw).ok()?.parse().ok();
    let (id, parent) = (number(fields.next()?)?, number(fields.next()?)?);
    let device = fields.next()?.to_vec();
    let (root, point) = (plain(fields.next()?), plain(fields.next()?));
    fields.find(|field| *field == b"-")?;
    Some(Mount {
        id,
        parent,
        device,
        root,
        point,
        kind: String::from_utf8_lossy(fields.next()?).into_owned(),
    })
}

/// Whether `path` is this folder or is inside it.
pub fn is_within(path: &[u8], folder: &[u8]) -> bool {
    let rest = path.strip_prefix(folder.strip_suffix(&[BYTE]).unwrap_or(folder));
    rest.is_some_and(|rest| rest.is_empty() || rest[0] == BYTE)
}

/// This folder and the ones above it, from the deepest to the root.
fn upwards(path: &[u8]) -> impl Iterator<Item = &[u8]> {
    let ends = (1..path.len()).rev().filter(|at| path[*at] == BYTE);
    let above = ends.map(|at| &path[..at]);
    std::iter::once(path)
        .chain(above)
        .chain((path.len() > 1).then_some(&path[..1]))
}

impl Mounts {
    /// `text` is what the system writes in `/proc/self/mountinfo`.
    pub fn read(text: &[u8]) -> Self {
        Self::without(text, &[])
    }

    /// The same, without the disks mounted on these folders. One that is mounted in two places leaves both.
    pub fn without(text: &[u8], out: &[Vec<u8>]) -> Self {
        let all: Vec<Mount> = text.split(|b| *b == b'\n').filter_map(mount).collect();
        // The topmost of all sits on one that is not in the list.
        let top = all.iter().find(|mount| {
            let is_under = |other: &Mount| other.id == mount.parent && other.id != mount.id;
            mount.point == [BYTE] && !all.iter().any(is_under)
        });
        // The one found by walking down from the root to this folder, as the system does.
        let reached = |path: &[u8]| {
            let mut here = top?.id;
            let mut folders: Vec<&[u8]> = upwards(path).collect();
            folders.reverse();
            for folder in folders {
                let above = |under: u32| {
                    let mut all = all.iter().filter(|mount| mount.id != under);
                    all.rfind(|mount| mount.parent == under && mount.point == folder)
                };
                // There may be several on the same folder, one on top of another.
                for _ in 0..all.len() {
                    match above(here) {
                        Some(next) => here = next.id,
                        None => break,
                    }
                }
            }
            Some(here)
        };
        // One that was covered by another mounted later is visible to no one.
        let is_seen = |mount: &&Mount| reached(&mount.point) == Some(mount.id);
        let seen: Vec<&Mount> = all.iter().filter(is_seen).collect();
        let has_files = |mount: &&&Mount| match &*mount.point {
            [BYTE] => true,
            b"/tmp" => mount.kind == "tmpfs" || DISKS.contains(&&*mount.kind),
            _ => DISKS.contains(&&*mount.kind),
        };
        let mut used: Vec<Mount> = Vec::new();
        let mut disks: Vec<&Mount> = seen.iter().filter(has_files).copied().collect();
        // The one that shows more of the disk comes first, and among equals the one with the shorter path.
        disks.sort_by_key(|m| (m.point.len() > 1, m.root.len(), m.point.len()));
        for mount in disks {
            let is_again =
                |other: &Mount| other.device == mount.device && is_within(&mount.root, &other.root);
            if !used.iter().any(is_again) {
                used.push(mount.clone());
            }
        }
        let (aside, used): (Vec<Mount>, Vec<Mount>) =
            used.into_iter().partition(|m| out.contains(&m.point));
        let is_used = |mount: &Mount| used.iter().any(|other| other.id == mount.id);
        let points = seen.iter().map(|m| (m.point.clone(), (m.id, is_used(m))));
        Self {
            points: points.collect(),
            used,
            aside,
        }
    }

    /// The ones that left and share no device with any that stayed. The system sends notifications per device, and on btrfs the root and the users' folder are often on the same one.
    pub fn alone(&self) -> impl Iterator<Item = &Mount> {
        let is_shared = |mount: &Mount| self.used.iter().any(|other| other.device == mount.device);
        self.aside.iter().filter(move |mount| !is_shared(mount))
    }

    /// Whether what surrounds this path goes into the search.
    fn is_inside(&self, path: &[u8]) -> bool {
        let mut above = upwards(path).filter_map(|path| self.points.get(path));
        above.next().is_none_or(|(_, is_used)| *is_used)
    }

    fn leads_to_used(&self, path: &[u8]) -> bool {
        self.used.iter().any(|mount| is_within(&mount.point, path))
    }

    /// Whether this path does not show up in the search. The folder with something left out mounted on it shows up empty, and the ones that lead to a disk that is in show up too, such as `/run/media/ana`.
    pub fn is_left_out(&self, path: &[u8]) -> bool {
        !self.is_inside(path) && !self.points.contains_key(path) && !self.leads_to_used(path)
    }

    /// Whether nothing under this path goes into the search: it is left out, and it leads to no disk that is in.
    pub fn is_shut(&self, path: &[u8]) -> bool {
        !self.is_inside(path) && !self.leads_to_used(path)
    }

    /// Whether `foto` and `Foto` may be the same name to the disk this path is on.
    pub fn is_loose(&self, path: &[u8]) -> bool {
        let above = upwards(path).find_map(|path| self.points.get(path));
        let mount = above.and_then(|(id, _)| self.used.iter().find(|mount| mount.id == *id));
        mount.is_some_and(|mount| LOOSE.contains(&&*mount.kind))
    }

    /// Whether a disk is mounted on this folder or on one inside it.
    pub fn is_holding(&self, path: &[u8]) -> bool {
        self.points.keys().any(|point| is_within(point, path))
    }

    /// What shows up in a folder that is left out: only the names that lead to a disk that goes in. `None` if the folder is in, and then everything shows up.
    pub fn steps(&self, folder: &[u8]) -> Option<Vec<&[u8]>> {
        if self.is_inside(folder) {
            return None;
        }
        let start = folder.strip_suffix(&[BYTE]).unwrap_or(folder).len() + 1;
        let below = self
            .used
            .iter()
            .filter(|mount| mount.point.len() > start - 1 && is_within(&mount.point, folder));
        let first = |mount: &'_ Mount| {
            let rest = &mount.point[start..];
            let end = rest.iter().position(|b| *b == BYTE).unwrap_or(rest.len());
            start..start + end
        };
        let mut names: Vec<&[u8]> = below.map(|mount| &mount.point[first(mount)]).collect();
        names.sort_unstable();
        names.dedup();
        Some(names)
    }

    /// The folders where what is mounted is no longer what `old` had, starting with the ones higher up.
    pub fn changes(&self, old: &Self) -> Vec<Vec<u8>> {
        let all = self.points.keys().chain(old.points.keys());
        let is_other = |point: &&Vec<u8>| self.points.get(*point) != old.points.get(*point);
        let mut out: Vec<Vec<u8>> = all.filter(is_other).cloned().collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

#[cfg(all(test, any(unix, snout_unix)))]
mod tests {
    use super::*;

    const UBUNTU: &str = "\
24 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
25 24 0:6 / /dev rw,nosuid shared:2 - devtmpfs udev rw
26 25 0:24 / /dev/pts rw shared:3 - devpts devpts rw
27 24 0:25 / /run rw,nosuid shared:5 - tmpfs tmpfs rw
28 24 0:22 / /proc rw shared:14 - proc proc rw
29 24 8:1 / /boot/efi rw - vfat /dev/sda1 rw
30 24 7:0 / /snap/core22/1122 ro - squashfs /dev/loop0 ro
31 24 8:17 / /mnt/fotos\\040da\\040ana rw - ntfs3 /dev/sdb1 rw
32 27 8:33 / /run/media/ana/PEN rw - exfat /dev/sdc1 rw
33 24 8:2 /srv/casa /home/ana/casa rw - ext4 /dev/sda2 rw
34 24 0:50 / /mnt/servidor rw - nfs4 nas:/ rw
35 24 0:51 / /tmp rw - tmpfs tmpfs rw
36 27 0:52 / /run/user/1000 rw - tmpfs tmpfs rw
";

    fn points(mounts: &Mounts) -> Vec<String> {
        let points = mounts.used.iter();
        let points = points.map(|m| String::from_utf8_lossy(&m.point).into_owned());
        points.collect()
    }

    #[test]
    fn only_what_leads_to_no_disk_is_shut() {
        let mounts = Mounts::read(UBUNTU.as_bytes());
        for path in [
            "/proc",
            "/dev/pts",
            "/run/lock",
            "/run/user/1000",
            "/mnt/servidor",
        ] {
            assert!(mounts.is_shut(path.as_bytes()), "{path}");
        }
        for path in [
            "/",
            "/usr",
            "/run",
            "/run/media/ana",
            "/run/media/ana/PEN/fotos",
            "/tmp",
        ] {
            assert!(!mounts.is_shut(path.as_bytes()), "{path}");
        }
    }

    #[test]
    fn knows_on_which_disk_case_does_not_matter() {
        let text = b"1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 8:2 / /media/pen rw - vfat /dev/b rw\n3 2 8:3 / /media/pen/x rw - ext4 /dev/c rw\n";
        let mounts = Mounts::read(text);
        assert!(mounts.is_loose(b"/media/pen") && mounts.is_loose(b"/media/pen/fotos"));
        assert!(!mounts.is_loose(b"/media/penas") && !mounts.is_loose(b"/"));
        assert!(!mounts.is_loose(b"/media/pen/x/y"));
        assert!(mounts.is_holding(b"/media") && mounts.is_holding(b"/media/pen"));
        assert!(!mounts.is_holding(b"/media/pen/fotos"));
    }

    #[test]
    fn disks_go_in_and_nothing_twice() {
        let mounts = Mounts::read(UBUNTU.as_bytes());
        assert_eq!(
            points(&mounts),
            [
                "/",
                "/tmp",
                "/boot/efi",
                "/mnt/fotos da ana",
                "/run/media/ana/PEN"
            ]
        );
    }

    #[test]
    fn left_out_shows_only_the_way_to_a_disk() {
        let mounts = Mounts::read(UBUNTU.as_bytes());
        for (path, is_out) in [
            ("/", false),
            ("/home/ana/x", false),
            ("/proc", false),
            ("/proc/1", true),
            ("/dev/pts", false),
            ("/dev/sda", true),
            ("/run", false),
            ("/run/lock", true),
            ("/run/media", false),
            ("/run/media/outra", true),
            ("/run/media/ana/PEN", false),
            ("/run/media/ana/PEN/a/b", false),
            ("/home/ana/casa", false),
            ("/home/ana/casa/a", true),
            ("/mnt/servidor/a", true),
            ("/procurados/a", false),
        ] {
            assert_eq!(mounts.is_left_out(path.as_bytes()), is_out, "{path}");
        }
        let steps = |path: &str| {
            let steps = mounts.steps(path.as_bytes())?;
            let steps = steps.into_iter().map(|s| std::str::from_utf8(s).unwrap());
            Some(steps.collect::<Vec<_>>())
        };
        assert_eq!(steps("/"), None);
        assert_eq!(steps("/run"), Some(vec!["media"]));
        assert_eq!(steps("/run/media/ana"), Some(vec!["PEN"]));
        assert_eq!(steps("/run/media/ana/PEN"), None);
        assert_eq!(steps("/proc"), Some(vec![]));
    }

    #[test]
    fn disk_that_arrives_and_leaves() {
        let before = Mounts::read(UBUNTU.as_bytes());
        assert!(before.changes(&before).is_empty());
        let without: Vec<&str> = UBUNTU.lines().filter(|l| !l.contains("PEN")).collect();
        let after = Mounts::read(without.join("\n").as_bytes());
        let pen = b"/run/media/ana/PEN".to_vec();
        assert_eq!(after.changes(&before), std::slice::from_ref(&pen));
        assert!(after.is_left_out(b"/run/media"));
        // Another one in the same place, and one that stops being a repeat.
        let other = UBUNTU.replace("32 27 8:33", "40 27 8:49");
        let other = other.replace("33 24 8:2 /srv/casa", "33 24 8:3 /srv/casa");
        let other = Mounts::read(other.as_bytes());
        assert_eq!(other.changes(&before), [b"/home/ana/casa".to_vec(), pen]);
    }

    /// Taking a disk out is like unmounting it: its folder stays there, empty. What is mounted inside it is another disk, and it stays.
    #[test]
    fn disk_taken_out_by_the_administrator() {
        let out = |paths: &[&str]| -> Vec<Vec<u8>> {
            paths.iter().map(|path| path.as_bytes().to_vec()).collect()
        };
        let whole = Mounts::read(UBUNTU.as_bytes());
        let pen = "/run/media/ana/PEN";
        let mounts = Mounts::without(UBUNTU.as_bytes(), &out(&[pen, "/não existe"]));
        assert_eq!(
            points(&mounts),
            ["/", "/tmp", "/boot/efi", "/mnt/fotos da ana"]
        );
        assert_eq!(mounts.aside.len(), 1);
        assert_eq!(mounts.changes(&whole), out(&[pen]));
        assert!(mounts.is_shut(pen.as_bytes()) && mounts.is_left_out(b"/run/media/ana/PEN/a"));

        // Without the root, the folders that lead to the others remain, and what shows up twice does not come back through the other door.
        let mounts = Mounts::without(UBUNTU.as_bytes(), &out(&["/"]));
        assert_eq!(mounts.used.len(), 4);
        assert_eq!(
            mounts.steps(b"/"),
            Some(vec![&b"boot"[..], b"mnt", b"run", b"tmp"])
        );
        assert!(mounts.is_left_out(b"/home/ana/casa/x") && mounts.is_left_out(b"/usr"));
        assert!(!mounts.is_left_out(b"/mnt/fotos da ana/x"));
    }

    #[test]
    fn notifications_stop_only_on_a_device_that_left_whole() {
        let text = b"1 0 0:28 /@ / rw - btrfs /dev/a rw\n2 1 0:28 /@home /home rw - btrfs /dev/a rw\n3 1 8:2 / /dados rw - ext4 /dev/b rw\n";
        let out = [b"/home".to_vec(), b"/dados".to_vec()];
        let mounts = Mounts::without(text, &out);
        let alone: Vec<&[u8]> = mounts.alone().map(|m| &*m.point).collect();
        assert_eq!(alone, [b"/dados"]);
    }

    #[test]
    fn odd_path_fits_on_one_line() {
        let paths = [b"/mnt/a b".to_vec(), b"/mnt/a\n\\040\xE9".to_vec()];
        let text = paths.each_ref().map(|path| escaped(path)).join(&b'\n');
        assert_eq!(text, b"/mnt/a b\n/mnt/a\\012\\134040\xE9");
        assert_eq!(lines(&[&text[..], b"\n\n"].concat()), paths);
        assert_ne!(number(b"/mnt/a"), number(b"/mnt/b"));
    }

    #[test]
    fn what_was_mounted_on_top_wins() {
        let text = "\
1 0 0:1 / / rw - overlay overlay rw
2 1 8:1 / /dados rw - ext4 /dev/sda1 rw
3 2 8:2 / /dados/dentro rw - ext4 /dev/sda2 rw
4 2 8:3 / /dados rw - xfs /dev/sda3 rw
5 1 0:28 /@home /home rw - btrfs /dev/sdb rw
6 1 0:28 /@fotos /fotos rw - btrfs /dev/sdb rw
7 5 0:28 /@home/ana /home/bia rw - btrfs /dev/sdb rw
";
        let mounts = Mounts::read(text.as_bytes());
        assert_eq!(points(&mounts), ["/", "/dados", "/home", "/fotos"]);
        assert_eq!(mounts.used[1].kind, "xfs");
        // The temporary folder was covered by another, and what was mounted inside it was mounted again. These are lines from Ubuntu on WSL.
        let again = "\
85 69 8:48 / / rw - ext4 /dev/sdd rw
135 85 0:40 /.X11-unix /tmp/.X11-unix ro shared:2 - tmpfs none rw
145 85 0:74 / /tmp rw - tmpfs tmpfs rw
165 145 0:40 /.X11-unix /tmp/.X11-unix ro shared:2 - tmpfs none rw
";
        let again = Mounts::read(again.as_bytes());
        assert_eq!(points(&again), ["/", "/tmp"]);
        assert!(!again.is_left_out(b"/tmp/.X11-unix"));
        assert!(again.is_left_out(b"/tmp/.X11-unix/X0"));
        // What cannot be understood does not bring down the rest.
        let odd = Mounts::read(b"\n1 2\nx y z\n1 0 8:1 / / rw - ext4 /dev/sda1 rw\n");
        assert_eq!(points(&odd), ["/"]);
        assert_eq!(plain(b"a\\040b\\134\\9\\04"), b"a b\\\\9\\04");
    }
}
