//! Dar nome novo a vários itens de uma vez: o que cada um vai se chamar, o que impede, e em que ordem fazer as trocas.
//!
//! O modelo usa `<` e `>` em volta das partes que mudam de um item para outro, porque são letras que o Windows não aceita em nome nenhum. No Linux elas valem num nome, mas quase ninguém as usa, e o modelo é o mesmo nos dois.

use crate::captures::Regex;
use snout::build::EPOCH;
use snout::calendar::clock_of;
use snout::fold::{folded, folded_with_places};
use snout::kind::extension;
use snout::protocol::Row;
use snout::slash::{self, IS_UNIX, SLASH};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// O que o sistema não aceita em nome de arquivo.
pub const FORBIDDEN: &str = if IS_UNIX { "/\0" } else { "\\/:*?\"<>|" };
/// O maior nome que o disco guarda: no NTFS em unidades de UTF-16, no Linux em bytes.
const LONGEST: usize = 255;
/// Uma expressão pode ser aceita e ainda assim levar uma eternidade em milhares de nomes.
const PATIENCE: Duration = Duration::from_secs(1);
/// Com uma numeração maior que isto o nome seria quase só zeros.
const WIDEST: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    Same,
    Upper,
    Lower,
    /// A primeira letra de cada palavra, ou só a do começo.
    Title,
    Sentence,
}

/// Que parte de um texto usar, e com que letras.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    /// Da letra tal até a letra tal, contando de 1. Negativo conta do fim.
    part: Option<(i32, i32)>,
    case: Case,
}

