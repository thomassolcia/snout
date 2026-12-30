//! A Lixeira que os programas do Linux dividem: uma pasta com os arquivos e outra com um bilhete para cada um, que diz de onde ele veio e quando. O que o Snout põe nela, o gerenciador de arquivos mostra e devolve. As regras são as da [especificação do freedesktop](https://specifications.freedesktop.org/trash-spec/latest/).

use super::actions::path_of;
use super::screen::{News, Post, escaped};
use super::work;
use snout::linux::mounts::Mounts;
use snout::protocol::Row;
use std::ffi::{CString, OsStr};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const MOUNTS: &str = "/proc/self/mountinfo";
/// O maior nome que os discos do Linux guardam.
pub const LONGEST: usize = 255;
const TICKET: &str = ".trashinfo";
/// O bit que só deixa cada um mexer no que é seu.
const STICKY: u32 = 0o1000;

/// Por que um item ficou onde estava.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// O disco dele não tem uma Lixeira que esta pessoa possa usar.
    NoTrash,
    /// Ele já está na Lixeira.
    InTrash,
    /// Há um disco dentro dele, e o que está lá iria junto.
    HasDisk,
    /// O número que o sistema dá ao motivo.
    Other(i32),
}

pub fn number(error: &io::Error) -> i32 {
    error.raw_os_error().unwrap_or(match error.kind() {
        ErrorKind::AlreadyExists => libc::EEXIST,
        ErrorKind::InvalidInput => libc::EINVAL,
        _ => libc::EIO,
    })
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        Self::Other(number(&error))
    }
}

/// Como terminou: quantos foram e os que ficaram.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub is_forever: bool,
    pub done: usize,
    pub left: Vec<(Row, Fault)>,
}

/// Move sem passar por cima de ninguém. Um disco que não sabe fazer isso numa vez só recebe a pergunta antes.
pub fn shift(from: &Path, to: &Path) -> io::Result<()> {
    let text = |path: &Path| CString::new(path.as_os_str().as_bytes());
    let (old, new) = (text(from)?, text(to)?);
    // SAFETY: os dois textos terminam em zero e vivem durante a chamada.
    let done = unsafe {
        let (old, new) = (old.as_ptr(), new.as_ptr());
        libc::renameat2(
            libc::AT_FDCWD,
            old,
            libc::AT_FDCWD,
            new,
            libc::RENAME_NOREPLACE,
        )
    };
    if done == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if !matches!(error.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS)) {
        return Err(error);
    }
    match fs::symlink_metadata(to) {
        Ok(_) => Err(ErrorKind::AlreadyExists.into()),
        Err(_) => fs::rename(from, to),
    }
}

/// Uma Lixeira, e a pasta de onde o caminho no bilhete é contado. Na da casa da pessoa ele vai inteiro.
#[derive(Debug, PartialEq)]
struct Bin {
    folder: PathBuf,
    top: Option<PathBuf>,
}

/// Onde a pessoa guarda o que é só dela, e o número da conta dela.
struct Owner {
    data: PathBuf,
    id: u32,
}

impl Owner {
    fn current() -> Option<Self> {
        let folder = |name| std::env::var_os(name).map(PathBuf::from);
        let data = folder("XDG_DATA_HOME").filter(|path| path.is_absolute());
        let data = data.or_else(|| Some(folder("HOME")?.join(".local/share")))?;
        // SAFETY: a chamada não recebe nada e nunca falha.
        let id = unsafe { libc::geteuid() };
        Some(Self { data, id })
    }

    fn home(&self) -> Bin {
        Bin {
            folder: self.data.join("Trash"),
            top: None,
        }
    }

    /// Cria a pasta, se ainda não existe, e confere que é uma pasta mesmo e que é desta pessoa. Num pendrive qualquer um poderia ter deixado ali um atalho para outro lugar.
    fn own(&self, folder: &Path) -> bool {
        _ = DirBuilder::new().mode(0o700).create(folder);
        fs::symlink_metadata(folder).is_ok_and(|now| now.is_dir() && now.uid() == self.id)
    }

