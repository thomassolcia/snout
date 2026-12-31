//! The account of whoever is at the other end of the channel, and what it can open.
//!
//! The service belongs to the administrator and reads everything. It is not the service that decides what an account sees, it is the system: a thread starts acting with the account and its groups, tries each folder and ends. That way groups and permissions given to a single user also count, without the service needing to understand any rule.

use super::files::open;
use crate::server::{Gate, Place, Sight};
use std::collections::HashMap;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;

// On 32-bit systems, the calls here with the same name only take 16-bit account numbers.
const _: () = assert!(usize::BITS == 64);

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub user: u32,
    group: u32,
    groups: Vec<u32>,
}

/// Reads an answer of the system about a socket. Returns how many bytes it has.
fn ask<T>(stream: &UnixStream, what: i32, out: &mut [T]) -> io::Result<usize> {
    let mut len = size_of_val(out) as u32;
    // SAFETY: the system writes at most the size given, which is that of `out`, and the caller only asks for numbers.
    let ok = unsafe {
        let to = out.as_mut_ptr().cast();
        libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, what, to, &mut len)
    };
    match ok {
        0 => Ok(len as usize),
        _ => Err(io::Error::last_os_error()),
    }
}

/// The other groups of the account. How many there are is only known by asking.
fn groups(stream: &UnixStream) -> io::Result<Vec<u32>> {
    const MOST: usize = 65_536;
    let mut out = vec![0u32; 64];
    loop {
        match ask(stream, libc::SO_PEERGROUPS, &mut out) {
            Ok(len) => {
                out.truncate(len / size_of::<u32>());
                return Ok(out);
            }
            Err(e) if e.raw_os_error() == Some(libc::ERANGE) && out.len() < MOST => {
                out.resize(out.len() * 4, 0);
            }
            Err(e) => return Err(e),
        }
    }
}

impl Account {
    /// The account that opened the other end. The system says which, not the other end.
    pub fn of(stream: &UnixStream) -> io::Result<Self> {
        let mut who = [libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        }];
        ask(stream, libc::SO_PEERCRED, &mut who)?;
        Ok(Self {
            user: who[0].uid,
            group: who[0].gid,
            groups: groups(stream)?,
        })
    }

    /// Makes this thread, and only it, look at the files as this account. The C library functions would change the account of the whole process, so the calls go straight to the system.
    fn wear(&self) -> io::Result<()> {
        // SAFETY: the list lives through the call, and the size given is its own. The others only take numbers.
        unsafe {
            let (count, list) = (self.groups.len(), self.groups.as_ptr());
            if libc::syscall(libc::SYS_setgroups, count, list) != 0 {
                return Err(io::Error::last_os_error());
            }
            libc::syscall(libc::SYS_setfsgid, self.group);
            libc::syscall(libc::SYS_setfsuid, self.user);
            // They don't say whether it worked. With a number that does not exist nothing changes, and the answer is what is in effect now.
            let group = libc::syscall(libc::SYS_setfsgid, u32::MAX);
            let user = libc::syscall(libc::SYS_setfsuid, u32::MAX);
            if (group as u32, user as u32) != (self.group, self.user) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        Ok(())
    }

    /// For each of these folders, whether this account can see what is in it. Whatever can't be known counts as no.
    pub fn can_open(&self, folders: &[Vec<u8>]) -> Vec<bool> {
        // SAFETY: the call takes nothing.
        let own = unsafe { libc::geteuid() };
        if self.user == own {
            return folders.iter().map(|folder| is_open(folder)).collect();
        }
        let look = || folders.iter().map(|folder| is_open(folder)).collect();
        self.act(look)
            .unwrap_or_else(|_| vec![false; folders.len()])
    }

    /// Does something as this account, in a thread that ends right after and never goes back to being who it was.
    fn act<T: Send>(&self, what: impl FnOnce() -> T + Send) -> io::Result<T> {
        std::thread::scope(|s| {
            let thread = std::thread::Builder::new().stack_size(64 << 10);
            let thread = thread.spawn_scoped(s, || self.wear().map(|()| what()))?;
            thread
                .join()
                .map_err(|_| io::Error::other("the thread stopped"))?
        })
    }
}

/// Whether this process can look at the files as another account. Without that, what is not open to everyone only shows up for the administrator.
pub fn can_be_others() -> io::Result<()> {
    let nobody = Account {
        user: 65_534,
        group: 65_534,
        groups: Vec::new(),
    };
    nobody.act(|| ())
}

/// Whether who this thread is now can enter this folder and read what is in it.
fn is_open(path: &[u8]) -> bool {
    let can = |folder: OwnedFd| {
        let (mode, flags) = (
            libc::R_OK | libc::X_OK,
            libc::AT_EACCESS | libc::AT_EMPTY_PATH,
        );
        // SAFETY: the name ends in zero, and the rest are numbers.
        let ok = unsafe {
            let call = libc::SYS_faccessat2;
            libc::syscall(call, folder.as_raw_fd(), c"".as_ptr(), mode, flags)
        };
        ok == 0
    };
    open(path, libc::O_PATH | libc::O_DIRECTORY).is_ok_and(can)
}

/// Whether who this thread is now gets to this folder by opening one by one those before it, as someone looking for it does.
fn is_reached(path: &[u8], known: &mut HashMap<Vec<u8>, bool>) -> bool {
    let ends = path.iter().enumerate().filter(|(_, b)| **b == b'/');
    let above = ends.map(|(at, _)| &path[..at.max(1)]);
    above.chain([path]).all(|folder| {
        *known
            .entry(folder.to_vec())
            .or_insert_with(|| is_open(folder))
    })
}

/// What says, one folder at a time, what this account can see. The questions all go to the same thread, which is the only one that acts as the account and ends when nobody has anything left to ask.
pub fn sight(account: Account) -> Sight {
    let (ask, asked) = mpsc::channel::<Vec<u8>>();
    let (tell, told) = mpsc::channel();
    // SAFETY: the call takes nothing.
    let is_own = account.user == unsafe { libc::geteuid() };
    let look = move || {
        if !is_own && account.wear().is_err() {
            return;
        }
        let mut known = HashMap::new();
        for folder in asked {
            if tell.send(is_reached(&folder, &mut known)).is_err() {
                return;
            }
        }
    };
    let thread = std::thread::Builder::new().stack_size(64 << 10);
    // Without it nobody answers, and the answer is no.
    _ = thread.spawn(look);
    Box::new(move |folder| {
        let is_sent = ask.send(folder.as_bytes().to_vec()).is_ok();
        is_sent && told.recv() == Ok(true)
    })
}

/// What the searches of whoever is at this end must not show. The administrator sees everything.
pub fn gate(stream: &UnixStream) -> Option<Gate> {
    match Account::of(stream) {
        Ok(account) if account.user == 0 => None,
        Ok(account) => Some(Box::new(move |places| {
            let paths: Vec<Vec<u8>> = places.iter().map(|place| place.path.clone()).collect();
            account.can_open(&paths).into_iter().map(Some).collect()
        })),
        // Without knowing who it is, it can only see what everyone can.
        Err(_) => Some(Box::new(|places: &[Place]| vec![Some(false); places.len()])),
    }
}
