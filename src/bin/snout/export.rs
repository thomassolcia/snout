//! A lista de achados num arquivo: uma planilha CSV ou um caminho por linha.
//!
//! Quem escreve é o processo de `picker`, com uma conversa só dele com o serviço. As linhas vão chegando e indo para o disco, então nem a lista inteira do computador passa pela memória da janela, e dá para fechar o Snout no meio.

use crate::format::Local;
use crate::window::kind_name;
use snout::calendar::local_time;
use snout::client::each_piece;
use snout::pipe::connect;
use snout::protocol::{
    Ask, MAX_REPLY, MAX_ROWS, Reply, Request, Row, Search, read_message, write_message,
};
use snout::text::{Text, plain, text};
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Sem esta marca o Excel e o PowerShell trocam os acentos por outras letras.
const MARK: &[u8] = "\u{feff}".as_bytes();
/// O serviço troca a numeração dos itens de tempos em tempos, e quem estiver no meio da lista recomeça.
const TRIES: usize = 3;

/// O que vai para o arquivo.
#[derive(Debug, PartialEq)]
pub enum List {
    /// Tudo o que esta busca acha.
    Whole(Search),
    These(Vec<Row>),
}

impl List {
    /// Do jeito que passa de um processo para o outro.
    pub fn pack(self) -> Vec<u8> {
        match self {
            Self::Whole(search) => {
                let request = Request {
                    ask: Ask::Search(search),
                    list: 0,
                    first: 0,
                    count: 0,
                };
                [vec![0], request.encode()].concat()
            }
            Self::These(rows) => {
                let mut out = Vec::new();
                // Escrever num `Vec` não falha.
                _ = send(&mut out, rows.len() as u32, |range| {
                    Some(rows[range.start as usize..range.end as usize].to_vec())
                });
                out
            }
        }
    }

    pub fn unpack(bytes: &[u8]) -> Option<Self> {
        let (kind, mut rest) = bytes.split_first()?;
        if *kind == 0 {
            return match Request::decode(rest)?.ask {
                Ask::Search(search) => Some(Self::Whole(search)),
                _ => None,
            };
        }
        let mut out = Vec::new();
        while let Reply::Taken(rows) = Reply::decode(&read_message(&mut rest, MAX_REPLY).ok()??)? {
            // Um pedaço vazio diz que a lista chegou ao fim. Sem ele, ela parou no meio.
            if rows.is_empty() {
                return Some(Self::These(out));
            }
            out.extend(rows);
        }
        None
    }
}

/// Manda `total` linhas como uma [`List::These`], pedindo a `rows` um punhado de cada vez.
pub fn send(
    mut to: impl Write,
    total: u32,
    mut rows: impl FnMut(Range<u32>) -> Option<Vec<Row>>,
) -> io::Result<()> {
    to.write_all(&[1])?;
    for start in (0..total).step_by(MAX_ROWS as usize) {
        let piece = rows(start..total.min(start + MAX_ROWS));
        let piece = piece.filter(|rows| !rows.is_empty());
        let piece = piece.ok_or(io::ErrorKind::UnexpectedEof)?;
        write_message(&mut to, &Reply::Taken(piece).encode())?;
    }
    write_message(&mut to, &Reply::Taken(Vec::new()).encode())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Format {
    Csv,
    Paths,
}

impl Format {
    /// Quem escolhe é o nome do arquivo. A janela do Windows já troca a extensão junto com o tipo.
    fn of(path: &Path) -> Self {
        let is_text = |e: &std::ffi::OsStr| e.eq_ignore_ascii_case("txt");
        if path.extension().is_some_and(is_text) {
            Self::Paths
        } else {
            Self::Csv
        }
    }
}

/// Um arquivo sendo escrito.
struct Sheet<W> {
    out: W,
    format: Format,
    /// O que separa uma coluna da outra. O Excel espera o da região, que no Brasil é o ponto e vírgula.
    between: &'static str,
    count: usize,
}

impl<W: Write> Sheet<W> {
    fn new(mut out: W, format: Format, between: &'static str, t: &Text) -> io::Result<Self> {
        out.write_all(MARK)?;
        let mut sheet = Self {
            out,
            format,
            between,
            count: 0,
        };
        if format == Format::Csv {
            sheet.line(&t.columns.map(plain))?;
        }
        Ok(sheet)
    }

    fn line(&mut self, cells: &[String]) -> io::Result<()> {
        let cells: Vec<String> = cells.iter().map(|c| quoted(c, self.between)).collect();
        write!(self.out, "{}\r\n", cells.join(self.between))
    }

    fn put(&mut self, row: &Row) -> io::Result<()> {
        // O item sumiu do disco depois da busca.
        if row.name.is_empty() {
            return Ok(());
        }
        self.count += 1;
        let words = |raw: &[u8]| String::from_utf8_lossy(raw).into_owned();
        match self.format {
            Format::Paths => write!(self.out, "{}\r\n", words(&row.path())),
            Format::Csv => self.line(&[
                words(&row.name),
                words(&row.folder),
                kind_name(row),
                // Em bytes, para dar para somar e comparar.
                row.size.to_string(),
                moment(row.modified),
            ]),
        }
    }
}

/// Uma célula entre aspas, se sem elas a planilha a leria como duas.
fn quoted(cell: &str, between: &str) -> String {
    let is_risky = cell.contains(['"', '\r', '\n'])
        || cell.contains(between)
        || cell.starts_with(' ')
        || cell.ends_with(' ');
    if is_risky {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_owned()
    }
}

/// A data na hora deste computador, no formato que qualquer programa entende, seja qual for a região.
fn moment(seconds: u32) -> String {
    let at = local_time(seconds as u64).filter(|_| seconds > 0);
    at.map_or_else(String::new, |at| {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            at.wYear, at.wMonth, at.wDay, at.wHour, at.wMinute, at.wSecond
        )
    })
}