    /// A Lixeira que fica no próprio disco, na pasta mais alta dele.
    fn on_disk(&self, top: PathBuf) -> Option<Bin> {
        let shared = top.join(".Trash");
        let is_safe = |now: fs::Metadata| now.is_dir() && now.mode() & STICKY != 0;
        let mine = shared.join(self.id.to_string());
        let folder = if fs::symlink_metadata(&shared).is_ok_and(is_safe) && self.own(&mine) {
            mine
        } else {
            let alone = top.join(format!(".Trash-{}", self.id));
            self.own(&alone).then_some(alone)?
        };
        Some(Bin {
            folder,
            top: Some(top),
        })
    }

    /// Onde este item cabe sem ser copiado. Mudar de disco levaria o tempo de uma cópia inteira.
    fn bin_for(&self, path: &Path) -> Result<Bin, Fault> {
        let disk = fs::symlink_metadata(path)?.dev();
        let of = |folder: &Path| fs::metadata(folder).ok().map(|now| now.dev());
        // Quem nunca apagou nada ainda não tem a pasta, e vale o disco da que a conteria.
        if self.data.ancestors().find_map(of) == Some(disk) {
            return Ok(self.home());
        }
        let above = path.ancestors().skip(1);
        let top = above.take_while(|folder| of(folder) == Some(disk)).last();
        let top = top.ok_or(Fault::NoTrash)?;
        self.on_disk(top.to_owned()).ok_or(Fault::NoTrash)
    }

    fn put(&self, path: &Path, now: &str) -> Result<(), Fault> {
        let bin = self.bin_for(path)?;
        if path.starts_with(&bin.folder) {
            return Err(Fault::InTrash);
        }
        match bin.take(path, now) {
            // O mesmo disco pode estar montado em dois lugares, e de um para o outro também não se move.
            Err(error) if error.kind() == ErrorKind::CrossesDevices => Err(Fault::NoTrash),
            other => Ok(other?),
        }
    }
}

impl Bin {
    fn take(&self, path: &Path, now: &str) -> io::Result<()> {
        let (files, tickets) = (self.folder.join("files"), self.folder.join("info"));
        for folder in [&files, &tickets] {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)?;
        }
        let from = match &self.top {
            Some(top) => path.strip_prefix(top).unwrap_or(path),
            None => path,
        };
        let from = escaped(from.as_os_str().as_bytes());
        let ticket = format!("[Trash Info]\nPath={from}\nDeletionDate={now}\n");
        let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
        for count in 1.. {
            let name = numbered(name.as_bytes(), count);
            let place = tickets.join(OsStr::from_bytes(&[&name, TICKET.as_bytes()].concat()));
            // O bilhete é quem garante que dois programas não usem o mesmo nome ao mesmo tempo.
            let made = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&place);
            let mut file = match made {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                other => other?,
            };
            let moved = file
                .write_all(ticket.as_bytes())
                .and_then(|()| shift(path, &files.join(OsStr::from_bytes(&name))));
            match moved {
                Ok(()) => return Ok(()),
                Err(error) => {
                    _ = fs::remove_file(&place);
                    // Alguém deixou um arquivo ali sem bilhete.
                    if error.kind() != ErrorKind::AlreadyExists {
                        return Err(error);
                    }
                }
            }
        }
        Err(ErrorKind::AlreadyExists.into())
    }
}

/// `foto.jpg`, `foto.2.jpg`, `foto.3.jpg`. É só o nome dentro da Lixeira: o de verdade está no bilhete.
fn numbered(name: &[u8], count: u32) -> Vec<u8> {
    let number = if count > 1 {
        format!(".{count}")
    } else {
        String::new()
    };
    let dot = name.iter().rposition(|b| *b == b'.').filter(|at| *at > 0);
    let (stem, end) = name.split_at(dot.unwrap_or(name.len()));
    // O bilhete tem o nome do arquivo e mais o fim dele, e juntos podem não caber.
    fitted(stem, &number, end, LONGEST - TICKET.len())
}

/// Um nome com um número no meio, cortado para caber em `longest` bytes sem partir nenhuma letra.
pub fn fitted(stem: &[u8], number: &str, end: &[u8], longest: usize) -> Vec<u8> {
    let room = longest - number.len();
    let end = if end.len() < room { end } else { &[] };
    let mut stem = &stem[..stem.len().min(room - end.len())];
    if let Err(error) = std::str::from_utf8(stem)
        && error.error_len().is_none()
    {
        stem = &stem[..error.valid_up_to()];
    }
    [stem, number.as_bytes(), end].concat()
}