impl Shape {
    fn apply(self, text: &str) -> String {
        let letters: Vec<char> = text.chars().collect();
        let count = letters.len() as i32;
        let (first, last) = match self.part {
            None => (1, count),
            Some((first, last)) if first < 0 => (count + first + 1, last),
            Some(part) => part,
        };
        let (first, last) = (first.max(1), last.min(count));
        let part: String = if first <= last {
            letters[first as usize - 1..last as usize].iter().collect()
        } else {
            String::new()
        };
        match self.case {
            Case::Same => part,
            Case::Upper => part.to_uppercase(),
            Case::Lower => part.to_lowercase(),
            Case::Title | Case::Sentence => {
                let mut is_first = true;
                let mut out = String::new();
                for c in part.chars() {
                    if is_first && c.is_alphanumeric() {
                        out.extend(c.to_uppercase());
                        is_first = false;
                    } else {
                        out.extend(c.to_lowercase());
                        // O apóstrofo faz parte da palavra.
                        let ends = !c.is_alphanumeric() && !matches!(c, '\'' | '’');
                        is_first |= self.case == Case::Title && ends;
                    }
                }
                out
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Time {
    Date,
    Year,
    Month,
    Day,
    Hour,
    Minute,
    Second,
}

#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Text(String),
    Name(Shape),
    Extension(Shape),
    Folder(Shape),
    Number { first: u64, step: u64, wide: usize },
    Time(Time),
}

/// As partes, nas duas línguas. A primeira de cada par é a que a tela escreve.
const WORDS: [(&str, &str, Piece); 10] = [
    ("nome", "name", Piece::Name(PLAIN)),
    ("ext", "ext", Piece::Extension(PLAIN)),
    ("pasta", "folder", Piece::Folder(PLAIN)),
    ("data", "date", Piece::Time(Time::Date)),
    ("ano", "year", Piece::Time(Time::Year)),
    ("mes", "month", Piece::Time(Time::Month)),
    ("dia", "day", Piece::Time(Time::Day)),
    ("hora", "hour", Piece::Time(Time::Hour)),
    ("minuto", "minute", Piece::Time(Time::Minute)),
    ("segundo", "second", Piece::Time(Time::Second)),
];
const PLAIN: Shape = Shape {
    part: None,
    case: Case::Same,
};
const CASES: [(&str, &str, Case); 4] = [
    ("maiusculas", "upper", Case::Upper),
    ("minusculas", "lower", Case::Lower),
    ("titulo", "title", Case::Title),
    ("frase", "sentence", Case::Sentence),
];

impl Piece {
    /// O que está entre `<` e `>`.
    fn read(text: &str) -> Option<Self> {
        let text = String::from_utf8(folded(text.as_bytes())).ok()?;
        let text = text.trim();
        if text.starts_with(|c: char| c.is_ascii_digit()) {
            let (first, step) = text.split_once('+').unwrap_or((text, "1"));
            let is_number = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
            return (is_number(first) && first.len() <= WIDEST).then_some(Self::Number {
                first: first.parse().ok()?,
                step: step.parse().ok()?,
                wide: first.len(),
            });
        }
        let mut words = text.split(':').map(str::trim);
        let word = words.next()?;
        let (_, _, piece) = WORDS.iter().find(|w| w.0 == word || w.1 == word)?;
        let mut piece = piece.clone();
        for how in words {
            let (Self::Name(shape) | Self::Extension(shape) | Self::Folder(shape)) = &mut piece
            else {
                return None;
            };
            match CASES.iter().find(|case| case.0 == how || case.1 == how) {
                Some(case) => shape.case = case.2,
                None => shape.part = Some(read_part(how)?),
            }
        }
        Some(piece)
    }
}

/// `3`, `1-3`, `4-` ou `-3`, que são as três últimas.
fn read_part(text: &str) -> Option<(i32, i32)> {
    let number = |t: &str| t.parse::<u16>().ok().filter(|n| *n > 0).map(i32::from);
    match text.split_once('-') {
        None => number(text).map(|n| (n, n)),
        Some(("", last)) => number(last).map(|n| (-n, i32::MAX)),
        Some((first, "")) => number(first).map(|n| (n, i32::MAX)),
        Some((first, last)) => Some((number(first)?, number(last)?)),
    }
}

/// O que a pessoa pediu, como ela escreveu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recipe {
    pub template: String,
    pub find: String,
    pub with: String,
    pub is_regex: bool,
    /// A troca olha também a extensão.
    pub is_whole: bool,
}

/// O que não deu para entender.
#[derive(Debug, PartialEq)]
pub enum Wrong {
    Piece(String),
    Find,
}

enum Find {
    Nothing,
    Plain(Vec<u8>),
    Regex(Regex),
}

fn template(text: &str) -> Result<Vec<Piece>, Wrong> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(['<', '>']) {
        let wrong = || Wrong::Piece(rest[start..].to_owned());
        let inside = rest[start..].strip_prefix('<').ok_or_else(wrong)?;
        let end = inside.find('>').ok_or_else(wrong)?;
        if start > 0 {
            out.push(Piece::Text(rest[..start].to_owned()));
        }
        let piece = Piece::read(&inside[..end]);
        out.push(piece.ok_or_else(|| Wrong::Piece(format!("<{}>", &inside[..end])))?);
        rest = &inside[end + 1..];
    }
    if !rest.is_empty() {
        out.push(Piece::Text(rest.to_owned()));
    }
    Ok(out)
}

/// O nome sem a extensão, e ela. O ponto de uma pasta faz parte do nome, e em `.gitignore` não sobraria nada.
fn split(name: &str, is_dir: bool) -> (&str, &str) {
    let extension = extension(name.as_bytes()).len();
    let end = name.len() - extension;
    if is_dir || extension == 0 || end <= 1 {
        (name, "")
    } else {
        (&name[..end - 1], &name[end..])
    }
}

/// Sem ligar para maiúsculas nem acentos, como na busca.
fn replace(text: &str, find: &[u8], with: &str) -> String {
    let (plain, places) = folded_with_places(text.as_bytes());
    let (mut out, mut from) = (String::new(), 0);
    for at in memchr::memmem::find_iter(&plain, find) {
        let (start, end) = (places[at], places[at + find.len()]);
        // Uma letra só que vira duas, como o ß, pode ter ficado pela metade.
        if start < from || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            continue;
        }
        out.push_str(&text[from..start]);
        out.push_str(with);
        from = end;
    }
    out + &text[from..]
}

/// O nome que vale: o Windows ignora espaço e ponto no fim, e com eles o nome pareceria outro. No Linux eles fazem parte do nome.
pub fn tidy(name: &str) -> &str {
    if IS_UNIX {
        return name;
    }
    name.trim_start().trim_end_matches([' ', '.'])
}

