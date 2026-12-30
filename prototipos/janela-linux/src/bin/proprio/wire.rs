//! A conversa com o gerenciador de janelas, no protocolo do Wayland: mensagens curtas por um soquete, sem biblioteca no meio.

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

pub const DISPLAY: u32 = 1;

pub enum Arg<'a> {
    U(u32),
    I(i32),
    S(&'a str),
    Fd(RawFd),
}

/// Uma mensagem que chegou: de qual objeto, qual delas e o que veio junto.
pub struct Event {
    pub object: u32,
    pub code: u16,
    body: Vec<u8>,
    at: usize,
}

impl Event {
    /// O que falta na mensagem vale zero, para uma resposta estranha não derrubar a janela.
    pub fn u(&mut self) -> u32 {
        let raw = self.body.get(self.at..self.at + 4);
        self.at += 4;
        raw.map_or(0, |raw| u32::from_ne_bytes(raw.try_into().unwrap()))
    }

    pub fn i(&mut self) -> i32 {
        self.u() as i32
    }

    /// As posições do mouse vêm em 256 avos.
    pub fn fixed(&mut self) -> f32 {
        self.i() as f32 / 256.0
    }

    pub fn bytes(&mut self) -> Vec<u8> {
        let len = self.u() as usize;
        let raw = self.body.get(self.at..self.at.saturating_add(len));
        let raw = raw.unwrap_or_default().to_vec();
        self.at = self.at.saturating_add(len.next_multiple_of(4));
        raw
    }

    pub fn text(&mut self) -> String {
        let mut raw = self.bytes();
        raw.pop();
        String::from_utf8_lossy(&raw).into_owned()
    }
}

/// Tira do começo de `raw` as mensagens que já chegaram inteiras.
pub fn split(raw: &mut Vec<u8>) -> Vec<Event> {
    let (mut out, mut at) = (Vec::new(), 0);
    while let Some(head) = raw.get(at..at + 8) {
        let word = |at: usize| u32::from_ne_bytes(head[at..at + 4].try_into().unwrap());
        let len = (word(4) >> 16) as usize;
        let Some(body) = raw.get(at + 8..at + len.max(8)) else {
            break;
        };
        out.push(Event {
            object: word(0),
            code: word(4) as u16,
            body: body.to_vec(),
            at: 0,
        });
        at += len.max(8);
    }
    raw.drain(..at);
    out
}

pub struct Wire {
    socket: UnixStream,
    out: Vec<u8>,
    out_files: Vec<RawFd>,
    input: Vec<u8>,
    pub files: VecDeque<OwnedFd>,
    last: u32,
    free: Vec<u32>,
}

impl Wire {
    pub fn open() -> io::Result<Self> {
        let name = std::env::var_os("WAYLAND_DISPLAY").unwrap_or("wayland-0".into());
        let folder = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
        let socket = UnixStream::connect(PathBuf::from(folder).join(name))?;
        Ok(Self {
            socket,
            out: Vec::new(),
            out_files: Vec::new(),
            input: Vec::new(),
            files: VecDeque::new(),
            last: DISPLAY,
            free: Vec::new(),
        })
    }

    pub fn fd(&self) -> RawFd {
        self.socket.as_raw_fd()
    }

    /// Um número para um objeto novo. O protocolo só aceita o seguinte ou um que ele já devolveu.
    pub fn new_id(&mut self) -> u32 {
        self.free.pop().unwrap_or_else(|| {
            self.last += 1;
            self.last
        })
    }

    pub fn give_back(&mut self, id: u32) {
        self.free.push(id);
    }

    pub fn send(&mut self, object: u32, code: u16, args: &[Arg]) {
        let start = self.out.len();
        self.out.extend(object.to_ne_bytes());
        self.out.extend([0; 4]);
        for arg in args {
            match arg {
                Arg::U(value) => self.out.extend(value.to_ne_bytes()),
                Arg::I(value) => self.out.extend(value.to_ne_bytes()),
                Arg::S(text) => {
                    self.out.extend((text.len() as u32 + 1).to_ne_bytes());
                    self.out.extend(text.as_bytes());
                    let end = (text.len() + 1).next_multiple_of(4) - text.len();
                    self.out.extend(&[0; 4][..end]);
                }
                Arg::Fd(file) => self.out_files.push(*file),
            }
        }
        let head = ((self.out.len() - start) as u32) << 16 | u32::from(code);
        self.out[start + 4..start + 8].copy_from_slice(&head.to_ne_bytes());
    }

    /// Pede um objeto novo com `code`, que recebe o número dele antes do resto.
    pub fn make(&mut self, object: u32, code: u16, rest: &[Arg]) -> u32 {
        let id = self.new_id();
        let mut args = vec![Arg::U(id)];
        args.extend(rest.iter().map(|arg| match arg {
            Arg::U(value) => Arg::U(*value),
            Arg::I(value) => Arg::I(*value),
            Arg::S(text) => Arg::S(text),
            Arg::Fd(file) => Arg::Fd(*file),
        }));
        self.send(object, code, &args);
        id
    }

