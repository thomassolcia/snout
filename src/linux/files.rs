//! Os arquivos como o disco os mostra. Nenhum caminho passa por um atalho: no lugar de uma pasta, um atalho levaria a leitura para outro canto do computador.

use super::mounts::Mounts;
use crate::attributes::{KEPT, SHUT};
use crate::build::Data;
use crate::catalog::Fact;
use crate::listing::{Item, Listing};
use crate::slash::BYTE;
use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;

const READ_ONLY: u32 = 0x1;
const HIDDEN: u32 = 0x2;
const LINK: u32 = 0x400;
const _: () = assert!((READ_ONLY | HIDDEN | LINK) & !KEPT == 0);

/// Cabem uns mil nomes de cada vez.
const BUFFER: usize = 32 << 10;

fn check(result: i64) -> io::Result<i64> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

pub fn text(raw: &[u8]) -> io::Result<CString> {
    CString::new(raw).map_err(|_| io::ErrorKind::InvalidInput.into())
}

/// Abre um caminho sem seguir atalho nenhum, nem no fim dele.
pub fn open(path: &[u8], flags: i32) -> io::Result<OwnedFd> {
    let path = text(path)?;
    // SAFETY: zero vale para todos os campos da estrutura.
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (flags | libc::O_CLOEXEC | libc::O_NOFOLLOW) as u64;
    how.resolve = libc::RESOLVE_NO_SYMLINKS;
    // SAFETY: o caminho termina em zero, a estrutura vive durante a chamada e o tamanho é o dela. Se deu certo, o número é de um arquivo que acabou de ser aberto e é só nosso.
    unsafe {
        let (how, size) = (&raw const how, size_of::<libc::open_how>());
        let fd = libc::syscall(libc::SYS_openat2, libc::AT_FDCWD, path.as_ptr(), how, size);
        Ok(OwnedFd::from_raw_fd(check(fd)? as i32))
    }
}

/// Pergunta ao sistema sobre `name` numa pasta aberta. Com o nome vazio, sobre a própria pasta.
fn ask(folder: &OwnedFd, name: &CStr) -> io::Result<libc::statx> {
    let flags = libc::AT_SYMLINK_NOFOLLOW | libc::AT_NO_AUTOMOUNT | libc::AT_EMPTY_PATH;
    let mask = libc::STATX_BASIC_STATS | libc::STATX_BTIME;
    // SAFETY: zero vale para todos os campos, o nome termina em zero e o sistema só preenche a estrutura.
    unsafe {
        let mut out: libc::statx = std::mem::zeroed();
        let ok = libc::statx(folder.as_raw_fd(), name.as_ptr(), flags, mask, &mut out);
        check(ok.into())?;
        Ok(out)
    }
}

/// O número do disco e o do arquivo nele, que juntos são de um arquivo só.
pub fn identity(file: &OwnedFd) -> io::Result<(u32, u32, u64)> {
    let raw = ask(file, c"")?;
    Ok((raw.stx_dev_major, raw.stx_dev_minor, raw.stx_ino))
}

fn seconds(time: &libc::statx_timestamp) -> u32 {
    time.tv_sec.clamp(0, u32::MAX.into()) as u32
}

/// O que o dono, o grupo dele e os outros precisam poder para uma pasta ser aberta a todos: ler o que há nela e passar por ela.
const OPEN: u32 = 0o555;

/// Se uma pasta tem permissões dadas a uma pessoa ou a um grupo só, que podem fechá-la para alguém mesmo que o resto a deixe aberta. Os sistemas de arquivos que não sabem fazer isso respondem que não.
fn has_own_rules(folder: &OwnedFd, name: &[u8]) -> bool {
    // Não há como perguntar isso a partir de uma pasta aberta só para olhar, a não ser por este caminho.
    let name = if name.is_empty() { b"." } else { name };
    let path = [
        format!("/proc/self/fd/{}/", folder.as_raw_fd()).as_bytes(),
        name,
    ]
    .concat();
    let Ok(path) = text(&path) else {
        return true;
    };
    let rules = c"system.posix_acl_access";
    // SAFETY: os dois textos terminam em zero, e sem lugar para a resposta o sistema só diz o tamanho dela.
    let len = unsafe { libc::lgetxattr(path.as_ptr(), rules.as_ptr(), std::ptr::null_mut(), 0) };
    let why = io::Error::last_os_error().raw_os_error();
    len >= 0 || !matches!(why, Some(libc::ENODATA | libc::EOPNOTSUPP))
}

