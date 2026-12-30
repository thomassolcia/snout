//! A lista de achados num arquivo: uma planilha CSV, um caminho por linha ou uma lista que abre de novo.
//!
//! No Windows quem escreve é o processo de `picker`, e no Linux uma thread à parte da janela, sempre com uma conversa só dela com o serviço. As linhas vão chegando e indo para o disco, então nem a lista inteira do computador passa pela memória da janela, e dá para fechar o Snout no meio.
//!
//! As colunas de "Mais colunas" vão junto na planilha. Elas saem de dentro dos arquivos, um por um, e por isso uma lista grande pode levar muitos minutos: a janela acompanha e pode mandar parar.

use snout::attributes::letters;
use snout::calendar::moment;
use snout::client::each_piece;
use snout::command::END;
use snout::efu;
use snout::pipe::connect;
use snout::process;
use snout::property::{Fact, Value};
#[cfg(windows)]
use snout::protocol::{Ask, Request};
use snout::protocol::{MAX_REPLY, MAX_ROWS, Reply, Row, Search, read_message, write_message};
use snout::sheet::quoted;
use snout::sieve;
use snout::text::{Text, plain, text};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Seek, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Sem esta marca o Excel e o PowerShell trocam os acentos por outras letras. No Linux ela só atrapalharia, porque lá todo texto já é assim.
const MARK: &str = if cfg!(windows) { "\u{feff}" } else { "" };
/// O serviço troca a numeração dos itens de tempos em tempos, e quem estiver no meio da lista recomeça.
const TRIES: usize = 3;
/// De quanto em quanto tempo a janela sabe em que pé está a leitura das colunas.
const NEWS: Duration = Duration::from_millis(500);

/// Uma coluna de "Mais colunas".
#[derive(Clone, Debug, PartialEq)]
pub struct Extra {
    pub field: String,
    pub title: String,
}

/// As colunas do jeito que passam de um processo para o outro, antes da lista. Nem o nome nem o título têm letras de controle.
#[cfg(windows)]
pub fn head(extras: &[Extra]) -> Vec<u8> {
    let one = |extra: &Extra| format!("{}\t{}\t", extra.field, extra.title);
    let mut line: String = extras.iter().map(one).collect();
    line.push('\n');
    line.into()
}

/// As colunas e a lista que vieram do outro processo.
#[cfg(windows)]
pub fn unpack(bytes: &[u8]) -> Option<(Vec<Extra>, List)> {
    let end = bytes.iter().position(|b| *b == b'\n')?;
    let words = std::str::from_utf8(&bytes[..end]).ok()?;
    let words: Vec<&str> = words.split_terminator('\t').collect();
    let (pairs, []) = words.as_chunks() else {
        return None;
    };
    let one = |[field, title]: &[&str; 2]| Extra {
        field: (*field).to_owned(),
        title: (*title).to_owned(),
    };
    Some((
        pairs.iter().map(one).collect(),
        List::unpack(&bytes[end + 1..])?,
    ))
}

/// O que vai para o arquivo.
#[derive(Debug, PartialEq)]
#[cfg_attr(unix, derive(Clone))]
pub enum List {
    /// Tudo o que esta busca acha.
    Whole(Search),
    These(Vec<Row>),
    /// A lista que só a janela sabe fazer, porque precisou abrir os arquivos.
    #[cfg(unix)]
    Kept(Kept),
}

/// As linhas de uma lista dessas, guardadas num arquivo desde que se mandou exportar. A pessoa pode buscar outra coisa enquanto escolhe onde salvar.
#[cfg(unix)]
#[derive(Clone)]
pub struct Kept(std::sync::Arc<Mutex<std::sync::mpsc::Receiver<File>>>);

#[cfg(unix)]
impl Kept {
    pub fn new(
        total: u32,
        rows: impl FnMut(Range<u32>) -> Option<Vec<Row>> + Send + 'static,
    ) -> Self {
        let (to, from) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let file = aside(|out| Ok(pour(out, total, rows)?));
            // Se a pessoa já desistiu, o arquivo some com ele.
            _ = file.map(|file| to.send(file));
        });
        Self(std::sync::Arc::new(Mutex::new(from)))
    }

    /// Só dá para pegar uma vez.
    fn take(&self) -> Result<File, Trouble> {
        self.0.lock().unwrap().recv().map_err(|_| Trouble::Service)
    }
}

