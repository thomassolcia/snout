//! Opening another process of Snout itself and talking to it, on Linux.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// How much a process that reads other files may take up, counting the programs it calls. It is the same as on Windows.
const MEMORY: u64 = 1 << 30;

pub struct Process(Child);

/// A process we talk to: it reads on its input what is written to `to`, and what it writes on its output arrives in `from`.
pub struct Talk {
    pub process: Process,
    pub to: File,
    pub from: File,
}

/// Enough to kill a process from another thread, as long as its owner has not let go of it.
pub type Grip = libc::pid_t;

/// Kills the process without waiting for it.
///
/// # Safety
///
/// The owner must not have let go of the process yet, otherwise the number may already belong to another.
pub unsafe fn cut(grip: Grip) {
    // SAFETY: the caller guarantees that the number is still theirs.
    unsafe { libc::kill(grip, libc::SIGKILL) };
}

/// This same program, to open another instance of it. The path will not do: after an update, what is there is already something else.
pub fn own() -> io::Result<PathBuf> {
    Ok("/proc/self/exe".into())
}

/// Where the program is. After an update, the system says that the file of an already open instance was deleted, and the new one is in the same place.
pub fn myself() -> Option<PathBuf> {
    living(std::env::current_exe().ok()?)
}

fn living(path: PathBuf) -> Option<PathBuf> {
    if path.exists() {
        return Some(path);
    }
    let name = path.as_os_str().as_bytes().strip_suffix(b" (deleted)")?;
    let path = PathBuf::from(OsStr::from_bytes(name));
    path.exists().then_some(path)
}

impl Process {
    /// Opens the program to talk to it. What confines it is the program itself, in [`become_hand`].
    pub fn talk(program: &Path, argument: &str, _is_caged: bool) -> io::Result<Talk> {
        let mut child = Command::new(program)
            .arg0("snout")
            .arg(argument)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let to = child.stdin.take().map(OwnedFd::from);
        let from = child.stdout.take().map(OwnedFd::from);
        let process = Self(child);
        let (to, from) = to.zip(from).ok_or(io::ErrorKind::BrokenPipe)?;
        Ok(Talk {
            process,
            to: to.into(),
            from: from.into(),
        })
    }

    pub fn grip(&self) -> Grip {
        self.0.id() as Grip
    }

    /// Kills without waiting for it.
    pub fn end(&self) {
        // SAFETY: it is ours, and is only let go when this structure is dropped.
        unsafe { cut(self.grip()) };
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Without waiting for it, the system would keep the number it exited with until Snout closed.
        _ = self.0.kill();
        _ = self.0.wait();
    }
}

/// The input or output of this process as a file, which can move from one thread to another.
pub fn standard(stream: impl AsFd) -> io::Result<File> {
    Ok(stream.as_fd().try_clone_to_owned()?.into())
}

/// This process is the one that reads the files: it yields to all the others and ends with whoever opened it.
pub fn become_sieve() {
    // SAFETY: the calls only change this process, and the name ends in zero.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
        // A process opened through `/proc/self/exe` would show up as `exe` in the computer's process list.
        libc::prctl(libc::PR_SET_NAME, c"snout-leitor".as_ptr());
    }
}

/// This process is a helper: a file crafted to fill up memory brings down only this process, and nothing it opened is left behind.
pub fn become_hand() {
    become_sieve();
    for (what, most) in [(libc::RLIMIT_AS, MEMORY), (libc::RLIMIT_CORE, 0)] {
        let limit = libc::rlimit {
            rlim_cur: most,
            rlim_max: most,
        };
        // SAFETY: the structure lives for the duration of the call, which only changes this process.
        unsafe { libc::setrlimit(what, &limit) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn talk_goes_back_and_forth() {
        // The program gets a single argument, so the one answering is `cat` reading its input.
        let mut talk = Process::talk(Path::new("/usr/bin/cat"), "-", true).unwrap();
        talk.to.write_all("ação\0dois".as_bytes()).unwrap();
        drop(talk.to);
        let mut out = String::new();
        talk.from.read_to_string(&mut out).unwrap();
        assert_eq!(out, "ação\0dois");
        assert!(Process::talk(Path::new("/não existe"), "", true).is_err());
    }

    #[test]
    fn updated_program_stays_in_the_same_place() {
        let folder = std::env::temp_dir().join(format!("snout-lugar-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("snout");
        let old = folder.join("snout (deleted)");
        assert_eq!(living(old.clone()), None);
        std::fs::write(&path, "").unwrap();
        assert_eq!(living(path.clone()), Some(path.clone()));
        assert_eq!(living(old), Some(path));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// A process no one wants anymore cannot stay open, or stay in the system's list after it ends.
    #[test]
    fn released_process_ends_and_disappears() {
        let mut talk = Process::talk(Path::new("/usr/bin/sleep"), "600", true).unwrap();
        let place = PathBuf::from(format!("/proc/{}", talk.process.grip()));
        assert!(place.exists());
        talk.process.end();
        assert_eq!(talk.from.read(&mut [0; 1]).unwrap(), 0);
        drop(talk.process);
        assert!(!place.exists());
    }
}
