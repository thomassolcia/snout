//! As listas de arquivos do Everything: uma planilha CSV com os caminhos e o que se sabia deles quando ela foi guardada.
//!
//! Uma lista pode ter vindo do outro sistema, e os caminhos dela aparecem com a barra deste. O começo de cada um é que diz de onde ele é.
//!
//! A primeira linha diz o que há em cada coluna, e só a do caminho é obrigatória. As datas são as do Windows, em décimos de milionésimo de segundo desde 1601, ou escritas por extenso.

use crate::attributes;
use crate::build::{Builder, Data, EPOCH, Entry, short_time};
use crate::calendar::{self, Calendar, Day, Habits};
use crate::index::VolumeInfo;
use crate::protocol::Row;
use crate::sheet::quoted;
use crate::slash::{self, IS_UNIX, SLASH};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub const EXTENSION: &str = "efu";
pub const HEADER: &str = "Filename,Size,Date Modified,Date Created,Attributes";
/// As pastas com número daqui em diante não estavam na lista. Só existem porque alguma coisa está dentro delas.
pub const HIDDEN: u32 = 1 << 31;
/// Bem mais que um computador cheio, que dá perto de 200 MB por milhão de itens.
const MOST_BYTES: u64 = 1 << 30;
/// O caminho mais comprido que o Windows aceita.
const LONGEST: usize = 32_767;
/// O número do volume ocupa um byte no índice.
const MOST_ROOTS: usize = 250;
/// Maior que qualquer disco, para a soma de uma lista estragada não dar a volta.
const LARGEST: u64 = 1 << 53;
const FOLDER: u32 = 16;
const TICKS: u64 = 10_000_000;

/// Um item da lista, como ele está escrito nela.
#[derive(Debug, Default, PartialEq)]
struct Item<'a> {
    path: Cow<'a, str>,
    size: Option<u64>,
    /// Segundos desde 1601, como as outras datas.
    modified: Option<u64>,
    created: Option<u64>,
    accessed: Option<u64>,
    attributes: Option<u32>,
}

impl Item<'_> {
    fn is_folder(&self) -> bool {
        self.attributes.is_some_and(|a| a & FOLDER != 0)
    }

    fn data(&self) -> Data {
        let time = |at: Option<u64>| short_time(at.unwrap_or(0));
        Data {
            size: self.size.unwrap_or(0),
            modified: time(self.modified),
            created: time(self.created),
            accessed: time(self.accessed),
            seen: 0,
            attributes: self.attributes.unwrap_or(0) & attributes::KEPT,
        }
    }
}

/// Uma linha da planilha. Uma célula entre aspas pode ter vírgula e até quebra de linha dentro.
fn record<'a>(text: &mut &'a str, cells: &mut Vec<Cow<'a, str>>) -> bool {
    cells.clear();
    if text.is_empty() {
        return false;
    }
    loop {
        let whole = *text;
        if let Some(rest) = whole.strip_prefix('"') {
            let (mut end, mut has_quotes) = (0, false);
            loop {
                // Sem as aspas do fim, a célula vai até o fim do arquivo.
                end += rest[end..].find('"').unwrap_or(rest.len() - end);
                if !rest[end..].starts_with("\"\"") {
                    break;
                }
                has_quotes = true;
                end += 2;
            }
            let cell = &rest[..end];
            cells.push(if has_quotes {
                cell.replace("\"\"", "\"").into()
            } else {
                cell.into()
            });
            let rest = rest[end..].strip_prefix('"').unwrap_or("");
            // Um resto grudado depois das aspas não é de ninguém.
            *text = &rest[rest.find([',', '\n']).unwrap_or(rest.len())..];
        } else {
            let end = whole.find([',', '\n']).unwrap_or(whole.len());
            cells.push(whole[..end].trim_end_matches('\r').into());
            *text = &whole[end..];
        }
        match text.strip_prefix(',') {
            Some(rest) => *text = rest,
            None => break,
        }
    }
    *text = text.strip_prefix('\n').unwrap_or(text);
    true
}

/// Lê as datas. As linhas costumam vir em grupos do mesmo dia, e achar onde ele começa neste fuso é a parte cara.
#[derive(Default)]
struct Clock {
    last: Option<(Day, u64)>,
}

