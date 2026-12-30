//! O que atender o navegador precisa do Linux: o arquivo da escolha, a senha e a trava que diz quem está atendendo.
//!
//! Só um processo atende por pessoa, e quem sabe qual é ele é o sistema: ele segura a trava de um arquivo vazio, que é solta quando o processo acaba, seja como for. Assim ninguém precisa ficar ouvindo ordens, e um número antigo nunca passa pelo de quem está no ar.

use super::ARGUMENT;
use super::stretch;
use crate::linux::start;
use crate::protocol::PIPE;
use crate::{lists, process, shelf};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;

const NAME: &str = "Web";
const LOCK: &str = "snout-web.lock";
/// O nome do arquivo que faz o ambiente atender quando a pessoa entra.
const START: &str = "io.github.thomassolcia.Snout.Web";
/// O número com que o processo termina quando o motivo não é um erro do sistema.
const UNKNOWN: i32 = 255;

/// Onde ficam as preferências desta pessoa.
pub fn key() -> String {
    shelf::home()
}

/// Por onde se fala com o serviço. Uma versão de teste conversa com um só dela.
pub fn pipe() -> String {
    std::env::var("SNOUT_CANAL").unwrap_or_else(|_| PIPE.to_owned())
}

/// O programa que passa a atender.
pub fn program() -> io::Result<PathBuf> {
    process::myself().ok_or(io::ErrorKind::NotFound.into())
}

/// O nome deste computador na rede.
pub fn name() -> Option<String> {
    let mut raw = [0u8; 256];
    // SAFETY: o tamanho informado deixa o último byte de fora, e por isso sempre há um zero no fim.
    let ok = unsafe { libc::gethostname(raw.as_mut_ptr().cast(), raw.len() - 1) };
    let end = raw.iter().position(|byte| *byte == 0)?;
    let name = str::from_utf8(&raw[..end]).ok()?;
    (ok == 0 && !name.is_empty()).then(|| name.to_owned())
}

/// O que foi guardado, se houver. É o mesmo que o Windows põe no registro, escrito em letras.
pub fn read(key: &str) -> Option<Vec<u8>> {
    let lines = lists::load(key, NAME).ok()?;
    let text = lines.first()?.as_bytes();
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let pairs = text.as_chunks::<2>();
    let bytes = pairs.0.iter();
    let bytes = bytes.map(|[high, low]| Some((digit(*high)? * 16 + digit(*low)?) as u8));
    bytes.collect::<Option<_>>().filter(|_| pairs.1.is_empty())
}

/// Guarda ou, sem nada, apaga.
pub fn write(key: &str, raw: Option<&[u8]>) -> io::Result<()> {
    let line = |raw: &[u8]| raw.iter().map(|byte| format!("{byte:02x}")).collect();
    lists::save(key, NAME, raw.map(line).as_slice())
}

/// Faz o ambiente começar a atender quando a pessoa entrar, ou deixar de fazer isso.
pub fn save_start(program: Option<&Path>) -> io::Result<()> {
    let program = program.map(|program| program.to_string_lossy());
    start::save(START, program.as_deref(), ARGUMENT)
}

pub fn listen(place: Ipv4Addr, port: u16) -> io::Result<TcpListener> {
    TcpListener::bind((place, port))
}

/// A trava fica na pasta que o sistema dá a cada pessoa enquanto ela usa o computador, e que as outras contas não abrem. Sem uma, serve a das preferências.
fn place() -> PathBuf {
    let given = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    // SAFETY: a chamada não recebe nada.
    let usual = format!("/run/user/{}", unsafe { libc::getuid() });
    let mut all = given.into_iter().chain([usual.into()]);
    let folder = all.find(|folder| folder.is_dir());
    folder.unwrap_or_else(|| shelf::home().into()).join(LOCK)
}

/// Pede a trava ou pergunta por ela. O sistema devolve quem a tem.
fn lock(file: &File, what: libc::c_int) -> io::Result<libc::flock> {
    // SAFETY: a estrutura só tem números, e zero neles quer dizer o arquivo inteiro.
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = libc::F_WRLCK as _;
    // SAFETY: o arquivo está aberto, e a estrutura vive durante a chamada.
    match unsafe { libc::fcntl(file.as_raw_fd(), what, &mut lock) } {
        -1 => Err(io::Error::last_os_error()),
        _ => Ok(lock),
    }
}

/// O processo que está atendendo.
fn holder() -> Option<libc::pid_t> {
    let file = File::open(place()).ok()?;
    let lock = lock(&file, libc::F_GETLK).ok()?;
    (lock.l_type != libc::F_UNLCK as libc::c_short).then_some(lock.l_pid)
}

/// Se há alguém atendendo.
pub fn is_up() -> bool {
    holder().is_some()
}

