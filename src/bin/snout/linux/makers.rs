//! Quem faz as miniaturas: os programas que o sistema já tem para isso, os mesmos que o gerenciador de arquivos chama. Cada um diz, num arquivo em `share/thumbnailers`, que tipos conhece e como chamá-lo.
//!
//! Abrir um arquivo qualquer é o que há de mais arriscado numa janela que mostra o disco inteiro: um vídeo baixado e nunca aberto pode ter sido feito para atacar quem o lê. Por isso o programa roda numa caixa do bubblewrap em que só existem os programas do sistema, este arquivo e a pasta da resposta, sem rede. Sem o bubblewrap, nenhum é chamado.

use std::collections::HashMap;
use std::ffi::{CString, OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const BOX: &str = "/usr/bin/bwrap";
/// Um arquivo que demora mais que isto não vale a espera.
const PATIENCE: i32 = 10_000;
/// Uma miniatura não chega perto disto.
const MOST: u64 = 16 << 20;

/// O que há numa pasta do sistema além da `/usr`, e que alguns programas só acham assim.
const ROOTS: [&str; 5] = ["/bin", "/lib", "/lib32", "/lib64", "/sbin"];
const EXTRAS: [&str; 4] = [
    "/etc/ld.so.cache",
    "/etc/alternatives",
    "/etc/fonts",
    "/var/cache/fontconfig",
];

pub struct Makers {
    /// As palavras de cada comando.
    all: Vec<Vec<String>>,
    /// Quem cuida de cada extensão.
    of: HashMap<Vec<u8>, usize>,
    /// O que se diz ao bubblewrap antes do arquivo.
    walls: Vec<OsString>,
}

/// Uma linha do arquivo de quem faz miniaturas.
fn value<'a>(entry: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = entry.lines();
    lines.find_map(|line| {
        line.trim()
            .strip_prefix(name)?
            .trim_start()
            .strip_prefix('=')
    })
}

/// O comando em palavras. As aspas juntam as que têm espaço.
fn words(line: &str) -> Vec<String> {
    let (mut out, mut word, mut is_in, mut has_word) = (Vec::new(), String::new(), false, false);
    for letter in line.chars() {
        match letter {
            '"' => (is_in, has_word) = (!is_in, true),
            ' ' | '\t' if !is_in => {
                if std::mem::take(&mut has_word) {
                    out.push(std::mem::take(&mut word));
                }
            }
            _ => {
                word.push(letter);
                has_word = true;
            }
        }
    }
    if has_word {
        out.push(word);
    }
    out
}

