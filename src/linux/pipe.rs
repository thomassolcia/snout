//! O canal entre a janela e o serviço no Linux: um soquete com nome, que só existe dentro desta máquina.

use crate::linux::account::{self, Account};
use crate::server::{Caller, Gate, Sight};
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

/// Uma ponta do canal.
pub type Stream = UnixStream;

/// Quem está usando o computador pode conversar. A pasta em que o soquete fica é que não deixa ninguém pôr outro no lugar dele.
const EVERYONE: u32 = 0o666;
const OWNER: u32 = 0o600;
const FOLDER: u32 = 0o755;

pub struct Listener {
    socket: UnixListener,
    path: PathBuf,
}

impl Listener {
    /// Falha se já houver outro serviço igual atendendo.
    pub fn new(name: &str) -> io::Result<Self> {
        Self::with(name, EVERYONE)
    }

    /// Um canal em que ninguém mais do computador entra.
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
        // O nome continua no disco depois que o serviço cai, e com ele ali não dá para abrir outro.
        match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let socket = UnixListener::bind(&path)?;
        fs::set_permissions(&path, Permissions::from_mode(mode))?;
        Ok(Self { socket, path })
    }

    /// Espera uma janela chegar.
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

    /// Por enquanto ninguém pergunta o que mudou por último no Linux, e na dúvida a resposta é não.
    fn sight(&self) -> Option<Sight> {
        None
    }

    fn gate(&self) -> Option<Gate> {
        account::gate(self)
    }
}

/// Entra no canal pelo lado da janela.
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
    fn duas_janelas_ao_mesmo_tempo_e_um_dono_so() {
        let name = name("dois");
        assert!(connect(&name).is_err());
        let mut listener = Listener::new(&name).unwrap();
        assert!(
            Listener::new(&name).is_err(),
            "dois serviços no mesmo canal"
        );
        // O segundo entrou no canal para saber se havia alguém nele, e foi embora.
        drop(listener.accept().unwrap());
        let mut windows = [connect(&name).unwrap(), connect(&name).unwrap()];
        for (at, window) in windows.iter_mut().enumerate() {
            let mut stream = listener.accept().unwrap();
            // SAFETY: a chamada não recebe nada.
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

    /// Um serviço que caiu deixa o nome do canal para trás.
    #[test]
    fn nome_que_sobrou_nao_impede_o_serviço_de_voltar() {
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
