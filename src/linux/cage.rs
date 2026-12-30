//! A caixa em que rodam os programas de fora que abrem os arquivos da pessoa.
//!
//! Abrir um arquivo qualquer é o que há de mais arriscado num programa que mexe com o disco inteiro: um vídeo ou um PDF baixado e nunca aberto pode ter sido feito para atacar quem o lê. Por isso quem o lê roda no bubblewrap, onde só existem os programas do sistema e o que for posto lá de propósito, sem rede. Sem o bubblewrap, nenhum é chamado.

use std::ffi::{OsStr, OsString};
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Stdio};

const BOX: &str = "/usr/bin/bwrap";
/// Onde o arquivo aparece para [`read`]. O nome de verdade não interessa a quem está na caixa.
pub const INSIDE: &str = "/tmp/in";

/// O que há numa pasta do sistema além da `/usr`, e que alguns programas só acham assim.
const ROOTS: [&str; 5] = ["/bin", "/lib", "/lib32", "/lib64", "/sbin"];
const EXTRAS: [&str; 4] = [
    "/etc/ld.so.cache",
    "/etc/alternatives",
    "/etc/fonts",
    "/var/cache/fontconfig",
];

/// Se dá para prender alguém neste computador.
pub fn is_here() -> bool {
    Path::new(BOX).is_file()
}

/// Onde está um programa do sistema. Os de fora da `/usr` não existem dentro da caixa.
pub fn program(name: &str) -> Option<String> {
    let is_ours = |path: &str| {
        let is_in = path.starts_with("/usr/") || ROOTS.iter().any(|root| path.starts_with(root));
        is_in && Path::new(path).is_file()
    };
    if name.contains('/') {
        return is_ours(name).then(|| name.to_owned());
    }
    let folders = ["/usr/local/bin", "/usr/bin"].into_iter();
    folders
        .map(|folder| format!("{folder}/{name}"))
        .find(|path| is_ours(path))
}

/// Quem chama põe depois disto o que mais houver na caixa, um `--` e o programa. Aqui há os programas do sistema só para leitura, uma pasta temporária vazia e mais nada.
pub fn new() -> Command {
    let mut call = Command::new(BOX);
    call.args([
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
        "--ro-bind",
        "/usr",
        "/usr",
    ]);
    for root in ROOTS {
        match std::fs::read_link(root) {
            Ok(to) => call.args([OsStr::new("--symlink"), to.as_os_str(), root.as_ref()]),
            Err(_) => call.args(["--ro-bind-try", root, root]),
        };
    }
    for extra in EXTRAS {
        call.args(["--ro-bind-try", extra, extra]);
    }
    call.args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]);
    for (name, value) in [("PATH", "/usr/local/bin:/usr/bin:/bin"), ("HOME", "/tmp")] {
        call.args(["--setenv", name, value]);
    }
    call.args(["--chdir", "/"]);
    call.stdin(Stdio::null()).stderr(Stdio::null());
    call
}

/// Chama um programa com este arquivo em [`INSIDE`] e entrega aos pedaços o que ele escreve. `see` devolve se é para continuar. Quem limita o tempo é quem chamou: o programa cai junto com este processo.
pub fn read(
    name: &str,
    words: &[&str],
    file: &Path,
    mut see: impl FnMut(&[u8]) -> bool,
) -> io::Result<()> {
    let program = program(name).filter(|_| is_here());
    let program = program.ok_or(io::ErrorKind::NotFound)?;
    let mut call = new();
    let place: [OsString; 3] = ["--ro-bind".into(), file.into(), INSIDE.into()];
    call.args(place).args(["--", &program]).args(words);
    let mut child = call.stdout(Stdio::piped()).spawn()?;
    let mut from = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let mut piece = vec![0; 64 << 10];
    loop {
        match from.read(&mut piece) {
            Ok(0) => break,
            Ok(len) if see(&piece[..len]) => {}
            // Já se sabe o que se queria, ou não se vai saber.
            other => {
                _ = child.kill();
                child.wait()?;
                return other.map(drop);
            }
        }
    }
    if child.wait()?.success() {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programa_de_fora_do_sistema_nao_serve() {
        assert_eq!(program("sh").as_deref(), Some("/usr/bin/sh"));
        assert_eq!(program("/usr/bin/sh").as_deref(), Some("/usr/bin/sh"));
        assert_eq!(program("/tmp/sh"), None);
        assert_eq!(program("nao-existe-mesmo"), None);
    }
}