/// A hora daqui, como o bilhete a guarda.
fn now() -> String {
    // SAFETY: as funções preenchem uma estrutura nossa, que vive durante as chamadas.
    let now = unsafe {
        let mut now: libc::tm = std::mem::zeroed();
        libc::localtime_r(&libc::time(std::ptr::null_mut()), &mut now);
        now
    };
    let (year, month) = (now.tm_year + 1900, now.tm_mon + 1);
    let (day, hour, minute, second) = (now.tm_mday, now.tm_hour, now.tm_min, now.tm_sec);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
}

pub fn erase(path: &Path) -> io::Result<()> {
    // Um atalho para uma pasta é só o atalho, e o que está do outro lado fica.
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)?;
    } else {
        fs::remove_file(path)?;
    }
    if let Some(ticket) = ticket_of(path) {
        _ = fs::remove_file(ticket);
    }
    Ok(())
}

/// O bilhete de um item que está numa Lixeira. Sem o item ele não serve para nada, e a Lixeira mostraria algo que não existe mais.
fn ticket_of(path: &Path) -> Option<PathBuf> {
    let files = path.parent().filter(|folder| folder.ends_with("files"))?;
    let bin = files.parent()?;
    let is_bin = |folder: &Path| {
        let name = folder.file_name().unwrap_or_default().as_bytes();
        name == b"Trash" || name.starts_with(b".Trash")
    };
    if !is_bin(bin) && !bin.parent().is_some_and(is_bin) {
        return None;
    }
    let name = [path.file_name()?.as_bytes(), TICKET.as_bytes()].concat();
    Some(bin.join("info").join(OsStr::from_bytes(&name)))
}

/// Tira cada um do lugar, e continua com os outros quando um não vai.
fn away_from(owner: Option<&Owner>, rows: Vec<Row>, is_forever: bool, mounts: &Mounts) -> Outcome {
    let now = now();
    let mut out = Outcome {
        is_forever,
        ..Outcome::default()
    };
    for row in rows {
        let path = path_of(&row);
        let gone = if mounts.is_holding(path.as_os_str().as_bytes()) {
            Err(Fault::HasDisk)
        } else if is_forever {
            erase(&path).map_err(Fault::from)
        } else {
            owner.map_or(Err(Fault::NoTrash), |owner| owner.put(&path, &now))
        };
        match gone {
            Ok(()) => out.done += 1,
            Err(fault) => out.left.push((row, fault)),
        }
    }
    out
}

/// Os discos montados agora.
pub fn mounts() -> Mounts {
    Mounts::read(&fs::read(MOUNTS).unwrap_or_default())
}

/// Manda um só para a Lixeira.
pub fn toss(path: &Path, mounts: &Mounts) -> Result<(), Fault> {
    if mounts.is_holding(path.as_os_str().as_bytes()) {
        return Err(Fault::HasDisk);
    }
    let owner = Owner::current().ok_or(Fault::NoTrash)?;
    owner.put(path, &now())
}

