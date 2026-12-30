//! A conta de quem está do outro lado do canal, e o que ela pode abrir.
//!
//! O serviço é do administrador e lê tudo. Quem decide o que uma conta vê não é ele, é o sistema: uma thread passa a agir com a conta e os grupos dela, tenta cada pasta e acaba. Assim valem também os grupos e as permissões dadas a uma pessoa só, sem o serviço precisar entender nenhuma regra.

use super::files::open;
use crate::server::{Gate, Sight};
use std::collections::HashMap;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;

// Nos sistemas de 32 bits, as chamadas daqui com o mesmo nome só levam números de conta de 16.
const _: () = assert!(usize::BITS == 64);

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub user: u32,
    group: u32,
    groups: Vec<u32>,
}

/// Lê uma resposta do sistema sobre um soquete. Devolve quantos bytes ela tem.
fn ask<T>(stream: &UnixStream, what: i32, out: &mut [T]) -> io::Result<usize> {
    let mut len = size_of_val(out) as u32;
    // SAFETY: o sistema escreve no máximo o tamanho informado, que é o de `out`, e quem chama só pede números.
    let ok = unsafe {
        let to = out.as_mut_ptr().cast();
        libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, what, to, &mut len)
    };
    match ok {
        0 => Ok(len as usize),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Os outros grupos da conta. Quantos são só se sabe perguntando.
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
    /// A conta que abriu a outra ponta. Quem diz é o sistema, e não ela.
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

    /// Faz esta thread, e só ela, olhar os arquivos como esta conta. As funções da biblioteca do C trocariam a conta do processo inteiro, e por isso as chamadas vão direto ao sistema.
    fn wear(&self) -> io::Result<()> {
        // SAFETY: a lista vive durante a chamada, e o tamanho informado é o dela. As outras só levam números.
        unsafe {
            let (count, list) = (self.groups.len(), self.groups.as_ptr());
            if libc::syscall(libc::SYS_setgroups, count, list) != 0 {
                return Err(io::Error::last_os_error());
            }
            libc::syscall(libc::SYS_setfsgid, self.group);
            libc::syscall(libc::SYS_setfsuid, self.user);
            // Elas não dizem se deu certo. Com um número que não existe nada muda, e a resposta é o que vale agora.
            let group = libc::syscall(libc::SYS_setfsgid, u32::MAX);
            let user = libc::syscall(libc::SYS_setfsuid, u32::MAX);
            if (group as u32, user as u32) != (self.group, self.user) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        Ok(())
    }

    /// De cada uma destas pastas, se esta conta pode ver o que há nela. O que não der para saber conta como não.
    pub fn can_open(&self, folders: &[Vec<u8>]) -> Vec<bool> {
        // SAFETY: a chamada não recebe nada.
        let own = unsafe { libc::geteuid() };
        if self.user == own {
            return folders.iter().map(|folder| is_open(folder)).collect();
        }
        let look = || folders.iter().map(|folder| is_open(folder)).collect();
        self.act(look)
            .unwrap_or_else(|_| vec![false; folders.len()])
    }

    /// Faz uma coisa como esta conta, numa thread que acaba logo depois e nunca volta a ser de quem era.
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

/// Se este processo consegue olhar os arquivos como outra conta. Sem isso, o que não é aberto a todos só aparece para o administrador.
pub fn can_be_others() -> io::Result<()> {
    let nobody = Account {
        user: 65_534,
        group: 65_534,
        groups: Vec::new(),
    };
    nobody.act(|| ())
}

/// Se quem esta thread é agora pode entrar nesta pasta e ler o que há nela.
fn is_open(path: &[u8]) -> bool {
    let can = |folder: OwnedFd| {
        let (mode, flags) = (
            libc::R_OK | libc::X_OK,
            libc::AT_EACCESS | libc::AT_EMPTY_PATH,
        );
        // SAFETY: o nome termina em zero, e o resto são números.
        let ok = unsafe {
            let call = libc::SYS_faccessat2;
            libc::syscall(call, folder.as_raw_fd(), c"".as_ptr(), mode, flags)
        };
        ok == 0
    };
    open(path, libc::O_PATH | libc::O_DIRECTORY).is_ok_and(can)
}

/// Se quem esta thread é agora chega até esta pasta abrindo uma por uma as que vêm antes dela, como faz quem procura.
fn is_reached(path: &[u8], known: &mut HashMap<Vec<u8>, bool>) -> bool {
    let ends = path.iter().enumerate().filter(|(_, b)| **b == b'/');
    let above = ends.map(|(at, _)| &path[..at.max(1)]);
    above.chain([path]).all(|folder| {
        *known
            .entry(folder.to_vec())
            .or_insert_with(|| is_open(folder))
    })
}

/// Quem diz, uma pasta de cada vez, o que esta conta pode ver. As perguntas vão todas para a mesma thread, que é a única a agir como ela e acaba quando ninguém mais tem o que perguntar.
pub fn sight(account: Account) -> Sight {
    let (ask, asked) = mpsc::channel::<Vec<u8>>();
    let (tell, told) = mpsc::channel();
    // SAFETY: a chamada não recebe nada.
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
    // Sem ela ninguém responde, e a resposta é não.
    _ = thread.spawn(look);
    Box::new(move |folder| {
        let is_sent = ask.send(folder.as_bytes().to_vec()).is_ok();
        is_sent && told.recv() == Ok(true)
    })
}

/// O que as buscas de quem está nesta ponta não podem mostrar. O administrador vê tudo.
pub fn gate(stream: &UnixStream) -> Option<Gate> {
    match Account::of(stream) {
        Ok(account) if account.user == 0 => None,
        Ok(account) => Some(Box::new(move |folders| account.can_open(folders))),
        // Sem saber quem é, ninguém além de todos pode ver.
        Err(_) => Some(Box::new(|folders| vec![false; folders.len()])),
    }
}