#[cfg(unix)]
impl PartialEq for Kept {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

#[cfg(unix)]
impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Kept")
    }
}

#[cfg(windows)]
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

    fn unpack(bytes: &[u8]) -> Option<Self> {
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
#[cfg(windows)]
pub fn send(
    mut to: impl Write,
    total: u32,
    rows: impl FnMut(Range<u32>) -> Option<Vec<Row>>,
) -> io::Result<()> {
    to.write_all(&[1])?;
    pour(&mut to, total, rows)?;
    write_message(&mut to, &Reply::Taken(Vec::new()).encode())
}

/// Escreve `total` linhas, um punhado de cada vez. Um que não venha quer dizer que a lista mudou no meio.
fn pour(
    mut to: impl Write,
    total: u32,
    mut rows: impl FnMut(Range<u32>) -> Option<Vec<Row>>,
) -> io::Result<()> {
    for start in (0..total).step_by(MAX_ROWS as usize) {
        let piece = rows(start..total.min(start + MAX_ROWS));
        let piece = piece.filter(|rows| !rows.is_empty());
        let piece = piece.ok_or(io::ErrorKind::UnexpectedEof)?;
        write_message(&mut to, &Reply::Taken(piece).encode())?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Csv,
    Paths,
    /// A lista de arquivos do Everything.
    Efu,
}

impl Format {
    /// Na ordem em que são oferecidos. O primeiro é o que já vem escolhido.
    #[cfg(unix)]
    pub const ALL: [Self; 3] = [Self::Csv, Self::Paths, Self::Efu];

    /// A extensão dos arquivos dele e o nome que aparece na escolha.
    #[cfg(unix)]
    pub fn words(self, t: &Text) -> (&'static str, &'static str) {
        match self {
            Self::Csv => ("csv", t.export_sheet),
            Self::Paths => ("txt", t.export_paths),
            Self::Efu => (efu::EXTENSION, t.export_efu),
        }
    }

    /// Quem escolhe é o nome do arquivo. A janela do Windows já troca a extensão junto com o tipo.
    pub fn of(path: &Path) -> Self {
        let is = |end| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(end))
        };
        if is("txt") {
            Self::Paths
        } else if is(efu::EXTENSION) {
            Self::Efu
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
    fn new(
        mut out: W,
        format: Format,
        between: &'static str,
        t: &Text,
        extras: &[Extra],
    ) -> io::Result<Self> {
        if format == Format::Efu {
            write!(out, "{}\r\n", efu::HEADER)?;
        } else {
            out.write_all(MARK.as_bytes())?;
        }
        let mut sheet = Self {
            out,
            format,
            between,
            count: 0,
        };
        if format == Format::Csv {
            let titles = t.columns.map(plain).into_iter();
            let extras = extras.iter().map(|extra| extra.title.clone());
            sheet.line(&titles.chain(extras).collect::<Vec<_>>())?;
        }
        Ok(sheet)
    }

    fn line(&mut self, cells: &[String]) -> io::Result<()> {
        let cells: Vec<String> = cells.iter().map(|c| quoted(c, self.between)).collect();
        write!(self.out, "{}{END}", cells.join(self.between))
    }

    /// Mais um item, com o que ele tem em cada coluna a mais.
    fn put(&mut self, row: &Row, extras: Vec<String>) -> io::Result<()> {
        // O item sumiu do disco depois da busca.
        if row.name.is_empty() {
            return Ok(());
        }
        self.count += 1;
        let words = |raw: &[u8]| String::from_utf8_lossy(raw).into_owned();
        match self.format {
            // No Linux um nome são bytes, que podem não formar texto, e trocar um deles levaria a outro arquivo.
            #[cfg(unix)]
            Format::Paths => {
                self.out.write_all(&row.path())?;
                self.out.write_all(END.as_bytes())
            }
            #[cfg(windows)]
            Format::Paths => write!(self.out, "{}{END}", words(&row.path())),
            Format::Efu => self.out.write_all(efu::line(row).as_bytes()),
            Format::Csv => {
                let mut cells = vec![
                    words(&row.name),
                    words(&row.folder),
                    kind_name(row),
                    // Em bytes, para dar para somar e comparar.
                    row.size.to_string(),
                    moment(row.modified.into()),
                    moment(row.created.into()),
                    moment(row.accessed.into()),
                    moment(row.seen.into()),
                    letters(row.attributes, row.is_dir),
                ];
                cells.extend(extras);
                self.line(&cells)
            }
        }
    }
}

#[cfg(windows)]
use crate::window::kind_name;

#[cfg(unix)]
fn kind_name(row: &Row) -> String {
    crate::linux::line::kind(row)
}

/// O que a planilha de cada região espera entre uma coluna e outra.
#[cfg(windows)]
fn between() -> &'static str {
    &crate::format::Local::current().list
}

/// O Linux não tem onde perguntar isso. Quem usa a vírgula nos decimais separa as colunas com ponto e vírgula.
#[cfg(unix)]
fn between() -> &'static str {
    if text().decimal == "," { ";" } else { "," }
}