/// Encerra quem está atendendo e espera ele acabar, para a porta já estar livre.
pub fn stop() {
    const PATIENCE: i32 = 2000;
    // O número de quem está fora do nosso alcance, como noutra máquina que divide a mesma pasta, não é positivo.
    let Some(pid) = holder().filter(|pid| *pid > 0) else {
        return;
    };
    // SAFETY: a chamada só leva números, e o que ela abre ganha um dono só.
    let handle = unsafe {
        match libc::syscall(libc::SYS_pidfd_open, pid, 0) {
            -1 => return,
            handle => OwnedFd::from_raw_fd(handle as i32),
        }
    };
    // Se ele ainda tem a trava, foi ele mesmo que abrimos, e não outro que herdou o número.
    if holder() != Some(pid) {
        return;
    }
    let handle = handle.as_raw_fd();
    let mut wait = libc::pollfd {
        fd: handle,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: o processo está aberto, o endereço nulo quer dizer um sinal comum, e a estrutura vive durante a espera.
    unsafe {
        let none = std::ptr::null::<libc::siginfo_t>();
        libc::syscall(libc::SYS_pidfd_send_signal, handle, libc::SIGTERM, none, 0);
        libc::poll(&mut wait, 1, PATIENCE);
    }
}

/// O número com que o processo que atende termina, para quem o abriu saber por que não deu. Os erros do sistema cabem nele.
pub fn code(error: &io::Error) -> i32 {
    error.raw_os_error().unwrap_or(UNKNOWN)
}

fn reason(status: io::Result<ExitStatus>) -> io::Error {
    let code = status.ok().and_then(|status| status.code());
    match code.filter(|code| ![0, UNKNOWN].contains(code)) {
        Some(code) => io::Error::from_raw_os_error(code),
        None => io::ErrorKind::Other.into(),
    }
}

/// Abre o processo que atende. O que volta diz por que ele terminou, se terminou.
pub fn launch(program: &Path) -> io::Result<impl FnMut() -> Option<io::Error>> {
    let mut command = Command::new(program);
    command.arg(ARGUMENT).process_group(0).stdin(Stdio::null());
    command.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.env_remove("XDG_ACTIVATION_TOKEN").spawn()?;
    let (tell, told) = mpsc::channel();
    // Alguém precisa esperar por ele enquanto a janela estiver aberta, senão o processo morto fica na lista do sistema.
    let wait = move || _ = tell.send(child.wait());
    std::thread::Builder::new()
        .stack_size(64 << 10)
        .spawn(wait)?;
    Ok(move || told.try_recv().ok().map(reason))
}

/// Avisa que a porta é nossa, com a trava, e atende até alguém encerrar o processo.
pub fn stay(serve: impl FnOnce()) -> io::Result<()> {
    crate::memory::share_one_heap();
    let place = place();
    if let Some(folder) = place.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false).mode(0o600);
    let file = options.open(place)?;
    lock(&file, libc::F_SETLK)?;
    // Na pasta de onde foi aberto ele não deixaria ejetar o pendrive em que ela estivesse.
    std::env::set_current_dir("/")?;
    crate::memory::give_back();
    serve();
    Ok(())
}

pub fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut out = [0; N];
    // SAFETY: o destino tem o tamanho informado.
    let len = unsafe { libc::getrandom(out.as_mut_ptr().cast(), N, 0) };
    if usize::try_from(len) != Ok(N) {
        return Err(io::Error::last_os_error());
    }
    Ok(out)
}

/// A conta demorada da senha, o PBKDF2 com o SHA-256.
pub fn stretch(password: &str, salt: &[u8], rounds: u32) -> io::Result<[u8; 32]> {
    Ok(stretch::stretch(password.as_bytes(), salt, rounds))
}

/// Como as tabelas de conexões do sistema escrevem um endereço: os números da memória, de quatro em quatro bytes.
fn written(address: &[u8], port: u16) -> String {
    let words = address.as_chunks::<4>().0.iter();
    let words = words.map(|word| format!("{:08X}", u32::from_ne_bytes(*word)));
    format!("{}:{port:04X}", words.collect::<String>())
}

/// A conta dona da ponta `from` de uma conexão com `to`, numa dessas tabelas.
fn owner(table: impl BufRead, from: &str, to: &str) -> Option<u32> {
    table.lines().map_while(Result::ok).find_map(|line| {
        let mut words = line.split_whitespace().skip(1);
        if (words.next()?, words.next()?) != (from, to) {
            return None;
        }
        words.nth(4)?.parse().ok()
    })
}

