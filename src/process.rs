//! Abrir outro programa. A biblioteca padrão também faz isto, mas sozinha ela aumentaria o Snout em mais de um décimo.

use crate::pipe::wide;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, PROCESS_INFORMATION, STARTUPINFOW, TerminateProcess,
    WaitForSingleObject,
};

pub struct Process {
    handle: OwnedHandle,
    pub id: u32,
}

impl Process {
    pub fn start(program: &Path, arguments: &str) -> io::Result<Self> {
        let mut line = wide(&format!("\"{}\" {arguments}", program.display()));
        let setup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut out = PROCESS_INFORMATION::default();
        // SAFETY: a linha termina em zero e pode ser mexida pela chamada. Os dois identificadores devolvidos são nossos, e cada um ganha um dono só.
        unsafe {
            let ok = CreateProcessW(
                std::ptr::null(),
                line.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                0,
                std::ptr::null(),
                std::ptr::null(),
                &setup,
                &mut out,
            );
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            drop(OwnedHandle::from_raw_handle(out.hThread));
            Ok(Self {
                handle: OwnedHandle::from_raw_handle(out.hProcess),
                id: out.dwProcessId,
            })
        }
    }

    /// Para esperar por ele junto com outras coisas.
    pub fn raw(&self) -> HANDLE {
        self.handle.as_raw_handle()
    }

    /// Encerra sem esperar por ele.
    pub fn end(&self) {
        // SAFETY: o identificador é nosso, e um processo que já terminou só faz a chamada falhar.
        unsafe { TerminateProcess(self.raw(), 1) };
    }

    /// O número com que ele terminou, ou `None` se ainda está aberto.
    pub fn result(&self) -> Option<u32> {
        let mut code = 0;
        // SAFETY: o identificador é nosso, e com espera zero a primeira chamada só consulta.
        unsafe {
            if WaitForSingleObject(self.raw(), 0) != WAIT_OBJECT_0 {
                return None;
            }
            GetExitCodeProcess(self.raw(), &mut code);
        }
        Some(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numero_do_fim_chega_a_quem_abriu() {
        let shell = std::env::var_os("ComSpec").unwrap();
        let child = Process::start(Path::new(&shell), "/c exit 7").unwrap();
        let code = loop {
            if let Some(code) = child.result() {
                break code;
            }
            std::thread::yield_now();
        };
        assert_eq!(code, 7);
        // Este ficaria aberto esperando alguém digitar.
        let child = Process::start(Path::new(&shell), "/d /c pause").unwrap();
        child.end();
        while child.result().is_none() {
            std::thread::yield_now();
        }
        assert!(Process::start(Path::new(r"C:\não existe.exe"), "").is_err());
    }
}
