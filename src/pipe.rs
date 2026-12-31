//! The pipe between the window and the service: a named pipe, which only exists inside this machine.

use crate::account;
use crate::server::{Caller, Gate, Sight};
use std::fs::File;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ, INVALID_HANDLE_VALUE,
    LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_WRITE_DATA, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

/// Whoever is using the computer can talk, but not create another end of the pipe: with that an ordinary program could pass itself off as the service. Only the system, administrators and whoever opened the pipe can.
const ACCESS: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)(A;;0x12008b;;;IU)";
/// The same without the other users, for what only concerns whoever opened the pipe.
const PRIVATE: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)";
const BUFFER: u32 = 64 << 10;

/// One end of the channel.
pub type Stream = File;

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Permissions of a new object, from the text in SDDL.
pub struct Access(PSECURITY_DESCRIPTOR);

// SAFETY: the descriptor does not change after being created and is only freed in `Drop`.
unsafe impl Send for Access {}

impl Access {
    pub fn new(sddl: &str) -> io::Result<Self> {
        let mut out: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: the text ends in zero and `out` receives a block that `Drop` frees.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(sddl).as_ptr(),
                SDDL_REVISION_1,
                &mut out,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(out))
    }

    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }
}

impl Drop for Access {
    fn drop(&mut self) {
        // SAFETY: the block came from Windows in `new` and is not used after this.
        unsafe { LocalFree(self.0) };
    }
}

pub struct Listener {
    name: Vec<u16>,
    access: Access,
    /// The next end is made ready before the current one is handed over. With none open, the pipe's name would be free for another program.
    next: File,
}

impl Listener {
    /// Fails if the pipe already exists, whether from another service like this one or from an impostor.
    pub fn new(name: &str) -> io::Result<Self> {
        Self::with(name, ACCESS)
    }

    /// A pipe no one else on the computer gets into.
    pub fn private(name: &str) -> io::Result<Self> {
        Self::with(name, PRIVATE)
    }

    fn with(name: &str, access: &str) -> io::Result<Self> {
        let name = wide(name);
        let access = Access::new(access)?;
        let next = create(&name, &access, FILE_FLAG_FIRST_PIPE_INSTANCE)?;
        Ok(Self { name, access, next })
    }

    /// Waits for a window to arrive.
    pub fn accept(&mut self) -> io::Result<File> {
        loop {
            // SAFETY: the end is valid, and without an overlapped structure the call waits.
            let ok = unsafe { ConnectNamedPipe(self.next.as_raw_handle(), std::ptr::null_mut()) };
            if ok == 0 {
                let error = io::Error::last_os_error();
                match error.raw_os_error().map(|e| e as u32) {
                    Some(ERROR_PIPE_CONNECTED) => {}
                    // The window arrived and has already left.
                    Some(ERROR_NO_DATA) => {
                        // SAFETY: the end is valid.
                        unsafe { DisconnectNamedPipe(self.next.as_raw_handle()) };
                        continue;
                    }
                    _ => return Err(error),
                }
            }
            let next = create(&self.name, &self.access, 0)?;
            return Ok(std::mem::replace(&mut self.next, next));
        }
    }
}

fn create(name: &[u16], access: &Access, flags: u32) -> io::Result<File> {
    let attributes = access.attributes();
    // SAFETY: the name ends in zero and the permissions live during the call.
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | flags,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            BUFFER,
            BUFFER,
            0,
            &attributes,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle has just been created and no one else owns it.
    Ok(File::from(unsafe { OwnedHandle::from_raw_handle(handle) }))
}

impl Caller for File {
    fn owner(&self) -> Option<u64> {
        account::owner(self)
    }

    fn is_admin(&self) -> bool {
        account::is_admin(self)
    }

    fn sight(&self) -> Option<Sight> {
        account::sight(self)
    }

    fn gate(&self) -> Option<Gate> {
        account::gate(self)
    }
}

/// Joins the pipe from the window's side.
pub fn connect(name: &str) -> io::Result<File> {
    let mut tries = 0;
    loop {
        let result = File::options()
            .access_mode(GENERIC_READ | FILE_WRITE_DATA)
            // The service may know who we are, but not act on our behalf.
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(name);
        match result {
            // Between serving a window and preparing the next end a moment goes by.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && tries < 50 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(5));
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn two_windows_at_once_and_a_single_owner() {
        let name = format!(r"\\.\pipe\snout-teste-canal-{}", std::process::id());
        assert!(connect(&name).is_err());
        let mut listener = Listener::new(&name).unwrap();
        assert!(
            Listener::new(&name).is_err(),
            "another program managed to open the same pipe"
        );
        std::thread::scope(|s| {
            s.spawn(|| {
                for _ in 0..2 {
                    let mut stream = listener.accept().unwrap();
                    std::thread::spawn(move || {
                        let mut byte = [0];
                        stream.read_exact(&mut byte).unwrap();
                        // Both belong to the same user, and asking does not change the conversation.
                        assert!(stream.owner().is_some());
                        assert_eq!(stream.owner(), stream.owner());
                        stream.write_all(&[byte[0] + 1]).unwrap();
                        while stream.read(&mut byte).unwrap() == 1 {
                            stream.write_all(&[byte[0] + 1]).unwrap();
                        }
                    });
                }
            });
            let mut windows = [connect(&name).unwrap(), connect(&name).unwrap()];
            for (i, window) in windows.iter_mut().enumerate() {
                window.write_all(&[i as u8 * 10]).unwrap();
            }
            for (i, window) in windows.iter_mut().enumerate() {
                let mut byte = [0];
                window.read_exact(&mut byte).unwrap();
                assert_eq!(byte[0], i as u8 * 10 + 1);
            }
        });
    }
}
