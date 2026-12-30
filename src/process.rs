//! Abrir outro programa. A biblioteca padrão também faz isto, mas sozinha ela aumentaria o Snout em mais de um décimo.

use crate::pipe::wide;
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use windows_sys::Win32::Foundation::{
    HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
    TerminateProcess, WaitForSingleObject,
};

pub struct Process {
    handle: OwnedHandle,
    pub id: u32,
}

impl Process {
    pub fn start(program: &Path, arguments: &str) -> io::Result<Self> {
        Self::launch(program, arguments, None)
    }

    /// Abre o programa e manda `data` pela entrada padrão dele. Só volta quando ele leu tudo.
    pub fn feed(program: &Path, arguments: &str, data: &[u8]) -> io::Result<Self> {
        let (mut read, mut write) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: as duas pontas são nossas, e cada uma ganha um dono só.
        let (read, mut write) = unsafe {
            if CreatePipe(&mut read, &mut write, std::ptr::null(), 0) == 0 {
                return Err(io::Error::last_os_error());
            }
            // Só a ponta de leitura vai para o outro lado. Com a de escrita também lá, a leitura nunca chegaria ao fim.
            SetHandleInformation(read, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
            (
                OwnedHandle::from_raw_handle(read),
                File::from_raw_handle(write),
            )
        };
        let child = Self::launch(program, arguments, Some(read))?;
        // Só falha se ele já tiver terminado, e aí o número com que terminou diz mais do que este erro.
        _ = write.write_all(data);
        Ok(child)
    }

    fn launch(program: &Path, arguments: &str, input: Option<OwnedHandle>) -> io::Result<Self> {
        let mut line = wide(&format!("\"{}\" {arguments}", program.display()));
        let mut setup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        if let Some(input) = &input {
            setup.dwFlags = STARTF_USESTDHANDLES;
            setup.hStdInput = input.as_raw_handle();
        }
        let mut out = PROCESS_INFORMATION::default();
        // SAFETY: a linha termina em zero e pode ser mexida pela chamada. Os dois identificadores devolvidos são nossos, e cada um ganha um dono só.
        unsafe {
            let ok = CreateProcessW(
                std::ptr::null(),
                line.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                input.is_some() as i32,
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

    fn end_of(child: &Process) -> u32 {
        loop {
            if let Some(code) = child.result() {
                return code;
            }
            std::thread::yield_now();
        }
    }

    /// O findstr só termina quando a entrada chega ao fim, e aí conta se achou.
    #[test]
    fn dados_chegam_inteiros_e_com_fim() {
        let shell = std::env::var_os("ComSpec").unwrap();
        let mut data = b"linha qualquer\r\n".repeat(20_000);
        data.extend(b"a ultima\r\n");
        for (what, code) in [("ultima", 0), ("nenhuma", 1)] {
            let line = format!("/d /c findstr {what} >nul");
            let child = Process::feed(Path::new(&shell), &line, &data).unwrap();
            assert_eq!(end_of(&child), code, "{what}");
        }
        // Quem não lê nada não pode travar quem mandou.
        let child = Process::feed(Path::new(&shell), "/d /c exit 3", &data).unwrap();
        assert_eq!(end_of(&child), 3);
    }

    #[test]
    fn numero_do_fim_chega_a_quem_abriu() {
        let shell = std::env::var_os("ComSpec").unwrap();
        let child = Process::start(Path::new(&shell), "/c exit 7").unwrap();
        assert_eq!(end_of(&child), 7);
        // Este ficaria aberto esperando alguém digitar.
        let child = Process::start(Path::new(&shell), "/d /c pause").unwrap();
        child.end();
        assert_eq!(end_of(&child), 1);
        assert!(Process::start(Path::new(r"C:\não existe.exe"), "").is_err());
    }
}