fn is_shut(raw: &libc::statx, folder: &OwnedFd, name: &[u8]) -> bool {
    let mode = u32::from(raw.stx_mode);
    mode & libc::S_IFMT == libc::S_IFDIR && (mode & OPEN != OPEN || has_own_rules(folder, name))
}

fn fact(name: &[u8], raw: &libc::statx, is_shut: bool) -> Fact {
    let mode = u32::from(raw.stx_mode);
    let kind = mode & libc::S_IFMT;
    let mut attributes = 0;
    if name.starts_with(b".") {
        attributes |= HIDDEN;
    }
    if kind == libc::S_IFLNK {
        attributes |= LINK;
    } else if mode & 0o222 == 0 {
        attributes |= READ_ONLY;
    }
    if is_shut {
        attributes |= SHUT;
    }
    // Nem todo sistema de arquivos sabe quando um arquivo foi criado.
    let has_created = raw.stx_mask & libc::STATX_BTIME != 0;
    Fact {
        is_dir: kind == libc::S_IFDIR,
        data: Data {
            size: raw.stx_size,
            modified: seconds(&raw.stx_mtime),
            created: if has_created {
                seconds(&raw.stx_btime)
            } else {
                0
            },
            accessed: seconds(&raw.stx_atime),
            seen: 0,
            attributes,
        },
    }
}

fn last(path: &[u8]) -> &[u8] {
    path.rsplit(|b| *b == BYTE).next().unwrap_or_default()
}

/// Como está um arquivo ou uma pasta já aberta. O nome é o que ela tem na pasta de cima.
fn about(file: &OwnedFd, name: &[u8]) -> io::Result<Fact> {
    let raw = ask(file, c"")?;
    Ok(fact(name, &raw, is_shut(&raw, file, b"")))
}

/// O que há neste caminho. `None` se não há nada, também quando o que era pasta no meio dele virou outra coisa.
pub fn stat(path: &[u8]) -> io::Result<Option<Fact>> {
    let found = open(path, libc::O_PATH).and_then(|file| about(&file, last(path)));
    match found {
        Ok(fact) => Ok(Some(fact)),
        Err(e) => match e.raw_os_error() {
            Some(libc::ENOENT | libc::ENOTDIR | libc::ELOOP) => Ok(None),
            // Um disco que outra pessoa montou só para ela, em que nem o administrador entra.
            Some(libc::EACCES) => Ok(Some(Fact {
                is_dir: open(path, libc::O_PATH | libc::O_DIRECTORY).is_ok(),
                data: Data::default(),
            })),
            _ => Err(e),
        },
    }
}

/// Abre uma pasta para ler o que há nela, e diz como ela está.
fn folder(path: &[u8]) -> io::Result<(OwnedFd, Fact)> {
    let flags = libc::O_RDONLY | libc::O_DIRECTORY;
    let folder = match open(path, flags | libc::O_NOATIME) {
        // Só o dono e o administrador podem ler sem deixar rastro.
        Err(e) if e.raw_os_error() == Some(libc::EPERM) => open(path, flags)?,
        folder => folder?,
    };
    let own = about(&folder, last(path))?;
    Ok((folder, own))
}

/// Lê pastas, uma de cada vez, sempre no mesmo espaço de memória.
pub struct Reader {
    mounts: Arc<Mounts>,
    buffer: Vec<u64>,
}

impl Reader {
    pub fn new(mounts: Arc<Mounts>) -> Self {
        Self {
            mounts,
            buffer: vec![0; BUFFER / 8],
        }
    }

    pub fn mounts(&self) -> &Mounts {
        &self.mounts
    }

    /// Como está uma pasta e o que há nela. A leitura não muda a data de acesso.
    pub fn list(&mut self, path: &[u8]) -> io::Result<(Fact, Listing)> {
        let (folder, own) = folder(path)?;
        let mut out = Listing::default();
        if let Some(steps) = self.mounts.steps(path) {
            for name in steps {
                add(&mut out, &folder, &text(name)?, false);
            }
            return Ok((own, out));
        }
        self.each(&folder, |kind, name| {
            add(&mut out, &folder, name, kind == libc::DT_DIR);
        })?;
        Ok((own, out))
    }

