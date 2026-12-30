//! Os textos da lista e do rodapé, no jeito do idioma da pessoa. No Windows quem sabe isso é o próprio sistema, em `format.rs`.

use snout::attributes;
use snout::calendar::{Clock, clock_of};
use snout::fold::folded;
use snout::kind::{Kind, extension};
use snout::protocol::Row;
use snout::search::{Order, Query};
use snout::text::{plain, text};
use snout::units::{Units, listed};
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

fn kind(row: &Row) -> String {
    let shown = String::from_utf8_lossy(ending(row)).to_uppercase();
    let name = text().kinds[kind_of(row) as usize].replace('*', &shown);
    let mut letters = name.trim().chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

fn is_portuguese() -> bool {
    text().items == "itens"
}

/// O número com o separador de milhar do idioma.
pub fn number(value: u64) -> String {
    let raw = value.to_string();
    let separator = if is_portuguese() { '.' } else { ',' };
    let mut out = String::new();
    for (at, digit) in raw.chars().enumerate() {
        if at > 0 && (raw.len() - at).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(digit);
    }
    out
}

/// Três algarismos, como a lista do Windows mostra.
pub fn size(bytes: u64) -> String {
    const NAMES: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1000.0 && unit + 1 < NAMES.len() {
        value /= 1024.0;
        unit += 1;
    }
    let places = match value {
        _ if unit == 0 => 0,
        v if v < 9.995 => 2,
        v if v < 99.95 => 1,
        _ => 0,
    };
    let mut out = format!("{value:.places$} {}", NAMES[unit]);
    if is_portuguese() {
        out = out.replace('.', ",");
    }
    out
}

/// O mesmo numa unidade só. Um arquivo que não está vazio nunca aparece com zero, por menor que seja perto dela.
pub fn size_in(bytes: u64, units: Units) -> String {
    match units {
        Units::Automatic => size(bytes),
        Units::Bytes => format!("{} bytes", number(bytes)),
        // Para cima, como nos gerenciadores de arquivos.
        Units::Kilo => format!("{} KB", number(bytes.div_ceil(1024))),
        Units::Mega => {
            let tenths = (bytes as f64 / 1024.0 / 1024.0 * 10.0).round() as u64;
            let tenths = tenths.max(u64::from(bytes > 0));
            let point = if is_portuguese() { ',' } else { '.' };
            format!("{}{point}{} MB", number(tenths / 10), tenths % 10)
        }
    }
}

pub fn date(seconds: u32) -> String {
    if seconds == 0 {
        return String::new();
    }
    // O motor guarda as datas como o Windows, em décimos de microssegundo desde 1601.
    let ticks = (u64::from(seconds) + 11_644_473_600) * 10_000_000;
    let mut out = clock_of(ticks).map_or_else(String::new, exact);
    // A lista não mostra os segundos.
    out.truncate(out.rfind(':').unwrap_or(0));
    out
}

/// Uma data com os segundos, que é como ela se escreve para mudar.
pub fn exact([year, month, day, hour, minute, second]: Clock) -> String {
    let hour = format!("{hour:02}:{minute:02}:{second:02}");
    if is_portuguese() {
        format!("{day:02}/{month:02}/{year} {hour}")
    } else {
        format!("{year}-{month:02}-{day:02} {hour}")
    }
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

    #[test]
    fn tamanho_numa_unidade_so_nunca_zera_o_que_nao_esta_vazio() {
        let cases = [
            (0, ["0 bytes", "0 KB", "0,0 MB"]),
            (1, ["1 bytes", "1 KB", "0,1 MB"]),
            (1025, ["1.025 bytes", "2 KB", "0,1 MB"]),
            (
                9_663_676_416,
                ["9.663.676.416 bytes", "9.437.184 KB", "9.216,0 MB"],
            ),
        ];
        for (bytes, texts) in cases {
            let got = [Units::Bytes, Units::Kilo, Units::Mega].map(|u| size_in(bytes, u));
            let texts = texts.map(|text| {
                let swapped = |c| match c {
                    '.' => ',',
                    ',' => '.',
                    c => c,
                };
                if is_portuguese() {
                    text.to_owned()
                } else {
                    text.chars().map(swapped).collect()
                }
            });
            assert_eq!(got, texts, "{bytes}");
        }
    }

    fn asked(text: &str) -> Query {
        Query::read(text, &Calendar::now(Habits::default()))
    }

    #[test]
    fn numeros_do_tamanho_da_lista() {
        let point = if is_portuguese() { "," } else { "." };
        for (bytes, wanted) in [
            (0, "0 bytes"),
            (999, "999 bytes"),
            (1000, "0.98 KB"),
            (1536, "1.50 KB"),
            (14336, "14.0 KB"),
            (1023 * 1024, "1.00 MB"),
            (655_360_000, "625 MB"),
            (u64::MAX, "16777216 TB"),
        ] {
            assert_eq!(size(bytes), wanted.replace('.', point), "{bytes}");
        }
        let comma = if is_portuguese() { "." } else { "," };
        assert_eq!(number(1_076_091), ["1", "076", "091"].join(comma));
        assert_eq!(number(100), "100");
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

    /// Sem data o lugar fica vazio. O sistema de arquivos pode não guardar a de criação.
    #[test]
    fn data_que_nao_existe_fica_vazia() {
        assert_eq!(date(0), "");
        assert!(date(1_700_000_000).contains("2023"));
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
