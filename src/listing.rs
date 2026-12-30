//! O que há numa pasta e em tudo abaixo dela, lido do jeito comum, uma pasta de cada vez.
//!
//! É o caminho dos discos que não são NTFS e das pastas de rede: ali não há MFT para ler de uma vez nem diário que conte o que mudou. A lista sai inteira a cada leitura, e quem a compara com o índice é o [`Catalog::refresh`](crate::catalog::Catalog::refresh).
//!
//! Na memória ela já tem o formato em que atravessa o canal, porque a de uma pasta de rede é lida pela janela e entregue ao serviço.

use crate::attributes::{KEPT, SHUT};
use crate::build::{Builder, Data, Entry};
use crate::fold::{to_utf16, utf16_into};
use crate::index::VolumeInfo;
use crate::slash::{self, SLASH};
use std::io;
use std::path::Path;

/// Pai, tipo, tamanho, as três datas, atributos e comprimento do nome.
const HEAD: usize = 4 + 1 + 8 + 4 * 4 + 2;
/// Passa de um milhão de itens. Quem entrega uma lista ao serviço pode ser qualquer programa.
pub const LARGEST: usize = 64 << 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    raw: Vec<u8>,
    len: u32,
}

/// Um item da lista. O primeiro é a raiz, que é pasta de si mesma, e cada um vem depois da pasta em que está.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item<'a> {
    pub parent: u32,
    pub is_dir: bool,
    pub data: Data,
    pub name: &'a [u8],
}

impl Item<'_> {
    /// O que vale para o índice, em que o tamanho de uma pasta é a soma do que há nela.
    pub fn data(&self) -> Data {
        Data {
            size: if self.is_dir { 0 } else { self.data.size },
            ..self.data
        }
    }
}

/// As partes de um caminho. Num caminho de rede a primeira é o servidor, com as duas barras. Uma barra no fim deixa uma última parte vazia.
pub fn parts(path: &str) -> impl Iterator<Item = &str> {
    let start = slash::far(path.as_bytes());
    let rest = path[start..].find(SLASH);
    let (first, rest) = path.split_at(rest.map_or(path.len(), |at| start + at));
    std::iter::once(first).chain(rest.split(SLASH).skip(1))
}

fn read_item(raw: &[u8]) -> Option<(Item<'_>, &[u8])> {
    let (head, rest) = raw.split_at_checked(HEAD)?;
    let len = u16::from_le_bytes(head[29..31].try_into().ok()?);
    let word = |at: usize| Some(u32::from_le_bytes(head[at..at + 4].try_into().ok()?));
    let (name, rest) = rest.split_at_checked(len as usize)?;
    let item = Item {
        parent: word(0)?,
        is_dir: head[4] != 0,
        data: Data {
            size: u64::from_le_bytes(head[5..13].try_into().ok()?),
            modified: word(13)?,
            created: word(17)?,
            accessed: word(21)?,
            seen: 0,
            attributes: word(25)? & (KEPT | SHUT),
        },
        name,
    };
    Some((item, rest))
}

/// Se o sistema aceitaria este nome. No Windows, o começo de um caminho de rede tem barras, e só ele pode ter. No Linux qualquer sequência de bytes serve, e quem não tem nome é a raiz.
fn is_name(name: &[u8], is_root: bool) -> bool {
    if slash::IS_UNIX {
        return name.is_empty() == is_root && !name.iter().any(|b| [0, slash::BYTE].contains(b));
    }
    let mut again = Vec::with_capacity(name.len());
    utf16_into(&to_utf16(name), &mut again);
    let is_plain = |b: &u8| *b != 0 && (*b != b'\\' || is_root);
    !name.is_empty() && again == name && name.iter().all(is_plain)
}