/// Onde está um programa do sistema. Os de fora da `/usr` não existem dentro da caixa.
fn program(name: &str) -> Option<String> {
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

/// Onde os programas deixam o que é de todos, da pasta que mais vale para a que menos vale. A primeira é da pessoa.
pub fn data_folders() -> Vec<PathBuf> {
    let of = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    let own = of("XDG_DATA_HOME").map(PathBuf::from);
    let own = own.or_else(|| Some(std::env::home_dir()?.join(".local/share")));
    let shared = of("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    own.into_iter()
        .chain(shared.split(':').map(PathBuf::from))
        .collect()
}

impl Makers {
    /// Procura os que há no sistema.
    pub fn find() -> Self {
        let (mut entries, mut globs) = (Vec::new(), String::new());
        for folder in data_folders() {
            let found = fs::read_dir(folder.join("thumbnailers"));
            let mut paths: Vec<PathBuf> = found
                .into_iter()
                .flatten()
                .flatten()
                .map(|f| f.path())
                .collect();
            paths.sort();
            entries.extend(
                paths
                    .iter()
                    .filter_map(|path| fs::read_to_string(path).ok()),
            );
            globs += &fs::read_to_string(folder.join("mime/globs2")).unwrap_or_default();
        }
        if !Path::new(BOX).is_file() {
            entries.clear();
        }
        Self {
            walls: walls(),
            ..Self::read(&entries, &globs, program)
        }
    }

    /// `globs` diz de que tipo é cada extensão, da que mais vale para a que menos vale.
    fn read(entries: &[String], globs: &str, program: impl Fn(&str) -> Option<String>) -> Self {
        let mut all = Vec::new();
        let mut kinds: HashMap<&str, usize> = HashMap::new();
        for entry in entries {
            let line = value(entry, "Exec").map(words).unwrap_or_default();
            let Some((first, rest)) = line.split_first() else {
                continue;
            };
            let Some(first) = program(first) else {
                continue;
            };
            let line: Vec<String> = [first].into_iter().chain(rest.iter().cloned()).collect();
            all.push(line);
            for kind in value(entry, "MimeType").unwrap_or_default().split(';') {
                if !kind.is_empty() {
                    kinds.entry(kind.trim()).or_insert(all.len() - 1);
                }
            }
        }
        let mut of = HashMap::new();
        for line in globs.lines() {
            let mut parts = line.split(':').skip(1);
            let (Some(kind), Some(ending)) = (parts.next(), parts.next()) else {
                continue;
            };
            let ending = ending
                .strip_prefix("*.")
                .filter(|e| !e.contains(['*', '[', '.']));
            if let (Some(maker), Some(ending)) = (kinds.get(kind), ending) {
                let ending = ending.to_ascii_lowercase().into_bytes();
                of.entry(ending).or_insert(*maker);
            }
        }
        Self {
            all,
            of,
            walls: Vec::new(),
        }
    }

    /// Faz uma de até `side` pontos e devolve o arquivo dela.
    pub fn make(&self, path: &[u8], ending: &[u8], side: i32) -> Option<Vec<u8>> {
        let bench = Bench::new()?;
        let line = &self.all[*self.of.get(ending)?];
        // Fora da extensão, o nome de verdade não interessa a quem está na caixa.
        let inside = format!("/tmp/in.{}", String::from_utf8_lossy(ending));
        let mut call = Command::new(BOX);
        call.args(&self.walls)
            .args([
                OsStr::new("--ro-bind"),
                OsStr::from_bytes(path),
                inside.as_ref(),
            ])
            .args([
                OsStr::new("--bind"),
                bench.0.as_os_str(),
                "/tmp/out".as_ref(),
            ])
            .arg("--")
            .args(line.iter().map(|word| filled(word, &inside, side)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let is_done = run(call).unwrap_or(false);
        is_done.then(|| read(&bench.0.join(OUT)).ok()).flatten()
    }
}

const OUT: &str = "thumb.png";

/// A pasta em que o programa escreve a resposta. O que ele deixou nela some junto.
struct Bench(PathBuf);

impl Bench {
    fn new() -> Option<Self> {
        let mask = std::env::temp_dir().join("snout-XXXXXX");
        let mask = CString::new(mask.into_os_string().into_vec()).ok()?;
        let raw = mask.into_raw();
        // SAFETY: o texto termina em zero, a chamada só troca as letras do fim dele, e ele volta para quem o solta.
        let (is_made, name) = unsafe { (!libc::mkdtemp(raw).is_null(), CString::from_raw(raw)) };
        is_made.then(|| Self(OsString::from_vec(name.into_bytes()).into()))
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

fn filled(word: &str, inside: &str, side: i32) -> String {
    let mut out = String::with_capacity(word.len());
    let mut letters = word.chars();
    while let Some(letter) = letters.next() {
        if letter != '%' {
            out.push(letter);
            continue;
        }
        match letters.next() {
            Some('u') => out.push_str(&format!("file://{inside}")),
            Some('i') => out.push_str(inside),
            Some('o') => out.push_str(&format!("/tmp/out/{OUT}")),
            Some('s') => out.push_str(&side.to_string()),
            Some('%') => out.push('%'),
            _ => {}
        }
    }
    out
}

/// A caixa: os programas do sistema só para leitura, uma pasta temporária vazia e mais nada.
fn walls() -> Vec<OsString> {
    let mut out: Vec<OsString> = Vec::new();
    let mut put = |words: &[&OsStr]| out.extend(words.iter().map(|word| (*word).to_owned()));
    let word = OsStr::new;
    for flag in [
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
    ] {
        put(&[word(flag)]);
    }
    put(&[word("--ro-bind"), word("/usr"), word("/usr")]);
    for root in ROOTS {
        match fs::read_link(root) {
            Ok(to) => put(&[word("--symlink"), to.as_os_str(), word(root)]),
            Err(_) => put(&[word("--ro-bind-try"), word(root), word(root)]),
        }
    }
    for extra in EXTRAS {
        put(&[word("--ro-bind-try"), word(extra), word(extra)]);
    }
    put(&["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"].map(word));
    // A lista dos formatos de vídeo, que o GStreamer levaria segundos para refazer a cada arquivo.
    if let Some(home) = std::env::home_dir() {
        let list = home.join(".cache/gstreamer-1.0");
        put(&[
            word("--ro-bind-try"),
            list.as_os_str(),
            word("/tmp/.cache/gstreamer-1.0"),
        ]);
    }
    for (name, value) in [
        ("PATH", "/usr/local/bin:/usr/bin:/bin"),
        ("HOME", "/tmp"),
        ("GIO_USE_VFS", "local"),
    ] {
        put(&["--setenv", name, value].map(word));
    }
    put(&["--chdir", "/"].map(word));
    out
}

/// Chama e espera, até o limite. Diz se deu certo.
fn run(mut call: Command) -> io::Result<bool> {
    let mut child = call.spawn()?;
    let is_over = wait(&child).unwrap_or(false);
    if !is_over {
        // Quem está dentro da caixa cai junto com ela.
        child.kill()?;
    }
    Ok(child.wait()?.success() && is_over)
}

/// Se ele terminou antes de a paciência acabar.
fn wait(child: &Child) -> io::Result<bool> {
    // SAFETY: o processo é filho deste e ainda não foi recolhido, então o número é dele. O descritor é novo e só nosso.
    unsafe {
        let raw = libc::syscall(libc::SYS_pidfd_open, child.id() as libc::pid_t, 0);
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let watch = OwnedFd::from_raw_fd(raw as i32);
        let mut one = libc::pollfd {
            fd: watch.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        Ok(libc::poll(&mut one, 1, PATIENCE) > 0)
    }
}

/// Lê a resposta. Quem a escreveu pode ter sido tomado pelo arquivo que abriu, e por isso um atalho ou um arquivo que nunca acaba não servem.
fn read(path: &Path) -> io::Result<Vec<u8>> {
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)?;
    let about = file.metadata()?;
    if !about.is_file() || about.len() > MOST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut raw = Vec::with_capacity(about.len() as usize);
    file.take(MOST).read_to_end(&mut raw)?;
    Ok(raw)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const GLOBS: &str = "# comentário\n50:image/jpeg:*.jpg\n50:image/jpeg:*.jpeg\n50:video/mp2t:*.ts\n50:text/x-c:*.C:cs\n50:application/pdf:*.pdf\n50:image/png:*.png\n50:text/plain:readme*\n";

    fn entry(exec: &str, kinds: &str) -> String {
        format!("[Thumbnailer Entry]\nTryExec=x\nExec={exec}\nMimeType={kinds}\n")
    }

    #[test]
    fn cada_extensao_vai_para_quem_a_conhece() {
        let entries = [
            entry("fotos -s %s %u %o", "image/jpeg;image/png;"),
            entry("sumido %u %o", "application/pdf;"),
            entry("outro %u %o", "image/png;video/mp2t"),
            "[Thumbnailer Entry]\nMimeType=application/pdf\n".to_owned(),
        ];
        let program = |name: &str| (name != "sumido").then(|| format!("/usr/bin/{name}"));
        let makers = Makers::read(&entries, GLOBS, program);
        let who = |ending: &[u8]| makers.of.get(ending).map(|at| makers.all[*at][0].as_str());
        assert_eq!(who(b"jpg"), Some("/usr/bin/fotos"));
        assert_eq!(who(b"jpeg"), Some("/usr/bin/fotos"));
        // Com dois que servem, vale o primeiro.
        assert_eq!(who(b"png"), Some("/usr/bin/fotos"));
        assert_eq!(who(b"ts"), Some("/usr/bin/outro"));
        assert_eq!(who(b"pdf"), None);
        assert_eq!(who(b"txt"), None);
    }

    #[test]
    fn comando_recebe_o_arquivo_e_o_lugar_da_resposta() {
        let line = words(r#"fazer  --nome="a b" -s %s %u %i %o 100%% %x"#);
        assert_eq!(line[1], "--nome=a b");
        let line: Vec<_> = line
            .iter()
            .map(|word| filled(word, "/tmp/in.jpg", 256))
            .collect();
        let wanted =
            "fazer|--nome=a b|-s|256|file:///tmp/in.jpg|/tmp/in.jpg|/tmp/out/thumb.png|100%|";
        assert_eq!(line.join("|"), wanted);
    }

    #[test]
    fn programa_de_fora_do_sistema_nao_serve() {
        assert_eq!(program("sh").as_deref(), Some("/usr/bin/sh"));
        assert_eq!(program("/usr/bin/sh").as_deref(), Some("/usr/bin/sh"));
        assert_eq!(program("/tmp/sh"), None);
        assert_eq!(program("nao-existe-mesmo"), None);
    }

    /// Quem chama um programa pelo caminho dele, para os testes não dependerem do que está instalado.
    pub fn only(ending: &str, line: &str) -> Makers {
        Makers {
            all: vec![words(line)],
            of: HashMap::from([(ending.as_bytes().to_vec(), 0)]),
            walls: walls(),
        }
    }

    /// Uma pasta vazia só deste teste.
    fn place(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    /// Só com a caixa de verdade dá para saber se ela isola.
    fn has_box() -> bool {
        let can = Command::new(BOX)
            .args(walls())
            .args(["--", "/usr/bin/true"])
            .status();
        let can = can.is_ok_and(|status| status.success());
        if !can {
            eprintln!("sem bubblewrap neste computador, e o teste não disse nada");
        }
        can
    }

    #[test]
    fn dentro_da_caixa_so_ha_o_arquivo_e_o_sistema() {
        if !has_box() {
            return;
        }
        let folder = place("caixa");
        fs::write(folder.join("segredo.txt"), "não é para ver").unwrap();
        let file = folder.join("foto de teste.jpg");
        fs::write(&file, "conteúdo").unwrap();
        // O programa conta o que vê, e tenta mudar o que recebeu.
        let line = r#"/usr/bin/sh -c "{ cat %i; echo; ls /tmp /home; echo mudou > %i; cat /etc/passwd; ls /sys /proc/1/root/home; grep -c : /proc/net/dev; } > %o 2>/dev/null; true""#;
        let raw = only("jpg", line).make(file.as_os_str().as_bytes(), b"jpg", 256);
        let said = String::from_utf8(raw.unwrap()).unwrap();
        assert_eq!(said, "conteúdo\n/tmp:\nin.jpg\nout\n1\n");
        assert_eq!(fs::read_to_string(&file).unwrap(), "conteúdo");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn resposta_que_nao_e_um_arquivo_e_recusada() {
        if !has_box() {
            return;
        }
        let folder = place("resposta");
        let file = folder.join("a.jpg");
        fs::write(&file, "x").unwrap();
        let path = file.as_os_str().as_bytes();
        for line in [
            r#"/usr/bin/sh -c "ln -s /etc/passwd %o""#,
            r#"/usr/bin/sh -c "mkfifo %o""#,
            r#"/usr/bin/sh -c "mkdir -p %o/a""#,
            r#"/usr/bin/sh -c "echo meio > %o; exit 1""#,
            "/usr/bin/true",
            "/usr/bin/nao-existe-mesmo",
        ] {
            assert_eq!(only("jpg", line).make(path, b"jpg", 256), None, "{line}");
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
