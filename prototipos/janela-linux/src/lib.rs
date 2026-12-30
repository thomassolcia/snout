//! O que os dois protótipos têm em comum: a conversa com o serviço, os textos, as cores e a medição. Assim o que muda de um para o outro é só como a janela é feita.
#![cfg(target_os = "linux")]

use snout::calendar::{Calendar, Habits, clock_of};
use snout::client::Client;
use snout::fold::folded;
use snout::kind::{Kind, extension};
use snout::protocol::{PIPE, Row, Search};
use snout::search::{Order, Query};
use snout::text::{plain, text};
use std::ops::Range;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// As cores do tema escuro, as mesmas de `src/theme.rs`, que ainda é só do Windows.
pub mod color {
    pub const BACK: u32 = 0x1B1A18;
    pub const FIELD: u32 = 0x282622;
    pub const TEXT: u32 = 0xECE9E3;
    pub const MUTED: u32 = 0xA59F94;
    pub const LINE: u32 = 0x38352F;
    pub const ACCENT: u32 = 0xF2B33D;
    pub const MARK: u32 = 0x4D3D1E;
    pub const ON_MARK: u32 = 0xFFD98C;
    pub const HOVER: u32 = 0x282622;
    pub const CHOSEN: u32 = 0x35322C;
    pub const SELECT: u32 = 0x5A4722;
}

/// As medidas de `src/design.rs`, pelo mesmo motivo.
pub mod size {
    pub const TIGHT: i32 = 4;
    pub const SMALL: i32 = 8;
    pub const MARGIN: i32 = 12;
    pub const ROW: i32 = 28;
    pub const FIELD: i32 = 38;
    pub const TITLE: i32 = 36;
    pub const ROUND: i32 = 6;
    pub const FIRST: (i32, i32) = (1100, 660);
    pub const LEAST: (i32, i32) = (560, 380);
    pub const FONT: &str = "Ubuntu Sans";
    /// Em pixels de uma tela a 100%.
    pub const LETTER: i32 = 13;
    pub const FIELD_LETTER: i32 = 16;
}

/// As cinco colunas de fábrica: o título, a ordem que ele liga e a largura. A do nome e a da pasta dividem o que sobrar.
pub const COLUMNS: [(Order, i32); 5] = [
    (Order::Name, 0),
    (Order::Path, 0),
    (Order::Kind, 130),
    (Order::Size, 100),
    (Order::Modified, 150),
];

pub fn title(column: usize) -> String {
    plain(text().columns[column])
}

/// O que está pedido na tela.
pub struct Wanted {
    pub text: String,
    pub kind: Option<Kind>,
    pub order: Order,
    pub descending: bool,
}

impl Default for Wanted {
    fn default() -> Self {
        Self {
            text: String::new(),
            kind: None,
            order: Order::Name,
            descending: false,
        }
    }
}

impl Wanted {
    pub fn search(&self) -> Search {
        Search {
            text: self.text.clone(),
            kind: self.kind,
            order: self.order,
            descending: self.descending,
            ..Search::default()
        }
    }

    pub fn query(&self) -> Query {
        Query::read(&self.text, &Calendar::now(Habits::default()))
    }

    /// Clicar no título da coluna que já ordena inverte a ordem.
    pub fn sort_by(&mut self, order: Order) {
        self.descending = if self.order == order {
            !self.descending
        } else {
            order.starts_descending()
        };
        self.order = order;
    }
}

pub fn connect(notify: impl Fn() + Send + 'static) -> Client {
    let pipe = std::env::var("SNOUT_CANAL").unwrap_or_else(|_| PIPE.to_owned());
    Client::start(pipe, notify)
}

/// Uma linha pronta para aparecer.
#[derive(Debug, Default, PartialEq)]
pub struct Line {
    pub is_dir: bool,
    pub name: String,
    pub folder: String,
    pub kind: String,
    pub size: String,
    pub date: String,
    pub in_name: Vec<Range<usize>>,
    pub in_folder: Vec<Range<usize>>,
}

impl Line {
    pub fn of(row: &Row, query: &Query) -> Self {
        let [in_folder, in_name] = query.marks(&row.folder, &row.name);
        Self {
            is_dir: row.is_dir,
            // Quem não tem nome é a raiz.
            name: if row.name.is_empty() {
                "/".to_owned()
            } else {
                shown(&row.name)
            },
            folder: if row.folder.is_empty() {
                "/".to_owned()
            } else {
                shown(&row.folder)
            },
            kind: kind(row),
            size: size(row.size),
            date: date(row.modified),
            in_name: kept(in_name, &row.name),
            in_folder: kept(in_folder, &row.folder),
        }
    }

    pub fn cell(&self, column: usize) -> &str {
        [&self.name, &self.folder, &self.kind, &self.size, &self.date][column]
    }

    pub fn marks(&self, column: usize) -> &[Range<usize>] {
        match column {
            0 => &self.in_name,
            1 => &self.in_folder,
            _ => &[],
        }
    }
}