impl Clock {
    fn read(&mut self, text: &str) -> Option<u64> {
        if let Ok(ticks) = text.parse::<u64>() {
            return (ticks > 0).then_some(ticks / TICKS);
        }
        let number = |start, end| text.get(start..end)?.parse::<i64>().ok();
        let day = calendar::day(number(0, 4)?, number(5, 7)?, number(8, 10)?)?;
        let clock = [11, 14, 17].map(|at| number(at, at + 2).unwrap_or(0));
        let seconds = clock.iter().fold(0, |all, part| all * 60 + part);
        let start = if text.ends_with(['Z', 'z']) {
            u64::try_from(day * 86_400).ok()?
        } else {
            match self.last {
                Some((last, start)) if last == day => start,
                _ => {
                    let start = Calendar::now(Habits::default()).seconds(day..day).start;
                    self.last = Some((day, start));
                    start
                }
            }
        };
        (start + EPOCH).checked_add_signed(seconds)
    }
}

/// As colunas que interessam, pela posição.
struct Layout {
    path: usize,
    size: Option<usize>,
    modified: Option<usize>,
    created: Option<usize>,
    /// O Everything não a grava sozinho, mas a entende se a lista a tiver.
    accessed: Option<usize>,
    attributes: Option<usize>,
}

impl Layout {
    fn read(head: &[Cow<str>]) -> Option<Self> {
        let find = |name: &str| {
            let is_it = |cell: &Cow<str>| cell.trim().eq_ignore_ascii_case(name);
            head.iter().position(is_it)
        };
        Some(Self {
            path: find("Filename")?,
            size: find("Size"),
            modified: find("Date Modified"),
            created: find("Date Created"),
            accessed: find("Date Accessed"),
            attributes: find("Attributes"),
        })
    }

    fn item<'a>(&self, cells: &mut [Cow<'a, str>], clock: &mut Clock) -> Option<Item<'a>> {
        let get = |at: Option<usize>| at.and_then(|at| cells.get(at)).map(|cell| cell.trim());
        let attributes = |text: &str| match text.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => text.parse().ok(),
        };
        let mut time = |at| get(at).and_then(|cell| clock.read(cell));
        let item = Item {
            path: Cow::default(),
            size: get(self.size)
                .and_then(|cell| cell.parse().ok())
                .map(|size: u64| size.min(LARGEST)),
            modified: time(self.modified),
            created: time(self.created),
            accessed: time(self.accessed),
            attributes: get(self.attributes).and_then(attributes),
        };
        let path = std::mem::take(cells.get_mut(self.path)?);
        Some(Item { path, ..item })
    }
}

/// Passa por todos os itens. `false` se o texto não é uma lista.
fn each<'a>(mut text: &'a str, mut see: impl FnMut(Item<'a>)) -> bool {
    let mut cells = Vec::new();
    record(&mut text, &mut cells);
    let Some(layout) = Layout::read(&cells) else {
        return false;
    };
    let mut clock = Clock::default();
    while record(&mut text, &mut cells) {
        if let Some(item) = layout.item(&mut cells, &mut clock) {
            see(item);
        }
    }
    true
}

/// Quantas letras do começo do caminho são as duas barras de um servidor do Windows, que uma lista traz mesmo aberta no Linux.
fn far(path: &str) -> usize {
    let is_far = path.as_bytes().starts_with(&[slash::BYTE; 2]);
    if is_far { 2 } else { 0 }
}

/// Se o caminho começa pela letra de um disco. No Linux `a:b` é um nome como outro qualquer.
fn has_disk(path: &str) -> bool {
    let start = path.as_bytes();
    let is_whole = !IS_UNIX || matches!(start.get(2), None | Some(&slash::BYTE));
    start.get(1) == Some(&b':') && is_whole
}