    /// Só os nomes, como estão escritos no disco.
    pub fn names(&mut self, path: &[u8]) -> io::Result<(Fact, HashSet<Vec<u8>>)> {
        let (folder, own) = folder(path)?;
        let mut out = HashSet::new();
        self.each(&folder, |_, name| _ = out.insert(name.to_bytes().to_vec()))?;
        Ok((own, out))
    }

    fn each(&mut self, folder: &OwnedFd, mut see: impl FnMut(u8, &CStr)) -> io::Result<()> {
        loop {
            let (to, size) = (self.buffer.as_mut_ptr(), self.buffer.len() * 8);
            // SAFETY: o sistema escreve no máximo o tamanho do buffer.
            let len = unsafe { libc::syscall(libc::SYS_getdents64, folder.as_raw_fd(), to, size) };
            let len = check(len)? as usize;
            if len == 0 {
                return Ok(());
            }
            // SAFETY: estes bytes acabaram de ser escritos, e qualquer valor serve para um byte.
            let raw = unsafe { std::slice::from_raw_parts(to.cast::<u8>(), len) };
            entries(raw).for_each(|(kind, name)| see(kind, name));
        }
    }
}

/// Os nomes de um pedaço da pasta, e de que tipo cada um é. Antes do nome vêm dois números de oito bytes, o tamanho do registro e o tipo.
fn entries(raw: &[u8]) -> impl Iterator<Item = (u8, &CStr)> {
    let mut rest = raw;
    let all = std::iter::from_fn(move || {
        let len = u16::from_ne_bytes(rest.get(16..18)?.try_into().ok()?);
        let (entry, more) = rest.split_at_checked(len as usize)?;
        rest = more;
        Some((
            entry[18],
            CStr::from_bytes_until_nul(entry.get(19..)?).ok()?,
        ))
    });
    all.filter(|(_, name)| *name != c"." && *name != c"..")
}