fn shown(raw: &[u8]) -> String {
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

fn kind(row: &Row) -> String {
    let extension = if row.is_dir {
        b""
    } else {
        extension(&row.name)
    };
    let kind = Kind::of(row.is_dir, &folded(extension));
    let shown = String::from_utf8_lossy(extension).to_uppercase();
    let name = text().kinds[kind as usize].replace('*', &shown);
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

pub fn date(seconds: u32) -> String {
    // O motor guarda as datas como o Windows, em décimos de microssegundo desde 1601.
    let ticks = (u64::from(seconds) + 11_644_473_600) * 10_000_000;
    let Some([year, month, day, hour, minute, _]) = clock_of(ticks) else {
        return String::new();
    };
    if is_portuguese() {
        format!("{day:02}/{month:02}/{year} {hour:02}:{minute:02}")
    } else {
        format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02}")
    }
}

pub fn foot(total: u32, space: u64) -> String {
    let items = if total == 1 {
        text().items.trim_end_matches('s').replace("iten", "item")
    } else {
        text().items.to_owned()
    };
    format!("{} {items} · {}", number(u64::from(total)), size(space))
}

/// Escreve na saída de erros quanto tempo passou, quando `SNOUT_MEDE` diz a hora em que o programa foi chamado, em nanossegundos.
pub struct Watch {
    started: Option<u128>,
    is_shown: bool,
    typed: Option<Instant>,
}

impl Default for Watch {
    fn default() -> Self {
        let started = std::env::var("SNOUT_MEDE").ok();
        Self {
            started: started.and_then(|v| v.parse().ok()),
            is_shown: false,
            typed: None,
        }
    }
}

impl Watch {
    pub fn typed(&mut self) {
        self.typed = self.started.map(|_| Instant::now());
    }

    /// Um quadro foi para a tela. `is_full` diz se nele já estava a resposta da última busca.
    pub fn drawn(&mut self, is_full: bool) {
        let Some(started) = self.started.filter(|_| is_full) else {
            return;
        };
        if !std::mem::replace(&mut self.is_shown, true) {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let passed = now.unwrap_or_default().as_nanos().saturating_sub(started);
            eprintln!("abriu {:.1} ms", passed as f64 / 1e6);
        }
        if let Some(typed) = self.typed.take() {
            eprintln!("tecla {:.2} ms", typed.elapsed().as_secs_f64() * 1e3);
        }
    }
}

/// O programa que abre um item, o mesmo que o gerenciador de arquivos usaria.
pub fn open(path: Vec<u8>) {
    use std::os::unix::ffi::OsStringExt;
    let path = std::ffi::OsString::from_vec(path);
    let child = std::process::Command::new("xdg-open").arg(path).spawn();
    if let Ok(mut child) = child {
        // Alguém precisa esperar por ele, senão o processo morto fica na lista do sistema.
        std::thread::spawn(move || _ = child.wait());
    }
}

pub fn filters() -> &'static [(String, Option<Kind>); 9] {
    static ALL: OnceLock<[(String, Option<Kind>); 9]> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut at = 0;
        text().filters.map(|name| {
            let kind = (at > 0).then(|| Kind::ALL[at - 1]);
            at += 1;
            (plain(name), kind)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let wanted = Wanted {
            text: text.to_owned(),
            ..Wanted::default()
        };
        wanted.query()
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
        let line = Line::of(
            &row("/home/ana", "aula de violão.mkv".as_bytes(), false),
            &asked("violao"),
        );
        assert_eq!(line.in_name.len(), 1);
        assert_eq!(&line.name[line.in_name[0].clone()], "violão");
        assert!(line.in_folder.is_empty());
    }

    #[test]
    fn nome_que_nao_e_texto_aparece_sem_grifo() {
        let line = Line::of(&row("/tmp", b"a\xFFfoto.jpg", false), &asked("foto"));
        assert_eq!(line.name, "a\u{FFFD}foto.jpg");
        assert!(line.in_name.is_empty());
    }

    #[test]
    fn raiz_aparece_como_barra() {
        assert_eq!(Line::of(&row("", b"etc", true), &asked("")).folder, "/");
    }

    #[test]
    fn segundo_clique_no_titulo_inverte() {
        let mut wanted = Wanted::default();
        wanted.sort_by(Order::Size);
        let first = wanted.descending;
        wanted.sort_by(Order::Size);
        assert_eq!((wanted.order, wanted.descending), (Order::Size, !first));
        wanted.sort_by(Order::Name);
        assert_eq!(wanted.descending, Order::Name.starts_descending());
    }

    #[test]
    fn cada_filtro_tem_o_seu_tipo() {
        assert_eq!(filters()[0].1, None);
        assert_eq!(filters()[1].1, Some(Kind::Folder));
        assert_eq!(filters()[8].1, Some(Kind::Code));
    }
}
