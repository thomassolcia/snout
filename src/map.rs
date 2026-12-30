//! Read-only file seen as memory.

use std::fs::File;
use std::io;
use std::path::Path;

#[cfg(windows)]
pub struct Map {
    ptr: *const u8,
    len: usize,
}

#[cfg(windows)]
impl Map {
    pub fn open(path: &Path) -> io::Result<Self> {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY,
        };
        let file = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(path)?;
        let len = file.metadata()?.len() as usize;
        if len == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "empty index file",
            ));
        }
        // SAFETY: the handle is valid during the calls, and the view stays valid after it and the mapping are closed.
        unsafe {
            let handle = CreateFileMappingW(
                file.as_raw_handle(),
                std::ptr::null(),
                PAGE_READONLY,
                0,
                0,
                std::ptr::null(),
            );
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
            let error = io::Error::last_os_error();
            CloseHandle(handle);
            if view.Value.is_null() {
                return Err(error);
            }
            Ok(Self {
                ptr: view.Value.cast(),
                len,
            })
        }
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the view covers `len` bytes and lives until `Drop`.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

#[cfg(windows)]
impl Drop for Map {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};
        // SAFETY: `ptr` came from `MapViewOfFile` and is not used after this.
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.ptr as *mut _,
            })
        };
    }
}

#[cfg(unix)]
pub struct Map {
    ptr: *const u8,
    len: usize,
}

#[cfg(unix)]
impl Map {
    pub fn open(path: &Path) -> io::Result<Self> {
        use std::os::fd::AsRawFd;
        let file = File::open(path)?;
        let len = file.metadata()?.len() as usize;
        if len == 0 {
            let error = "empty index file";
            return Err(io::Error::new(io::ErrorKind::InvalidData, error));
        }
        // SAFETY: the file is open during the call, and the map stays valid after it is closed.
        let view = unsafe {
            let how = (libc::PROT_READ, libc::MAP_SHARED);
            libc::mmap(std::ptr::null_mut(), len, how.0, how.1, file.as_raw_fd(), 0)
        };
        if view == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            ptr: view.cast_const().cast(),
            len,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the map covers `len` bytes and lives until `Drop`.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

#[cfg(unix)]
impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: the address and the size came from `mmap`, and are not used after this.
        unsafe { libc::munmap(self.ptr.cast_mut().cast(), self.len) };
    }
}

// SAFETY: the memory is read-only.
unsafe impl Send for Map {}
unsafe impl Sync for Map {}