fn add(out: &mut Listing, folder: &OwnedFd, name: &CStr, is_dir: bool) {
    let bytes = name.to_bytes();
    let fact = match ask(folder, name) {
        Ok(raw) => fact(bytes, &raw, is_shut(&raw, folder, bytes)),
        // Já saiu, e o aviso disso está a caminho.
        Err(e) if e.raw_os_error() == Some(libc::ENOENT) => return,
        // Está ali, mesmo que não dê para saber mais nada, como um disco que outra pessoa montou só para ela.
        Err(_) => Fact {
            is_dir,
            data: Data::default(),
        },
    };
    out.push(Item {
        parent: 0,
        is_dir: fact.is_dir,
        data: fact.data,
        name: bytes,
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::linux::trail::join;
    use std::fs;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::os::unix::fs::{PermissionsExt, symlink};

    /// Uma pasta de teste que some no fim.
    pub struct Temp(pub Vec<u8>);

    impl Temp {
        pub fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
            _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path.canonicalize().unwrap().into_os_string().into_vec())
        }

        pub fn at(&self, name: &str) -> std::path::PathBuf {
            std::ffi::OsStr::from_bytes(&join(&self.0, name.as_bytes())).into()
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(std::ffi::OsStr::from_bytes(&self.0));
        }
    }

    /// Uma regra que nega tudo à conta 61002, no formato em que o sistema a guarda: a versão e, de cada linha, para quem é, o que pode e o número.
    fn deny(folder: &std::path::Path) {
        let mut rules = 2u32.to_le_bytes().to_vec();
        let none = u32::MAX;
        for (who, can, id) in [
            (1u16, 7u16, none),
            (2, 0, 61_002),
            (4, 5, none),
            (16, 5, none),
            (32, 5, none),
        ] {
            rules.extend(who.to_le_bytes());
            rules.extend(can.to_le_bytes());
            rules.extend(id.to_le_bytes());
        }
        let path = text(folder.as_os_str().as_bytes()).unwrap();
        let name = c"system.posix_acl_access".as_ptr();
        // SAFETY: os textos terminam em zero, e o tamanho informado é o das regras.
        let ok =
            unsafe { libc::setxattr(path.as_ptr(), name, rules.as_ptr().cast(), rules.len(), 0) };
        check(ok.into()).unwrap();
    }

    /// Quem lista a pasta de cima e quem pergunta por ela precisam dizer a mesma coisa, ou o serviço acharia que ela mudou a cada comparação.
    #[test]
    fn pasta_que_nem_todos_abrem_fica_anotada() {
        let temp = Temp::new("fechadas");
        let folders = [
            ("aberta", 0o755, false),
            ("de todos", 0o1777, false),
            ("de um grupo", 0o750, true),
            ("de uma conta", 0o700, true),
            ("negada a uma conta", 0o755, true),
            ("só de passagem", 0o711, true),
        ];
        for (name, mode, _) in folders {
            fs::create_dir(temp.at(name)).unwrap();
            fs::set_permissions(temp.at(name), fs::Permissions::from_mode(mode)).unwrap();
        }
        deny(&temp.at("negada a uma conta"));
        fs::write(temp.at("arquivo"), "").unwrap();
        fs::set_permissions(temp.at("arquivo"), fs::Permissions::from_mode(0o600)).unwrap();
        let mut reader = Reader::new(Arc::default());
        let (_, read) = reader.list(&temp.0).unwrap();
        let shut: HashSet<&[u8]> = read
            .items()
            .filter(|item| item.data.attributes & SHUT != 0)
            .map(|item| item.name)
            .collect();
        assert!(!shut.contains(&b"arquivo"[..]));
        for (name, _, is_shut) in folders {
            let path = join(&temp.0, name.as_bytes());
            let alone = stat(&path).unwrap().unwrap();
            let (own, _) = reader.list(&path).unwrap();
            assert_eq!(shut.contains(name.as_bytes()), is_shut, "{name}");
            for fact in [alone, own] {
                assert_eq!(fact.data.attributes & SHUT != 0, is_shut, "{name}");
            }
        }
    }

    #[test]
    fn pasta_lida_com_o_que_ha_nela() {
        let temp = Temp::new("lista");
        fs::write(temp.at("carta.txt"), "olá").unwrap();
        fs::write(temp.at(".escondido"), "").unwrap();
        fs::create_dir(temp.at("dentro")).unwrap();
        symlink("dentro", temp.at("atalho")).unwrap();
        let odd = std::ffi::OsStr::from_bytes(b"latin-\xe9");
        fs::write(temp.at("").join(odd), "").unwrap();
        let closed = fs::Permissions::from_mode(0o444);
        fs::set_permissions(temp.at("carta.txt"), closed).unwrap();

        let mut reader = Reader::new(Arc::default());
        let (own, read) = reader.list(&temp.0).unwrap();
        let (_, names) = reader.names(&temp.0).unwrap();
        assert_eq!(names.len(), read.items().count());
        assert!(read.items().all(|item| names.contains(item.name)));
        assert!(own.is_dir);
        let mut all: Vec<_> = read.items().collect();
        all.sort_by_key(|item| item.name);
        let shown: Vec<_> = all
            .iter()
            .map(|i| (i.name, i.is_dir, i.data.attributes))
            .collect();
        assert_eq!(
            shown,
            [
                (&b".escondido"[..], false, HIDDEN),
                (b"atalho", false, LINK),
                (b"carta.txt", false, READ_ONLY),
                (b"dentro", true, 0),
                (b"latin-\xe9", false, 0),
            ]
        );
        assert_eq!(all[2].data.size, 4);
        for item in &all {
            let found = stat(&join(&temp.0, item.name)).unwrap().unwrap();
            assert_eq!(found, Fact::from(*item));
        }
    }

    #[test]
    fn nenhum_caminho_passa_por_um_atalho() {
        let temp = Temp::new("atalho");
        fs::create_dir(temp.at("pasta")).unwrap();
        fs::write(temp.at("pasta/x"), "").unwrap();
        symlink("pasta", temp.at("atalho")).unwrap();
        let at = |name: &str| join(&temp.0, name.as_bytes());
        assert!(stat(&at("pasta/x")).unwrap().is_some());
        assert_eq!(stat(&at("atalho/x")).unwrap(), None);
        assert_eq!(stat(&at("pasta/x/y")).unwrap(), None);
        assert_eq!(stat(&at("nada")).unwrap(), None);
        assert!(!stat(&at("atalho")).unwrap().unwrap().is_dir);
        assert!(Reader::new(Arc::default()).list(&at("atalho")).is_err());
    }
}