impl Recipe {
    /// O nome novo de cada um, na ordem em que vieram, que é a da numeração.
    pub fn names(&self, rows: &[Row]) -> Result<Vec<String>, Wrong> {
        let pieces = template(&self.template)?;
        let find = if self.find.is_empty() {
            Find::Nothing
        } else if self.is_regex {
            Find::Regex(Regex::new(&self.find).ok_or(Wrong::Find)?)
        } else {
            Find::Plain(folded(self.find.as_bytes()))
        };
        let has_extension = pieces.iter().any(|p| matches!(p, Piece::Extension(_)));
        let name = |(at, row): (usize, &Row)| {
            // Um nome que nem é texto fica como está, porque escrevê-lo de novo o estragaria.
            let Ok(old) = str::from_utf8(&row.name) else {
                return String::from_utf8_lossy(&row.name).into_owned();
            };
            let (stem, extension) = if self.is_whole {
                (old, "")
            } else {
                split(old, row.is_dir)
            };
            let changed = match &find {
                Find::Nothing => stem.to_owned(),
                Find::Plain(find) => replace(stem, find, &self.with),
                Find::Regex(regex) => regex.replace(stem, &self.with),
            };
            let (stem, extension) = if self.is_whole {
                split(&changed, row.is_dir)
            } else {
                (&changed[..], extension)
            };
            let mut out = String::new();
            for piece in &pieces {
                piece.write(&mut out, at as u64, row, stem, extension);
            }
            if !has_extension && !extension.is_empty() {
                out = format!("{out}.{extension}");
            }
            // O ponto era para a extensão que ele não tem.
            if extension.is_empty() && matches!(pieces.last(), Some(Piece::Extension(_))) {
                out.truncate(out.strip_suffix('.').unwrap_or(&out).len());
            }
            tidy(&out).to_owned()
        };
        let start = Instant::now();
        let mut out = Vec::with_capacity(rows.len());
        for pair in rows.iter().enumerate() {
            out.push(name(pair));
            if start.elapsed() > PATIENCE {
                return Err(Wrong::Find);
            }
        }
        Ok(out)
    }
}

impl Piece {
    fn write(&self, out: &mut String, at: u64, row: &Row, stem: &str, extension: &str) {
        match self {
            Self::Text(text) => out.push_str(text),
            Self::Name(shape) => out.push_str(&shape.apply(stem)),
            Self::Extension(shape) => out.push_str(&shape.apply(extension)),
            Self::Folder(shape) => {
                let folder = String::from_utf8_lossy(&row.folder);
                let mut name = folder.rsplit(SLASH).next().unwrap_or("");
                // Num disco do Windows não há nome de pasta, só a letra.
                if !IS_UNIX {
                    name = name.trim_end_matches(':');
                }
                out.push_str(&shape.apply(name));
            }
            Self::Number { first, step, wide } => {
                let number = first.saturating_add(step.saturating_mul(at));
                out.push_str(&format!("{number:0wide$}"));
            }
            Self::Time(time) => {
                let ticks = (u64::from(row.modified) + EPOCH) * 10_000_000;
                let Some([year, month, day, hour, minute, second]) = clock_of(ticks) else {
                    return;
                };
                out.push_str(&match time {
                    Time::Date => format!("{year:04}-{month:02}-{day:02}"),
                    Time::Year => format!("{year:04}"),
                    Time::Month => format!("{month:02}"),
                    Time::Day => format!("{day:02}"),
                    Time::Hour => format!("{hour:02}"),
                    Time::Minute => format!("{minute:02}"),
                    Time::Second => format!("{second:02}"),
                });
            }
        }
    }
}

/// O que impede um nome de valer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flaw {
    Empty,
    Letter(char),
    /// `CON`, `NUL` e os outros que o Windows guarda para aparelhos. No Linux, os que querem dizer a própria pasta e a de cima.
    Reserved,
    TooLong,
    /// Dois dos escolhidos ficariam iguais.
    Twice,
    /// Já é de um item que não está entre os escolhidos.
    Taken,
}

fn is_reserved(name: &str) -> bool {
    if IS_UNIX {
        return matches!(name, "." | "..");
    }
    let base = name.split('.').next().unwrap_or("").trim_end();
    let base = base.to_ascii_uppercase();
    if ["CON", "PRN", "AUX", "NUL"].contains(&&*base) {
        return true;
    }
    let number = base.strip_prefix("COM").or(base.strip_prefix("LPT"));
    number.is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit() && n != "0")
}