/// Por que o arquivo não saiu.
#[derive(Debug)]
pub enum Trouble {
    /// O serviço não respondeu.
    Service,
    File(io::Error),
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        Self::File(error)
    }
}

/// Guarda a lista em `path` e devolve quantos itens foram. O arquivo só aparece com esse nome depois de inteiro, e o que houver nele até lá continua como estava.
pub fn save(path: &Path, list: &List, pipe: &str) -> Result<usize, Trouble> {
    // Aberto numa planilha ele não aceita ser trocado, e é melhor saber disso antes de escrever a lista toda.
    match File::options().write(true).open(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        there => drop(there?),
    }
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let draft = PathBuf::from(name);
    let mut result = Err(Trouble::Service);
    for _ in 0..TRIES {
        result = write(&draft, Format::of(path), list, pipe);
        if !matches!(result, Err(Trouble::Service)) {
            break;
        }
    }
    let result = result.and_then(|count| {
        std::fs::rename(&draft, path)?;
        Ok(count)
    });
    if result.is_err() {
        _ = std::fs::remove_file(&draft);
    }
    result
}

fn write(draft: &Path, format: Format, list: &List, pipe: &str) -> Result<usize, Trouble> {
    let out = BufWriter::new(File::create(draft)?);
    let mut sheet = Sheet::new(out, format, &Local::current().list, text())?;
    let mut trouble = Ok(());
    let mut see = |rows: &[Row]| {
        trouble = rows.iter().try_for_each(|row| sheet.put(row));
        trouble.is_ok()
    };
    match list {
        List::These(rows) => _ = see(rows),
        List::Whole(search) => connect(pipe)
            .and_then(|mut stream| each_piece(&mut stream, search.clone(), see))
            .map_err(|_| Trouble::Service)?,
    }
    trouble?;
    sheet.out.flush()?;
    Ok(sheet.count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::text::BOTH;
    use std::os::windows::fs::OpenOptionsExt;

    fn row(folder: &str, name: &str, size: u64) -> Row {
        Row {
            size,
            name: name.into(),
            folder: folder.into(),
            ..Default::default()
        }
    }

    fn written(format: Format, between: &'static str, t: &Text, rows: &[Row]) -> String {
        let mut sheet = Sheet::new(Vec::new(), format, between, t).unwrap();
        for row in rows {
            sheet.put(row).unwrap();
        }
        assert_eq!(
            sheet.count,
            rows.iter().filter(|r| !r.name.is_empty()).count()
        );
        let text = String::from_utf8(sheet.out).unwrap();
        text.strip_prefix('\u{feff}').unwrap().to_owned()
    }

    #[test]
    fn lista_passa_inteira_de_um_processo_ao_outro() {
        let rows = |n: usize| (0..n).map(|i| row(r"C:\ação", &format!("{i}.txt"), i as u64));
        for count in [0, 1, 256, 257, 1000] {
            let packed = List::These(rows(count).collect()).pack();
            assert_eq!(
                List::unpack(&packed),
                Some(List::These(rows(count).collect()))
            );
            assert_eq!(List::unpack(&packed[..packed.len() - 1]), None);
        }
        // A lista mudou enquanto as linhas saíam dela, e metade dela não pode passar por inteira.
        let mut half = Vec::new();
        let first = |range: Range<u32>| (range.start == 0).then(|| rows(256).collect());
        assert!(send(&mut half, 600, first).is_err());
        assert_eq!(List::unpack(&half), None);
        let search = || Search {
            text: "relatório !backup".into(),
            descending: true,
            without: vec![r"C:\Windows".into()],
            ..Default::default()
        };
        let packed = List::Whole(search()).pack();
        assert_eq!(List::unpack(&packed), Some(List::Whole(search())));
        assert_eq!(List::unpack(&[]), None);
        assert_eq!(List::unpack(&[0, 9]), None);
    }

    #[test]
    fn planilha_tem_as_colunas_da_lista() {
        for t in BOTH {
            let titles = t.columns.map(plain).join(";");
            let sheet = written(Format::Csv, ";", t, &[row(r"C:\São João", "a.txt", 1536)]);
            let mut lines = sheet.split("\r\n");
            assert_eq!(lines.next(), Some(&titles[..]));
            let line = lines.next().unwrap();
            assert!(line.starts_with(r"a.txt;C:\São João;"), "{line}");
            assert!(line.ends_with(";1536;"), "{line}");
            assert_eq!((lines.next(), lines.next()), (Some(""), None));
        }
    }

    /// O nome de um arquivo pode ter o próprio separador, e ele não pode virar outra coluna.
    #[test]
    fn nome_com_separador_continua_numa_celula_so() {
        assert_eq!(quoted("a;b.txt", ";"), "\"a;b.txt\"");
        assert_eq!(quoted("a;b.txt", ","), "a;b.txt");
        assert_eq!(quoted("a,b.txt", ","), "\"a,b.txt\"");
        assert_eq!(quoted("diz \"oi\"", ";"), "\"diz \"\"oi\"\"\"");
        assert_eq!(quoted("duas\nlinhas", ";"), "\"duas\nlinhas\"");
        assert_eq!(quoted(" a", ";"), "\" a\"");
        assert_eq!(quoted("a b", ";"), "a b");
    }

    #[test]
    fn texto_tem_um_caminho_por_linha() {
        let rows = [
            row(r"C:\a", "ação; 1.txt", 5),
            // Sumiu do disco depois da busca.
            Row::default(),
            row("", "D:", 9),
        ];
        let text = written(Format::Paths, ";", BOTH[0], &rows);
        assert_eq!(text, "C:\\a\\ação; 1.txt\r\nD:\\\r\n");
    }

    #[test]
    fn extensao_escolhe_o_formato() {
        for (name, format) in [
            ("lista.csv", Format::Csv),
            ("lista.txt", Format::Paths),
            ("LISTA.TXT", Format::Paths),
            ("lista", Format::Csv),
            ("txt", Format::Csv),
        ] {
            assert_eq!(Format::of(Path::new(name)), format, "{name}");
        }
    }

    #[test]
    fn data_sai_igual_em_qualquer_regiao() {
        assert_eq!(moment(0), "");
        // Meio-dia de 15/06/2024 em Greenwich.
        let text = moment(1_718_452_800);
        assert!(text.starts_with("2024-06-1") && text.len() == 19, "{text}");
    }

    #[test]
    fn arquivo_so_aparece_depois_de_inteiro() {
        let folder = std::env::temp_dir().join(format!("snout-exporta-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("lista.txt");
        std::fs::write(&path, "o que já estava").unwrap();
        let names = || {
            let all = std::fs::read_dir(&folder).unwrap();
            let names = all.map(|e| e.unwrap().file_name().into_string().unwrap());
            names.collect::<Vec<_>>()
        };

        // Sem serviço nenhum neste canal.
        let nowhere = r"\\.\pipe\snout-teste-de-exportar-que-nao-existe";
        let whole = List::Whole(Search::default());
        assert!(matches!(
            save(&path, &whole, nowhere),
            Err(Trouble::Service)
        ));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "o que já estava");
        assert_eq!(names(), ["lista.txt"]);

        let these = List::These(vec![row(r"C:\a", "1.txt", 1), row(r"C:\a", "2.txt", 2)]);
        assert_eq!(save(&path, &these, nowhere).unwrap(), 2);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "\u{feff}C:\\a\\1.txt\r\nC:\\a\\2.txt\r\n");
        assert_eq!(names(), ["lista.txt"]);

        // Outro programa está com ele aberto, e isso aparece antes de se falar com o serviço.
        let busy = File::options()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(matches!(
            save(&path, &whole, nowhere),
            Err(Trouble::File(_))
        ));
        drop(busy);

        // Uma pasta no lugar do arquivo não some, e o rascunho não fica para trás.
        let taken = folder.join("pasta.csv");
        std::fs::create_dir(&taken).unwrap();
        assert!(matches!(
            save(&taken, &these, nowhere),
            Err(Trouble::File(_))
        ));
        assert!(taken.is_dir());
        assert_eq!(names(), ["lista.txt", "pasta.csv"]);
        let lost = folder.join("não existe").join("lista.csv");
        assert!(matches!(
            save(&lost, &these, nowhere),
            Err(Trouble::File(_))
        ));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