/// Se quem pediu é outra conta deste computador, ou se não deu para saber.
///
/// O serviço mostra a cada conta só o que ela pode abrir, e quem pergunta a ele aqui é esta pessoa. Responder a outra seria mostrar a ela as pastas fechadas desta. Nem o administrador passa: um programa dele pode estar só repassando o pedido de alguém.
pub fn is_stranger(stream: &TcpStream) -> bool {
    // A tabela pode mudar enquanto é lida, e uma linha se perder no meio.
    const TRIES: usize = 3;
    let (Ok(SocketAddr::V4(from)), Ok(SocketAddr::V4(to))) =
        (stream.peer_addr(), stream.local_addr())
    else {
        return true;
    };
    let ends = [from, to];
    // Um programa que fala os dois protocolos aparece na segunda, com o endereço antigo escrito dentro de um novo.
    let old = ends.map(|end| written(&end.ip().octets(), end.port()));
    let new = ends.map(|end| written(&end.ip().to_ipv6_mapped().octets(), end.port()));
    let tables = [("/proc/net/tcp", old), ("/proc/net/tcp6", new)];
    let look = |(table, [from, to]): &(&str, [String; 2])| {
        owner(BufReader::new(File::open(table).ok()?), from, to)
    };
    let found = (0..TRIES).find_map(|_| tables.iter().find_map(look));
    // SAFETY: a chamada não recebe nada.
    found != Some(unsafe { libc::getuid() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    #[test]
    fn escolha_estragada_nao_e_lida() {
        let key = TestKey::new("web-linux");
        write(&key.0, Some(&[1, 0xAB, 0])).unwrap();
        assert_eq!(read(&key.0), Some(vec![1, 0xAB, 0]));
        assert_eq!(lists::load(&key.0, NAME).unwrap(), ["01ab00"]);
        for text in ["01a", "01zz", "+1", "ção", "01 ab"] {
            lists::save(&key.0, NAME, &[text.to_owned()]).unwrap();
            assert_eq!(read(&key.0), None, "{text}");
        }
        write(&key.0, None).unwrap();
        assert_eq!(read(&key.0), None);
    }

    #[test]
    fn nome_do_computador_vem_do_sistema() {
        let known = fs::read_to_string("/proc/sys/kernel/hostname").unwrap();
        assert_eq!(name().as_deref(), Some(known.trim()));
    }

    #[test]
    fn numeros_sorteados_nao_se_repetem() {
        assert_ne!(random::<32>().unwrap(), random::<32>().unwrap());
    }

    #[test]
    fn porta_de_outro_programa_e_dita() {
        for (theirs, ours) in [
            (Ipv4Addr::LOCALHOST, Ipv4Addr::UNSPECIFIED),
            (Ipv4Addr::UNSPECIFIED, Ipv4Addr::LOCALHOST),
        ] {
            let other = TcpListener::bind((theirs, 0)).unwrap();
            let error = listen(ours, other.local_addr().unwrap().port()).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
            assert_eq!(code(&error), libc::EADDRINUSE);
        }
    }

    #[test]
    fn motivo_vai_e_volta_pelo_numero_do_processo() {
        use std::os::unix::process::ExitStatusExt;
        let back = |error: &io::Error| reason(Ok(ExitStatus::from_raw(code(error) << 8)));
        let taken = io::Error::from_raw_os_error(libc::EADDRINUSE);
        assert_eq!(back(&taken).kind(), io::ErrorKind::AddrInUse);
        for error in [
            back(&io::ErrorKind::NotFound.into()),
            reason(Ok(ExitStatus::from_raw(libc::SIGKILL))),
            reason(Ok(ExitStatus::from_raw(0))),
        ] {
            assert_eq!(error.kind(), io::ErrorKind::Other);
        }
    }

    #[test]
    fn dono_da_conexao_sai_da_tabela_do_sistema() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
            \x20  0: 0100007F:2081 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 23456 1 0 100 0 0 10 0\n\
            \x20  1: 0100007F:2081 0100007F:B2C4 01 00000000:00000000 00:00000000 00000000  1000        0 23458 1 0 20 4 0 10 -1\n\
            \x20  2: 0100007F:B2C4 0100007F:2081 01 00000000:00000000 00:00000000 00000000  1001        0 23457 1 0 20 4 0 10 -1\n";
        let find = |from, to| owner(table.as_bytes(), from, to);
        // A nossa ponta também está lá, com o nosso número, e não pode responder pela outra.
        assert_eq!(find("0100007F:B2C4", "0100007F:2081"), Some(1001));
        assert_eq!(find("0100007F:2081", "0100007F:B2C4"), Some(1000));
        assert_eq!(find("0100007F:B2C5", "0100007F:2081"), None);
        assert_eq!(owner(&b"lixo\n0: a"[..], "a", "b"), None);
    }

    #[test]
    fn a_propria_conta_nao_e_estranha() {
        let listener = listen(Ipv4Addr::LOCALHOST, 0).unwrap();
        let port = listener.local_addr().unwrap().port();
        let new = Ipv4Addr::LOCALHOST.to_ipv6_mapped();
        for place in [
            SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            SocketAddr::from((new, port)),
        ] {
            let _client = TcpStream::connect(place).unwrap();
            let (stream, _) = listener.accept().unwrap();
            assert!(!is_stranger(&stream), "{place}");
        }
    }
}