    pub fn flush(&mut self) -> io::Result<()> {
        while !self.out.is_empty() {
            let mut part = libc::iovec {
                iov_base: self.out.as_mut_ptr().cast(),
                iov_len: self.out.len(),
            };
            let mut space = [0u64; 32];
            // SAFETY: a estrutura só tem números e ponteiros, e zero serve para todos.
            let mut head: libc::msghdr = unsafe { std::mem::zeroed() };
            (head.msg_iov, head.msg_iovlen) = (&mut part, 1);
            let files = self.out_files.len().min(16);
            if files > 0 {
                let len = (files * 4) as u32;
                head.msg_control = space.as_mut_ptr().cast();
                // SAFETY: o espaço comporta 16 arquivos com folga, e o cabeçalho fica dentro dele.
                unsafe {
                    head.msg_controllen = libc::CMSG_SPACE(len) as usize;
                    let note = libc::CMSG_FIRSTHDR(&head);
                    (*note).cmsg_level = libc::SOL_SOCKET;
                    (*note).cmsg_type = libc::SCM_RIGHTS;
                    (*note).cmsg_len = libc::CMSG_LEN(len) as usize;
                    let to = libc::CMSG_DATA(note).cast::<RawFd>();
                    std::ptr::copy_nonoverlapping(self.out_files.as_ptr(), to, files);
                }
            }
            // SAFETY: tudo o que a estrutura aponta continua vivo até a chamada voltar.
            let sent = unsafe { libc::sendmsg(self.fd(), &head, libc::MSG_NOSIGNAL) };
            if sent < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            self.out.drain(..sent as usize);
            self.out_files.drain(..files);
        }
        Ok(())
    }

    /// Espera chegar alguma coisa e devolve as mensagens inteiras.
    pub fn read(&mut self) -> io::Result<Vec<Event>> {
        let mut bytes = [0u8; 4096];
        let mut space = [0u64; 32];
        let mut part = libc::iovec {
            iov_base: bytes.as_mut_ptr().cast(),
            iov_len: bytes.len(),
        };
        // SAFETY: a estrutura só tem números e ponteiros, e zero serve para todos.
        let mut head: libc::msghdr = unsafe { std::mem::zeroed() };
        (head.msg_iov, head.msg_iovlen) = (&mut part, 1);
        head.msg_control = space.as_mut_ptr().cast();
        head.msg_controllen = size_of_val(&space);
        // SAFETY: os dois espaços têm os tamanhos informados.
        let got = unsafe { libc::recvmsg(self.fd(), &mut head, libc::MSG_CMSG_CLOEXEC) };
        match got {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            ..0 => {
                let error = io::Error::last_os_error();
                let is_nothing = error.kind() == io::ErrorKind::Interrupted;
                return if is_nothing {
                    Ok(Vec::new())
                } else {
                    Err(error)
                };
            }
            _ => self.input.extend(&bytes[..got as usize]),
        }
        // SAFETY: os cabeçalhos são percorridos como o sistema os deixou, e cada arquivo recebido passa a ser só nosso.
        unsafe {
            let mut note = libc::CMSG_FIRSTHDR(&head);
            while !note.is_null() {
                if (*note).cmsg_type == libc::SCM_RIGHTS {
                    let len = (*note).cmsg_len - libc::CMSG_LEN(0) as usize;
                    let from = libc::CMSG_DATA(note).cast::<RawFd>();
                    for at in 0..len / 4 {
                        let file = from.add(at).read_unaligned();
                        self.files.push_back(OwnedFd::from_raw_fd(file));
                    }
                }
                note = libc::CMSG_NXTHDR(&head, note);
            }
        }
        Ok(split(&mut self.input))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Wire, UnixStream) {
        let (socket, other) = UnixStream::pair().unwrap();
        let wire = Wire {
            socket,
            out: Vec::new(),
            out_files: Vec::new(),
            input: Vec::new(),
            files: VecDeque::new(),
            last: DISPLAY,
            free: Vec::new(),
        };
        (wire, other)
    }

    #[test]
    fn mensagem_vai_e_volta_com_o_arquivo() {
        let (mut from, socket) = pair();
        let (mut to, _) = pair();
        to.socket = socket;
        let file = std::fs::File::open("/dev/null").unwrap();
        for text in ["", "abc", "abcd", "violão"] {
            let args = [
                Arg::U(7),
                Arg::S(text),
                Arg::Fd(file.as_raw_fd()),
                Arg::I(-3),
            ];
            from.send(9, 4, &args);
            from.flush().unwrap();
            let mut events = to.read().unwrap();
            assert_eq!(events.len(), 1);
            let event = &mut events[0];
            assert_eq!((event.object, event.code, event.u()), (9, 4, 7));
            assert_eq!((event.text().as_str(), event.i()), (text, -3));
            assert!(to.files.pop_front().is_some());
        }
    }

    #[test]
    fn mensagem_pela_metade_espera_o_resto() {
        let (mut wire, _other) = pair();
        wire.send(3, 1, &[Arg::S("resposta")]);
        wire.send(5, 2, &[]);
        let whole = wire.out.clone();
        for cut in 0..whole.len() {
            let mut raw = whole[..cut].to_vec();
            let mut seen = split(&mut raw).len();
            raw.extend(&whole[cut..]);
            seen += split(&mut raw).len();
            assert_eq!((seen, raw.len()), (2, 0), "{cut}");
        }
    }

    #[test]
    fn mensagem_menor_que_o_prometido_nao_derruba() {
        let mut raw = Vec::new();
        for word in [2u32, 12 << 16, 900] {
            raw.extend(word.to_ne_bytes());
        }
        let mut event = split(&mut raw).remove(0);
        assert_eq!(event.bytes(), Vec::<u8>::new());
        assert_eq!(event.u(), 0);
    }

    #[test]
    fn numero_devolvido_e_usado_de_novo() {
        let (mut wire, _other) = pair();
        assert_eq!((wire.new_id(), wire.new_id()), (2, 3));
        wire.give_back(2);
        assert_eq!((wire.new_id(), wire.new_id()), (2, 4));
    }
}