/// O caminho inteiro, com as barras deste sistema. Um escrito pela metade é contado a partir da pasta da lista.
///
/// A raiz do Linux não tem nome, e por isso o caminho dela sai vazio.
fn full<'a>(path: &Cow<'a, str>, base: &str) -> Option<Cow<'a, str>> {
    const UP: &str = "..";
    const OTHER: char = if IS_UNIX { '\\' } else { '/' };
    let mut path = path.clone();
    // Num caminho do Linux a outra barra é uma letra do nome.
    let mut is_own = IS_UNIX && path.starts_with(SLASH);
    if !is_own && path.contains(OTHER) {
        path = path.replace(OTHER, SLASH.encode_utf8(&mut [0; 4])).into();
    }
    if !path.starts_with(SLASH) && !has_disk(&path) && !path.is_empty() {
        path = format!("{base}{SLASH}{path}").into();
        is_own = IS_UNIX;
    }
    let start = if is_own { 1 } else { far(&path) };
    if path[start..]
        .split(SLASH)
        .any(|part| part.is_empty() || part == "." || part == UP)
    {
        let least = !is_own as usize;
        let mut parts: Vec<&str> = Vec::new();
        for part in path[start..].split(SLASH) {
            if part == UP {
                // Da raiz não se sobe.
                parts.truncate(parts.len().saturating_sub(1).max(least));
            } else if !part.is_empty() && part != "." {
                parts.push(part);
            }
        }
        if is_own && parts.is_empty() {
            return Some(Cow::default());
        }
        let parts = parts.join(SLASH.encode_utf8(&mut [0; 4]));
        path = format!("{}{parts}", &path[..start]).into();
    }
    (path.len() > start && path.len() <= LONGEST).then_some(path)
}

/// Onde acaba a raiz: o disco ou, numa pasta de rede, o servidor. A do Linux acaba onde começa.
fn root(path: &str) -> usize {
    let start = far(path);
    let end = path[start..].find(SLASH);
    end.map_or(path.len(), |at| start + at)
}

/// Onde acaba a pasta em que o item está. A raiz não está em nenhuma.
fn parent(path: &str) -> Option<usize> {
    path.rfind(SLASH).filter(|at| *at >= root(path))
}

/// O caminho como ele é comparado. No Windows as maiúsculas não importam, e no Linux elas fazem outro arquivo.
fn key(path: &str) -> Cow<'_, str> {
    let is_own = IS_UNIX && (path.is_empty() || path.starts_with(SLASH) && far(path) == 0);
    if is_own {
        path.into()
    } else {
        path.to_lowercase().into()
    }
}

struct Folder {
    name: Box<str>,
    parent: u32,
    is_listed: bool,
    data: Data,
}

/// As pastas da lista e as que faltam nela para os caminhos existirem. Quem está dentro vem sempre depois.
#[derive(Default)]
struct Tree {
    folders: Vec<Folder>,
    places: HashMap<String, u32>,
    /// A pasta da linha anterior, que costuma ser a mesma.
    last: Option<(String, u32)>,
}

impl Tree {
    fn place(&mut self, path: &str) -> u32 {
        if let Some((last, at)) = &self.last
            && last == path
        {
            return *at;
        }
        // Sem uma função que chama a si mesma, porque uma lista estragada pode ter milhares de pastas uma na outra.
        let mut missing = Vec::new();
        let mut end = path.len();
        let mut up = loop {
            if let Some(at) = self.places.get(&*key(&path[..end])) {
                break Some(*at);
            }
            missing.push(end);
            match parent(&path[..end]) {
                Some(at) => end = at,
                None => break None,
            }
        };
        for end in missing.into_iter().rev() {
            let at = self.folders.len() as u32;
            let start = up.map_or(0, |_| path[..end].rfind(SLASH).map_or(0, |bar| bar + 1));
            self.folders.push(Folder {
                name: path[start..end].into(),
                parent: up.unwrap_or(at),
                is_listed: false,
                data: Data::default(),
            });
            self.places.insert(key(&path[..end]).into_owned(), at);
            up = Some(at);
        }
        let at = up.unwrap_or_default();
        self.last = Some((path.to_owned(), at));
        at
    }

    fn list(&mut self, at: u32, item: &Item) {
        let folder = &mut self.folders[at as usize];
        folder.is_listed = true;
        folder.data = item.data();
    }

    fn is_root(&self, at: usize) -> bool {
        self.folders[at].parent == at as u32
    }
}

/// O Everything grava em UTF-8. Quem edita a lista em outro programa pode acabar com outra coisa.
fn decode(raw: &[u8]) -> String {
    match raw {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => {
            let units = rest.as_chunks().0.iter().map(|u| u16::from_le_bytes(*u));
            let units: Vec<u16> = units.collect();
            String::from_utf16_lossy(&units)
        }
        _ => String::from_utf8_lossy(raw).into_owned(),
    }
}

