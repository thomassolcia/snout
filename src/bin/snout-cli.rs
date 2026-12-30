//! Snout in the terminal: runs a search, writes what it found and exits.
//!
//! The window does not work for this because Windows does not wait for a window program to finish, nor give it the terminal's output.

use snout::command::{self, Coded, Column, END, Format, Sheet, Show, Sort, Wish, Wrong};
use snout::protocol::{MAX_ROWS, MAX_TEXT, PIPE, Row, Search};
use snout::saved::{self, Saved};
use snout::search::Order;
use snout::seek::{Found, Trouble, seek};
use snout::text::text;
use snout::{process, sieve};
use std::collections::VecDeque;
use std::io::{self, BufWriter, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

/// The codes it exits with, which are those of `es`.
const FAILED: u8 = 1;
const BAD_OPTION: u8 = 6;
const OFFLINE: u8 = 8;
const NOTHING: u8 = 9;

fn main() -> ExitCode {
    #[cfg(windows)]
    process::keep_quiet();
    ExitCode::from(help_out().unwrap_or_else(run))
}

/// This same program is also the confined helper of the sieve and the one that serves a saved list. Returns the code it exits with, if that is what it was called for.
fn help_out() -> Option<u8> {
    match std::env::args_os().nth(1)?.to_str()? {
        sieve::HAND => Some(sieve::hand().is_err() as u8),
        saved::SERVE => Some(saved::serve().is_err() as u8),
        _ => None,
    }
}

/// The saved list to search in, or why it did not open.
fn list(wish: &Wish) -> Result<Option<Saved>, String> {
    let Some(path) = wish.list.as_deref() else {
        return Ok(None);
    };
    let saved = Saved::open(path).map_err(|e| saved::explain(path, &e))?;
    Ok(Some(saved))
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
    let list = match list(&wish) {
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
        // Whoever was reading the output already has what they wanted, as in `snout-cli foto | select -First 1`.
        Err(Trouble::Broken(e)) if e.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(Trouble::Broken(e)) => {
            eprintln!("{}", t.cli_failed.replace('*', &e.to_string()));
            FAILED
        }
    }
}

/// The service's pipe. A test talks to its own service, not to this user's.
fn pipe() -> String {
    let other = std::env::var("SNOUT_TEST_PIPE").ok();
    other
        .filter(|_| cfg!(debug_assertions))
        .unwrap_or_else(|| PIPE.to_owned())
}

/// Where the list goes when it is not to a file.
fn output(wish: &Wish) -> Coded<impl Write + use<>> {
    let out = io::stdout();
    // In the terminal the library takes care of the characters, with any code page. An Everything list is always UTF-8, otherwise it does not open again.
    let is_plain = out.is_terminal() || wish.is_utf8 || wish.format == Format::Efu;
    Coded {
        page: if is_plain { 0 } else { system::page() },
        out: BufWriter::new(out),
    }
}

/// Writes what was asked for and returns how many items there were.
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
        // In a file the text is always UTF-8, and without this mark Excel and PowerShell garble the accents.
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

/// Writes the lines with the properties of each file alongside.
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

/// The lines of the list, one at a time, requested from the service in handfuls.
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

/// What changes from one system to the other.
#[cfg(windows)]
mod system {
    use super::*;
    use snout::calendar::Habits;
    use snout::format::Local;
    use snout::lists;
    use snout::setup::SETTINGS;
    use windows_sys::Win32::System::Console::GetConsoleOutputCP;

    pub fn wish() -> Result<Wish, Wrong> {
        command::read(&command::line())
    }

    pub fn page() -> u32 {
        // SAFETY: the call only queries.
        unsafe { GetConsoleOutputCP() }
    }

    pub fn excluded() -> io::Result<Vec<String>> {
        lists::excluded(SETTINGS)
    }

    pub fn habits() -> Habits {
        Local::current().habits
    }
}

/// What changes from one system to the other.
#[cfg(unix)]
mod system {
    use super::*;
    use snout::calendar::Habits;
    use snout::{lists, prefs};

    pub fn wish() -> Result<Wish, Wrong> {
        let words = std::env::args_os().skip(1);
        command::read_args(words.map(|word| word.to_string_lossy().into_owned()))
    }

    pub fn page() -> u32 {
        0
    }

    pub fn excluded() -> io::Result<Vec<String>> {
        match lists::excluded(&prefs::home()) {
            // With `runuser` and the like, the preferences folder may be someone else's, and their list does not apply to this account.
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(Vec::new()),
            result => result,
        }
    }

    pub fn habits() -> Habits {
        Habits::current()
    }
}