/// O que vai na célula: o mesmo que a janela mostra, com as datas como a da coluna de sempre.
fn cell(fact: Fact) -> String {
    match fact.value {
        Value::Date(at) => moment(at),
        Value::Number(number) if fact.shown.is_empty() => number.to_string(),
        _ => fact.shown,
    }
}

/// Por que o arquivo não saiu.
#[derive(Debug)]
pub enum Trouble {
    /// O serviço não respondeu.
    Service,
    /// A pessoa mandou parar.
    Stopped,
    File(io::Error),
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        Self::File(error)
    }
}

/// Guarda a lista em `path` e devolve quantos itens foram. O arquivo só aparece com esse nome depois de inteiro, e o que houver nele até lá continua como estava. Enquanto as colunas a mais são lidas, `tell` recebe de tempos em tempos quantos itens já foram e responde se é para parar.
pub fn save(
    path: &Path,
    format: Format,
    extras: &[Extra],
    list: &List,
    pipe: &str,
    tell: &(dyn Fn(usize) -> bool + Sync),
) -> Result<usize, Trouble> {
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
        result = write(&draft, format, extras, list, pipe, tell);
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

fn write(
    draft: &Path,
    format: Format,
    extras: &[Extra],
    list: &List,
    pipe: &str,
    tell: &(dyn Fn(usize) -> bool + Sync),
) -> Result<usize, Trouble> {
    let out = BufWriter::new(File::create(draft)?);
    let mut sheet = Sheet::new(out, format, between(), text(), extras)?;
    if format == Format::Csv && !extras.is_empty() {
        let aside;
        let rows: &mut dyn Iterator<Item = Row> = match list {
            List::These(rows) => &mut rows.iter().cloned(),
            List::Whole(search) => {
                aside = set_aside(search, pipe)?;
                &mut back(aside)
            }
            #[cfg(unix)]
            List::Kept(kept) => {
                aside = kept.take()?;
                &mut back(aside)
            }
        };
        look_up(&mut sheet, extras, rows, tell)?;
    } else {
        each(list, pipe, |rows| {
            rows.iter().try_for_each(|row| sheet.put(row, Vec::new()))
        })?;
    }
    sheet.out.flush()?;
    Ok(sheet.count)
}

/// Passa por todas as linhas, em pedaços.
fn each(
    list: &List,
    pipe: &str,
    mut see: impl FnMut(&[Row]) -> io::Result<()>,
) -> Result<(), Trouble> {
    let search = match list {
        List::These(rows) => return Ok(see(rows)?),
        List::Whole(search) => search.clone(),
        #[cfg(unix)]
        List::Kept(kept) => {
            for row in back(kept.take()?) {
                see(&[row])?;
            }
            return Ok(());
        }
    };
    let mut trouble = Ok(());
    let see = |rows: &[Row]| {
        trouble = see(rows);
        trouble.is_ok()
    };
    connect(pipe)
        .and_then(|mut stream| each_piece(&mut stream, search, see))
        .map_err(|_| Trouble::Service)?;
    Ok(trouble?)
}

/// Deixa as linhas da busca à parte. Ler as colunas demora, e o serviço não guarda a lista por tanto tempo.
fn set_aside(search: &Search, pipe: &str) -> Result<File, Trouble> {
    aside(|to| {
        each(&List::Whole(search.clone()), pipe, |rows| {
            write_message(&mut *to, &Reply::Taken(rows.to_vec()).encode())
        })
    })
}

/// Um arquivo que some sozinho ao ser fechado, com o que `fill` escrever nele.
fn aside(fill: impl FnOnce(&mut BufWriter<&File>) -> Result<(), Trouble>) -> Result<File, Trouble> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let number = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = format!("snout-lista-{}-{number}.tmp", std::process::id());
    let file = passing(&name)?;
    let mut to = BufWriter::new(&file);
    fill(&mut to)?;
    to.flush()?;
    drop(to);
    (&file).rewind()?;
    Ok(file)
}