/// Se o começo do texto diz quais são as colunas de uma lista.
fn has_head(text: &str) -> io::Result<()> {
    let (mut head, mut cells) = (text.lines().next().unwrap_or(""), Vec::new());
    record(&mut head, &mut cells);
    let layout = Layout::read(&cells).map(|_| ());
    layout.ok_or_else(|| io::ErrorKind::InvalidData.into())
}

/// Olha só o começo do arquivo. Um que não é uma lista volta como [`io::ErrorKind::InvalidData`].
pub fn check(path: &Path) -> io::Result<()> {
    let mut head = Vec::new();
    File::open(path)?.take(4096).read_to_end(&mut head)?;
    has_head(&decode(&head))
}

/// O texto de uma lista.
pub fn read(path: &Path) -> io::Result<String> {
    if std::fs::metadata(path)?.len() > MOST_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let text = decode(&std::fs::read(path)?);
    has_head(&text)?;
    Ok(text)
}
/// Monta um índice com o que há na lista. `base` é a pasta em que ela está.
pub fn index(text: &str, base: &str, to: &Path) -> io::Result<()> {
    let base = base.trim_end_matches(SLASH);
    let mut tree = Tree::default();
    each(text, |item| {
        let Some(path) = full(&item.path, base) else {
            return;
        };
        match parent(&path) {
            Some(up) if !item.is_folder() => _ = tree.place(&path[..up]),
            // Um disco é uma pasta mesmo que a lista não diga.
            _ => {
                let at = tree.place(&path);
                tree.list(at, &item);
            }
        }
    });
    if tree.folders.is_empty() {
        // Um índice sem nada não é aceito, e uma lista vazia ainda é uma lista.
        tree.place(if IS_UNIX { "" } else { "C:" });
    }
    let all = tree.folders.len();
    if (0..all).filter(|at| tree.is_root(*at)).count() > MOST_ROOTS {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    // Sem os atributos, quem tem alguma coisa dentro só pode ser uma pasta. Isso só se sabe depois de passar pela lista toda.
    each(text, |item| {
        if item.attributes.is_none()
            && let Some(path) = full(&item.path, base)
            && let Some(at) = tree.places.get(&*key(&path))
        {
            tree.list(*at, &item);
        }
    });

    let mut builder = Builder::default();
    let mut volumes = vec![0u8; all];
    let mut roots = 0;
    for (at, folder) in tree.folders.iter().enumerate() {
        if tree.is_root(at) {
            let letter = folder.name.strip_suffix(':').and_then(|n| n.bytes().next());
            builder.volume(VolumeInfo {
                root: at as u32,
                letter: letter.unwrap_or(0).to_ascii_uppercase().into(),
                ..VolumeInfo::default()
            });
            volumes[at] = roots;
            roots += 1;
        } else {
            volumes[at] = volumes[folder.parent as usize];
        }
        let hidden = if folder.is_listed { 0 } else { HIDDEN };
        let entry = Entry {
            parent: folder.parent,
            is_dir: true,
            data: folder.data,
            volume: volumes[at],
            record: hidden | at as u32,
        };
        builder.push(folder.name.as_bytes(), entry);
    }
    // O que já se sabe que há em cada pasta, para não ser contado de novo no tamanho que a lista diz.
    let mut inside = vec![0u64; all];
    each(text, |item| {
        let Some(path) = full(&item.path, base).filter(|_| !item.is_folder()) else {
            return;
        };
        let Some(up) = parent(&path) else { return };
        if item.attributes.is_none() && tree.places.contains_key(&*key(&path)) {
            return;
        }
        let at = tree.place(&path[..up]);
        let data = item.data();
        inside[at as usize] = inside[at as usize].saturating_add(data.size);
        let entry = Entry {
            parent: at,
            is_dir: false,
            data,
            volume: volumes[at as usize],
            record: 0,
        };
        builder.push(&path.as_bytes()[up + 1..], entry);
    });
    for (at, folder) in tree.folders.iter().enumerate().rev() {
        // A lista pode dizer o tamanho de uma pasta sem trazer tudo o que há nela.
        let whole = folder.data.size.max(inside[at]);
        builder.set_size(at as u32, whole - inside[at]);
        if !tree.is_root(at) {
            let up = &mut inside[folder.parent as usize];
            *up = up.saturating_add(whole);
        }
    }
    builder.finish(to)
}

/// Um item como ele vai para a lista. Uma data que não se sabe fica vazia.
pub fn line(row: &Row) -> String {
    let path = row.path();
    let path = quoted(&String::from_utf8_lossy(&path), ",");
    let [modified, created] = [row.modified, row.created].map(|at| match at {
        0 => String::new(),
        at => ((u64::from(at) + EPOCH) * TICKS).to_string(),
    });
    let attributes = attributes::full(row.attributes, row.is_dir);
    format!("{path},{},{modified},{created},{attributes}\r\n", row.size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Catalog;
    use crate::search::{Order, Query};
    use crate::slash::test::{back, way};
    use std::path::PathBuf;

    fn items(text: &str) -> Vec<Item<'_>> {
        let mut out = Vec::new();
        assert!(each(text, |item| out.push(item)));
        out
    }

    struct List {
        catalog: Option<Catalog>,
        path: PathBuf,
    }

    impl List {
        fn new(name: &str, text: &str) -> Self {
            let name = format!("snout-efu-{name}-{}.snout", std::process::id());
            let path = std::env::temp_dir().join(name);
            index(text, &way(r"E:\listas"), &path).unwrap();
            let mut catalog = Catalog::open(&path).unwrap();
            catalog.hide(HIDDEN);
            Self {
                catalog: Some(catalog),
                path,
            }
        }

        fn catalog(&self) -> &Catalog {
            self.catalog.as_ref().unwrap()
        }

        /// Cada item achado, na ordem dos caminhos: onde está, o tamanho e se é pasta. A busca e os caminhos são escritos como no Windows.
        fn find(&self, search: &str) -> Vec<(String, u64, bool)> {
            let mut all = self.found(&way(search));
            for one in &mut all {
                one.0 = back(std::mem::take(&mut one.0).into());
            }
            all.sort();
            all
        }

        /// O mesmo, com tudo como está no índice.
        fn found(&self, search: &str) -> Vec<(String, u64, bool)> {
            let catalog = self.catalog();
            let hits = catalog.search(&Query::parse(search));
            let one = |item| {
                let path = String::from_utf8(catalog.path(item)).unwrap();
                (path, catalog.data(item).0, catalog.is_dir(item))
            };
            let mut all: Vec<_> = hits.page(0..hits.len()).into_iter().map(one).collect();
            all.sort();
            all
        }
    }

    impl Drop for List {
        fn drop(&mut self) {
            // O arquivo só pode ser apagado depois que o mapa dele sai.
            self.catalog = None;
            _ = std::fs::remove_file(&self.path);
        }
    }

    #[test]
    fn planilha_e_lida_como_ela_e_escrita() {
        let text = "Filename,Size,Date Modified,Date Created,Attributes\r\n\
            \"C:\\a, b.txt\",12,133627968000000000,,32\r\n\
            C:\\sem aspas.txt,,,,\r\n\
            \"C:\\com \"\"aspas\"\"\",0,0,,0x10\n\
            \n\
            \"C:\\fim";
        let all = items(text);
        assert_eq!(all.len(), 5);
        let first = Item {
            path: r"C:\a, b.txt".into(),
            size: Some(12),
            modified: Some(13_362_796_800),
            attributes: Some(32),
            ..Default::default()
        };
        assert_eq!(all[0], first);
        assert_eq!((&*all[1].path, all[1].size), (r"C:\sem aspas.txt", None));
        assert_eq!(&*all[2].path, "C:\\com \"aspas\"");
        assert_eq!((all[2].modified, all[2].attributes), (None, Some(16)));
        assert_eq!((&*all[3].path, &*all[4].path), ("", r"C:\fim"));
        // A ordem das colunas é a que o arquivo disser.
        let other = items("size,FILENAME\n7,C:\\x\n");
        assert_eq!((other[0].size, &*other[0].path), (Some(7), r"C:\x"));
        for bad in ["", "nome,tamanho\n", "C:\\a.txt\nC:\\b.txt\n"] {
            assert!(!each(bad, |_| panic!()), "{bad}");
        }
    }

    #[test]
    fn datas_por_extenso_tambem_valem() {
        let mut clock = Clock::default();
        let day = calendar::day(2024, 6, 15).unwrap() as u64 * 86_400 + EPOCH;
        assert_eq!(clock.read("2024-06-15T01:02:03Z"), Some(day + 3723));
        for text in [
            "2024-06-15",
            "2024-06-15T00:00:00",
            "2024-06-15 00:00:00.123",
        ] {
            let at = clock.read(text).unwrap() - EPOCH;
            assert_eq!(calendar::moment(at), "2024-06-15 00:00:00", "{text}");
        }
        for bad in ["", "ontem", "2024-13-01", "-5", "99999999999999999999"] {
            assert_eq!(clock.read(bad), None, "{bad}");
        }
    }

    #[test]
    fn caminho_fica_inteiro_e_com_as_barras_do_sistema() {
        let base = way(r"E:\listas");
        let read = |path: &'static str| full(&path.into(), &base).map(Cow::into_owned);
        let above = format!("{0}\\1.jpg", "..");
        for (path, wanted) in [
            (r"C:\a\b.txt", r"C:\a\b.txt"),
            (r"C:\", "C:"),
            (r"C:\a\\b\", r"C:\a\b"),
            ("C:/a/b", r"C:\a\b"),
            (r"fotos\1.jpg", r"E:\listas\fotos\1.jpg"),
            (r"C:\.\x", r"C:\x"),
            (r"\\casa\fotos\1.jpg", r"\\casa\fotos\1.jpg"),
            (r"\\casa\fotos\", r"\\casa\fotos"),
        ] {
            assert_eq!(read(path), Some(way(wanted)), "{path}");
        }
        assert_eq!(full(&above.into(), &base).unwrap(), way(r"E:\1.jpg"));
        let far = format!("C:\\{0}\\{0}\\x", "..");
        assert_eq!(full(&far.into(), "").unwrap(), way(r"C:\x"));
        assert_eq!(read(""), None);
        assert_eq!(read(r"\\"), None);
        assert_eq!(
            full(&format!(r"C:\{}", "a".repeat(LONGEST)).into(), ""),
            None
        );
        for (path, end) in [
            (r"C:\a", 2),
            ("C:", 2),
            (r"\\casa\fotos\1", 6),
            (r"\\casa", 6),
        ] {
            assert_eq!(root(&way(path)), end, "{path}");
        }
    }

    fn row(path: &str, size: u64, is_dir: bool) -> (String, u64, bool) {
        (path.to_owned(), size, is_dir)
    }

    #[test]
    fn so_aparece_o_que_esta_na_lista() {
        let list = List::new(
            "lista",
            "Filename,Size,Date Modified,Date Created,Attributes\r\n\
            C:\\Fotos\\2019\\praia.jpg,100,,,32\r\n\
            C:\\Fotos\\2019\\SERRA.jpg,20,,,32\r\n\
            c:\\fotos\\2019,500,,,16\r\n\
            \\\\casa\\fotos\\casa.jpg,3,,,\r\n\
            D:\\,9,,,16\r\n",
        );
        // As pastas do caminho existem, mas não foram guardadas na lista.
        let all = [
            row(r"C:\Fotos\2019", 500, true),
            row(r"C:\Fotos\2019\SERRA.jpg", 20, false),
            row(r"C:\Fotos\2019\praia.jpg", 100, false),
            row("D:", 9, true),
            row(r"\\casa\fotos\casa.jpg", 3, false),
        ];
        assert_eq!(list.find(""), all);
        assert_eq!(list.find(r"2019\ jpg"), all[1..3]);
        assert_eq!(list.find("pasta:"), [all[0].clone(), all[3].clone()]);
        assert_eq!(list.find(r"casa\fotos\"), all[4..]);
        assert_eq!(list.find(r"\\casa\").len(), !IS_UNIX as usize);
        assert_eq!(list.find("windows"), []);
        let hits = list.catalog().search(&Query::parse(""));
        assert_eq!(list.catalog().space(&hits), 512);
        for order in Order::ALL {
            assert_eq!(list.catalog().sorted(&hits, order).len(), all.len());
        }
    }

    #[test]
    fn tamanho_de_uma_pasta_conta_o_que_falta_na_lista_uma_vez_so() {
        let list = List::new(
            "tamanhos",
            "Filename,Size,Attributes\n\
            C:\\a,100,16\nC:\\a\\b,60,16\nC:\\a\\b\\1.txt,10,32\nC:\\a\\2.txt,5,32\nC:\\c,,16\nC:\\c\\3.txt,7,32\n",
        );
        let sizes: Vec<u64> = list.find("pasta:").iter().map(|row| row.1).collect();
        // A última não diz quanto ocupa, e vale a soma do que está nela.
        assert_eq!(sizes, [100, 60, 7]);
    }

    #[test]
    fn sem_atributos_a_pasta_e_quem_tem_algo_dentro() {
        let list = List::new("nua", "Filename\nC:\\a\nC:\\a\\b\nC:\\a\\b\\c.txt\n");
        let all = [
            row(r"C:\a", 0, true),
            row(r"C:\a\b", 0, true),
            row(r"C:\a\b\c.txt", 0, false),
        ];
        assert_eq!(list.find(""), all);
        assert_eq!(List::new("vazia", "Filename\r\n").find(""), []);
    }

    #[test]
    fn lista_estragada_nao_derruba_ninguem() {
        let deep = format!("Filename\nC:{}\\x.txt\n", r"\a".repeat(15_000));
        assert_eq!(List::new("funda", &deep).find("x.txt").len(), 1);
        let path = std::env::temp_dir().join("snout-efu-discos.snout");
        let many: String = (0..300).map(|i| format!("\\\\s{i}\\a\\b\n")).collect();
        let result = index(&format!("Filename\n{many}"), "", &path);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::FileTooLarge);
        let huge = format!("Filename,Size\nC:\\a\\1,{0}\nC:\\a\\2,{0}\n", u64::MAX);
        for text in [
            "Filename\n\"",
            "Filename\n,,,\n\n\n",
            "Filename\n\\\\\n.\n",
            &huge,
        ] {
            _ = List::new("torta", text).find("");
        }
    }

    #[test]
    fn o_que_e_escrito_volta_igual() {
        let rows = [
            Row {
                size: 12,
                modified: 1_718_452_800,
                created: 1_600_000_000,
                attributes: 3,
                name: "a, b ção.txt".into(),
                folder: way(r"C:\São João").into(),
                ..Default::default()
            },
            Row {
                is_dir: true,
                size: 700,
                modified: 1_700_000_000,
                created: 1_650_000_000,
                attributes: 0x800,
                name: "vazia".into(),
                folder: "D:".into(),
                ..Default::default()
            },
        ];
        let text: String = rows.iter().map(line).collect();
        let list = List::new("volta", &format!("{HEADER}\r\n{text}"));
        let catalog = list.catalog();
        let hits = catalog.search(&Query::parse(""));
        let items = hits.page(0..hits.len());
        assert_eq!(items.len(), rows.len());
        for (item, row) in items.into_iter().zip(rows) {
            assert_eq!(catalog.path(item), row.path());
            let wanted = Data {
                size: row.size,
                modified: row.modified,
                created: row.created,
                attributes: row.attributes,
                ..Default::default()
            };
            assert_eq!(catalog.facts(item), wanted);
            assert_eq!(catalog.is_dir(item), row.is_dir);
        }
    }

    #[test]
    fn criacao_acesso_e_atributos_respondem_a_busca() {
        let list = List::new(
            "datas",
            "Filename,Date Created,Date Accessed,Attributes\r\n\
            C:\\a,2020-03-01T12:00:00,,17\r\n\
            C:\\a\\1.txt,2021-03-01T12:00:00,2022-03-01T12:00:00,2\r\n\
            C:\\a\\2.txt,,2023-03-01T12:00:00,32\r\n\
            C:\\a\\3.txt,133627968000000000,,\r\n",
        );
        let names = |search: &str| -> Vec<String> {
            let found = list.find(search).into_iter();
            found.map(|row| row.0.replace(r"C:\", "")).collect()
        };
        assert_eq!(names("dc:2020"), ["a"]);
        assert_eq!(names("dc:>=2021"), [r"a\1.txt", r"a\3.txt"]);
        assert_eq!(names("da:2022..2023"), [r"a\1.txt", r"a\2.txt"]);
        assert_eq!(names("attrib:h"), [r"a\1.txt"]);
        assert_eq!(names("attrib:rd"), ["a"]);
        assert_eq!(names("attrib:n"), [r"a\3.txt"]);
        // Uma pasta que só existe por causa do caminho não tem data que se possa contar.
        assert_eq!(list.find("dc:").len(), 4);
    }

    /// As duas barras do começo de um servidor não se confundem com a do Linux, e um nome pode ter a barra do Windows dentro dele.
    #[cfg(any(unix, snout_unix))]
    #[test]
    fn caminho_do_linux_fica_como_foi_escrito() {
        let read = |path: &'static str| full(&path.into(), "/home/ana").map(Cow::into_owned);
        for (path, wanted) in [
            ("/home/Ana/b.txt", "/home/Ana/b.txt"),
            ("/", ""),
            ("//", ""),
            ("/..", ""),
            ("//etc//fstab", "/etc/fstab"),
            ("/a/./b/../c/", "/a/c"),
            (r"/tmp/a\b.txt", r"/tmp/a\b.txt"),
            ("fotos/1.jpg", "/home/ana/fotos/1.jpg"),
            (r"fotos\1.jpg", "/home/ana/fotos/1.jpg"),
            ("./1.jpg", "/home/ana/1.jpg"),
            ("a:b.txt", "/home/ana/a:b.txt"),
            (r"D:\a\b", "D:/a/b"),
            ("D:", "D:"),
        ] {
            assert_eq!(read(path).as_deref(), Some(wanted), "{path}");
        }
        assert_eq!(full(&"x".into(), "").unwrap(), "/x");
        assert_eq!(read(""), None);
        for (path, end) in [("", 0), ("/home", 0), ("/home/ana", 0)] {
            assert_eq!(root(path), end, "{path}");
        }
        assert_eq!(
            (parent(""), parent("/a"), parent("/a/b")),
            (None, Some(0), Some(2))
        );
    }

    #[cfg(any(unix, snout_unix))]
    #[test]
    fn lista_do_linux_e_do_windows_na_mesma_janela() {
        let list = List::new(
            "linux",
            "Filename,Size,Attributes\n\
            /home/ana/Fotos,30,16\n\
            /home/ana/Fotos/praia.jpg,10,128\n\
            /home/ana/fotos/PRAIA.jpg,7,128\n\
            /home/ana/fotos/praia.jpg,5,128\n\
            C:\\Fotos\\serra.jpg,2,32\n\
            c:\\fotos\\Lago.jpg,3,32\n",
        );
        let of_ana = [
            row("/home/ana/Fotos", 30, true),
            row("/home/ana/Fotos/praia.jpg", 10, false),
            row("/home/ana/fotos/PRAIA.jpg", 7, false),
            row("/home/ana/fotos/praia.jpg", 5, false),
        ];
        let of_windows = [
            row("C:/Fotos/Lago.jpg", 3, false),
            row("C:/Fotos/serra.jpg", 2, false),
        ];
        assert_eq!(list.found("/home/"), of_ana);
        assert_eq!(list.found("lago | serra"), of_windows);
        assert_eq!(list.found("pasta:"), of_ana[..1]);
        assert_eq!(list.found("").len(), 6);
        // A raiz também pode estar na lista, e uma lista sem nada continua sendo uma.
        let root = List::new("raiz", "Filename,Attributes\n/,16\n/a.txt,32\n");
        assert_eq!(root.found("").len(), 2);
        assert_eq!(root.found("a.txt"), [row("/a.txt", 0, false)]);
    }

    #[test]
    fn arquivo_que_nao_e_lista_e_recusado() {
        let path = std::env::temp_dir().join(format!("snout-efu-ler-{}.efu", std::process::id()));
        let wide: Vec<u8> = "\u{feff}Filename\r\nC:\\ação\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        for raw in [&wide[..], "\u{feff}Filename\r\nC:\\ação\r\n".as_bytes()] {
            std::fs::write(&path, raw).unwrap();
            check(&path).unwrap();
            assert_eq!(items(&read(&path).unwrap())[0].path, r"C:\ação");
        }
        std::fs::write(&path, b"\x00\x01\x02 qualquer coisa").unwrap();
        assert_eq!(check(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(read(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
        std::fs::remove_file(&path).unwrap();
    }
}
