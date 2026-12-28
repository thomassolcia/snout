//! Arquivo somente leitura visto como memória.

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
                "arquivo de índice vazio",
            ));
        }
        // SAFETY: o identificador é válido durante as chamadas, e a visão continua válida depois que ele e o mapeamento são fechados.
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
        // SAFETY: a visão cobre `len` bytes e vive até o `Drop`.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

#[cfg(windows)]
impl Drop for Map {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};
        // SAFETY: `ptr` veio de `MapViewOfFile` e não é usado depois daqui.
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.ptr as *mut _,
            })
        };
    }
}

// SAFETY: a memória é somente leitura.
#[cfg(windows)]
unsafe impl Send for Map {}
#[cfg(windows)]
unsafe impl Sync for Map {}

/// Fora do Windows só os testes usam o índice, então basta ler tudo.
#[cfg(not(windows))]
pub struct Map {
    words: Vec<u64>,
    len: usize,
}

#[cfg(not(windows))]
impl Map {
    pub fn open(path: &Path) -> io::Result<Self> {
        use std::io::Read;
        let mut bytes = Vec::new();
        File::open(path)?.read_to_end(&mut bytes)?;
        let len = bytes.len();
        bytes.resize(len.next_multiple_of(8), 0);
        let words = bytes
            .chunks_exact(8)
            .map(|c| u64::from_ne_bytes(c.try_into().unwrap()));
        Ok(Self {
            words: words.collect(),
            len,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: `words` tem ao menos `len` bytes inicializados.
        unsafe { std::slice::from_raw_parts(self.words.as_ptr().cast(), self.len) }
    }
}
