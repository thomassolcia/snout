//! A sheet to draw on, in a piece of memory that the window manager can see too.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

pub struct Sheet {
    pub file: OwnedFd,
    dots: *mut u32,
    len: usize,
}

impl Sheet {
    /// With room for `len` pixels.
    pub fn new(len: usize) -> io::Result<Self> {
        let bytes = len * 4;
        // SAFETY: the file in memory is new, ours alone, and has the mapped size.
        unsafe {
            let raw = libc::memfd_create(c"snout".as_ptr(), libc::MFD_CLOEXEC);
            if raw < 0 {
                return Err(io::Error::last_os_error());
            }
            let file = OwnedFd::from_raw_fd(raw);
            if libc::ftruncate(raw, bytes as i64) != 0 {
                return Err(io::Error::last_os_error());
            }
            let access = libc::PROT_READ | libc::PROT_WRITE;
            let place = std::ptr::null_mut();
            let dots = libc::mmap(place, bytes, access, libc::MAP_SHARED, file.as_raw_fd(), 0);
            if dots == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                file,
                dots: dots.cast(),
                len,
            })
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn dots(&mut self) -> &mut [u32] {
        // SAFETY: the sheet has this size as long as it exists, and the other side only reads it after being told.
        unsafe { std::slice::from_raw_parts_mut(self.dots, self.len) }
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: the sheet was mapped with this size and nobody else uses it on this side.
        unsafe { libc::munmap(self.dots.cast(), self.len * 4) };
    }
}
