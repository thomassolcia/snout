//! Abrir outro processo do próprio Snout e conversar com ele, no Linux.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// O que um processo que lê os arquivos dos outros pode ocupar, contando os programas que ele chamar. É o mesmo do Windows.
const MEMORY: u64 = 1 << 30;

pub struct Process(Child);

/// Um processo com quem se conversa: o que se escreve em `to` ele lê na entrada, e o que ele escreve na saída chega em `from`.
pub struct Talk {
    pub process: Process,
    pub to: File,
    pub from: File,
}

/// O bastante para encerrar um processo de outra thread, enquanto o dono dele não o solta.
pub type Grip = libc::pid_t;

/// Encerra o processo sem esperar por ele.
///
/// # Safety
///
/// O dono ainda não pode ter soltado o processo, senão o número já pode ser de outro.
pub unsafe fn cut(grip: Grip) {
    // SAFETY: quem chamou garante que o número ainda é dele.
    unsafe { libc::kill(grip, libc::SIGKILL) };
}

/// Este mesmo programa, para abrir outro dele. Pelo caminho não serve: depois de uma atualização, o que há lá já é outro.
pub fn own() -> io::Result<PathBuf> {
    Ok("/proc/self/exe".into())
}

/// Onde está o programa. Depois de uma atualização, o sistema diz que o arquivo de quem já estava aberto foi apagado, e o novo está no mesmo lugar.
pub fn myself() -> Option<PathBuf> {
    living(std::env::current_exe().ok()?)
}

fn living(path: PathBuf) -> Option<PathBuf> {
    if path.exists() {
        return Some(path);
    }
    let name = path.as_os_str().as_bytes().strip_suffix(b" (deleted)")?;
    let path = PathBuf::from(OsStr::from_bytes(name));
    path.exists().then_some(path)
}

impl Process {
    /// Abre o programa para conversar com ele. O que o prende quem faz é ele mesmo, em [`become_hand`].
    pub fn talk(program: &Path, argument: &str, _is_caged: bool) -> io::Result<Talk> {
        let mut child = Command::new(program)
            .arg0("snout")
            .arg(argument)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let to = child.stdin.take().map(OwnedFd::from);
        let from = child.stdout.take().map(OwnedFd::from);
        let process = Self(child);
        let (to, from) = to.zip(from).ok_or(io::ErrorKind::BrokenPipe)?;
        Ok(Talk {
            process,
            to: to.into(),
            from: from.into(),
        })
    }

    pub fn grip(&self) -> Grip {
        self.0.id() as Grip
    }

    /// Encerra sem esperar por ele.
    pub fn end(&self) {
        // SAFETY: ele é nosso, e só é solto quando esta estrutura acaba.
        unsafe { cut(self.grip()) };
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Sem esperar por ele, o sistema guardaria o número com que ele terminou até o Snout fechar.
        _ = self.0.kill();
        _ = self.0.wait();
    }
}

/// A entrada ou a saída deste processo como um arquivo, que pode ir de uma thread para outra.
pub fn standard(stream: impl AsFd) -> io::Result<File> {
    Ok(stream.as_fd().try_clone_to_owned()?.into())
}

/// Este processo é o que lê os arquivos: ele cede a vez a todos os outros e termina com quem o abriu.
pub fn become_sieve() {
    // SAFETY: as chamadas só mudam este processo, e o nome termina em zero.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
        // Quem foi aberto por `/proc/self/exe` apareceria como `exe` na lista de processos do computador.
        libc::prctl(libc::PR_SET_NAME, c"snout-leitor".as_ptr());
    }
}

/// Este processo é um ajudante: um arquivo feito para encher a memória derruba só a ele, e nada do que ele abriu fica para trás.
pub fn become_hand() {
    become_sieve();
    for (what, most) in [(libc::RLIMIT_AS, MEMORY), (libc::RLIMIT_CORE, 0)] {
        let limit = libc::rlimit {
            rlim_cur: most,
            rlim_max: most,
        };
        // SAFETY: a estrutura vive durante a chamada, que só muda este processo.
        unsafe { libc::setrlimit(what, &limit) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn conversa_vai_e_volta() {
        // O programa recebe um argumento só, então quem responde é o `cat` lendo a entrada dele.
        let mut talk = Process::talk(Path::new("/usr/bin/cat"), "-", true).unwrap();
        talk.to.write_all("ação\0dois".as_bytes()).unwrap();
        drop(talk.to);
        let mut out = String::new();
        talk.from.read_to_string(&mut out).unwrap();
        assert_eq!(out, "ação\0dois");
        assert!(Process::talk(Path::new("/não existe"), "", true).is_err());
    }

    #[test]
    fn programa_atualizado_continua_no_mesmo_lugar() {
        let folder = std::env::temp_dir().join(format!("snout-lugar-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("snout");
        let old = folder.join("snout (deleted)");
        assert_eq!(living(old.clone()), None);
        std::fs::write(&path, "").unwrap();
        assert_eq!(living(path.clone()), Some(path.clone()));
        assert_eq!(living(old), Some(path));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Um processo que ninguém mais quer não pode continuar aberto, nem ficar na lista do sistema depois de terminar.
    #[test]
    fn processo_solto_termina_e_some() {
        let mut talk = Process::talk(Path::new("/usr/bin/sleep"), "600", true).unwrap();
        let place = PathBuf::from(format!("/proc/{}", talk.process.grip()));
        assert!(place.exists());
        talk.process.end();
        assert_eq!(talk.from.read(&mut [0; 1]).unwrap(), 0);
        drop(talk.process);
        assert!(!place.exists());
    }
}