fn flaw_of(name: &str) -> Option<Flaw> {
    let is_bad = |c: &char| FORBIDDEN.contains(*c) || (!IS_UNIX && c.is_control());
    let length = if IS_UNIX {
        name.len()
    } else {
        name.encode_utf16().count()
    };
    if name.trim().is_empty() {
        Some(Flaw::Empty)
    } else if let Some(letter) = name.chars().find(is_bad) {
        Some(Flaw::Letter(letter))
    } else if is_reserved(name) {
        Some(Flaw::Reserved)
    } else if length > LONGEST {
        Some(Flaw::TooLong)
    } else {
        None
    }
}

/// Se este nome é outro. Um que nem é texto nunca muda, porque o que [`Recipe::names`] devolve para ele só serve para mostrar.
pub fn is_changed(row: &Row, name: &str) -> bool {
    str::from_utf8(&row.name).is_ok_and(|old| old != name)
}

/// Um caminho como o sistema o compara. Para o Windows, dois nomes que só diferem em maiúsculas são o mesmo.
fn key(row: &Row, name: &[u8]) -> Vec<u8> {
    let path = Row {
        name: name.to_vec(),
        ..row.clone()
    }
    .path();
    if IS_UNIX {
        return path;
    }
    String::from_utf8_lossy(&path).to_lowercase().into_bytes()
}

/// O que há de errado com cada nome novo. `exists` diz se já há algo no disco com aquele caminho.
pub fn check(rows: &[Row], names: &[String], exists: impl Fn(&[u8]) -> bool) -> Vec<Option<Flaw>> {
    let mut wanted: HashMap<Vec<u8>, u32> = HashMap::new();
    let mut leaving = HashSet::new();
    for (row, name) in rows.iter().zip(names) {
        *wanted.entry(key(row, name.as_bytes())).or_default() += 1;
        if is_changed(row, name) {
            leaving.insert(key(row, &row.name));
        }
    }
    let flaw = |(row, name): (&Row, &String)| {
        if !is_changed(row, name) {
            return None;
        }
        flaw_of(name).or_else(|| {
            let to = key(row, name.as_bytes());
            if wanted[&to] > 1 {
                Some(Flaw::Twice)
            } else {
                let path = Row {
                    name: name.clone().into(),
                    ..row.clone()
                };
                (!leaving.contains(&to) && exists(&path.path())).then_some(Flaw::Taken)
            }
        })
    };
    rows.iter().zip(names).map(flaw).collect()
}

/// Uma troca de nome: o caminho naquele momento e o nome que ele passa a ter.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub path: Vec<u8>,
    pub name: Vec<u8>,
}

impl Step {
    fn of(row: &Row, from: &[u8], to: &[u8]) -> Self {
        let from = Row {
            name: from.to_vec(),
            ..row.clone()
        };
        Self {
            path: from.path(),
            name: to.to_vec(),
        }
    }

    /// Onde o item fica depois desta troca.
    pub fn target(&self) -> Vec<u8> {
        let end = self.path.iter().rposition(|b| *b == slash::BYTE);
        let folder = end.map_or(&[][..], |end| &self.path[..=end]);
        [folder, &self.name].concat()
    }

    /// A troca que desfaz esta.
    pub fn back(&self) -> Self {
        let end = self.path.iter().rposition(|b| *b == slash::BYTE);
        Self {
            path: self.target(),
            name: self.path[end.map_or(0, |end| end + 1)..].to_vec(),
        }
    }
}