impl Listing {
    pub fn len(&self) -> u32 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn push(&mut self, item: Item) -> u32 {
        self.raw.extend(item.parent.to_le_bytes());
        self.raw.push(item.is_dir as u8);
        self.raw.extend(item.data.size.to_le_bytes());
        let data = &item.data;
        for word in [data.modified, data.created, data.accessed, data.attributes] {
            self.raw.extend(word.to_le_bytes());
        }
        self.raw.extend((item.name.len() as u16).to_le_bytes());
        self.raw.extend(item.name);
        self.len += 1;
        self.len - 1
    }

    pub fn items(&self) -> impl Iterator<Item = Item<'_>> {
        let mut rest = &self.raw[..];
        std::iter::from_fn(move || {
            let (item, more) = read_item(rest)?;
            rest = more;
            Some(item)
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.raw
    }

    /// `None` se não for uma lista inteira e coerente.
    pub fn from_bytes(raw: Vec<u8>) -> Option<Self> {
        let mut is_dir = Vec::new();
        let mut rest = &raw[..];
        while !rest.is_empty() {
            let (item, more) = read_item(rest)?;
            let is_root = is_dir.is_empty();
            let has_place = if is_root {
                item.parent == 0 && item.is_dir
            } else {
                is_dir.get(item.parent as usize) == Some(&true)
            };
            if !has_place || !is_name(item.name, is_root) {
                return None;
            }
            is_dir.push(item.is_dir);
            rest = more;
        }
        let len = u32::try_from(is_dir.len()).ok().filter(|len| *len > 0)?;
        Some(Self { raw, len })
    }

    /// Um índice só com esta lista.
    pub fn build(&self, path: &Path, info: VolumeInfo) -> io::Result<()> {
        let mut builder = Builder::default();
        for item in self.items() {
            let entry = Entry {
                parent: item.parent,
                is_dir: item.is_dir,
                data: item.data(),
                volume: 0,
                record: 0,
            };
            builder.push(item.name, entry);
        }
        builder.volume(VolumeInfo { root: 0, ..info });
        builder.finish(path)
    }
}

#[cfg(windows)]
mod walk {
    use super::*;
    use crate::build::short_time;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Storage::FileSystem::*;

    /// Uma pasta em leitura, que o Windows entrega um item de cada vez.
    struct Search {
        handle: HANDLE,
        data: WIN32_FIND_DATAW,
    }

    impl Search {
        fn new(folder: &[u16]) -> io::Result<Self> {
            let mut pattern = folder.to_vec();
            pattern.extend([b'\\' as u16, b'*' as u16, 0]);
            let mut data = WIN32_FIND_DATAW::default();
            // SAFETY: o caminho termina em zero e a estrutura só é preenchida. Sem o nome curto e com blocos grandes, a leitura faz menos viagens, que na rede são o que custa.
            let handle = unsafe {
                FindFirstFileExW(
                    pattern.as_ptr(),
                    FindExInfoBasic,
                    (&raw mut data).cast(),
                    FindExSearchNameMatch,
                    std::ptr::null(),
                    FIND_FIRST_EX_LARGE_FETCH,
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { handle, data })
        }

        fn next(&mut self) -> io::Result<bool> {
            // SAFETY: o identificador é nosso e a estrutura só é preenchida.
            if unsafe { FindNextFileW(self.handle, &mut self.data) } != 0 {
                return Ok(true);
            }
            let error = io::Error::last_os_error();
            match error.raw_os_error().map(|e| e as u32) {
                Some(ERROR_NO_MORE_FILES) => Ok(false),
                _ => Err(error),
            }
        }
    }

    impl Drop for Search {
        fn drop(&mut self) {
            // SAFETY: o identificador é nosso e não é usado depois daqui.
            unsafe { FindClose(self.handle) };
        }
    }

    /// Se este erro só diz que não há nada na raiz de um disco. Toda outra pasta tem pelo menos o `.` e o `..`; a raiz não, e o Windows responde que não achou o arquivo.
    pub(super) fn is_bare(error: &io::Error, folder: &[u16]) -> bool {
        let folder = String::from_utf16_lossy(folder);
        error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32)
            && std::fs::metadata(folder + "\\").is_ok_and(|data| data.is_dir())
    }

