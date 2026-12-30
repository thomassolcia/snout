//! Uma folha para desenhar, num pedaço de memória que o gerenciador de janelas também enxerga.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

pub struct Sheet {
    pub file: OwnedFd,
    dots: *mut u32,
    len: usize,
}

impl Sheet {
    /// Com lugar para `len` pontos.
    pub fn new(len: usize) -> io::Result<Self> {
        let bytes = len * 4;
        // SAFETY: o arquivo na memória é novo, só nosso, e tem o tamanho mapeado.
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
        // SAFETY: a folha tem este tamanho enquanto existir, e o outro lado só a lê depois do aviso.
        unsafe { std::slice::from_raw_parts_mut(self.dots, self.len) }
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: a folha foi mapeada com este tamanho e ninguém mais a usa deste lado.
        unsafe { libc::munmap(self.dots.cast(), self.len * 4) };
    }
}
