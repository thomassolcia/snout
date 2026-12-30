//! O canal entre a janela e o serviço: um pipe com nome, que só existe dentro desta máquina.

use crate::build::hash;
use crate::server::Caller;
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
use windows_sys::Win32::Security::{
    GetLengthSid, GetTokenInformation, PSECURITY_DESCRIPTOR, RevertToSelf, SECURITY_ATTRIBUTES,
    TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_WRITE_DATA, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, ImpersonateNamedPipeClient,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{GetCurrentThread, OpenThreadToken};

/// Quem está usando o computador pode conversar, mas não criar outra ponta do canal: com isso um programa comum se passaria pelo serviço. Só o sistema, administradores e quem abriu o canal podem.
const ACCESS: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)(A;;0x12008b;;;IU)";
/// O mesmo sem as outras pessoas, para o que só interessa a quem abriu o canal.
const PRIVATE: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)";
const BUFFER: u32 = 64 << 10;

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Permissões de um objeto novo, a partir do texto em SDDL.
pub struct Access(PSECURITY_DESCRIPTOR);

// SAFETY: o descritor não muda depois de criado e só é liberado no `Drop`.
unsafe impl Send for Access {}

impl Access {
    pub fn new(sddl: &str) -> io::Result<Self> {
        let mut out: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: o texto termina em zero e `out` recebe um bloco que o `Drop` libera.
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
        // SAFETY: o bloco veio do Windows em `new` e não é usado depois daqui.
        unsafe { LocalFree(self.0) };
    }
}

pub struct Listener {
    name: Vec<u16>,
    access: Access,
    /// A próxima ponta já fica pronta antes de a atual ser entregue. Sem nenhuma aberta, o nome do canal ficaria livre para outro programa.
    next: File,
}

impl Listener {
    /// Falha se o canal já existir, seja de outro serviço igual ou de um impostor.
    pub fn new(name: &str) -> io::Result<Self> {
        Self::with(name, ACCESS)
    }

    /// Um canal em que ninguém mais do computador entra.
    pub fn private(name: &str) -> io::Result<Self> {
        Self::with(name, PRIVATE)
    }

    fn with(name: &str, access: &str) -> io::Result<Self> {
        let name = wide(name);
        let access = Access::new(access)?;
        let next = create(&name, &access, FILE_FLAG_FIRST_PIPE_INSTANCE)?;
        Ok(Self { name, access, next })
    }

    /// Espera uma janela chegar.
    pub fn accept(&mut self) -> io::Result<File> {
        loop {
            // SAFETY: a ponta é válida, e sem estrutura de sobreposição a chamada espera.
            let ok = unsafe { ConnectNamedPipe(self.next.as_raw_handle(), std::ptr::null_mut()) };
            if ok == 0 {
                let error = io::Error::last_os_error();
                match error.raw_os_error().map(|e| e as u32) {
                    Some(ERROR_PIPE_CONNECTED) => {}
                    // A janela chegou e já foi embora.
                    Some(ERROR_NO_DATA) => {
                        // SAFETY: a ponta é válida.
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
    // SAFETY: o nome termina em zero e as permissões vivem durante a chamada.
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
    // SAFETY: o identificador acabou de ser criado e ninguém mais é dono dele.
    Ok(File::from(unsafe { OwnedHandle::from_raw_handle(handle) }))
}

impl Caller for File {
    /// O número sai da conta do Windows com que a janela foi aberta, e quem o diz é o próprio Windows, não ela.
    fn owner(&self) -> Option<u64> {
        let mut token = std::ptr::null_mut();
        // SAFETY: o identificador é válido. Entre as duas chamadas esta thread se passa pela outra ponta, só para o Windows dizer quem ela é.
        let ok = unsafe {
            if ImpersonateNamedPipeClient(self.as_raw_handle()) == 0 {
                return None;
            }
            let ok = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token);
            // Continuar no lugar de outra pessoa seria pior do que parar.
            if RevertToSelf() == 0 {
                std::process::abort();
            }
            ok
        };
        if ok == 0 {
            return None;
        }
        // SAFETY: o identificador acabou de ser criado e ninguém mais é dono dele.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        // Cabe a maior conta que existe, de 68 bytes, depois da estrutura.
        let mut out = [0u64; 16];
        let mut len = 0;
        // SAFETY: o tamanho informado é o do buffer, que tem o alinhamento da estrutura. O ponteiro que ela traz aponta para dentro dele.
        unsafe {
            let ok = GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                out.as_mut_ptr().cast(),
                size_of_val(&out) as u32,
                &mut len,
            );
            if ok == 0 {
                return None;
            }
            let sid = (*out.as_ptr().cast::<TOKEN_USER>()).User.Sid;
            let sid = std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize);
            Some(hash(sid))
        }
    }
}

/// Entra no canal pelo lado da janela.
pub fn connect(name: &str) -> io::Result<File> {
    let mut tries = 0;
    loop {
        let result = File::options()
            .access_mode(GENERIC_READ | FILE_WRITE_DATA)
            // O serviço pode saber quem somos, mas não agir em nosso nome.
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(name);
        match result {
            // Entre atender uma janela e preparar a ponta seguinte passa um instante.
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
    fn duas_janelas_ao_mesmo_tempo_e_um_dono_so() {
        let name = format!(r"\\.\pipe\snout-teste-canal-{}", std::process::id());
        assert!(connect(&name).is_err());
        let mut listener = Listener::new(&name).unwrap();
        assert!(
            Listener::new(&name).is_err(),
            "outro programa conseguiu abrir o mesmo canal"
        );
        std::thread::scope(|s| {
            s.spawn(|| {
                for _ in 0..2 {
                    let mut stream = listener.accept().unwrap();
                    std::thread::spawn(move || {
                        let mut byte = [0];
                        stream.read_exact(&mut byte).unwrap();
                        // As duas são da mesma pessoa, e perguntar não muda a conversa.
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