    /// Um problema só daquela pasta: ela sumiu no meio da leitura, é fechada para esta conta ou está estragada. Os outros são do disco ou da rede, e uma lista pela metade faria o resto parecer apagado.
    fn is_local(error: &io::Error) -> bool {
        const LOCAL: [u32; 9] = [
            ERROR_FILE_NOT_FOUND,
            ERROR_PATH_NOT_FOUND,
            ERROR_ACCESS_DENIED,
            ERROR_SHARING_VIOLATION,
            ERROR_INVALID_NAME,
            ERROR_FILE_CORRUPT,
            ERROR_CANT_ACCESS_FILE,
            ERROR_CANT_RESOLVE_FILENAME,
            ERROR_FILE_NOT_SUPPORTED,
        ];
        let code = error.raw_os_error().map(|e| e as u32);
        code.is_some_and(|code| LOCAL.contains(&code))
    }

    /// Com este prefixo o Windows aceita caminhos compridos e nomes que ele mesmo não deixaria criar.
    pub(super) fn literal(path: &str) -> Vec<u16> {
        let full = match path.strip_prefix(r"\\") {
            Some(rest) => format!(r"\\?\UNC\{rest}"),
            None => format!(r"\\?\{path}"),
        };
        full.encode_utf16().collect()
    }

