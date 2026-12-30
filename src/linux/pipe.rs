//! The pipe between the window and the service on Linux: a named socket, which only exists inside this machine.

use crate::linux::account::{self, Account};
use crate::server::{Caller, Gate, Sight};
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

/// One end of the channel.
pub type Stream = UnixStream;

/// Whoever is using the computer can talk. The folder the socket is in is what keeps anyone from putting another one in its place.
const EVERYONE: u32 = 0o666;
const OWNER: u32 = 0o600;
const FOLDER: u32 = 0o755;

pub struct Listener {
    socket: UnixListener,
    path: PathBuf,
}

impl Listener {
    /// Fails if another service like this one is already listening.
    pub fn new(name: &str) -> io::Result<Self> {
        Self::with(name, EVERYONE)
    }

    /// A channel no one else on the computer gets into.
    pub fn private(name: &str) -> io::Result<Self> {
        Self::with(name, OWNER)
    }

    fn with(name: &str, mode: u32) -> io::Result<Self> {
        let path = PathBuf::from(name);
        if let Some(folder) = path.parent().filter(|folder| !folder.exists()) {
            fs::create_dir_all(folder)?;
            fs::set_permissions(folder, Permissions::from_mode(FOLDER))?;
        }
        if UnixStream::connect(&path).is_ok() {
            return Err(io::ErrorKind::AddrInUse.into());
        }
        // The name stays on disk after the service goes down, and with it there another one cannot be opened.
        match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let socket = UnixListener::bind(&path)?;
        fs::set_permissions(&path, Permissions::from_mode(mode))?;
        Ok(Self { socket, path })
    }

    /// Waits for a window to arrive.
    pub fn accept(&mut self) -> io::Result<Stream> {
        self.socket.accept().map(|(stream, _)| stream)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        _ = fs::remove_file(&self.path);
    }
}

fn user(stream: &Stream) -> Option<u32> {
    Account::of(stream).ok().map(|account| account.user)
}

impl Caller for Stream {
    fn owner(&self) -> Option<u64> {
        user(self).map(u64::from)
    }

    fn is_admin(&self) -> bool {
        user(self) == Some(0)
    }

    fn sight(&self) -> Option<Sight> {
        Account::of(self).ok().map(account::sight)
    }

    fn gate(&self) -> Option<Gate> {
        account::gate(self)
    }
}

/// Joins the channel from the window's side.
pub fn connect(name: &str) -> io::Result<Stream> {
    UnixStream::connect(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn name(end: &str) -> String {
        let folder = std::env::temp_dir().join(format!("snout-canal-{}", std::process::id()));
        folder.join(end).to_str().unwrap().to_owned()
    }

    #[test]
    fn two_windows_at_once_and_a_single_owner() {
        let name = name("dois");
        assert!(connect(&name).is_err());
        let mut listener = Listener::new(&name).unwrap();
        assert!(
            Listener::new(&name).is_err(),
            "two services on the same socket"
        );
        // The second one joined the channel to find out whether anyone was on it, and left.
        drop(listener.accept().unwrap());
        let mut windows = [connect(&name).unwrap(), connect(&name).unwrap()];
        for (at, window) in windows.iter_mut().enumerate() {
            let mut stream = listener.accept().unwrap();
            // SAFETY: the call takes nothing.
            let me = unsafe { libc::getuid() };
            assert_eq!(stream.owner(), Some(me.into()));
            assert_eq!(stream.is_admin(), me == 0);
            window.write_all(&[at as u8]).unwrap();
            let mut byte = [9];
            stream.read_exact(&mut byte).unwrap();
            assert_eq!(byte, [at as u8]);
        }
        drop(listener);
        assert!(!Path::new(&name).exists());
    }

    /// A service that went down leaves the channel's name behind.
    #[test]
    fn leftover_name_does_not_stop_the_serviceço_de_voltar() {
        let name = name("sobrou");
        fs::create_dir_all(Path::new(&name).parent().unwrap()).unwrap();
        drop(UnixListener::bind(&name).unwrap());
        assert!(Path::new(&name).exists());
        let listener = Listener::private(&name).unwrap();
        let mode = fs::metadata(listener.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, OWNER);
        connect(&name).unwrap();
    }
}