/// Faz numa thread à parte, porque excluir de vez uma pasta cheia demora, e conta pelo `post` como foi.
pub fn away(rows: Vec<Row>, is_forever: bool, post: &Post) {
    let post = post.clone();
    work::begin(move || {
        let done = away_from(Owner::current().as_ref(), rows, is_forever, &mounts());
        post.send(News::Away(done));
    });
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    /// Uma pasta que some no fim do teste.
    pub struct Room(pub PathBuf);

    impl Room {
        pub fn new(name: &str) -> Self {
            Self::on(std::env::temp_dir(), name)
        }

        /// A mesma, em outro lugar.
        pub fn on(place: impl Into<PathBuf>, name: &str) -> Self {
            let place = place
                .into()
                .join(format!("snout-{name}-{}", std::process::id()));
            _ = fs::remove_dir_all(&place);
            fs::create_dir_all(place.join("casa")).unwrap();
            Self(place)
        }

        fn owner(&self) -> Owner {
            Owner {
                data: self.0.join("casa/.local/share"),
                // SAFETY: a chamada não recebe nada e nunca falha.
                id: unsafe { libc::geteuid() },
            }
        }

        pub fn put(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        fn trash(&self, name: &str) -> String {
            let place = self.0.join("casa/.local/share/Trash").join(name);
            fs::read_to_string(&place).unwrap_or_else(|error| panic!("{place:?}: {error}"))
        }
    }

    impl Drop for Room {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    pub fn row(path: &Path) -> Row {
        Row {
            folder: path.parent().unwrap().as_os_str().as_bytes().to_vec(),
            name: path.file_name().unwrap().as_bytes().to_vec(),
            is_dir: fs::symlink_metadata(path).is_ok_and(|now| now.is_dir()),
            ..Row::default()
        }
    }

    #[test]
    fn vai_para_a_lixeira_com_o_bilhete_de_onde_estava() {
        let room = Room::new("lixeira");
        let (owner, when) = (room.owner(), "2026-12-30T06:40:00");
        let first = room.put("a/relatório 100%.txt", "um");
        owner.put(&first, when).unwrap();
        assert!(!first.exists());
        assert_eq!(room.trash("files/relatório 100%.txt"), "um");
        let from = escaped(first.as_os_str().as_bytes());
        assert!(from.ends_with("/a/relat%C3%B3rio%20100%25.txt"), "{from}");
        let ticket = format!("[Trash Info]\nPath={from}\nDeletionDate={when}\n");
        assert_eq!(room.trash("info/relatório 100%.txt.trashinfo"), ticket);
        // Outro com o mesmo nome não apaga o que já estava lá.
        let second = room.put("b/relatório 100%.txt", "dois");
        owner.put(&second, when).unwrap();
        assert_eq!(room.trash("files/relatório 100%.txt"), "um");
        assert_eq!(room.trash("files/relatório 100%.2.txt"), "dois");
        // Nem um que alguém deixou lá sem bilhete.
        room.put("casa/.local/share/Trash/files/solto", "antigo");
        owner.put(&room.put("solto", "novo"), when).unwrap();
        assert_eq!(room.trash("files/solto"), "antigo");
        assert_eq!(room.trash("files/solto.2"), "novo");
        // Uma pasta vai inteira.
        room.put("cheia/dentro/x.txt", "x");
        owner.put(&room.0.join("cheia"), when).unwrap();
        assert_eq!(room.trash("files/cheia/dentro/x.txt"), "x");
    }

    #[test]
    fn nome_comprido_cabe_com_o_fim_do_bilhete() {
        let long = "ç".repeat(127);
        for name in [
            long.clone(),
            format!("{}.txt", &long[..250]),
            "x".repeat(255),
        ] {
            for count in [1, 12] {
                let new = numbered(name.as_bytes(), count);
                assert!(new.len() + TICKET.len() <= LONGEST, "{}", new.len());
                assert!(std::str::from_utf8(&new).is_ok());
            }
        }
        assert_eq!(numbered(b".bashrc", 2), b".bashrc.2");
        assert_eq!(numbered(b"a.tar.gz", 3), b"a.tar.3.gz");
        let room = Room::new("comprido");
        let path = room.put(&long, "x");
        room.owner().put(&path, "agora").unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn falha_nao_deixa_bilhete_perdido() {
        let room = Room::new("bilhete");
        let owner = room.owner();
        let missing = room.0.join("nada");
        assert!(matches!(owner.put(&missing, "x"), Err(Fault::Other(_))));
        // A pasta em que a própria Lixeira está não cabe dentro dela.
        let home = room.0.join("casa");
        assert!(matches!(owner.put(&home, "x"), Err(Fault::Other(_))));
        assert!(home.exists());
        let tickets = fs::read_dir(home.join(".local/share/Trash/info")).unwrap();
        assert_eq!(tickets.count(), 0);
    }

    #[test]
    fn lixeira_de_outro_disco_precisa_ser_da_propria_pessoa() {
        let room = Room::new("disco");
        let owner = room.owner();
        let mine = format!(".Trash-{}", owner.id);
        let bin = owner.on_disk(room.0.clone()).unwrap();
        assert_eq!(bin.folder, room.0.join(&mine));
        let mode = fs::metadata(&bin.folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        // Ali o caminho no bilhete conta da raiz do disco, que pode ser montado em outro lugar depois.
        bin.take(&room.put("a/b.txt", "b"), "x").unwrap();
        let ticket = bin.folder.join("info/b.txt.trashinfo");
        assert!(
            fs::read_to_string(ticket)
                .unwrap()
                .contains("\nPath=a/b.txt\n")
        );
        // Um atalho no lugar da pasta levaria os arquivos para onde outra pessoa quisesse.
        fs::remove_dir_all(room.0.join(&mine)).unwrap();
        symlink(room.0.join("casa"), room.0.join(&mine)).unwrap();
        assert_eq!(owner.on_disk(room.0.clone()), None);
        // A que o administrador fez para todos vale mais, se ninguém puder mexer no que é dos outros.
        let shared = room.0.join(".Trash");
        fs::create_dir(&shared).unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(owner.on_disk(room.0.clone()), None);
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o1777)).unwrap();
        let bin = owner.on_disk(room.0.clone()).unwrap();
        assert_eq!(bin.folder, shared.join(owner.id.to_string()));
    }

    #[test]
    fn mover_nunca_passa_por_cima() {
        let room = Room::new("mover");
        let (a, b) = (room.put("a", "a"), room.put("b", "b"));
        let error = shift(&a, &b).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&b).unwrap(), "b");
        shift(&a, &room.0.join("c")).unwrap();
        assert!(!a.exists());
    }

    #[test]
    fn excluir_de_vez_apaga_o_atalho_e_nao_o_que_ele_mostra() {
        let room = Room::new("de-vez");
        let owner = room.owner();
        let kept = room.put("fica/x.txt", "x");
        room.put("sai/y/z.txt", "z");
        symlink(room.0.join("fica"), room.0.join("sai/atalho")).unwrap();
        symlink(room.0.join("fica"), room.0.join("atalho")).unwrap();
        let rows = ["sai", "atalho", "nada"].map(|name| row(&room.0.join(name)));
        let out = away_from(Some(&owner), rows.into(), true, &Mounts::read(b""));
        assert_eq!((out.done, out.left.len()), (2, 1));
        assert_eq!(out.left[0].0.name, b"nada");
        assert!(kept.exists() && !room.0.join("sai").exists());
        assert!(!room.0.join("casa/.local").exists());
    }

    #[test]
    fn o_que_ja_esta_na_lixeira_sai_de_vez_e_leva_o_bilhete() {
        let room = Room::new("dentro");
        let owner = room.owner();
        for name in ["a", "b"] {
            owner.put(&room.put(name, name), "x").unwrap();
        }
        let files = room.0.join("casa/.local/share/Trash/files");
        assert_eq!(owner.put(&files.join("a"), "x"), Err(Fault::InTrash));
        let out = away_from(None, vec![row(&files.join("a"))], true, &Mounts::read(b""));
        assert_eq!(out.done, 1);
        let left = fs::read_dir(files.with_file_name("info")).unwrap();
        let left: Vec<_> = left.map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, ["b.trashinfo"]);
        // Fora de uma Lixeira, dois nomes parecidos não querem dizer nada.
        let other = room.put("info/c.trashinfo", "c");
        room.put("files/c", "c");
        let rows = vec![row(&room.0.join("files/c"))];
        assert_eq!(away_from(None, rows, true, &Mounts::read(b"")).done, 1);
        assert!(other.exists());
    }

    /// Excluir a pasta em que um pendrive está montado levaria tudo o que há nele.
    #[test]
    fn pasta_com_um_disco_dentro_fica() {
        let room = Room::new("montado");
        let owner = room.owner();
        let inside = room.put("m/pen drive/x.txt", "x");
        let line = format!(
            "1 0 8:1 / / rw - ext4 /dev/r rw\n36 1 98:0 / {}/m/pen\\040drive rw - ext4 /dev/x rw\n",
            room.0.display()
        );
        let mounts = Mounts::read(line.as_bytes());
        for is_forever in [true, false] {
            let rows = ["m", "m/pen drive"].map(|name| row(&room.0.join(name)));
            let out = away_from(Some(&owner), rows.into(), is_forever, &mounts);
            assert!(
                out.left
                    .iter()
                    .all(|(_, why)| matches!(why, Fault::HasDisk))
            );
            assert_eq!((out.done, out.left.len()), (0, 2));
        }
        // O que está no disco e não o contém pode ir.
        let out = away_from(Some(&owner), vec![row(&inside)], true, &mounts);
        assert_eq!(out.done, 1);
    }
}
