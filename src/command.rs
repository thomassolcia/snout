//! A linha de comando: o que se pede nela e como a lista sai de volta.
//!
//! Os nomes das opções são os do `es.exe` do Everything onde ele tem uma igual, para quem já tem um script trocar só o programa. A mesma leitura serve para abrir a janela já com uma busca.

use crate::attributes;
use crate::calendar::moment;
use crate::efu;
use crate::fold::folded;
use crate::how::{Manner, Manners};
use crate::kind::{Kind, extension};
use crate::local::field_of;
use crate::property::{self, Fact, Value};
use crate::protocol::Row;
use crate::search::Order;
use crate::sheet::{json, quoted};
use crate::slash::{IS_UNIX, SLASH};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
#[cfg(windows)]
use windows_sys::Win32::Globalization::WideCharToMultiByte;
#[cfg(windows)]
use windows_sys::Win32::System::Environment::GetCommandLineW;

/// Como cada linha termina na saída.
pub const END: &str = if IS_UNIX { "\n" } else { "\r\n" };

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Format {
    #[default]
    Text,
    Csv,
    Tsv,
    Json,
    /// Uma lista de arquivos do Everything, que tem as colunas dela.
    Efu,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Column {
    Path,
    Name,
    Folder,
    Extension,
    Kind,
    Size,
    Modified,
    Created,
    Accessed,
    /// Quando o Snout viu a última mudança.
    Seen,
    Attributes,
    /// Uma propriedade do arquivo, pelo nome que ela tem no Windows.
    Field(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sort {
    By(Order),
    Field(String),
}

/// O que mostrar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Show {
    #[default]
    List,
    Count,
    Space,
    Help,
    Version,
}

/// Onde a busca aparece quando já há uma janela aberta.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Place {
    #[default]
    Here,
    Tab,
    Window,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wish {
    /// Como ficaria no campo de busca.
    pub text: String,
    /// Como ele é comparado, com o que as opções ligaram.
    pub manners: Manners,
    pub kind: Option<Kind>,
    /// E se é da maior para a menor.
    pub sort: Option<(Sort, bool)>,
    pub skip: u32,
    pub most: Option<u32>,
    /// Vazia quer dizer as de sempre do formato.
    pub columns: Vec<Column>,
    pub format: Format,
    pub file: Option<PathBuf>,
    pub no_header: bool,
    pub is_utf8: bool,
    /// Também o que está nas pastas que a pessoa deixou de fora.
    pub is_whole: bool,
    pub fails_empty: bool,
    pub show: Show,
    pub place: Place,
    /// Uma lista guardada, para procurar nela e não no computador.
    pub list: Option<PathBuf>,
}

/// O pedaço que não deu para entender.
#[derive(Clone, Debug, PartialEq)]
pub enum Wrong {
    Option(String),
    /// O valor que falta ou que não serve, e de que opção.
    Value(String),
}

/// Um pedaço da linha. As aspas dizem mais do que o programa costuma receber: é por elas que se sabe que `"nota fiscal"` é um trecho só.
#[derive(Debug, Default, PartialEq)]
struct Word {
    raw: String,
    plain: String,
    /// As aspas estão em volta dele inteiro.
    is_quoted: bool,
}

/// A linha inteira, como o Windows a recebeu.
#[cfg(windows)]
pub fn line() -> String {
    // SAFETY: o texto termina em zero e vive enquanto o processo viver.
    unsafe {
        let raw = GetCommandLineW();
        let len = (0..).take_while(|at| *raw.add(*at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(raw, len))
    }
}

fn words(line: &str) -> Vec<Word> {
    let mut left = line.trim_start();
    // O primeiro é o próprio programa, e nele a barra nunca escapa nada.
    left = match left.strip_prefix('"') {
        Some(rest) => rest.split_once('"').map_or("", |parts| parts.1),
        None => left.find(char::is_whitespace).map_or("", |at| &left[at..]),
    };
    let left: Vec<char> = left.chars().collect();
    let (mut out, mut at) = (Vec::new(), 0);
    while let Some(first) = left.get(at) {
        if first.is_whitespace() {
            at += 1;
            continue;
        }
        let starts_quoted = *first == '"';
        let (mut word, mut is_open, mut turns, mut last) = (Word::default(), false, 0, 0);
        while let Some(c) = left.get(at).filter(|c| is_open || !c.is_whitespace()) {
            let run = left[at..].iter().take_while(|c| **c == '"').count();
            let has_more = |after: usize| left.get(after).is_some_and(|c| !c.is_whitespace());
            if *c == '\\' && left.get(at + 1) == Some(&'"') && (!is_open || has_more(at + 2)) {
                // Fora deste caso a barra é o fim de uma pasta, como em `"C:\Meus dados\"`.
                word.raw.push('"');
                word.plain.push('"');
                at += 2;
            } else if run > 0 {
                // Aspas repetidas são as de quem as pôs dentro de outras, e valem por uma. Só duas sozinhas são um texto vazio.
                turns += 1 + (run == 2 && !is_open && !has_more(at + 2)) as u32;
                is_open = turns % 2 == 1;
                word.raw.push('"');
                last = word.raw.len();
                at += run;
            } else {
                word.raw.push(*c);
                word.plain.push(*c);
                at += 1;
            }
        }
        word.is_quoted = starts_quoted && turns == 2 && last == word.raw.len();
        out.push(word);
    }
    out
}

impl Word {
    /// Uma palavra que já veio separada, como o terminal do Linux as entrega. Ele tira as aspas, e só o espaço no meio diz que elas estavam ali.
    fn whole(text: String) -> Self {
        Self {
            is_quoted: text.contains(char::is_whitespace),
            raw: text.clone(),
            plain: text,
        }
    }

    /// O nome da opção, em minúsculas. As que começam por `/` são as do `dir`, que o `es` também aceita. No Linux a barra é o começo de um caminho.
    fn option(&self) -> Option<String> {
        let name = self.raw.strip_prefix("--").or(self.raw.strip_prefix('-'));
        let name = name.filter(|name| !name.is_empty()).map(str::to_lowercase);
        if IS_UNIX {
            return name;
        }
        name.or_else(|| match &*self.raw.to_lowercase() {
            "/ad" => Some("ad".to_owned()),
            "/a-d" => Some("a-d".to_owned()),
            "/?" => Some("help".to_owned()),
            raw => {
                let is_dir = |start: &str, letters: &str| {
                    let rest = raw.strip_prefix(start);
                    rest.is_some_and(|rest| {
                        !rest.trim_matches('-').is_empty()
                            && rest
                                .trim_start_matches('-')
                                .chars()
                                .all(|c| letters.contains(c))
                    })
                };
                (is_dir("/a", "rhsdantplcoiev-") || is_dir("/o", "nsed")).then(|| raw.to_owned())
            }
        })
    }

    /// O que ele é no campo de busca. O terminal obriga a pôr aspas em volta do que tem `|`, `<` ou `>`, e nome nenhum tem uma dessas letras: aí as aspas são só para ele. Com espaço no meio elas dizem que o trecho é um só, e o que vem antes do `:` fica do lado de fora.
    fn term(&self) -> String {
        let plain = &self.plain;
        if !self.is_quoted {
            return self.raw.clone();
        }
        if plain.contains(['"', '|', '<', '>']) || !plain.contains(char::is_whitespace) {
            return plain.clone();
        }
        let start = plain.len() - plain.trim_start_matches('!').len();
        let is_other = |c: char| !c.is_alphanumeric() && c != '-' && c != '_';
        let name = plain[start..].find(is_other);
        // Uma letra só é um disco.
        let name = name.filter(|end| *end > 1 && plain[start + end..].starts_with(':'));
        let (head, rest) = plain.split_at(start + name.map_or(0, |end| end + 1));
        format!("{head}\"{rest}\"")
    }
}

/// As palavras que dizem um tipo, nas duas línguas.
const KINDS: [(&str, Option<Kind>); 39] = [
    ("tudo", None),
    ("all", None),
    ("everything", None),
    ("pasta", Some(Kind::Folder)),
    ("pastas", Some(Kind::Folder)),
    ("folder", Some(Kind::Folder)),
    ("folders", Some(Kind::Folder)),
    ("documento", Some(Kind::Document)),
    ("documentos", Some(Kind::Document)),
    ("document", Some(Kind::Document)),
    ("documents", Some(Kind::Document)),
    ("imagem", Some(Kind::Picture)),
    ("imagens", Some(Kind::Picture)),
    ("picture", Some(Kind::Picture)),
    ("pictures", Some(Kind::Picture)),
    ("image", Some(Kind::Picture)),
    ("images", Some(Kind::Picture)),
    ("video", Some(Kind::Video)),
    ("videos", Some(Kind::Video)),
    ("audio", Some(Kind::Audio)),
    ("audios", Some(Kind::Audio)),
    ("compactado", Some(Kind::Archive)),
    ("compactados", Some(Kind::Archive)),
    ("archive", Some(Kind::Archive)),
    ("archives", Some(Kind::Archive)),
    ("compressed", Some(Kind::Archive)),
    ("programa", Some(Kind::Program)),
    ("programas", Some(Kind::Program)),
    ("program", Some(Kind::Program)),
    ("programs", Some(Kind::Program)),
    ("executable", Some(Kind::Program)),
    ("codigo", Some(Kind::Code)),
    ("codigos", Some(Kind::Code)),
    ("code", Some(Kind::Code)),
    ("outro", Some(Kind::Other)),
    ("outros", Some(Kind::Other)),
    ("other", Some(Kind::Other)),
    ("others", Some(Kind::Other)),
    ("resto", Some(Kind::Other)),
];

/// O nome de cada tipo na saída, que é sempre o mesmo para um script poder contar com ele.
const KIND_NAMES: [&str; 9] = [
    "folder", "document", "picture", "video", "audio", "archive", "program", "code", "other",
];

fn plain(word: &str) -> Vec<u8> {
    folded(word.replace('-', "").as_bytes())
}

fn column(word: &str) -> Option<Column> {
    if word.starts_with("system.") && word.len() <= property::LONGEST {
        return Some(match property::in_index(word) {
            Some(Order::Name) => Column::Name,
            Some(Order::Path) => Column::Folder,
            Some(Order::Kind) => Column::Kind,
            Some(Order::Size) => Column::Size,
            Some(Order::Modified) => Column::Modified,
            Some(Order::Created) => Column::Created,
            Some(Order::Accessed) => Column::Accessed,
            Some(Order::Attributes) => Column::Attributes,
            _ => Column::Field(word.to_owned()),
        });
    }
    Some(match &*plain(word) {
        b"path" | b"caminho" | b"fullpathandname" | b"filename" | b"filenamecolumn" => Column::Path,
        b"name" | b"nome" => Column::Name,
        b"folder" | b"pasta" | b"pathcolumn" => Column::Folder,
        b"ext" | b"extension" | b"extensao" => Column::Extension,
        b"type" | b"tipo" | b"kind" => Column::Kind,
        b"size" | b"tamanho" => Column::Size,
        b"date" | b"data" | b"dm" | b"modified" | b"datemodified" | b"modificado" => {
            Column::Modified
        }
        b"dc" | b"created" | b"datecreated" | b"criado" | b"criacao" => Column::Created,
        b"da" | b"accessed" | b"dateaccessed" | b"acessado" | b"acesso" => Column::Accessed,
        b"rc" | b"changed" | b"daterecentlychanged" | b"recentchange" | b"mudou" | b"mudanca" => {
            Column::Seen
        }
        b"attrib" | b"attribs" | b"attributes" | b"atributos" | b"atributo" => Column::Attributes,
        _ => Column::Field(field_of(word)?.to_owned()),
    })
}

/// A ordem, e se o normal dela é da maior para a menor, como no primeiro clique na coluna.
fn sort(word: &str) -> Option<(Sort, bool)> {
    let way = |end| word.strip_suffix(end);
    let (word, way) = match (way("-ascending"), way("-descending")) {
        (Some(word), _) => (word, Some(false)),
        (_, Some(word)) => (word, Some(true)),
        _ => (word, None),
    };
    let (sort, usual) = match column(word)? {
        Column::Path | Column::Folder => (Sort::By(Order::Path), false),
        Column::Name => (Sort::By(Order::Name), false),
        Column::Extension => (Sort::By(Order::Extension), false),
        Column::Kind => (Sort::By(Order::Kind), false),
        Column::Size => (Sort::By(Order::Size), true),
        Column::Modified => (Sort::By(Order::Modified), true),
        Column::Created => (Sort::By(Order::Created), true),
        Column::Accessed => (Sort::By(Order::Accessed), true),
        Column::Seen => (Sort::By(Order::Seen), true),
        Column::Attributes => (Sort::By(Order::Attributes), false),
        Column::Field(field) => (Sort::Field(field), false),
    };
    Some((sort, way.unwrap_or(usual)))
}

/// A pasta escrita como uma exigência da busca. O caminho pode ser relativo ao lugar em que o terminal está.
fn inside(folder: &str) -> Option<String> {
    let folder = folder.trim_matches('"');
    // Um `C:` sozinho seria a pasta em que o disco está, e não a raiz dele.
    let is_disk = !IS_UNIX && folder.len() == 2 && folder.ends_with(':');
    let folder = if is_disk {
        format!("{folder}\\")
    } else {
        let whole = std::path::absolute(folder).ok()?;
        // No índice do Linux nenhum caminho passa por um atalho, e a pasta de um `..` depende de para onde eles levam.
        let real = std::fs::canonicalize(&whole).ok().filter(|_| cfg!(unix));
        real.unwrap_or(whole).to_str()?.to_owned()
    };
    Some(format!("\"{}{SLASH}\"", folder.trim_end_matches(SLASH)))
}

/// As letras do `dir`, como em `/ah-s`: oculto e que não é do sistema.
fn attributes_of(letters: &str) -> String {
    format!("attrib:{}", letters.replace('-', "!"))
}

/// Lê a linha inteira, com o nome do programa no começo.
pub fn read(line: &str) -> Result<Wish, Wrong> {
    read_words(words(line))
}

/// O mesmo com as palavras já separadas, sem o nome do programa.
pub fn read_args(args: impl IntoIterator<Item = String>) -> Result<Wish, Wrong> {
    read_words(args.into_iter().map(Word::whole).collect())
}

fn read_words(words: Vec<Word>) -> Result<Wish, Wrong> {
    let mut wish = Wish::default();
    let (mut text, mut way, mut flags) = (Vec::new(), None, Vec::new());
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        let Some(name) = word.option() else {
            text.push(word.term());
            continue;
        };
        let mut value = || {
            let word = words.next().filter(|word| !word.plain.is_empty());
            word.ok_or_else(|| Wrong::Value(word_name(&name)))
        };
        let bad = || Wrong::Value(word_name(&name));
        match &*name {
            "help" | "h" | "?" | "ajuda" => wish.show = Show::Help,
            "version" => wish.show = Show::Version,
            "n" | "max-results" => {
                wish.most = Some(value()?.plain.parse().map_err(|_| bad())?);
            }
            "o" | "offset" => wish.skip = value()?.plain.parse().map_err(|_| bad())?,
            "s" => wish.sort = Some((Sort::By(Order::Path), false)),
            "sort" => {
                wish.sort = Some(sort(&value()?.plain.to_lowercase()).ok_or_else(bad)?);
            }
            "ascending" | "sort-ascending" => way = Some(false),
            "descending" | "sort-descending" => way = Some(true),
            "filter" => {
                let word = value()?.plain;
                let word = plain(&word);
                let kind = KINDS.iter().find(|kind| kind.0.as_bytes() == word);
                wish.kind = kind.ok_or_else(bad)?.1;
            }
            "path" => text.insert(0, inside(&value()?.plain).ok_or_else(bad)?),
            "parent" | "parent-path" => {
                let folder = inside(&value()?.plain).ok_or_else(bad)?;
                text.insert(0, format!("parent:{folder}"));
            }
            // A expressão é só o valor dela, e o resto da linha continua a ser lido como sempre.
            "r" | "regex" => {
                let value = value()?.plain;
                text.push(Manners::NONE.with(Manner::Regex).spelled(&value));
            }
            "i" | "case" => wish.manners = wish.manners.with(Manner::Case),
            "a" | "diacritics" => wish.manners = wish.manners.with(Manner::Accents),
            "w" | "ww" | "whole-word" | "whole-words" => {
                wish.manners = wish.manners.with(Manner::Words);
            }
            "p" | "match-path" => wish.manners = wish.manners.with(Manner::Path),
            "ad" => text.push("pasta:".to_owned()),
            "a-d" => text.push("arquivo:".to_owned()),
            "search" => text.push(value()?.plain),
            "all" => wish.is_whole = true,
            "columns" => {
                for name in value()?.plain.split([',', ';']) {
                    let name = name.trim().to_lowercase();
                    let column = column(&name).ok_or_else(bad)?;
                    wish.columns.push(column);
                }
            }
            "txt" => wish.format = Format::Text,
            "csv" => wish.format = Format::Csv,
            "tsv" => wish.format = Format::Tsv,
            "json" => wish.format = Format::Json,
            "efu" => wish.format = Format::Efu,
            // As listas do Everything são de caminhos do Windows.
            "filelist" | "f" if !IS_UNIX => wish.list = Some(value()?.plain.into()),
            "export-txt" | "export-csv" | "export-tsv" | "export-json" | "export-efu" => {
                wish.format = match &*name {
                    "export-txt" => Format::Text,
                    "export-csv" => Format::Csv,
                    "export-tsv" => Format::Tsv,
                    "export-efu" => Format::Efu,
                    _ => Format::Json,
                };
                wish.file = Some(value()?.plain.into());
            }
            "no-header" => wish.no_header = true,
            "utf8" => wish.is_utf8 = true,
            "get-result-count" => wish.show = Show::Count,
            "get-total-size" => wish.show = Show::Space,
            "no-result-error" => wish.fails_empty = true,
            "new-window" | "newwindow" => wish.place = Place::Window,
            "new-tab" | "newtab" => wish.place = Place::Tab,
            _ => {
                let order = name.strip_prefix("/o").map(|order| {
                    let letter = order.trim_start_matches('-');
                    let name = ["name", "size", "ext", "date"];
                    let name = name.into_iter().find(|name| name.starts_with(letter));
                    name.and_then(sort).map(|sort| (sort.0, order != letter))
                });
                if let Some(letters) = name.strip_prefix("/a") {
                    text.push(attributes_of(letters));
                } else if let Some(order) = order {
                    wish.sort = Some(order.ok_or(Wrong::Option(word.raw))?);
                } else if let Some(order) = name.strip_prefix("sort-").and_then(sort) {
                    wish.sort = Some(order);
                } else {
                    flags.push(column(&name).ok_or(Wrong::Option(word.raw))?);
                }
            }
        }
    }
    if !flags.is_empty() {
        // Como no `es`, quem pede só o tamanho quer o tamanho de alguma coisa.
        let has_name = |c: &Column| matches!(c, Column::Path | Column::Name);
        if wish.columns.is_empty() && !flags.iter().any(has_name) {
            flags.push(Column::Path);
        }
        wish.columns.splice(0..0, flags);
    }
    if let Some(way) = way {
        let sort = wish.sort.take();
        wish.sort = Some((sort.map_or(Sort::By(Order::Name), |sort| sort.0), way));
    }
    wish.text = text.join(" ").trim().to_owned();
    Ok(wish)
}

fn word_name(name: &str) -> String {
    format!("-{name}")
}

impl Wish {
    /// As colunas que saem, com as de sempre no lugar de nenhuma.
    pub fn shown(&self) -> Vec<Column> {
        if !self.columns.is_empty() {
            return self.columns.clone();
        }
        match self.format {
            Format::Text | Format::Efu => vec![Column::Path],
            _ => vec![Column::Path, Column::Kind, Column::Size, Column::Modified],
        }
    }
}

impl Column {
    fn title(&self) -> &str {
        match self {
            Self::Path => "path",
            Self::Name => "name",
            Self::Folder => "folder",
            Self::Extension => "extension",
            Self::Kind => "type",
            Self::Size => "size",
            Self::Modified => "modified",
            Self::Created => "created",
            Self::Accessed => "accessed",
            Self::Seen => "changed",
            Self::Attributes => "attributes",
            Self::Field(field) => field,
        }
    }

    /// Quanto reservar no terminal, em letras, e se o texto encosta na direita.
    fn room(&self) -> (usize, bool) {
        match self {
            Self::Size => (15, true),
            Self::Modified | Self::Created | Self::Accessed | Self::Seen => (19, false),
            Self::Extension | Self::Kind | Self::Attributes => (8, false),
            Self::Name => (40, false),
            Self::Path | Self::Folder => (60, false),
            Self::Field(field) if property::is_sum(field) => (0, false),
            Self::Field(_) => (20, false),
        }
    }
}

/// Sumiu do disco depois da busca. A raiz do Linux também não tem nome, mas é uma pasta.
fn is_gone(row: &Row) -> bool {
    row.name.is_empty() && !row.is_dir
}

/// A lista sendo escrita.
pub struct Sheet<W> {
    out: W,
    columns: Vec<Column>,
    format: Format,
    is_utf8: bool,
    pub count: u64,
}

impl<W: Write> Sheet<W> {
    /// Com `is_utf8` quem recebe a saída entende qualquer letra.
    pub fn new(out: W, wish: &Wish, is_utf8: bool) -> io::Result<Self> {
        let mut sheet = Self {
            out,
            columns: wish.shown(),
            format: wish.format,
            is_utf8,
            count: 0,
        };
        match sheet.format {
            Format::Csv | Format::Tsv if !wish.no_header => {
                let titles = sheet.columns.iter().map(|c| c.title().to_owned());
                let titles = titles.collect::<Vec<_>>();
                sheet.cells(&titles)?;
            }
            Format::Json => sheet.write("[")?,
            Format::Efu => sheet.write(&format!("{}\r\n", efu::HEADER))?,
            _ => {}
        }
        Ok(sheet)
    }

    /// Cada linha vai inteira de uma vez, porque quem troca de página de código não pode receber meia letra.
    fn write(&mut self, text: &str) -> io::Result<()> {
        self.out.write_all(text.as_bytes())
    }

    fn cells(&mut self, cells: &[String]) -> io::Result<()> {
        let line = if self.format == Format::Tsv {
            // O tabulador não tem como ir dentro de uma célula.
            let cells = cells.iter().map(|c| c.replace(['\t', '\r', '\n'], " "));
            cells.collect::<Vec<_>>().join("\t")
        } else {
            let cells = cells.iter().map(|c| quoted(c, ","));
            cells.collect::<Vec<_>>().join(",")
        };
        self.write(&format!("{line}{END}"))
    }

    /// Mais um item. `facts` traz as propriedades pedidas, na ordem das colunas.
    pub fn put(&mut self, row: &Row, facts: &[Fact]) -> io::Result<()> {
        if is_gone(row) {
            return Ok(());
        }
        self.count += 1;
        if self.format == Format::Efu {
            return self.write(&efu::line(row));
        }
        // No Linux um nome são bytes, que podem não formar texto. Sozinho na linha ele sai como é, para o programa seguinte achar o arquivo.
        if let ([column], Format::Text, true) = (&self.columns[..], self.format, IS_UNIX) {
            let raw = match column {
                Column::Path => Some(row.path()),
                Column::Name => Some(row.name.clone()),
                Column::Folder => Some(row.folder.clone()),
                _ => None,
            };
            if let Some(mut raw) = raw {
                raw.extend(END.as_bytes());
                return self.out.write_all(&raw);
            }
        }
        let mut facts = facts.iter();
        let nothing = Fact::default();
        let columns = self.columns.clone();
        let cells: Vec<Cell> = columns
            .iter()
            .map(|column| Cell::of(column, row, &mut || facts.next().unwrap_or(&nothing)))
            .collect();
        match self.format {
            Format::Csv | Format::Tsv => {
                let cells: Vec<String> = cells.iter().map(Cell::bare).collect();
                self.cells(&cells)
            }
            Format::Json => {
                let one = |(column, cell): (&Column, &Cell)| {
                    let name = json(column.title(), true);
                    format!("{name}:{}", cell.json(self.is_utf8))
                };
                let line: Vec<String> = columns.iter().zip(&cells).map(one).collect();
                let comma = if self.count > 1 { "," } else { "" };
                self.write(&format!("{comma}{END}{{{}}}", line.join(",")))
            }
            _ => {
                let mut line = String::new();
                for (at, (column, cell)) in columns.iter().zip(&cells).enumerate() {
                    let text = cell.shown();
                    let (room, is_right) = column.room();
                    let is_last = at + 1 == columns.len();
                    line += &if is_right {
                        format!("{text:>room$}")
                    } else if is_last {
                        text
                    } else {
                        format!("{text:<room$}")
                    };
                    if !is_last {
                        line += "  ";
                    }
                }
                self.write(&format!("{line}{END}"))
            }
        }
    }

    pub fn end(mut self) -> io::Result<()> {
        if self.format == Format::Json {
            let start = if self.count > 0 { END } else { "" };
            self.write(&format!("{start}]{END}"))?;
        }
        self.out.flush()
    }
}

/// O que há numa coluna de um item.
enum Cell {
    Nothing,
    Text(String),
    Count(u64),
    Number(f64, String),
    Date(u64),
}

impl Cell {
    fn of<'a>(column: &Column, row: &Row, fact: &mut impl FnMut() -> &'a Fact) -> Self {
        let words = |raw: &[u8]| Self::Text(String::from_utf8_lossy(raw).into_owned());
        let extension = || {
            if row.is_dir {
                &[][..]
            } else {
                extension(&row.name)
            }
        };
        match column {
            Column::Path => words(&row.path()),
            Column::Name => words(&row.name),
            Column::Folder => words(&row.folder),
            Column::Extension => words(extension()),
            Column::Kind => {
                let kind = Kind::of(row.is_dir, &folded(extension()));
                Self::Text(KIND_NAMES[kind as usize].to_owned())
            }
            Column::Size => Self::Count(row.size),
            Column::Modified => Self::Date(row.modified.into()),
            Column::Created => Self::Date(row.created.into()),
            Column::Accessed => Self::Date(row.accessed.into()),
            Column::Seen => Self::Date(row.seen.into()),
            Column::Attributes => Self::Text(attributes::letters(row.attributes, row.is_dir)),
            Column::Field(field) => {
                let fact = fact();
                match &fact.value {
                    Value::None => Self::Nothing,
                    // O número das dimensões só serve para comparar e ordenar.
                    Value::Number(_) if field == property::DIMENSIONS => {
                        Self::Text(fact.shown.clone())
                    }
                    Value::Number(number) => Self::Number(*number, fact.shown.clone()),
                    Value::Date(at) => Self::Date(*at),
                    Value::Text(text) => Self::Text(text.clone()),
                }
            }
        }
    }

    /// Para uma pessoa ler.
    fn shown(&self) -> String {
        match self {
            Self::Number(_, shown) if !shown.is_empty() => shown.clone(),
            _ => self.bare(),
        }
    }

    /// Para outro programa ler, sem unidade nem separador de milhar.
    fn bare(&self) -> String {
        match self {
            Self::Nothing => String::new(),
            Self::Text(text) => text.clone(),
            Self::Count(count) => count.to_string(),
            Self::Number(number, _) => number.to_string(),
            Self::Date(at) => moment(*at),
        }
    }

    fn json(&self, is_utf8: bool) -> String {
        match self {
            Self::Nothing | Self::Date(0) => "null".to_owned(),
            Self::Text(text) => json(text, is_utf8),
            Self::Count(count) => count.to_string(),
            Self::Number(number, _) if number.is_finite() => number.to_string(),
            Self::Number(..) => "null".to_owned(),
            Self::Date(at) => json(&moment(*at).replace(' ', "T"), true),
        }
    }
}

/// Passa o texto para a página de código do terminal, que é a que o PowerShell e o `cmd` esperam de um programa cuja saída eles leem.
pub struct Coded<W> {
    pub out: W,
    /// Zero ou 65001 deixam em UTF-8.
    pub page: u32,
}

impl<W> Coded<W> {
    pub fn is_utf8(&self) -> bool {
        const UTF8: u32 = 65001;
        [0, UTF8].contains(&self.page)
    }
}

impl<W: Write> Write for Coded<W> {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        if self.is_utf8() || text.is_ascii() {
            self.out.write_all(text)?;
            return Ok(text.len());
        }
        self.translate(text)?;
        Ok(text.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

impl<W: Write> Coded<W> {
    #[cfg(not(windows))]
    fn translate(&mut self, _: &[u8]) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    #[cfg(windows)]
    fn translate(&mut self, text: &[u8]) -> io::Result<()> {
        let units: Vec<u16> = String::from_utf8_lossy(text).encode_utf16().collect();
        // Nenhuma página gasta mais de três bytes por unidade.
        let mut out = vec![0u8; units.len() * 3];
        // SAFETY: os dois tamanhos são os dos buffers, e nenhum dos dois precisa terminar em zero.
        let len = unsafe {
            WideCharToMultiByte(
                self.page,
                0,
                units.as_ptr(),
                units.len() as i32,
                out.as_mut_ptr(),
                out.len() as i32,
                std::ptr::null(),
                std::ptr::null_mut(),
            )
        };
        if len <= 0 {
            return Err(io::Error::last_os_error());
        }
        self.out.write_all(&out[..len as usize])
    }
}

/// Grava num arquivo que só aparece com o nome dele depois de inteiro.
pub fn save(path: &Path, write: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> io::Result<()> {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let draft = PathBuf::from(name);
    let write = || {
        let mut out = io::BufWriter::new(std::fs::File::create(&draft)?);
        write(&mut out)?;
        out.flush()?;
        drop(out);
        std::fs::rename(&draft, path)
    };
    let result = write();
    if result.is_err() {
        _ = std::fs::remove_file(&draft);
    }
    result
}

/// O mesmo com os caminhos do Linux e com as palavras separadas pelo terminal dele.
#[cfg(all(test, any(unix, snout_unix)))]
mod slash_tests {
    use super::*;

    fn asked(words: &[&str]) -> Wish {
        let words = words.iter().map(|word| word.to_string());
        read_args(words).unwrap_or_else(|wrong| panic!("{wrong:?}"))
    }

    #[test]
    fn palavras_chegam_sem_as_aspas() {
        for (words, wanted) in [
            (&["foto", "praia"][..], "foto praia"),
            (&["nota fiscal", "ext:pdf"], r#""nota fiscal" ext:pdf"#),
            (&["!nota fiscal"], r#"!"nota fiscal""#),
            (&["conteúdo:nota fiscal"], r#"conteúdo:"nota fiscal""#),
            (&["foto|vídeo"], "foto|vídeo"),
            (&["tamanho:>1gb foto"], "tamanho:>1gb foto"),
            (&[r#"ext:pdf "nota fiscal""#], r#"ext:pdf "nota fiscal""#),
            (&["/home/ana/", "praia"], "/home/ana/ praia"),
            (&["/home/ana/Meus dados/"], r#""/home/ana/Meus dados/""#),
            (&["-search", "ext:pdf contrato"], "ext:pdf contrato"),
            (&["-r", "^a b"], r#"regex:"^a b""#),
            (&["foto", "-ad"], "foto pasta:"),
            // O que é opção do `dir` no Windows aqui é um caminho.
            (&["/ad", "/o-s"], "/ad /o-s"),
        ] {
            assert_eq!(asked(words).text, wanted, "{words:?}");
        }
        assert_eq!(asked(&[]), Wish::default());
        let wrong = read_args(["-filelist", "x.efu"].map(String::from));
        assert_eq!(wrong, Err(Wrong::Option("-filelist".into())));
    }

    #[cfg(unix)]
    #[test]
    fn pasta_vira_uma_exigencia_da_busca() {
        assert_eq!(
            asked(&["praia", "-path", "/nada/aqui"]).text,
            r#""/nada/aqui/" praia"#
        );
        assert_eq!(asked(&["-path", "/"]).text, r#""/""#);
        assert_eq!(asked(&["-parent", "/nada/"]).text, r#"parent:"/nada/""#);
        let folder = std::env::temp_dir().join(format!("snout-linha-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("de verdade/dentro")).unwrap();
        std::os::unix::fs::symlink("de verdade", folder.join("atalho")).unwrap();
        let real = std::fs::canonicalize(&folder).unwrap();
        let link = folder.join("atalho/dentro/..");
        let wanted = format!("\"{}/de verdade/\"", real.display());
        let text = asked(&["-path", link.to_str().unwrap()]).text;
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(text, wanted);
    }

    fn written(words: &[&str]) -> Vec<u8> {
        let row = |name: &[u8], folder: &str, is_dir| Row {
            name: name.into(),
            folder: folder.into(),
            is_dir,
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut sheet = Sheet::new(&mut out, &asked(words), true).unwrap();
        for row in [
            row(b"", "", true),
            // Sumiu do disco depois da busca.
            Row::default(),
            row(b"etc", "", true),
            row(b"a\xE7\xE3o.txt", "/home/ana", false),
        ] {
            sheet.put(&row, &[]).unwrap();
        }
        assert_eq!(sheet.count, 3);
        sheet.end().unwrap();
        out
    }

    #[test]
    fn nome_que_nao_e_texto_sai_como_e() {
        assert_eq!(written(&[]), b"/\n/etc\n/home/ana/a\xE7\xE3o.txt\n");
        assert_eq!(written(&["-name"]), b"\netc\na\xE7\xE3o.txt\n");
        let sheet = "path,type\n/,folder\n/etc,folder\n/home/ana/a\u{FFFD}\u{FFFD}o.txt,document\n";
        assert_eq!(
            written(&["-csv", "-columns", "path,type"]),
            sheet.as_bytes()
        );
        let json =
            "[\n{\"name\":\"\"},\n{\"name\":\"etc\"},\n{\"name\":\"a\u{FFFD}\u{FFFD}o.txt\"}\n]\n";
        assert_eq!(written(&["-json", "-name"]), json.as_bytes());
    }
}

/// As linhas e os caminhos daqui são os do Windows.
#[cfg(all(test, not(any(unix, snout_unix))))]
mod tests {
    use super::*;

    fn asked(line: &str) -> Wish {
        read(&format!("snout-cli {line}")).unwrap_or_else(|wrong| panic!("{line}: {wrong:?}"))
    }

    #[test]
    fn busca_chega_como_no_campo() {
        for (line, wanted) in [
            ("foto praia", "foto praia"),
            ("  foto   praia ", "foto praia"),
            (r#""nota fiscal" ext:pdf"#, r#""nota fiscal" ext:pdf"#),
            (r#"conteúdo:"nota fiscal""#, r#"conteúdo:"nota fiscal""#),
            // O PowerShell põe as aspas em volta de tudo.
            (r#""conteúdo:nota fiscal""#, r#"conteúdo:"nota fiscal""#),
            (r#""!nota fiscal""#, r#"!"nota fiscal""#),
            // As aspas eram só para o terminal.
            (r#""foto|vídeo""#, "foto|vídeo"),
            (r#""tamanho:>1gb foto""#, "tamanho:>1gb foto"),
            (r#""*.jpg""#, "*.jpg"),
            (r#""ext:pdf \"nota fiscal\"""#, r#"ext:pdf "nota fiscal""#),
            (r#"\"nota fiscal\""#, r#""nota fiscal""#),
            (r#"""nota fiscal"""#, r#""nota fiscal""#),
            (r#""""nota fiscal""""#, r#""nota fiscal""#),
            (r#""C:\Meus dados\" foto"#, r#""C:\Meus dados\" foto"#),
            (r"C:\Fotos\ praia", r"C:\Fotos\ praia"),
            (r#""" foto"#, "foto"),
            (r#"-search "ext:pdf contrato""#, "ext:pdf contrato"),
            ("foto /ad", "foto pasta:"),
            ("/A-D foto", "arquivo: foto"),
            ("/ah-s foto", "attrib:h!s foto"),
            (r"-parent C:\Fotos praia", r#"parent:"C:\Fotos\" praia"#),
            (r#"-r "^a b|\"c$" foto"#, r#"regex:"^a b|\x22c$" foto"#),
            ("-regex ^foto", r#"regex:"^foto""#),
        ] {
            assert_eq!(asked(line).text, wanted, "{line}");
        }
        assert_eq!(read("").unwrap(), Wish::default());
        assert_eq!(read(r#""C:\Program Files\x.exe""#).unwrap().text, "");
        assert_eq!(read(r#""C:\a b\x.exe" foto"#).unwrap().text, "foto");
    }

    #[test]
    fn pasta_vira_uma_exigencia_da_busca() {
        assert_eq!(asked(r"praia -path C:\Fotos").text, r#""C:\Fotos\" praia"#);
        let line = r#"-path "D:\Meus dados\" x"#;
        assert_eq!(asked(line).text, r#""D:\Meus dados\" x"#);
        assert_eq!(asked(r"-path c:").text, r#""c:\""#);
        assert_eq!(asked(r"-path c:\").text, r#""c:\""#);
        let here = std::env::current_dir().unwrap();
        let here = here.to_str().unwrap().trim_end_matches('\\');
        assert_eq!(asked("-path .").text, format!("\"{here}\\\""));
        assert_eq!(asked("-path src").text, format!("\"{here}\\src\\\""));
    }

    #[test]
    fn opcoes_sao_entendidas() {
        let wish = asked("-n 10 --offset 5 -sort size -filter imagens -JSON foto -no-result-error");
        assert_eq!(
            (wish.most, wish.skip, wish.fails_empty),
            (Some(10), 5, true)
        );
        assert_eq!(wish.sort, Some((Sort::By(Order::Size), true)));
        assert_eq!(
            (wish.kind, wish.format),
            (Some(Kind::Picture), Format::Json)
        );
        for (line, sort) in [
            ("-sort name", (Sort::By(Order::Name), false)),
            ("-sort name-descending", (Sort::By(Order::Name), true)),
            ("-sort tamanho-ascending", (Sort::By(Order::Size), false)),
            ("-sort dm -ascending", (Sort::By(Order::Modified), false)),
            ("-descending", (Sort::By(Order::Name), true)),
            ("-s", (Sort::By(Order::Path), false)),
            ("-sort dc", (Sort::By(Order::Created), true)),
            ("-sort date-accessed", (Sort::By(Order::Accessed), true)),
            ("-sort rc-ascending", (Sort::By(Order::Seen), false)),
            ("-sort atributos", (Sort::By(Order::Attributes), false)),
            ("-sort-size", (Sort::By(Order::Size), true)),
            (
                "-sort-date-created-ascending",
                (Sort::By(Order::Created), false),
            ),
            ("/o-s", (Sort::By(Order::Size), true)),
            ("/od", (Sort::By(Order::Modified), false)),
            (
                "-sort largura",
                (Sort::Field(property::WIDTH.into()), false),
            ),
            (
                "-sort run-count-descending",
                (Sort::Field(property::RUNS.into()), true),
            ),
        ] {
            assert_eq!(asked(line).sort, Some(sort), "{line}");
        }
        for (word, kind) in KINDS {
            assert_eq!(asked(&format!("-filter {word}")).kind, kind);
        }
        assert_eq!(asked("-filter Vídeos").kind, Some(Kind::Video));
        let wish = asked(r#"-export-csv "C:\a b.csv" -new-window"#);
        assert_eq!(wish.file, Some(r"C:\a b.csv".into()));
        assert_eq!((wish.format, wish.place), (Format::Csv, Place::Window));
        let wish = asked(r"-filelist C:\a.efu -export-efu D:\b.efu");
        assert_eq!(wish.list, Some(r"C:\a.efu".into()));
        assert_eq!(
            (wish.file, wish.format),
            (Some(r"D:\b.efu".into()), Format::Efu)
        );
        assert_eq!(asked("-get-result-count").show, Show::Count);
        assert_eq!(asked("/?").show, Show::Help);
    }

    #[test]
    fn colunas_pedidas_uma_a_uma_ou_numa_lista() {
        assert_eq!(asked("foto").shown(), [Column::Path]);
        assert_eq!(asked("foto -csv").shown().len(), 4);
        let sized = [Column::Size, Column::Modified, Column::Path];
        assert_eq!(asked("-size -dm foto").shown(), sized);
        assert_eq!(asked("-name -size").shown(), [Column::Name, Column::Size]);
        let fields = |names: &[&str]| -> Vec<Column> {
            let field = |name: &&str| Column::Field(name.to_string());
            names.iter().map(field).collect()
        };
        assert_eq!(
            asked(r#"-columns "largura, md5;system.author""#).shown(),
            fields(&[property::WIDTH, property::MD5, "system.author"])
        );
        assert_eq!(asked("-date-run -columns name").shown().len(), 2);
        let index = [
            Column::Created,
            Column::Accessed,
            Column::Seen,
            Column::Attributes,
            Column::Path,
        ];
        assert_eq!(asked("-dc -da -rc -attribs").shown(), index);
        let words = "criação,date-accessed,date-recently-changed,atributos,caminho";
        assert_eq!(asked(&format!("-columns {words}")).shown(), index);
        // O nome do Windows para o que o índice já sabe não faz abrir arquivo nenhum.
        let words = "system.datecreated,system.dateaccessed,rc,system.fileattributes,path";
        assert_eq!(asked(&format!("-columns {words}")).shown(), index);
        let sort = asked("-sort System.Size").sort;
        assert_eq!(sort, Some((Sort::By(Order::Size), true)));
    }

    #[test]
    fn jeitos_de_comparar_sao_os_do_es() {
        for (line, wanted) in [
            ("-i", Manner::Case),
            ("-case", Manner::Case),
            ("-a", Manner::Accents),
            ("-diacritics", Manner::Accents),
            ("-w", Manner::Words),
            ("-ww", Manner::Words),
            ("-whole-words", Manner::Words),
            ("-p", Manner::Path),
            ("-match-path", Manner::Path),
        ] {
            let wish = asked(&format!("{line} {line} foto"));
            assert_eq!(wish.manners, Manners::NONE.with(wanted), "{line}");
            assert_eq!(wish.text, "foto");
        }
        assert_eq!(asked("foto").manners, Manners::NONE);
    }

    #[test]
    fn o_que_nao_da_para_entender_e_dito() {
        let wrong = |line: &str| read(&format!("x {line}")).unwrap_err();
        assert_eq!(wrong("-nada foto"), Wrong::Option("-nada".into()));
        for (line, name) in [
            ("-n", "-n"),
            ("-n muitos", "-n"),
            ("-n -5", "-n"),
            ("-sort cor", "-sort"),
            ("-r", "-r"),
            ("-parent", "-parent"),
            ("-filter azul", "-filter"),
            ("-columns nome,cor", "-columns"),
            ("-export-csv", "-export-csv"),
            (r#"-path """#, "-path"),
        ] {
            assert_eq!(wrong(line), Wrong::Value(name.into()), "{line}");
        }
    }

    fn rows() -> Vec<Row> {
        let row = |name: &str, folder: &str, is_dir, size| Row {
            is_dir,
            size,
            name: name.into(),
            folder: folder.into(),
            attributes: if is_dir { 6 } else { 0 },
            ..Default::default()
        };
        vec![
            row("ação, 1.JPG", r"C:\Fotos", false, 1536),
            // Sumiu do disco depois da busca.
            Row::default(),
            row("D:", "", true, 9),
        ]
    }

    fn written(line: &str, facts: &[Fact]) -> String {
        let mut out = Vec::new();
        let wish = asked(line);
        let mut sheet = Sheet::new(&mut out, &wish, wish.is_utf8).unwrap();
        for row in rows() {
            sheet.put(&row, facts).unwrap();
        }
        assert_eq!(sheet.count, 2);
        sheet.end().unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn lista_sai_em_cada_formato() {
        assert_eq!(written("", &[]), "C:\\Fotos\\ação, 1.JPG\r\nD:\\\r\n");
        assert_eq!(
            written("-size", &[]),
            "           1536  C:\\Fotos\\ação, 1.JPG\r\n              9  D:\\\r\n"
        );
        assert_eq!(
            written("-csv", &[]),
            "path,type,size,modified\r\n\"C:\\Fotos\\ação, 1.JPG\",picture,1536,\r\nD:\\,folder,9,\r\n"
        );
        assert_eq!(
            written("-csv -name -dc -da -rc -attrib", &[]),
            "name,created,accessed,changed,attributes\r\n\"ação, 1.JPG\",,,,N\r\nD:,,,,HSD\r\n"
        );
        assert_eq!(
            written("-tsv -no-header -name -ext", &[]),
            "ação, 1.JPG\tJPG\r\nD:\t\r\n"
        );
        assert_eq!(
            written("-json -utf8", &[]),
            "[\r\n{\"path\":\"C:\\\\Fotos\\\\ação, 1.JPG\",\"type\":\"picture\",\"size\":1536,\"modified\":null},\r\n{\"path\":\"D:\\\\\",\"type\":\"folder\",\"size\":9,\"modified\":null}\r\n]\r\n"
        );
        assert_eq!(
            written("-efu", &[]),
            format!(
                "{}\r\n\"C:\\Fotos\\ação, 1.JPG\",1536,,,128\r\nD:\\,9,,,22\r\n",
                efu::HEADER
            )
        );
        let empty = Sheet::new(Vec::new(), &asked("-json"), true).unwrap();
        assert_eq!(empty.out, b"[");
    }

    #[test]
    fn propriedade_sai_com_o_tipo_dela() {
        let facts = [
            Fact {
                value: Value::Number(1920.0),
                shown: "1920 pixels".into(),
            },
            Fact {
                value: Value::Date(1_718_452_800),
                shown: String::new(),
            },
            Fact::default(),
        ];
        let line = "-name -width -date-taken -artist";
        let read = |format: &str| {
            let all = written(&format!("{line} {format}"), &facts);
            all.lines()
                .find(|line| line.contains("JPG"))
                .unwrap()
                .to_owned()
        };
        let text = read("");
        assert!(
            text.contains("  1920 pixels  ") && text.contains("  2024-06-1"),
            "{text}"
        );
        assert!(read("-csv").starts_with("\"ação, 1.JPG\",1920,2024-06-1"));
        assert!(read("-csv").ends_with(','));
        let json = read("-json");
        assert!(json.contains("\"Snout.Width\":1920,"), "{json}");
        assert!(
            json.contains("\"System.Photo.DateTaken\":\"2024-06-1"),
            "{json}"
        );
        assert!(json.contains("T") && json.contains("\"System.Music.Artist\":null}"));
        assert!(json.contains("a\\u00e7\\u00e3o"), "{json}");
    }

    /// Por dentro as dimensões são um número só, com um resto que ninguém pediu para ver.
    #[test]
    fn dimensoes_saem_como_se_escreve() {
        let facts = [Fact {
            value: Value::Number(property::area(48.0, 32.0)),
            shown: "48 x 32".into(),
        }];
        for (format, wanted) in [
            ("-csv", "\"ação, 1.JPG\",48 x 32"),
            ("-json", "\"Snout.Dimensions\":\"48 x 32\"}"),
        ] {
            let all = written(&format!("-name -dimensions {format}"), &facts);
            assert!(all.contains(wanted), "{all}");
        }
    }

    #[test]
    fn saida_segue_a_pagina_de_codigo() {
        let coded = |page, text: &str| {
            let mut out = Coded {
                out: Vec::new(),
                page,
            };
            out.write_all(text.as_bytes()).unwrap();
            out.out
        };
        assert_eq!(coded(850, "ação"), [b'a', 0x87, 0xC6, b'o']);
        assert_eq!(coded(1252, "ação"), [b'a', 0xE7, 0xE3, b'o']);
        for page in [0, 65001] {
            assert_eq!(coded(page, "ação"), "ação".as_bytes());
        }
    }

    #[test]
    fn arquivo_so_aparece_inteiro() {
        let path = std::env::temp_dir().join(format!("snout-linha-{}.csv", std::process::id()));
        std::fs::write(&path, "antes").unwrap();
        let failed = save(&path, |out| {
            out.write_all(b"metade")?;
            Err(io::ErrorKind::Interrupted.into())
        });
        assert!(failed.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "antes");
        save(&path, |out| out.write_all(b"inteiro")).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "inteiro");
        std::fs::remove_file(&path).unwrap();
    }
}