#[cfg(windows)]
fn passing(name: &str) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;
    let mut how = File::options();
    let how = how.read(true).write(true).create_new(true);
    let how = how.custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
    how.open(std::env::temp_dir().join(name))
}

/// Já sai da pasta ao nascer, e só quem o abriu o vê. O `/tmp` de muitos sistemas fica na memória, e uma lista grande a encheria.
#[cfg(unix)]
fn passing(name: &str) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut how = File::options();
    how.read(true).write(true).create_new(true).mode(0o600);
    let open = |folder: &Path| {
        let path = folder.join(name);
        let file = how.open(&path)?;
        std::fs::remove_file(&path)?;
        Ok(file)
    };
    open(Path::new("/var/tmp")).or_else(|_: io::Error| open(&std::env::temp_dir()))
}

/// As linhas que [`aside`] deixou.
fn back(file: File) -> impl Iterator<Item = Row> {
    let mut from = BufReader::new(file);
    let next = move || match Reply::decode(&read_message(&mut from, MAX_REPLY).ok()??)? {
        Reply::Taken(rows) => Some(rows),
        _ => None,
    };
    std::iter::from_fn(next).flatten()
}

/// Escreve as linhas com o que cada arquivo tem nas colunas a mais. Quem abre os arquivos é um ajudante, como para a lista na tela.
fn look_up(
    sheet: &mut Sheet<impl Write>,
    extras: &[Extra],
    rows: &mut dyn Iterator<Item = Row>,
    tell: &(dyn Fn(usize) -> bool + Sync),
) -> Result<(), Trouble> {
    let program = process::own()?;
    let fields: Vec<String> = extras.iter().map(|extra| extra.field.clone()).collect();
    let (done, last) = (AtomicUsize::new(0), Mutex::new(Instant::now()));
    let (is_stopped, is_broken) = (AtomicBool::new(false), AtomicBool::new(false));
    // Pergunta-se daqui, e não a cada item, porque um arquivo sozinho já pode demorar.
    let is_over = || {
        let mut last = last.lock().unwrap();
        if last.elapsed() >= NEWS {
            *last = Instant::now();
            is_stopped.fetch_or(tell(done.load(Ordering::Relaxed)), Ordering::Relaxed);
        }
        is_stopped.load(Ordering::Relaxed) || is_broken.load(Ordering::Relaxed)
    };
    let mut result = Ok(());
    // O que sumiu do disco depois da busca não tem o que ser lido.
    let mut rows = rows.filter(|row| !row.name.is_empty());
    let next = || rows.next().map(|row| (row, fields.clone()));
    let put = |row: &Row, facts: Option<Vec<Fact>>| {
        if result.is_ok() {
            let mut cells: Vec<String> = facts.into_iter().flatten().map(cell).collect();
            cells.resize(fields.len(), String::new());
            result = sheet.put(row, cells);
            is_broken.store(result.is_err(), Ordering::Relaxed);
            done.fetch_add(1, Ordering::Relaxed);
        }
    };
    sieve::look_up(&program, next, put, is_over);
    result?;
    if is_stopped.into_inner() {
        return Err(Trouble::Stopped);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::property;
    use snout::slash::SLASH;
    use snout::text::BOTH;

    fn row(folder: &str, name: &str, size: u64) -> Row {
        Row {
            size,
            name: name.into(),
            folder: folder.into(),
            ..Default::default()
        }
    }

    fn save(path: &Path, list: &List, pipe: &str) -> Result<usize, Trouble> {
        super::save(path, Format::of(path), &[], list, pipe, &|_| false)
    }

    fn extras(all: &[(&str, &str)]) -> Vec<Extra> {
        let one = |(field, title): &(&str, &str)| Extra {
            field: (*field).to_owned(),
            title: (*title).to_owned(),
        };
        all.iter().map(one).collect()
    }

    fn written(format: Format, between: &'static str, t: &Text, rows: &[Row]) -> String {
        let mut sheet = Sheet::new(Vec::new(), format, between, t, &[]).unwrap();
        for row in rows {
            sheet.put(row, Vec::new()).unwrap();
        }
        assert_eq!(
            sheet.count,
            rows.iter().filter(|r| !r.name.is_empty()).count()
        );
        let text = String::from_utf8(sheet.out).unwrap();
        text.strip_prefix(MARK).unwrap().replace(END, "\r\n")
    }

    #[cfg(windows)]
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

    #[cfg(windows)]
    #[test]
    fn colunas_vao_na_frente_da_lista() {
        let list = || List::These(vec![row(r"C:\a", "1.txt", 1)]);
        for extras in [
            extras(&[]),
            extras(&[("System.Music.Artist", "Artistas participantes")]),
            extras(&[("System.Title", ""), (property::MD5, "MD5")]),
        ] {
            let packed = [head(&extras), list().pack()].concat();
            assert_eq!(unpack(&packed), Some((extras, list())));
            assert_eq!(unpack(&packed[1..packed.len() - 1]), None);
        }
        assert_eq!(unpack(b""), None);
        assert_eq!(unpack(b"System.Title\t\n"), None);
    }

    #[test]
    fn celula_leva_o_que_a_janela_mostra() {
        let fact = |value, shown: &str| Fact {
            value,
            shown: shown.into(),
        };
        // O Windows guarda a duração em pedaços de cem nanossegundos, e ninguém quer isso numa planilha.
        let long = fact(Value::Number(2_000_000_000.0), "00:03:20");
        assert_eq!(cell(long), "00:03:20");
        assert_eq!(cell(fact(Value::Number(0.0), "")), "0");
        assert_eq!(cell(fact(Value::Text("a; b".into()), "a; b")), "a; b");
        assert_eq!(cell(Fact::default()), "");
        let at = 1_718_452_800;
        assert_eq!(cell(fact(Value::Date(at), "15/06/2024")), moment(at));
    }

    /// Nenhuma destas colunas precisa abrir os arquivos, que nem existem: a primeira vem do registro, e um texto não tem artista.
    #[cfg(windows)]
    #[test]
    fn planilha_leva_as_colunas_a_mais() {
        let folder = std::env::temp_dir().join(format!("snout-colunas-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (from, path) = (folder.join("lista.efu"), folder.join("saída.csv"));
        let count = 700;
        let line = |i| format!("X:{SLASH}não existe{SLASH}{i:03}.txt,{i}\r\n");
        let lines: String = (0..count).map(line).collect();
        std::fs::write(&from, format!("Filename,Size\r\n{lines}")).unwrap();
        let saved = snout::saved::Saved::open(&from).unwrap();
        let more = extras(&[
            (property::RUNS, "Aberturas; do Snout"),
            ("System.Music.Artist", "Artista"),
        ]);
        let whole = List::Whole(Search {
            text: ".txt".into(),
            ..Default::default()
        });
        let these = List::These(vec![
            row(r"X:\a", "1.txt", 1),
            Row::default(),
            row(r"X:\a", "2.txt", 2),
        ]);
        let between = between();
        for (list, wanted) in [(&whole, count), (&these, 2)] {
            let done =
                super::save(&path, Format::Csv, &more, list, saved.pipe(), &|_| false).unwrap();
            assert_eq!(done, wanted);
            let sheet = std::fs::read_to_string(&path).unwrap();
            let mut lines = sheet.trim_start_matches('\u{feff}').lines();
            let title = quoted("Aberturas; do Snout", between);
            let end = format!("{between}{title}{between}Artista");
            assert!(lines.next().unwrap().ends_with(&end), "{sheet}");
            let end = format!("{between}0{between}");
            assert!(lines.clone().all(|line| line.ends_with(&end)), "{sheet}");
            assert_eq!(lines.count(), wanted);
        }
        // Nos outros formatos não há onde pôr colunas.
        let paths = folder.join("saída.txt");
        super::save(&paths, Format::Paths, &more, &these, saved.pipe(), &|_| {
            true
        })
        .unwrap();
        assert_eq!(std::fs::read_to_string(&paths).unwrap().lines().count(), 2);

        // Quem manda parar fica com o que já tinha.
        let before = std::fs::read(&path).unwrap();
        let heard = Mutex::new(Vec::new());
        let endless = List::These(vec![row(r"X:\a", "1.txt", 1); 300_000]);
        let tell = |done| {
            heard.lock().unwrap().push(done);
            true
        };
        let stopped = super::save(&path, Format::Csv, &more, &endless, saved.pipe(), &tell);
        assert!(matches!(stopped, Err(Trouble::Stopped)), "{stopped:?}");
        assert!(matches!(heard.lock().unwrap()[..], [1..300_000]));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 3);
        drop(saved);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// A lista que a janela fez é guardada na hora, e o que ela mostrar depois não muda o arquivo.
    #[cfg(unix)]
    #[test]
    fn lista_da_janela_sai_como_estava_ao_exportar() {
        let folder = std::env::temp_dir().join(format!("snout-guardada-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("lista.txt");
        let rows = |range: Range<u32>| {
            let one = |at| row("/a", &format!("{at}.txt"), 1);
            Some(range.map(one).collect::<Vec<_>>())
        };
        let kept = List::Kept(Kept::new(700, rows));
        assert_eq!(save(&path, &kept, "").unwrap(), 700);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("/a/0.txt\n/a/1.txt\n") && text.ends_with("/a/699.txt\n"));
        assert_eq!(text.lines().count(), 700);
        // As colunas a mais também saem dela.
        let sheet = folder.join("lista.csv");
        let kept = List::Kept(Kept::new(300, rows));
        let more = extras(&[(property::RUNS, "Aberturas")]);
        let done = super::save(&sheet, Format::Csv, &more, &kept, "", &|_| false);
        assert_eq!(done.unwrap(), 300);
        let text = std::fs::read_to_string(&sheet).unwrap();
        assert!(
            text.lines().next().unwrap().ends_with("Aberturas"),
            "{text}"
        );
        // A lista mudou no meio, e metade dela não pode passar por inteira.
        let half = move |range: Range<u32>| (range.start == 0).then(|| rows(range)).flatten();
        let kept = List::Kept(Kept::new(700, half));
        let done = save(&folder.join("outra.txt"), &kept, "");
        assert!(matches!(done, Err(Trouble::Service)), "{done:?}");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Um nome que não é texto continua levando ao arquivo dele.
    #[cfg(unix)]
    #[test]
    fn caminho_que_nao_e_texto_sai_como_e() {
        let odd = Row {
            name: b"a\xff.txt".to_vec(),
            folder: b"/a".to_vec(),
            ..Row::default()
        };
        let mut sheet = Sheet::new(Vec::new(), Format::Paths, ";", text(), &[]).unwrap();
        sheet.put(&odd, Vec::new()).unwrap();
        assert_eq!(sheet.out, b"/a/a\xff.txt\n");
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
            assert!(line.ends_with(";1536;;;;;N"), "{line}");
            assert_eq!((lines.next(), lines.next()), (Some(""), None));
        }
    }

    #[test]
    fn planilha_traz_todas_as_datas_e_os_atributos() {
        let row = Row {
            modified: 86_400 * 400,
            created: 86_400 * 800,
            accessed: 86_400 * 1200,
            seen: 86_400 * 1600,
            attributes: 3,
            ..row("C:", "a.txt", 7)
        };
        let sheet = written(Format::Csv, ";", BOTH[0], std::slice::from_ref(&row));
        let dates = [row.modified, row.created, row.accessed, row.seen];
        let dates = dates.map(|at| moment(at.into()));
        let end = format!(";7;{};RH\r\n", dates.join(";"));
        assert!(sheet.ends_with(&end), "{sheet}");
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
        let paths = rows.map(|row| String::from_utf8(row.path()).unwrap());
        assert!(paths[0].ends_with("ação; 1.txt"));
        assert_eq!(text, format!("{}\r\n{}\r\n", paths[0], paths[2]));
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
            let mut names: Vec<_> = names.collect();
            names.sort();
            names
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
        let lines = ["1.txt", "2.txt"].map(|name| format!(r"C:\a{SLASH}{name}{END}"));
        assert_eq!(text, format!("{MARK}{}", lines.concat()));
        assert_eq!(names(), ["lista.txt"]);

        // Outro programa está com ele aberto, e isso aparece antes de se falar com o serviço.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let mut how = File::options();
            let busy = how.read(true).share_mode(0).open(&path).unwrap();
            let done = save(&path, &whole, nowhere);
            assert!(matches!(done, Err(Trouble::File(_))));
            drop(busy);
        }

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
