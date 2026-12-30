//! The box in which the outside programs that open the user's files run.
//!
//! Opening an arbitrary file is the riskiest thing there is in a program that deals with the whole disk: a video or a PDF downloaded and never opened may have been made to attack whoever reads it. So whatever reads it runs in bubblewrap, where only the system programs and what is put there on purpose exist, without network. Without bubblewrap, none is called.

use std::ffi::{OsStr, OsString};
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Stdio};

const BOX: &str = "/usr/bin/bwrap";
/// Where the file shows up for [`read`]. The real name is of no interest to whoever is in the box.
pub const INSIDE: &str = "/tmp/in";

/// What there is in a system folder besides `/usr`, and that some programs only find this way.
const ROOTS: [&str; 5] = ["/bin", "/lib", "/lib32", "/lib64", "/sbin"];
const EXTRAS: [&str; 4] = [
    "/etc/ld.so.cache",
    "/etc/alternatives",
    "/etc/fonts",
    "/var/cache/fontconfig",
];

/// Whether it is possible to lock anyone up on this computer.
pub fn is_here() -> bool {
    Path::new(BOX).is_file()
}

/// Where a system program is. Those outside `/usr` do not exist inside the box.
pub fn program(name: &str) -> Option<String> {
    let is_ours = |path: &str| {
        let is_in = path.starts_with("/usr/") || ROOTS.iter().any(|root| path.starts_with(root));
        is_in && Path::new(path).is_file()
    };
    if name.contains('/') {
        return is_ours(name).then(|| name.to_owned());
    }
    let folders = ["/usr/local/bin", "/usr/bin"].into_iter();
    folders
        .map(|folder| format!("{folder}/{name}"))
        .find(|path| is_ours(path))
}

/// The caller puts after this whatever else there is in the box, a `--` and the program. Here there are the system programs read-only, an empty temporary folder and nothing else.
pub fn new() -> Command {
    let mut call = Command::new(BOX);
    call.args([
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
        "--ro-bind",
        "/usr",
        "/usr",
    ]);
    for root in ROOTS {
        match std::fs::read_link(root) {
            Ok(to) => call.args([OsStr::new("--symlink"), to.as_os_str(), root.as_ref()]),
            Err(_) => call.args(["--ro-bind-try", root, root]),
        };
    }
    for extra in EXTRAS {
        call.args(["--ro-bind-try", extra, extra]);
    }
    call.args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]);
    for (name, value) in [("PATH", "/usr/local/bin:/usr/bin:/bin"), ("HOME", "/tmp")] {
        call.args(["--setenv", name, value]);
    }
    call.args(["--chdir", "/"]);
    call.stdin(Stdio::null()).stderr(Stdio::null());
    call
}

/// Calls a program with this file at [`INSIDE`] and hands over in pieces what it writes. `see` returns whether to continue. The one who limits the time is the caller: the program dies together with this process.
pub fn read(
    name: &str,
    words: &[&str],
    file: &Path,
    mut see: impl FnMut(&[u8]) -> bool,
) -> io::Result<()> {
    let program = program(name).filter(|_| is_here());
    let program = program.ok_or(io::ErrorKind::NotFound)?;
    let mut call = new();
    let place: [OsString; 3] = ["--ro-bind".into(), file.into(), INSIDE.into()];
    call.args(place).args(["--", &program]).args(words);
    let mut child = call.stdout(Stdio::piped()).spawn()?;
    let mut from = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let mut piece = vec![0; 64 << 10];
    loop {
        match from.read(&mut piece) {
            Ok(0) => break,
            Ok(len) if see(&piece[..len]) => {}
            // What was wanted is already known, or is not going to be.
            other => {
                _ = child.kill();
                child.wait()?;
                return other.map(drop);
            }
        }
    }
    if child.wait()?.success() {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_outside_the_system_does_not_serve() {
        assert_eq!(program("sh").as_deref(), Some("/usr/bin/sh"));
        assert_eq!(program("/usr/bin/sh").as_deref(), Some("/usr/bin/sh"));
        assert_eq!(program("/tmp/sh"), None);
        assert_eq!(program("nao-existe-mesmo"), None);
    }
}