/// As trocas numa ordem em que nenhuma esbarra no nome que outra ainda vai largar. Quando dois ou mais querem o lugar um do outro, um deles passa por um nome provisório, que sai de `spare`.
pub fn steps(rows: &[Row], names: &[String], mut spare: impl FnMut() -> String) -> Vec<Step> {
    let depth = |row: &Row| row.folder.iter().filter(|b| **b == slash::BYTE).count();
    let changed = |at: &usize| is_changed(&rows[*at], &names[*at]);
    let mut left: Vec<usize> = (0..rows.len()).filter(changed).collect();
    // O que está dentro vem antes da pasta, senão o caminho dele já seria outro.
    left.sort_by_key(|at| std::cmp::Reverse(depth(&rows[*at])));
    let mut out = Vec::new();
    for group in left.chunk_by(|a, b| depth(&rows[*a]) == depth(&rows[*b])) {
        let owner = |at: &usize| (key(&rows[*at], &rows[*at].name), *at);
        let owners: HashMap<Vec<u8>, usize> = group.iter().map(owner).collect();
        let mut done = HashSet::new();
        let mut last = Vec::new();
        for first in group {
            let mut chain = Vec::new();
            let mut next = Some(*first);
            let mut is_ring = false;
            while let Some(at) = next {
                if chain.first() == Some(&at) {
                    is_ring = chain.len() > 1;
                    break;
                }
                if !done.insert(at) {
                    break;
                }
                chain.push(at);
                next = owners.get(&key(&rows[at], names[at].as_bytes())).copied();
            }
            let step = |at: usize| Step::of(&rows[at], &rows[at].name, names[at].as_bytes());
            if is_ring {
                let (row, name) = (&rows[chain[0]], spare());
                out.push(Step::of(row, &row.name, name.as_bytes()));
                last.push(Step::of(row, name.as_bytes(), names[chain[0]].as_bytes()));
                chain.remove(0);
            }
            out.extend(chain.into_iter().rev().map(step));
        }
        out.append(&mut last);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::calendar::day;

    /// Os caminhos destes testes são escritos como no Windows. No Linux eles perdem a letra do disco e trocam de barra.
    fn way(path: &str) -> String {
        if IS_UNIX {
            path.trim_start_matches("C:").replace('\\', "/")
        } else {
            path.to_owned()
        }
    }

    fn row(folder: &str, name: &str, is_dir: bool) -> Row {
        Row {
            folder: way(folder).into(),
            name: name.into(),
            is_dir,
            // Meio-dia, para o fuso não trocar o dia.
            modified: (day(2024, 6, 5).unwrap() * 86_400 + 43_200) as u32,
            ..Default::default()
        }
    }

    fn files(names: &[&str]) -> Vec<Row> {
        let file = |name: &&str| row(r"C:\fotos\Praia Grande", name, false);
        names.iter().map(file).collect()
    }

    #[test]
    fn modelo_monta_o_nome_com_as_partes() {
        let rows = files(&["férias NO mar.JPG", "b.tar.gz", "LEIAME"]);
        for (template, wanted) in [
            ("<nome>", ["férias NO mar.JPG", "b.tar.gz", "LEIAME"]),
            ("foto <001>", ["foto 001.JPG", "foto 002.gz", "foto 003"]),
            ("<9>-<nome:1-3>", ["9-fér.JPG", "10-b.t.gz", "11-LEI"]),
            ("<10+5>", ["10.JPG", "15.gz", "20"]),
            ("<name:-3>", ["mar.JPG", "tar.gz", "AME"]),
            ("<nome:2->", ["érias NO mar.JPG", ".tar.gz", "EIAME"]),
            (
                "<NOME:maiúsculas>",
                ["FÉRIAS NO MAR.JPG", "B.TAR.gz", "LEIAME"],
            ),
            ("<nome:título>", ["Férias No Mar.JPG", "B.Tar.gz", "Leiame"]),
            (
                "<nome:sentence>.<ext:lower>",
                ["Férias no mar.jpg", "B.tar.gz", "Leiame"],
            ),
            (
                "<pasta:1-5> <data>",
                [
                    "Praia 2024-06-05.JPG",
                    "Praia 2024-06-05.gz",
                    "Praia 2024-06-05",
                ],
            ),
            (
                "<ano><mês><dia>_<1>",
                ["20240605_1.JPG", "20240605_2.gz", "20240605_3"],
            ),
        ] {
            let recipe = Recipe {
                template: template.into(),
                ..Default::default()
            };
            assert_eq!(recipe.names(&rows).unwrap(), wanted, "{template}");
        }
        let tidied = if IS_UNIX { "  a. b . " } else { "a. b" };
        assert_eq!(tidy("  a. b . "), tidied);
        for (template, wrong) in [
            ("a<nada>b", "<nada>"),
            ("<data:upper>", "<data:upper>"),
            ("<nome", "<nome"),
            ("a>b", ">b"),
            ("<1x>", "<1x>"),
            ("<>", "<>"),
            ("<0000000000001>", "<0000000000001>"),
        ] {
            let recipe = Recipe {
                template: template.into(),
                ..Default::default()
            };
            assert_eq!(recipe.names(&rows), Err(Wrong::Piece(wrong.into())));
        }
    }

    #[test]
    fn troca_mexe_so_no_que_foi_pedido() {
        let rows = files(&["Ação (1).jpeg", "ação ação.jpeg", "v1.2"]);
        let names = |find: &str, with: &str, is_regex, is_whole| {
            let recipe = Recipe {
                template: "<nome>".into(),
                find: find.into(),
                with: with.into(),
                is_regex,
                is_whole,
            };
            recipe.names(&rows)
        };
        let wanted = ["fim (1).jpeg", "fim fim.jpeg", "v1.2"];
        assert_eq!(names("acao", "fim", false, false).unwrap(), wanted);
        let wanted = ["Ação (1).jpg", "ação ação.jpg", "v1.2"];
        assert_eq!(names("jpeg", "jpg", false, true).unwrap(), wanted);
        assert_eq!(
            names("jpeg", "jpg", false, false).unwrap()[0],
            "Ação (1).jpeg"
        );
        let wanted = ["1 Ação.jpeg", "ação ação.jpeg", "v1.2"];
        assert_eq!(
            names(r"^(.*) \((\d+)\)$", "$2 $1", true, false).unwrap(),
            wanted
        );
        assert_eq!(names("(", "", true, false), Err(Wrong::Find));
        let slow = Recipe {
            template: "<nome>".into(),
            find: "(a+)+b".into(),
            is_regex: true,
            ..Default::default()
        };
        let long = "a".repeat(200);
        assert_eq!(slow.names(&files(&vec![&long[..]; 5000])), Err(Wrong::Find));
        assert_eq!(names("(", "", false, false).unwrap()[0], "Ação 1).jpeg");
    }

    /// O Windows aceita num nome metade de um par de UTF-16, que não é letra nenhuma. Escrever o nome de novo trocaria essa metade por outra coisa.
    #[test]
    fn nome_que_nao_e_texto_fica_como_esta() {
        let mut rows = files(&["a.txt", "?", "c.txt"]);
        rows[1].name = b"b\xED\xA0\x80.txt".to_vec();
        for template in ["<nome>", "foto <1>", "<nome:maiusculas>"] {
            let recipe = Recipe {
                template: template.into(),
                ..Default::default()
            };
            let names = recipe.names(&rows).unwrap();
            assert!(!is_changed(&rows[1], &names[1]), "{template}");
            assert_eq!(check(&rows, &names, |_| true)[1], None);
            let steps = steps(&rows, &names, || unreachable!());
            assert!(steps.iter().all(|step| step.path != rows[1].path()));
            assert_eq!(steps.len(), if template == "<nome>" { 0 } else { 2 });
        }
    }

    #[test]
    fn nome_que_nao_vale_diz_por_que() {
        // O que só um dos sistemas recusa.
        let [there, here] = [!IS_UNIX, IS_UNIX].map(|is_it| move |flaw| is_it.then_some(flaw));
        for (name, wanted) in [
            ("a.txt", None),
            ("", Some(Flaw::Empty)),
            ("a/b", Some(Flaw::Letter('/'))),
            ("a:b", there(Flaw::Letter(':'))),
            ("a\tb", there(Flaw::Letter('\t'))),
            ("nul", there(Flaw::Reserved)),
            ("Com3.txt", there(Flaw::Reserved)),
            ("..", here(Flaw::Reserved)),
            ("...", None),
            ("COM0", None),
            ("comando", None),
        ] {
            assert_eq!(flaw_of(name), wanted, "{name}");
        }
        assert_eq!(flaw_of(&"e".repeat(255)), None);
        assert_eq!(flaw_of(&"é".repeat(255)), here(Flaw::TooLong));
        assert_eq!(flaw_of(&"é".repeat(256)), Some(Flaw::TooLong));
    }

    #[test]
    fn conflito_conta_o_disco_e_os_outros_escolhidos() {
        let rows = files(&["a.txt", "b.txt", "c.txt", "d.txt"]);
        let there = |path: &[u8]| {
            let path = path.rsplit(|b| *b == slash::BYTE).next().unwrap();
            path == b"e.txt" || path == b"B.txt"
        };
        // No Linux, maiúsculas diferentes são nomes diferentes.
        let twice = (!IS_UNIX).then_some(Flaw::Twice);
        let check = |names: [&str; 4]| super::check(&rows, &names.map(str::to_owned), there);
        // Trocar de lugar com outro escolhido não é conflito, nem só mudar as maiúsculas.
        assert_eq!(check(["b.txt", "a.txt", "c.txt", "D.txt"]), [None; 4]);
        assert_eq!(
            check(["e.txt", "b.txt", "x.txt", "X.TXT"]),
            [Some(Flaw::Taken), None, twice, twice]
        );
        // O dono do nome está entre os escolhidos, mas não vai sair dele.
        assert_eq!(
            check(["c.txt", "b.txt", "c.txt", "d.txt"])[0],
            Some(Flaw::Twice)
        );
        let taken = IS_UNIX.then_some(Flaw::Taken);
        assert_eq!(check(["B.txt", "z.txt", "c.txt", "d.txt"])[0], taken);
    }

    /// Um disco de faz de conta, que recusa o mesmo que o de verdade.
    fn play(rows: &[Row], names: &[String]) {
        let mut disk: HashMap<String, usize> = HashMap::new();
        let lower = |path: &[u8]| {
            let path = String::from_utf8_lossy(path);
            if IS_UNIX {
                path.into_owned()
            } else {
                path.to_lowercase()
            }
        };
        for (at, row) in rows.iter().enumerate() {
            disk.insert(lower(&row.path()), at);
        }
        let start = disk.clone();
        let mut spares = 0;
        let steps = steps(rows, names, || {
            spares += 1;
            format!("~{spares}")
        });
        let run = |disk: &mut HashMap<String, usize>, step: &Step| {
            let (from, to) = (lower(&step.path), lower(&step.target()));
            let item = disk.remove(&from).unwrap_or_else(|| panic!("{from} sumiu"));
            assert!(!disk.contains_key(&to), "{from} esbarrou em {to}");
            // O que está dentro de uma pasta vai com ela.
            let (inside, new) = (format!("{from}{SLASH}"), format!("{to}{SLASH}"));
            let moved: Vec<_> = disk
                .extract_if(|path, _| path.starts_with(&inside))
                .collect();
            for (path, item) in moved {
                disk.insert(path.replacen(&inside, &new, 1), item);
            }
            disk.insert(to, item);
        };
        for step in &steps {
            run(&mut disk, step);
        }
        for (path, at) in &disk {
            let name = path.rsplit(SLASH).next().unwrap();
            assert_eq!(name, lower(names[*at].as_bytes()));
        }
        for step in steps.iter().rev() {
            run(&mut disk, &step.back());
        }
        assert_eq!(disk, start);
    }

    #[test]
    fn trocas_em_cadeia_e_em_roda_nao_se_atropelam() {
        let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let rows = files(&["a", "b", "c", "d", "e"]);
        play(&rows, &names(&["b", "a", "c", "d", "e"]));
        play(&rows, &names(&["b", "c", "d", "e", "f"]));
        play(&rows, &names(&["b", "c", "a", "e", "d"]));
        play(&rows, &names(&["A", "b", "C", "x", "y"]));
        // Uma pasta e o que há dentro dela, trocando com outra pasta.
        let rows = [
            row(r"C:\", "x", true),
            row(r"C:\x", "1", false),
            row(r"C:\x", "2", false),
            row(r"C:\", "y", true),
            row(r"C:\y", "1", false),
        ]
        .map(|r| Row {
            folder: r
                .folder
                .strip_suffix(&[slash::BYTE])
                .unwrap_or(&r.folder)
                .to_vec(),
            ..r
        });
        play(&rows, &names(&["y", "2", "1", "x", "z"]));
        // Todas as ordens possíveis de quatro nomes, e cada uma com um que sai para um nome novo.
        let rows = files(&["0", "1", "2", "3"]);
        for code in 0..5usize.pow(4) {
            let order: Vec<usize> = (0..4).map(|n| code / 5usize.pow(n) % 5).collect();
            let unique: HashSet<_> = order.iter().collect();
            if unique.len() == 4 {
                play(
                    &rows,
                    &order.iter().map(usize::to_string).collect::<Vec<_>>(),
                );
            }
        }
    }
}