    fn seconds(time: FILETIME) -> u32 {
        short_time(((time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64) / 10_000_000)
    }

    impl From<&std::fs::Metadata> for Data {
        fn from(data: &std::fs::Metadata) -> Self {
            use std::os::windows::fs::MetadataExt;
            let time = |time: u64| short_time(time / 10_000_000);
            Self {
                size: if data.is_dir() { 0 } else { data.len() },
                modified: time(data.last_write_time()),
                created: time(data.creation_time()),
                accessed: time(data.last_access_time()),
                seen: 0,
                attributes: data.file_attributes() & KEPT,
            }
        }
    }

    fn about(path: &str) -> Data {
        let data = std::fs::metadata(format!("{path}\\"));
        data.as_ref().map_or(Data::default(), Data::from)
    }

    impl Listing {
        /// Lê a pasta deste caminho completo, como `E:` ou `\\servidor\fotos`. As pastas acima dela entram na lista, mas não o que mais há nelas.
        pub fn read(path: &str) -> io::Result<Self> {
            let mut out = Self::default();
            let (mut here, mut at) = (String::new(), 0);
            for name in parts(path.trim_end_matches('\\')) {
                if !here.is_empty() {
                    here.push('\\');
                }
                here.push_str(name);
                at = out.push(Item {
                    parent: at,
                    is_dir: true,
                    data: about(&here),
                    name: name.as_bytes(),
                });
            }
            let base = literal(&here);
            // A segunda pergunta é porque um disco tirado no meio da leitura pode responder só que as pastas não existem.
            let read = out.enter(base.clone(), at, true);
            match read.and_then(|()| Search::new(&base).map(drop)) {
                Err(e) if !is_bare(&e, &base) => Err(e),
                _ => Ok(out),
            }
        }

        fn enter(&mut self, base: Vec<u16>, at: u32, is_strict: bool) -> io::Result<()> {
            let mut left = vec![(base, at)];
            let mut name = Vec::new();
            let mut is_strict = is_strict;
            while let Some((folder, at)) = left.pop() {
                let read = self.one(&folder, at, &mut left, &mut name);
                match read {
                    Err(e) if is_strict || !is_local(&e) => return Err(e),
                    _ => {}
                }
                is_strict = false;
                if self.raw.len() > LARGEST {
                    return Err(io::Error::other("too many files in this folder"));
                }
            }
            Ok(())
        }

        /// Lê uma pasta e anota as que estão dentro dela para depois.
        fn one(
            &mut self,
            folder: &[u16],
            at: u32,
            left: &mut Vec<(Vec<u16>, u32)>,
            name: &mut Vec<u8>,
        ) -> io::Result<()> {
            let mut search = Search::new(folder)?;
            loop {
                let data = &search.data;
                let end = data.cFileName.iter().position(|u| *u == 0);
                let units = &data.cFileName[..end.unwrap_or(data.cFileName.len())];
                let is_dots = units.iter().all(|u| *u == b'.' as u16) && units.len() < 3;
                if !is_dots {
                    let has = |flag| data.dwFileAttributes & flag != 0;
                    let is_dir = has(FILE_ATTRIBUTE_DIRECTORY);
                    name.clear();
                    utf16_into(units, name);
                    let item = Item {
                        parent: at,
                        is_dir,
                        data: Data {
                            size: if is_dir {
                                0
                            } else {
                                (data.nFileSizeHigh as u64) << 32 | data.nFileSizeLow as u64
                            },
                            modified: seconds(data.ftLastWriteTime),
                            created: seconds(data.ftCreationTime),
                            accessed: seconds(data.ftLastAccessTime),
                            seen: 0,
                            attributes: data.dwFileAttributes & KEPT,
                        },
                        name,
                    };
                    let this = self.push(item);
                    // Um atalho de pasta leva a outro lugar, que pode ser até a pasta de cima. O bit é o que o Windows usa para separá-los de outras marcas, como a de um arquivo guardado na nuvem.
                    let is_link =
                        has(FILE_ATTRIBUTE_REPARSE_POINT) && data.dwReserved0 & 0x2000_0000 != 0;
                    if is_dir && !is_link {
                        let mut inside = folder.to_vec();
                        inside.push(b'\\' as u16);
                        inside.extend(units);
                        left.push((inside, this));
                    }
                }
                if !search.next()? {
                    return Ok(());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slash::test::way;

    const ROOT: &str = if slash::IS_UNIX { "" } else { r"\\nas" };

    fn folder(parent: u32, name: &str) -> Item<'_> {
        Item {
            parent,
            is_dir: true,
            data: Data {
                modified: 5,
                created: 3,
                accessed: 8,
                attributes: 0x22,
                ..Data::default()
            },
            name: name.as_bytes(),
        }
    }

    fn file(parent: u32, name: &str) -> Item<'_> {
        let mut out = folder(parent, name);
        (out.is_dir, out.data.size) = (false, 7);
        out
    }

    fn listing(items: &[Item]) -> Listing {
        let mut out = Listing::default();
        for item in items {
            out.push(*item);
        }
        out
    }

    #[test]
    fn caminho_vira_partes() {
        let split = |path| {
            let path = way(path);
            parts(&path).map(str::to_owned).collect::<Vec<_>>()
        };
        assert_eq!(split(r"C:\Users\Ana"), ["C:", "Users", "Ana"]);
        assert_eq!(split(r"E:\"), ["E:", ""]);
        assert_eq!(split(r"\src\a"), ["", "src", "a"]);
        if slash::IS_UNIX {
            assert_eq!(split(r"\"), ["", ""]);
            return;
        }
        assert_eq!(split(r"\\nas\fotos\praia"), [r"\\nas", "fotos", "praia"]);
        assert_eq!(split(r"\\nas"), [r"\\nas"]);
    }

    #[test]
    fn lista_vai_e_volta() {
        let list = listing(&[
            folder(0, ROOT),
            folder(0, "ação 🎉"),
            file(1, "a.txt"),
            file(0, "b"),
        ]);
        let again = Listing::from_bytes(list.bytes().to_vec()).unwrap();
        assert_eq!(again, list);
        assert_eq!(again.len(), 4);
        assert_eq!(again.items().nth(2), Some(file(1, "a.txt")));
    }

    /// O que chega ao serviço pode ter sido escrito por qualquer programa.
    #[test]
    fn lista_incoerente_e_recusada() {
        let refused = |items: &[Item]| {
            let raw = listing(items).raw;
            assert_eq!(Listing::from_bytes(raw), None, "{items:?}");
        };
        let root = folder(0, ROOT);
        refused(&[]);
        refused(&[file(0, "E:")]);
        refused(&[folder(1, "E:")]);
        // Dentro de um arquivo, de si mesmo e de quem ainda não apareceu.
        refused(&[root, file(0, "a"), file(1, "b")]);
        refused(&[root, folder(1, "a")]);
        refused(&[root, folder(9, "a")]);
        refused(&[root, file(0, "")]);
        refused(&[root, file(0, &way(r"a\b"))]);
        refused(&[root, file(0, "a\0b")]);
        let broken = Item {
            name: b"\xC3",
            ..file(0, "")
        };
        if slash::IS_UNIX {
            // Lá um nome é qualquer sequência de bytes, e só a raiz não tem um.
            let raw = listing(&[root, broken, file(0, r"a\b")]).raw;
            assert!(Listing::from_bytes(raw).is_some());
            refused(&[folder(0, "tmp")]);
        } else {
            refused(&[root, broken]);
        }
        let good = listing(&[root, file(0, "a")]).raw;
        for len in 1..good.len() {
            let is_whole = len == listing(&[root]).raw.len();
            assert_eq!(
                Listing::from_bytes(good[..len].to_vec()).is_some(),
                is_whole
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn raiz_vazia_nao_e_um_erro() {
        use super::walk::{is_bare, literal};
        let error = io::Error::from_raw_os_error;
        let folder = std::env::temp_dir();
        let here = literal(folder.to_str().unwrap().trim_end_matches('\\'));
        let gone = literal(folder.join("snout-nunca-existiu").to_str().unwrap());
        assert!(is_bare(&error(2), &here));
        // O disco que saiu responde o mesmo, mas a raiz dele também não está mais lá.
        assert!(!is_bare(&error(2), &gone));
        assert!(!is_bare(&error(21), &here));
    }

    #[cfg(windows)]
    #[test]
    #[cfg_attr(snout_unix, ignore = "lê pastas pelo Windows")]
    fn le_a_pasta_e_tudo_abaixo_dela() {
        let base = std::env::temp_dir().join(format!("snout-lista-{}", std::process::id()));
        // Mais comprido do que o Windows aceita sem o prefixo.
        let deep = (0..12).fold(base.join("fundo"), |path, _| path.join("x".repeat(30)));
        std::fs::create_dir_all(format!(r"\\?\{}", deep.display())).unwrap();
        std::fs::create_dir(base.join("vazia")).unwrap();
        std::fs::write(base.join("ação.txt"), "12345").unwrap();
        std::fs::write(format!(r"\\?\{}\fim.txt", deep.display()), "1").unwrap();
        let list = Listing::read(base.to_str().unwrap()).unwrap();
        let items: Vec<Item> = list.items().collect();
        let path = |mut at: usize| {
            let mut out = Vec::new();
            loop {
                out.push(std::str::from_utf8(items[at].name).unwrap());
                if at == 0 {
                    break;
                }
                at = items[at].parent as usize;
            }
            out.reverse();
            out.join("\\")
        };
        let found = (0..items.len()).map(|at| (path(at), items[at].data.size));
        let mut found: Vec<(String, u64)> = found.collect();
        found.retain(|(path, _)| path.starts_with(base.to_str().unwrap()));
        assert!(found.contains(&(base.join("ação.txt").display().to_string(), 5)));
        assert!(found.contains(&(base.join("vazia").display().to_string(), 0)));
        assert!(found.contains(&(deep.join("fim.txt").display().to_string(), 1)));
        // A própria pasta, a vazia, a funda com doze dentro e os dois arquivos.
        assert_eq!(found.len(), 1 + 1 + 13 + 2);
        let last = items.last().unwrap().data;
        for time in [last.modified, last.created, last.accessed] {
            assert!(time > 1_700_000_000);
        }
        assert_ne!(last.attributes, 0);
        // Passou pelo canal sem perder nada.
        assert_eq!(Listing::from_bytes(list.bytes().to_vec()), Some(list));
        std::fs::remove_dir_all(format!(r"\\?\{}", base.display())).unwrap();
        assert!(Listing::read(base.to_str().unwrap()).is_err());
    }
}
