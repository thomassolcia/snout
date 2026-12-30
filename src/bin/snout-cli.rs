//! O Snout no terminal: faz uma busca, escreve o que achou e termina.
//!
//! A janela não serve para isso porque o Windows não espera um programa de janela acabar, nem dá a ele a saída do terminal.

use snout::command::{self, Coded, Column, END, Format, Sheet, Show, Sort, Wish, Wrong};
use snout::protocol::{MAX_ROWS, MAX_TEXT, PIPE, Row, Search};
use snout::search::Order;
use snout::seek::{Found, Trouble, seek};
use snout::text::text;
use snout::{process, sieve};
use std::collections::VecDeque;
use std::io::{self, BufWriter, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

/// Os códigos com que ele termina, que são os do `es`.
const FAILED: u8 = 1;
const BAD_OPTION: u8 = 6;
const OFFLINE: u8 = 8;
const NOTHING: u8 = 9;

fn main() -> ExitCode {
    ExitCode::from(system::help_out().unwrap_or_else(run))
}

fn run() -> u8 {
    let t = text();
    let wish = match system::wish() {
        Ok(wish) => wish,
        Err(wrong) => {
            let line = match wrong {
                Wrong::Option(name) => t.cli_option.replace('*', &name),
                Wrong::Value(name) => t.cli_value.replace('*', &name),
            };
            eprintln!("{line}");
            return BAD_OPTION;
        }
    };
    let list = match system::list(&wish) {
        Ok(list) => list,
        Err(line) => {
            eprintln!("{line}");
            return FAILED;
        }
    };
    match answer(&wish, list.as_ref().map(|list| list.pipe())) {
        Ok(0) if wish.fails_empty => NOTHING,
        Ok(_) => 0,
        Err(Trouble::Offline) => {
            eprintln!("{}", t.offline);
            OFFLINE
        }
        Err(Trouble::Unclear(term, is_mixed)) => {
            let line = if is_mixed { t.mixed } else { t.cli_unclear };
            eprintln!("{}", line.replace('*', &term));
            BAD_OPTION
        }
        Err(Trouble::NoRuns) => {
            eprintln!("{}", t.no_runs);
            FAILED
        }
        // Quem lia a saída já tem o que queria, como em `snout-cli foto | select -First 1`.
        Err(Trouble::Broken(e)) if e.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(Trouble::Broken(e)) => {
            eprintln!("{}", t.cli_failed.replace('*', &e.to_string()));
            FAILED
        }
    }
}

/// O canal do serviço. Um teste conversa com o serviço dele, e não com o desta pessoa.
fn pipe() -> String {
    let other = std::env::var("SNOUT_CANAL_DO_TESTE").ok();
    other
        .filter(|_| cfg!(debug_assertions))
        .unwrap_or_else(|| PIPE.to_owned())
}

/// Para onde a lista vai quando não é para um arquivo.
fn output(wish: &Wish) -> Coded<impl Write + use<>> {
    let out = io::stdout();
    // No terminal quem cuida das letras é a biblioteca, e com qualquer página de código. Uma lista do Everything é sempre UTF-8, senão ela não abre de volta.
    let is_plain = out.is_terminal() || wish.is_utf8 || wish.format == Format::Efu;
    Coded {
        page: if is_plain { 0 } else { system::page() },
        out: BufWriter::new(out),
    }
}

/// Escreve o que foi pedido e devolve quantos itens foram.
fn answer(wish: &Wish, list: Option<&str>) -> Result<u64, Trouble> {
    let t = text();
    let mut out = output(wish);
    match wish.show {
        Show::Help => {
            out.write_all(t.cli_help.replace('\n', END).as_bytes())?;
            out.flush()?;
            return Ok(1);
        }
        Show::Version => {
            write!(out, "Snout {}{END}", env!("CARGO_PKG_VERSION"))?;
            out.flush()?;
            return Ok(1);
        }
        _ => {}
    }
    if wish.text.len() > MAX_TEXT {
        return Err(io::Error::from(io::ErrorKind::ArgumentListTooLong).into());
    }
    let program = process::own()?;
    let (order, field) = match wish.sort.clone() {
        Some((Sort::By(order), is_descending)) => ((order, is_descending), None),
        Some((Sort::Field(field), way)) => ((Order::Name, false), Some((field, way))),
        None => ((Order::Name, false), None),
    };
    let without = if wish.is_whole || list.is_some() {
        Vec::new()
    } else {
        system::excluded()?
    };
    let pipe = list.map_or_else(pipe, str::to_owned);
    let search = Search {
        text: wish.text.clone(),
        manners: wish.manners,
        kind: wish.kind,
        order: order.0,
        descending: order.1,
        habits: system::habits(),
        without,
        ..Search::default()
    };
    let found = seek(&pipe, &program, search, field)?;
    if found.unread > 0 {
        let line = if found.unread == 1 {
            t.unread.to_owned()
        } else {
            t.unread_many.replace('*', &found.unread.to_string())
        };
        if cfg!(unix) && found.is_lame {
            eprintln!("{line} ({})", t.no_pages);
        } else {
            eprintln!("{line}");
        }
    }
    let total = found.total.into();
    match wish.show {
        Show::Count => write!(out, "{total}{END}")?,
        Show::Space => write!(out, "{}{END}", found.space)?,
        _ => return show(wish, found, program, out),
    }
    out.flush()?;
    Ok(total)
}

fn show(
    wish: &Wish,
    found: Found,
    program: PathBuf,
    out: Coded<impl Write>,
) -> Result<u64, Trouble> {
    let Some(path) = &wish.file else {
        let is_utf8 = out.is_utf8();
        return Ok(write(
            Sheet::new(out, wish, is_utf8)?,
            wish,
            found,
            program,
        )?);
    };
    let mut count = 0;
    command::save(path, |out| {
        // Num arquivo o texto é sempre UTF-8, e sem esta marca o Excel e o PowerShell trocam os acentos.
        if cfg!(windows) && ![Format::Json, Format::Efu].contains(&wish.format) {
            out.write_all("\u{feff}".as_bytes())?;
        }
        count = write(Sheet::new(out, wish, true)?, wish, found, program)?;
        Ok(())
    })?;
    Ok(count)
}

fn write(
    mut sheet: Sheet<impl Write>,
    wish: &Wish,
    found: Found,
    program: PathBuf,
) -> io::Result<u64> {
    let mut pages = Pages {
        left: wish.most.unwrap_or(u32::MAX),
        at: wish.skip,
        found,
        rows: VecDeque::new(),
        trouble: Ok(()),
    };
    let fields = wish.shown().into_iter().filter_map(|column| match column {
        Column::Field(field) => Some(field),
        _ => None,
    });
    let fields: Vec<String> = fields.collect();
    if fields.is_empty() {
        for row in pages.by_ref() {
            sheet.put(&row, &[])?;
        }
    } else {
        look_up(&program, &mut pages, &mut sheet, &fields)?;
    }
    pages.trouble?;
    let count = sheet.count;
    sheet.end()?;
    Ok(count)
}

/// Escreve as linhas com as propriedades de cada arquivo ao lado.
fn look_up(
    program: &Path,
    pages: &mut Pages,
    sheet: &mut Sheet<impl Write>,
    fields: &[String],
) -> io::Result<()> {
    let mut result = Ok(());
    let is_over = AtomicBool::new(false);
    let next = || pages.next().map(|row| (row, fields.to_vec()));
    let tell = |row: &Row, facts: Option<Vec<_>>| {
        if result.is_ok() {
            result = sheet.put(row, &facts.unwrap_or_default());
            is_over.store(result.is_err(), Ordering::Relaxed);
        }
    };
    let is_done = || is_over.load(Ordering::Relaxed);
    sieve::look_up(program, next, tell, is_done);
    result
}

/// As linhas da lista, uma de cada vez, pedidas ao serviço aos punhados.
struct Pages {
    found: Found,
    rows: VecDeque<Row>,
    at: u32,
    left: u32,
    trouble: io::Result<()>,
}

impl Iterator for Pages {
    type Item = Row;

    fn next(&mut self) -> Option<Row> {
        while self.rows.is_empty() {
            let count = self.left.min(MAX_ROWS);
            if count == 0 || self.at >= self.found.total {
                return None;
            }
            match self.found.page(self.at, count) {
                Ok(rows) => self.rows = rows.into(),
                Err(e) => {
                    self.trouble = Err(e);
                    return None;
                }
            }
            self.at = self.at.saturating_add(count);
            self.left -= count;
        }
        self.rows.pop_front()
    }
}

/// O que muda de um sistema para o outro.
#[cfg(windows)]
mod system {
    use super::*;
    use snout::calendar::Habits;
    use snout::format::Local;
    use snout::lists;
    use snout::saved::{self, Saved};
    use snout::setup::SETTINGS;
    use windows_sys::Win32::System::Console::GetConsoleOutputCP;

    /// Este mesmo programa também é o ajudante preso da peneira e quem serve uma lista guardada. Devolve o código com que ele termina, se foi para isso que o chamaram.
    pub fn help_out() -> Option<u8> {
        process::keep_quiet();
        match std::env::args().nth(1).as_deref()? {
            sieve::HAND => Some(sieve::hand().is_err() as u8),
            saved::SERVE => Some(saved::serve().is_err() as u8),
            _ => None,
        }
    }

    pub fn wish() -> Result<Wish, Wrong> {
        command::read(&command::line())
    }

    /// A lista guardada em que procurar, ou por que ela não abriu.
    pub fn list(wish: &Wish) -> Result<Option<Saved>, String> {
        let Some(path) = wish.list.as_deref() else {
            return Ok(None);
        };
        let saved = Saved::open(path).map_err(|e| saved::explain(path, &e))?;
        Ok(Some(saved))
    }

    pub fn page() -> u32 {
        // SAFETY: a chamada só consulta.
        unsafe { GetConsoleOutputCP() }
    }

    pub fn excluded() -> io::Result<Vec<String>> {
        lists::excluded(SETTINGS)
    }

    pub fn habits() -> Habits {
        Local::current().habits
    }
}

/// O que muda de um sistema para o outro.
#[cfg(unix)]
mod system {
    use super::*;
    use snout::calendar::Habits;
    use snout::{lists, prefs, property};

    pub enum NoList {}

    impl NoList {
        pub fn pipe(&self) -> &str {
            match *self {}
        }
    }

    /// Este mesmo programa também é o ajudante preso da peneira. Devolve o código com que ele termina, se foi para isso que o chamaram.
    pub fn help_out() -> Option<u8> {
        let is_hand = std::env::args_os()
            .nth(1)
            .is_some_and(|word| word == sieve::HAND);
        is_hand.then(|| sieve::hand().is_err() as u8)
    }

    pub fn wish() -> Result<Wish, Wrong> {
        let words = std::env::args_os().skip(1);
        command::read_args(words.map(|word| word.to_string_lossy().into_owned()))
    }

    pub fn list(wish: &Wish) -> Result<Option<NoList>, String> {
        let is_run =
            |column: &Column| matches!(column, Column::Field(field) if property::is_run(field));
        if wish.shown().iter().any(is_run) {
            return Err(text().no_runs.to_owned());
        }
        Ok(None)
    }

    pub fn page() -> u32 {
        0
    }

    pub fn excluded() -> io::Result<Vec<String>> {
        match lists::excluded(&prefs::home()) {
            // Com `runuser` e parecidos, a pasta das preferências pode ser a de outra pessoa, e a lista dela não vale para esta conta.
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(Vec::new()),
            result => result,
        }
    }

    pub fn habits() -> Habits {
        Habits::current()
    }
}
