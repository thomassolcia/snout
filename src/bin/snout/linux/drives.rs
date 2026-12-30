//! Which the disks of the index are and how to change the list of them.
//!
//! The index belongs to all users of the computer, so the service is what changes it, and it only answers the administrator. The window is not one: it asks `pkexec` to open `snout-service` with that right, and that is when the system asks for the password. With nobody to ask it, the user can still do the same in a terminal.

use crate::drives::Drive;
use snout::client;
use snout::linux::mounts::{Mounts, number};
use snout::process::myself;
use snout::protocol::{Alter, DiskInfo};
use snout::text::text;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MOUNTS: &str = "/proc/self/mountinfo";
const ELEVATE: &str = "pkexec";
/// Where the package puts the service, relative to the program's folder.
const PLACES: [&str; 2] = ["../lib/snout/snout-service", "snout-service"];
const USUAL: &str = "/usr/lib/snout/snout-service";
/// The number `pkexec` exits with when the user closes the prompt, and when there is nobody to ask or they are not an administrator.
const CLOSED: i32 = 126;
const UNASKED: i32 = 127;

/// How what was asked of the administrator ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Ended {
    Done,
    GaveUp,
    /// Nobody asked for the password. What to run in a terminal goes along.
    Unasked(String),
    /// The error number.
    Failed(i32),
}

fn mounts() -> io::Result<Mounts> {
    Ok(Mounts::read(&std::fs::read(MOUNTS)?))
}

/// The service refers to disks by number, and the system says where each one is. One that has just left is nowhere anymore.
fn joined(disks: Vec<DiskInfo>, mounts: &Mounts) -> Vec<Drive> {
    let about = |info: DiskInfo| {
        let mut all = mounts.used.iter();
        let mount = all.find(|mount| number(&mount.point) == info.serial)?;
        let title = match &mount.point[..] {
            b"/" => text().drives_root.to_owned(),
            point => super::line::shown(point),
        };
        Some(Drive {
            info,
            title,
            system: mount.kind.clone(),
        })
    };
    disks.into_iter().filter_map(about).collect()
}

pub fn find(pipe: &str) -> io::Result<Vec<Drive>> {
    let disks = client::disks(pipe)?;
    Ok(joined(disks, &mounts()?))
}

fn service() -> PathBuf {
    let folder = myself().and_then(|path| Some(path.parent()?.to_owned()));
    let mut near = PLACES
        .iter()
        .filter_map(|place| folder.as_ref()?.join(place).canonicalize().ok());
    near.next().unwrap_or_else(|| USUAL.into())
}

/// What `snout-service` gets on the command line, or nothing if the disk is not here anymore.
fn words(alter: Alter, mounts: &Mounts) -> Option<Vec<OsString>> {
    let (word, serial) = match alter {
        Alter::LeaveOut(serial) => ("leave-out", serial),
        Alter::TakeIn(serial) => ("take-in", serial),
        Alter::Again => return Some(vec!["rebuild".into()]),
    };
    let mut all = mounts.used.iter();
    let mount = all.find(|mount| number(&mount.point) == serial)?;
    Some(vec![word.into(), OsStr::from_bytes(&mount.point).into()])
}

/// The same thing to paste into a terminal.
fn by_hand(service: &Path, words: &[OsString]) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "/._-".contains(c);
    let quoted = |word: &OsStr| {
        let word = word.to_string_lossy();
        if word.chars().all(is_plain) {
            word.into_owned()
        } else {
            format!("'{}'", word.replace('\'', r"'\''"))
        }
    };
    let words = words.iter().map(|word| quoted(word));
    let line: Vec<String> = [quoted(service.as_os_str())]
        .into_iter()
        .chain(words)
        .collect();
    format!("sudo {}", line.join(" "))
}

fn ask(program: &str, service: &Path, words: &[OsString]) -> Ended {
    let mut child = Command::new(program);
    child.arg(service).args(words);
    // With nobody to ask on screen, it would ask in the terminal the window was opened from, where nobody is looking.
    child.stdin(Stdio::null()).stdout(Stdio::null());
    let ended = child.stderr(Stdio::null()).status();
    match ended.map(|how| how.code()) {
        Ok(Some(0)) => Ended::Done,
        Ok(Some(CLOSED)) => Ended::GaveUp,
        Ok(Some(UNASKED)) | Err(_) => Ended::Unasked(by_hand(service, words)),
        // One that died midway did not say why.
        Ok(code) => Ended::Failed(code.unwrap_or(libc::EINTR)),
    }
}

/// Asks the administrator and waits.
pub fn alter(what: Alter) -> Ended {
    let words = mounts().map(|mounts| words(what, &mounts));
    match words {
        Ok(Some(words)) => ask(ELEVATE, &service(), &words),
        Ok(None) => Ended::Failed(libc::ENODEV),
        Err(error) => Ended::Failed(error.raw_os_error().unwrap_or(libc::EIO)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::protocol::Standing;

    const TABLE: &[u8] = b"1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 8:2 / /media/ana/Fotos\\040da\\040Ana's rw - exfat /dev/b rw\n";

    fn info(point: &[u8]) -> DiskInfo {
        DiskInfo {
            letter: '\0',
            serial: number(point),
            has_journal: true,
            standing: Standing::Ready,
        }
    }

    #[test]
    fn disk_gets_its_place_and_its_file_system() {
        let mounts = Mounts::read(TABLE);
        let pen = b"/media/ana/Fotos da Ana's";
        let all = joined(vec![info(b"/"), info(pen), info(b"/mnt/saiu")], &mounts);
        let all: Vec<_> = all.iter().map(|d| (&d.title[..], &d.system[..])).collect();
        assert_eq!(
            all,
            [
                (text().drives_root, "ext4"),
                ("/media/ana/Fotos da Ana's", "exfat")
            ]
        );
        let words = |alter| words(alter, &mounts);
        let serial = number(pen);
        let asked = words(Alter::LeaveOut(serial)).unwrap();
        assert_eq!(asked, ["leave-out", "/media/ana/Fotos da Ana's"]);
        assert_eq!(
            words(Alter::TakeIn(number(b"/"))).unwrap(),
            ["take-in", "/"]
        );
        assert_eq!(words(Alter::Again).unwrap(), ["rebuild"]);
        assert_eq!(words(Alter::LeaveOut(7)), None);
        assert_eq!(
            by_hand(Path::new(USUAL), &asked),
            r"sudo /usr/lib/snout/snout-service leave-out '/media/ana/Fotos da Ana'\''s'"
        );
    }

    /// A fake program in the place of `pkexec` ends in each of the ways it has.
    #[test]
    fn each_way_the_prompt_can_end() {
        let ended = |code: &str| {
            let words = ["-c".into(), format!("exit {code}").into()];
            // `env` only passes it on, as `pkexec` does after the password.
            ask("env", Path::new("/bin/sh"), &words)
        };
        assert_eq!(ended("0"), Ended::Done);
        assert_eq!(ended("126"), Ended::GaveUp);
        assert_eq!(ended("16"), Ended::Failed(16));
        let line = "sudo /bin/sh -c 'exit 127'".to_owned();
        assert_eq!(ended("127"), Ended::Unasked(line));
        let line = "sudo /bin/sh".to_owned();
        assert_eq!(
            ask("snout-nao-existe", Path::new("/bin/sh"), &[]),
            Ended::Unasked(line)
        );
    }
}
