//! Os textos da lista e do rodapé, no jeito do idioma da pessoa.

use snout::attributes;
use snout::fold::folded;
pub use snout::format::{date, exact, number, size, size_in};
use snout::kind::{Kind, extension};
use snout::protocol::Row;
use snout::search::{Order, Query};
use snout::text::{plain, text};
use snout::units::listed;
use std::ops::Range;

pub const COLUMNS: usize = 9;
/// As cinco primeiras, que são as que aparecem para quem abre pela primeira vez.
pub const FIRST_SHOWN: u32 = 0b1_1111;
/// Larguras de quem abre pela primeira vez, iguais às do Windows.
pub const WIDTHS: [i32; COLUMNS] = [340, 300, 130, 96, 150, 150, 150, 150, 90];
/// O que cada coluna ordena, na ordem dos títulos em `text().columns`.
pub const ORDERS: [Order; COLUMNS] = [
    Order::Name,
    Order::Path,
    Order::Kind,
    Order::Size,
    Order::Modified,
    Order::Created,
    Order::Accessed,
    Order::Seen,
    Order::Attributes,
];
pub const NAME: usize = 0;
pub const FOLDER: usize = 1;
pub const SIZE: usize = 3;

pub fn title(column: usize) -> String {
    plain(text().columns[column])
}

/// Os trechos que a busca achou, no nome e na pasta, na ordem das colunas.
pub fn marks(row: &Row, query: &Query) -> [Vec<Range<usize>>; 2] {
    let [in_folder, in_name] = query.marks(&row.folder, &row.name);
    [kept(in_name, &row.name), kept(in_folder, &row.folder)]
}

pub fn cell(row: &Row, column: usize) -> String {
    match column {
        NAME => shown(&row.name),
        FOLDER => shown(&row.folder),
        2 => kind(row),
        SIZE => size_in(row.size, listed()),
        4 => date(row.modified),
        5 => date(row.created),
        6 => date(row.accessed),
        7 => date(row.seen),
        _ => attributes::letters(row.attributes, row.is_dir),
    }
}

/// Quem não tem nome, ou pasta, é a raiz.
pub fn shown(raw: &[u8]) -> String {
    if raw.is_empty() {
        return "/".to_owned();
    }
    String::from_utf8_lossy(raw).into_owned()
}

/// Num nome que não é texto as letras trocadas mudam as posições, e o grifo cairia no lugar errado ou no meio de uma letra.
fn kept(marks: Vec<Range<usize>>, raw: &[u8]) -> Vec<Range<usize>> {
    let Ok(text) = str::from_utf8(raw) else {
        return Vec::new();
    };
    let is_whole = |r: &Range<usize>| text.get(r.clone()).is_some_and(|t| !t.is_empty());
    marks.into_iter().filter(is_whole).collect()
}

fn ending(row: &Row) -> &[u8] {
    if row.is_dir {
        b""
    } else {
        extension(&row.name)
    }
}

pub fn kind_of(row: &Row) -> Kind {
    Kind::of(row.is_dir, &folded(ending(row)))
}

pub fn kind(row: &Row) -> String {
    let shown = String::from_utf8_lossy(ending(row)).to_uppercase();
    let name = text().kinds[kind_of(row) as usize].replace('*', &shown);
    let mut letters = name.trim().chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

/// O que a busca achou.
pub fn summary(total: u32, space: u64) -> String {
    let t = text();
    let items = if total == 1 { t.item } else { t.items };
    let mut line = format!("{} {items}", number(total.into()));
    if total > 0 {
        line += &format!(" · {}", size(space));
    }
    line
}

pub fn summary_of_chosen(many: u32, total: u32, space: u64) -> String {
    let line = text().chosen.replace('*', &number(many.into()));
    let line = line.replace('#', &number(total.into()));
    format!("{line} · {}", size(space))
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::calendar::{Calendar, Habits};

    fn row(folder: &str, name: &[u8], is_dir: bool) -> Row {
        Row {
            is_dir,
            folder: folder.as_bytes().to_vec(),
            name: name.to_vec(),
            size: 1536,
            ..Row::default()
        }
    }

    fn asked(text: &str) -> Query {
        Query::read(text, &Calendar::now(Habits::default()))
    }

    #[test]
    fn grifo_fica_onde_a_letra_esta() {
        let row = row("/home/ana", "aula de violão.mkv".as_bytes(), false);
        let [name, folder] = marks(&row, &asked("violao"));
        assert_eq!(name.len(), 1);
        assert_eq!(&cell(&row, NAME)[name[0].clone()], "violão");
        assert!(folder.is_empty());
        assert_eq!(kind_of(&row), Kind::Video);
    }

    #[test]
    fn nome_que_nao_e_texto_aparece_sem_grifo() {
        let row = row("/tmp", b"a\xFFfoto.jpg", false);
        assert_eq!(cell(&row, NAME), "a\u{FFFD}foto.jpg");
        assert!(marks(&row, &asked("foto"))[0].is_empty());
    }

    #[test]
    fn raiz_aparece_como_barra() {
        assert_eq!(cell(&row("", b"etc", true), FOLDER), "/");
    }

    #[test]
    fn cada_coluna_ordena_pelo_que_mostra() {
        for (column, order) in ORDERS.iter().enumerate() {
            let same = |a: &str, b: &str| plain(a) == plain(b);
            let (title, sort) = (text().columns[column], text().orders[*order as usize]);
            let is_date = matches!(column, 4..=7);
            assert!(
                is_date || column == FOLDER || same(title, sort),
                "{title} {sort}"
            );
        }
    }
}
