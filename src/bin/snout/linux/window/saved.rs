//! The saved list: the window that only shows what is in it, and how one is opened from another.

use super::*;
use snout::command::{Sort, Wish as Asked};
use snout::process::myself;
use snout::saved::{self, Lent};
use snout::{efu, format};
use std::path::Path;
use std::time::UNIX_EPOCH;

/// The list this window shows instead of the computer.
pub struct Listed {
    name: String,
    /// From when it is, for the status bar.
    about: String,
    pub pipe: String,
    /// Whoever serves it goes away with the window.
    _lent: Option<Lent>,
}

impl Listed {
    pub fn open(path: &Path) -> io::Result<Self> {
        let program = myself().ok_or(io::ErrorKind::NotFound)?;
        let lent = Lent::open(&program.with_file_name("snout-cli"), path)?;
        let pipe = lent.pipe().to_owned();
        Ok(Self {
            _lent: Some(lent),
            ..Self::at(path, pipe)
        })
    }

    pub(super) fn at(path: &Path, pipe: String) -> Self {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let changed = path.metadata().and_then(|data| data.modified()).ok();
        let at = changed.and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        let at = u32::try_from(at.map_or(0, |at| at.as_secs())).unwrap_or(0);
        Self {
            name: name.into_owned(),
            about: text().list_of.replace('*', &format::date(at)),
            pipe,
            _lent: None,
        }
    }
}

/// What concerns the search on the whole computer. The window of a saved list only has the list, and there this is grayed out.
fn is_of_computer(command: Command) -> bool {
    matches!(
        command,
        Command::Options
            | Command::Latest
            | Command::Drives
            | Command::Web
            | Command::Without
            | Command::Taste(Taste::Folders)
    )
}

/// Why the list didn't open.
fn reason(path: &Path, error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(number) => actions::reason(number, ""),
        None => saved::explain(path, error),
    }
}

impl Window {
    /// The same window, with what is in a list instead of what is on the computer.
    pub fn of_list(mut self, list: Listed) -> Self {
        self.pipe.clone_from(&list.pipe);
        self.saved = Some(list);
        self.show_folders();
        self.search();
        self
    }

    /// Runs the search that came on the command line.
    pub fn begin(&mut self, asked: Asked) {
        match asked.sort {
            Some((Sort::By(order), is_down)) => {
                (self.settings.order, self.settings.is_descending) = (order, is_down);
                self.extras.order = None;
            }
            Some((Sort::Field(field), is_down)) => self.extras.order = Some((field, is_down)),
            None if asked.text.is_empty() && asked.kind.is_none() => return,
            None => {}
        }
        self.kind = asked.kind;
        self.field.write(&asked.manners.spelled(&asked.text));
        self.search();
    }

    /// Says why the requested list isn't here.
    pub fn tell_unlisted(&mut self, path: &Path, error: &io::Error) {
        self.tell(text().list_failed, &reason(path, error));
    }

    /// Whether this command means anything in this window.
    pub(super) fn suits(&self, command: Command) -> bool {
        self.saved.is_none() || !is_of_computer(command)
    }

    /// What the field says when nothing is typed in it.
    pub fn hint(&self) -> String {
        match &self.saved {
            Some(list) => text().list_hint.replace('*', &list.name),
            None => text().hint.to_owned(),
        }
    }

    /// The name of the window in the taskbar. That of a list also says which list it is.
    pub fn caption(&self) -> String {
        let search = self.asked.trim();
        match &self.saved {
            Some(list) if search.is_empty() => caption(&list.name),
            Some(list) => caption(&format!("{search} - {}", list.name)),
            None => caption(search),
        }
    }

    /// What the status bar says about the list, before the rest.
    pub(super) fn about_list(&self, line: String) -> String {
        match &self.saved {
            Some(list) => format!("{} · {line}", list.about),
            None => line,
        }
    }

    /// Shows the list in another window, which belongs to a process of its own.
    pub(super) fn open_list(&mut self, path: PathBuf) {
        self.list_folder = path.parent().map(Path::to_owned);
        match efu::check(&path) {
            Ok(()) => self.wishes.push_back(Wish::List(path)),
            Err(error) => self.tell_unlisted(&path, &error),
        }
    }
}
