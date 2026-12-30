//! What is done with the chosen items.

use super::carry::{self, Outcome, Why};
use super::dates::Missed;
use super::line::{self, COLUMNS};
use super::menu::Action;
use super::programs::Program;
use super::screen::{Clip, News, Post};
use super::trash::{self, Fault};
use snout::protocol::Row;
use snout::text::{plain, text};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Up to how many programs and folders open without asking.
pub const OPEN_FREELY: usize = 15;
pub const REVEAL_FREELY: usize = 10;
/// And how many shortcuts the desktop gets.
pub const LINK_FREELY: usize = 15;

/// What to ask before changing a lot of things at once: title, explanation and button.
pub fn doubt(action: Action, rows: &[Row]) -> Option<[String; 3]> {
    let t = text();
    let ask = |title: &str, many: usize, body: &str| {
        let title = title.replace('*', &line::number(many as u64));
        Some([title, body.to_owned(), plain(t.open)])
    };
    let folders = folders(rows).len();
    match action {
        Action::Open if rows.len() > OPEN_FREELY => ask(t.open_many, rows.len(), t.open_many_body),
        Action::Reveal if folders > REVEAL_FREELY => {
            ask(t.reveal_many, folders, t.reveal_many_body)
        }
        Action::Link if rows.len() > LINK_FREELY => {
            let title = t.link_many.replace('*', &line::number(rows.len() as u64));
            Some([title, t.link_many_body.to_owned(), t.link_go.to_owned()])
        }
        // A single one goes right ahead, as in Explorer. With several, some of them may not even be on screen.
        Action::Delete if rows.len() > 1 => {
            let space = outermost(rows).iter().map(|row| row.size).sum();
            let body = t.trash_many_body.replace('*', &line::size(space));
            let body = body.replace('#', &names(rows));
            let title = t.delete_many.replace('*', &line::number(rows.len() as u64));
            Some([title, body, plain(t.delete)])
        }
        Action::Erase => {
            let title = match rows.len() {
                1 => t.erase_one.to_owned(),
                many => t.erase_many.replace('*', &line::number(many as u64)),
            };
            let body = format!("{}\n\n{}", t.erase_body, names(rows));
            Some([title, body, plain(t.erase)])
        }
        _ => None,
    }
}

/// How many names a question shows.
const NAMES: usize = 5;

fn short_name(row: &Row) -> String {
    const LONG: usize = 48;
    let name = line::shown(&row.name);
    if name.chars().count() <= LONG {
        return name;
    }
    let start: String = name.chars().take(LONG - 1).collect();
    format!("{start}…")
}

/// One name per line, and how many more there are.
fn names(rows: &[Row]) -> String {
    let mut names: Vec<String> = rows.iter().take(NAMES).map(short_name).collect();
    if let Some(more) = rows.len().checked_sub(NAMES).filter(|more| *more > 0) {
        names.push(text().and_more.replace('*', &line::number(more as u64)));
    }
    names.join("\n")
}

/// The items without those inside a folder that was also chosen, which go along with it.
pub fn outermost(rows: &[Row]) -> Vec<&Row> {
    let folders: HashSet<Vec<u8>> = rows.iter().filter(|r| r.is_dir).map(Row::path).collect();
    let is_inside = |row: &Row| {
        let ends = row.folder.iter().enumerate().filter(|(_, b)| **b == b'/');
        let ends = ends.map(|(at, _)| at).chain([row.folder.len()]);
        ends.into_iter()
            .any(|end| folders.contains(&row.folder[..end]))
    };
    rows.iter().filter(|row| !is_inside(row)).collect()
}

pub fn path_of(row: &Row) -> PathBuf {
    PathBuf::from(OsString::from_vec(row.path()))
}

/// Whether its name or place can be changed. The root is the disk itself.
pub fn can_change(row: &Row) -> bool {
    !row.name.is_empty()
}

/// Why the system did not do what was asked, by the error number.
pub fn reason(number: i32, name: &str) -> String {
    let t = text();
    match number {
        libc::EEXIST | libc::ENOTEMPTY => t.name_taken.replace('*', name),
        libc::EACCES | libc::EPERM => t.denied.to_owned(),
        libc::EROFS => t.read_only.to_owned(),
        libc::ENOENT => format!("{}.", t.gone),
        libc::ENAMETOOLONG => t.name_long.to_owned(),
        libc::EINVAL | libc::EILSEQ => t.name_wrong.to_owned(),
        _ => told(number),
    }
}

fn told(number: i32) -> String {
    let error = io::Error::from_raw_os_error(number).to_string();
    text().system_said.replace('*', &error)
}

/// The title and explanation for the items that stayed where they were.
pub fn kept(left: &[(Row, Fault)]) -> Option<[String; 2]> {
    let t = text();
    let (row, fault) = left.first()?;
    let title = match left.len() {
        1 => t.undeleted[0].to_owned(),
        many => t.undeleted[1].replace('*', &line::number(many as u64)),
    };
    let why = match fault {
        Fault::InTrash => t.in_trash.to_owned(),
        Fault::NoTrash => t.no_trash.to_owned(),
        Fault::HasDisk => t.has_disk.to_owned(),
        // Here there is no new name for the disk to refuse.
        Fault::Other(libc::EINVAL) => told(libc::EINVAL),
        Fault::Other(number) => reason(*number, ""),
    };
    let body = match left.len() {
        1 => format!("{why}\n\n{}", short_name(row)),
        _ => format!("{}: {why}", short_name(row)),
    };
    Some([title, body])
}

/// The question for what has nowhere to go: the Trash does not exist or is where it already is. `None` if what gets in the way is something else, which has to be understood first.
pub fn homeless(left: &[(Row, Fault)]) -> Option<[String; 3]> {
    let t = text();
    let fault = &left.first()?.1;
    let (title, body) = match fault {
        Fault::NoTrash => (t.no_trash, t.no_trash_body),
        Fault::InTrash => (t.in_trash, t.in_trash_body),
        _ => return None,
    };
    if left.iter().any(|(_, other)| other != fault) {
        return None;
    }
    let rows: Vec<Row> = left.iter().map(|(row, _)| row.clone()).collect();
    let body = body.replace('#', &names(&rows));
    Some([title.to_owned(), body, plain(t.erase)])
}

/// What a folder is called in a sentence.
pub fn folder_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    line::shown(name.as_bytes())
}

/// The title and explanation of a question about names that already exist at the destination.
pub fn clash(names: &[Vec<u8>], to: &Path) -> [String; 2] {
    let t = text();
    let row = |name: &Vec<u8>| Row {
        name: name.clone(),
        ..Row::default()
    };
    let rows: Vec<Row> = names.iter().map(row).collect();
    let title = match &rows[..] {
        [row] => t.clash_one.replace('*', &short_name(row)),
        rows => t.clash_many.replace('*', &line::number(rows.len() as u64)),
    };
    let body = match rows.len() {
        1 => t.clash_note.to_owned(),
        _ => format!("{}\n\n{}", self::names(&rows), t.clash_note),
    };
    [title.replace('#', &folder_name(to)), body]
}

/// The title and explanation for what was not copied or moved, if anything.
pub fn uncarried(out: &Outcome) -> Option<[String; 2]> {
    let (t, at) = (text(), usize::from(out.is_move));
    let is_only = out.done == 0 && out.missed == 1;
    let title = if is_only {
        t.uncarried[at]
    } else {
        t.uncarried_many[at]
    };
    let line = |(path, why): &(Vec<u8>, Why)| {
        let name = folder_name(Path::new(OsStr::from_bytes(path)));
        let row = Row {
            name: name.into_bytes(),
            ..Row::default()
        };
        let name = short_name(&row);
        let why = match why {
            Why::Inside => t.why_inside.to_owned(),
            Why::Unread => t.why_unread.to_owned(),
            Why::Special => t.why_special.to_owned(),
            Why::NoTrash => t.why_no_trash.to_owned(),
            Why::HasDisk => t.has_disk.to_owned(),
            Why::Full => t.why_full.to_owned(),
            Why::Other(number) => reason(*number, &name),
        };
        format!("{name}: {why}")
    };
    let mut lines: Vec<String> = out.left.iter().map(line).collect();
    if lines.is_empty() {
        return None;
    }
    if let Some(more) = out.missed.checked_sub(lines.len()).filter(|more| *more > 0) {
        lines.push(t.and_more.replace('*', &line::number(more as u64)));
    }
    let mut body = lines.join("\n");
    if out.is_move {
        body = format!("{body}\n\n{}", t.unmoved_note);
    }
    Some([title.to_owned(), body])
}

/// The title and explanation for the dates that did not change.
pub fn undated(missed: &Missed) -> [String; 2] {
    let t = text();
    let body = match missed.count {
        1 => t.dates_failed_one.to_owned(),
        many => {
            let others = line::number(many as u64 - 1);
            t.dates_failed_many.replace('%', &others)
        }
    };
    // Here what does not allow it is the item itself, not its folder.
    let why = match missed.error {
        libc::EACCES | libc::EPERM => t.why_not_mine.to_owned(),
        number => reason(number, &missed.name),
    };
    // The reason goes in before the name, which may have a # of its own.
    let body = body.replace('#', &why).replacen('*', &missed.name, 1);
    [t.dates_failed.to_owned(), body]
}

/// The desktop folder, which changes name with the language and is written in the file that says where the user's folders are.
fn desktop(home: &Path, list: &str) -> PathBuf {
    let found = list.lines().find_map(|line| {
        let place = line.trim().strip_prefix("XDG_DESKTOP_DIR=\"")?;
        let place = place.strip_suffix('"')?.replace('\\', "");
        match place.strip_prefix("$HOME") {
            Some(rest) => Some(home.join(rest.trim_start_matches('/'))),
            None => Some(PathBuf::from(place)).filter(|place| place.is_absolute()),
        }
    });
    found.unwrap_or_else(|| home.join("Desktop"))
}

fn my_desktop() -> Option<PathBuf> {
    let place = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let home = PathBuf::from(place("HOME")?);
    let settings = place("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let list = std::fs::read_to_string(settings.join("user-dirs.dirs")).unwrap_or_default();
    Some(desktop(&home, &list)).filter(|place| place.is_dir())
}

/// Puts a shortcut for each item on the desktop. Returns the title and explanation when one fails.
pub fn link(rows: &[Row]) -> Result<(), [String; 2]> {
    let t = text();
    let Some(folder) = my_desktop() else {
        return Err([t.unlinked, t.no_desktop].map(str::to_owned));
    };
    link_in(&folder, rows)
}

fn link_in(folder: &Path, rows: &[Row]) -> Result<(), [String; 2]> {
    for row in rows {
        let (path, name) = match row.name.is_empty() {
            true => (PathBuf::from("/"), text().root.as_bytes()),
            false => (path_of(row), &row.name[..]),
        };
        let is_taken = |error: &io::Error| error.kind() == io::ErrorKind::AlreadyExists;
        let make = |to: &Path| std::os::unix::fs::symlink(&path, to);
        carry::beside(folder, (name, row.is_dir), is_taken, make).map_err(|error| {
            let why = reason(trash::number(&error), &short_name(row));
            [text().unlinked.to_owned(), why]
        })?;
    }
    Ok(())
}

/// Renames, without writing over another item. Returns the title and explanation when it fails.
pub fn rename(row: &Row, name: &str) -> Result<(), [String; 2]> {
    let old = path_of(row);
    let new = old.with_file_name(name);
    let done = match name {
        "." | ".." => Err(libc::EINVAL),
        name if name.contains(['/', '\0']) => Err(libc::EINVAL),
        _ => shift_name(&old, &new),
    };
    done.map_err(|number| {
        let title = text().unrenamed.to_owned();
        [title, reason(number, name)]
    })
}

/// Changes the name on disk, without writing over anyone.
pub fn shift_name(old: &Path, new: &Path) -> Result<(), i32> {
    let done = match trash::shift(old, new) {
        // On a USB stick, `Foto` and `foto` are the same file, and changing only the letter case is not writing over anyone.
        Err(error) if trash::number(&error) == libc::EEXIST && is_same(old, new) => {
            in_two_steps(old, new)
        }
        done => done,
    };
    done.map_err(|error| trash::number(&error))
}

/// Goes through a name in between. To the system the two are the same item, and going straight from one to the other does nothing and still says it did.
fn in_two_steps(old: &Path, new: &Path) -> io::Result<()> {
    let middle = old.with_file_name(format!(".snout-{}", std::process::id()));
    trash::shift(old, &middle)?;
    trash::shift(&middle, new).inspect_err(|_| _ = trash::shift(&middle, old))
}

pub fn is_same(a: &Path, b: &Path) -> bool {
    let of = |path: &Path| std::fs::symlink_metadata(path).map(|now| (now.dev(), now.ino()));
    let is_one = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|now| now.nlink() == 1);
    // Two names of the same file in the same folder also have the same number, and then they really are two.
    matches!((of(a), of(b)), (Ok(a), Ok(b)) if a == b) && (is_one(a) || a.is_dir())
}

/// The folders the items are in, without repeating.
pub fn folders(rows: &[Row]) -> Vec<&[u8]> {
    let mut out: Vec<&[u8]> = rows.iter().map(|row| &row.folder[..]).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// What copy puts on the clipboard. `None` for the actions that copy nothing.
pub fn clip(
    action: Action,
    rows: &[Row],
    shown: u32,
    more: &[(String, Vec<String>)],
) -> Option<Clip> {
    let paths = || rows.iter().map(Row::path);
    let each = |of: &dyn Fn(&Row) -> String| rows.iter().map(of).collect::<Vec<_>>().join("\n");
    let path = |row: &Row| String::from_utf8_lossy(&row.path()).into_owned();
    let text = match action {
        Action::Cut | Action::Copy | Action::CopyPath => each(&path),
        Action::CopyName => each(&|row| line::shown(&row.name)),
        Action::CopyFolder => each(&|row| line::shown(&row.folder)),
        Action::CopyStem => each(&stem),
        Action::CopyTable => table(rows, shown, more),
        _ => return None,
    };
    let has_files = matches!(action, Action::Cut | Action::Copy);
    Some(Clip {
        text,
        files: if has_files {
            paths().collect()
        } else {
            Vec::new()
        },
        is_cut: action == Action::Cut,
    })
}

/// The name without the extension. A folder's stays whole, because what comes after the dot is also name.
fn stem(row: &Row) -> String {
    let name = line::shown(&row.name);
    if row.is_dir {
        return name;
    }
    match name.rfind('.').filter(|at| *at > 0) {
        Some(at) => name[..at].to_owned(),
        None => name,
    }
}

/// The columns shown, with the title of each one. `more` are those that do not come from the index, each with the value of each line. A spreadsheet separates columns by tabs.
fn table(rows: &[Row], shown: u32, more: &[(String, Vec<String>)]) -> String {
    let columns: Vec<usize> = (0..COLUMNS).filter(|at| shown >> at & 1 != 0).collect();
    let titles = columns.iter().map(|at| line::title(*at));
    let titles = titles.chain(more.iter().map(|one| one.0.clone()));
    let mut out = titles.collect::<Vec<_>>().join("\t");
    for (nth, row) in rows.iter().enumerate() {
        let cells = columns.iter().map(|at| line::cell(row, *at));
        let cells = cells.chain(more.iter().map(|one| one.1[nth].clone()));
        let cells = cells.map(|cell| cell.replace(['\t', '\n', '\r'], " "));
        out.push('\n');
        out.push_str(&cells.collect::<Vec<_>>().join("\t"));
    }
    out
}

/// Starts a program that goes on after Snout closes, and reports through `post` if it says it failed.
fn launch(mut command: Command, post: &Post, name: String) -> io::Result<()> {
    command.stdin(Stdio::null()).stdout(Stdio::null());
    command.stderr(Stdio::null()).process_group(0);
    // The token that put us in front was for us only.
    command.env_remove("XDG_ACTIVATION_TOKEN");
    let mut child = command.spawn()?;
    let (post, start) = (post.clone(), Instant::now());
    // Someone has to wait for it, otherwise the dead process stays in the system's list.
    std::thread::spawn(move || {
        let is_bad = child.wait().is_ok_and(|status| !status.success());
        if is_bad && start.elapsed() < PROMPT {
            post.send(News::Unopened(name));
        }
    });
    Ok(())
}

/// Opens in the program the user uses for that, the same one the file manager would use.
pub fn open(path: Vec<u8>, post: &Post) {
    let path = PathBuf::from(OsString::from_vec(path));
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = name.to_string_lossy().into_owned();
    // A test opens nothing on the screen of whoever runs it.
    let program = if cfg!(test) { "snout-nada" } else { "xdg-open" };
    let mut command = Command::new(program);
    command.arg(&path);
    if launch(command, post, name.clone()).is_err() {
        post.send(News::Unopened(name));
    }
}

/// How long a program has to say it failed. After that, exiting with an error is its own problem, not that of whoever opened it.
const PROMPT: Duration = Duration::from_secs(5);

/// Opens in the program the user chose.
pub fn open_with(program: &Program, path: &[u8], post: &Post) {
    let name = line::shown(path.rsplit(|b| *b == b'/').next().unwrap_or(path));
    let command = program.command(path, find_terminal());
    let is_open = command.is_some_and(|command| launch(command, post, name.clone()).is_ok());
    if !is_open {
        post.send(News::Unopened(name));
    }
}

/// The terminals, from the one that respects the user's choice to the ones that are just installed.
/// With each one, what it expects before a command.
const TERMINALS: [(&str, &str); 12] = [
    ("xdg-terminal-exec", ""),
    ("x-terminal-emulator", "-e"),
    ("ptyxis", "--"),
    ("kgx", "--"),
    ("gnome-terminal", "--"),
    ("konsole", "-e"),
    ("xfce4-terminal", "-x"),
    ("mate-terminal", "-x"),
    ("foot", ""),
    ("alacritty", "-e"),
    ("kitty", ""),
    ("xterm", "-e"),
];

/// The terminal that shows a program without a window.
fn find_terminal() -> Option<(PathBuf, &'static str)> {
    let mut all = TERMINALS.iter();
    all.find_map(|(name, flag)| Some((find(name)?, *flag)))
}

pub fn find(name: &str) -> Option<PathBuf> {
    let folders = std::env::var_os("PATH")?;
    let mut places = std::env::split_paths(&folders).map(|folder| folder.join(name));
    places.find(|path| path.is_file())
}

/// A terminal in the item's folder, or inside it, if it is one. Returns whether there was any to open.
pub fn terminal(row: &Row, post: &Post) -> bool {
    let folder = if row.is_dir {
        row.path()
    } else {
        row.folder.clone()
    };
    let folder = if folder.is_empty() { b"/" } else { &folder[..] };
    let folder = Path::new(OsStr::from_bytes(folder));
    let chosen = std::env::var("TERMINAL").ok();
    let names = TERMINALS.map(|(name, _)| name);
    let names = chosen.as_deref().into_iter().chain(names);
    names.filter_map(find).any(|program| {
        let mut command = Command::new(program);
        // Some terminals only look at the variable, not at the folder they were born in.
        command.current_dir(folder).env("PWD", folder);
        launch(command, post, line::shown(folder.as_os_str().as_bytes())).is_ok()
    })
}

/// Another Snout window.
pub fn another(post: &Post) {
    if let Some(program) = super::myself() {
        _ = launch(Command::new(program), post, "Snout".to_owned());
    }
}

/// Opens another window with this saved list.
pub fn show_list(path: &Path, post: &Post) {
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = name.to_string_lossy().into_owned();
    let is_open = super::myself().is_some_and(|program| {
        let mut command = Command::new(program);
        command.arg("-filelist").arg(path);
        launch(command, post, name.clone()).is_ok()
    });
    if !is_open {
        post.send(News::Unopened(name));
    }
}

/// What is known about an item, for someone who has no file manager that shows it.
pub fn about(row: &Row) -> String {
    let columns = (1..COLUMNS).map(|at| (line::title(at), line::cell(row, at)));
    let lines = columns.filter(|(_, value)| !value.is_empty());
    let lines = lines.map(|(title, value)| format!("{title}: {value}"));
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(folder: &str, name: &str) -> Row {
        Row {
            name: name.into(),
            folder: folder.into(),
            size: 1536,
            ..Row::default()
        }
    }

    #[test]
    fn copying_takes_the_file_and_the_path() {
        let rows = [file("/a", "x y.txt"), file("", "etc")];
        let clip = |action| super::clip(action, &rows, 0b1001, &[]).unwrap();
        let copied = clip(Action::Copy);
        assert_eq!(copied.text, "/a/x y.txt\n/etc");
        assert_eq!(copied.files, [b"/a/x y.txt".to_vec(), b"/etc".to_vec()]);
        assert!(!copied.is_cut && clip(Action::Cut).is_cut);
        assert_eq!(clip(Action::CopyPath).text, copied.text);
        assert!(clip(Action::CopyPath).files.is_empty());
        assert_eq!(clip(Action::CopyName).text, "x y.txt\netc");
        assert_eq!(clip(Action::CopyFolder).text, "/a\n/");
        assert_eq!(clip(Action::CopyStem).text, "x y\netc");
        assert_eq!(super::clip(Action::Open, &rows, 1, &[]), None);
    }

    #[test]
    fn name_without_extension_does_not_vanish() {
        assert_eq!(stem(&file("/a", ".bashrc")), ".bashrc");
        assert_eq!(stem(&file("/a", "a.tar.gz")), "a.tar");
        let folder = Row {
            is_dir: true,
            ..file("/a", "versão 1.2")
        };
        assert_eq!(stem(&folder), "versão 1.2");
    }

    #[test]
    fn table_has_the_columns_that_show() {
        let more = [("Autores".to_owned(), vec!["Ana\ne Bia".to_owned()])];
        let table = table(&[file("/a", "x\ty.txt")], 0b1001, &more);
        let lines: Vec<Vec<&str>> = table.lines().map(|l| l.split('\t').collect()).collect();
        assert_eq!(lines[0], [&line::title(0), &line::title(3), "Autores"]);
        assert_eq!(lines[1], ["x y.txt", &line::size(1536), "Ana e Bia"]);
    }

    #[test]
    fn desktop_comes_from_the_folders_file() {
        let home = Path::new("/home/ana");
        let of = |list: &str| desktop(home, list);
        let list = "# comentário\nXDG_DESKTOP_DIR=\"$HOME/Área de trabalho\"\nXDG_X=\"y\"\n";
        assert_eq!(of(list), home.join("Área de trabalho"));
        assert_eq!(
            of("XDG_DESKTOP_DIR=\"/dados/mesa\"\n"),
            Path::new("/dados/mesa")
        );
        // Someone who does not want a folder for it points to the home folder itself.
        assert_eq!(of("XDG_DESKTOP_DIR=\"$HOME/\""), home.join(""));
        for empty in ["", "XDG_DESKTOP_DIR=\"mesa\"", "XDG_DESKTOP_DIR=mesa"] {
            assert_eq!(of(empty), home.join("Desktop"));
        }
    }

    #[test]
    fn shortcut_points_to_the_item_and_erases_no_other() {
        let place = std::env::temp_dir().join(format!("snout-atalho-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&place);
        std::fs::create_dir_all(&place).unwrap();
        let rows = [
            file("/a", "foto.jpg"),
            file("/b", "foto.jpg"),
            Row::default(),
        ];
        link_in(&place, &rows).unwrap();
        let to = |name: &str| std::fs::read_link(place.join(name)).unwrap();
        assert_eq!(to("foto.jpg"), Path::new("/a/foto.jpg"));
        assert_eq!(to("foto (2).jpg"), Path::new("/b/foto.jpg"));
        assert_eq!(to(text().root), Path::new("/"));
        let [title, _] = link_in(&place.join("nada"), &rows).unwrap_err();
        assert_eq!(title, text().unlinked);
        std::fs::remove_dir_all(&place).unwrap();
    }

    #[test]
    fn what_was_not_copied_is_named() {
        let left = |path: &str, why| (path.as_bytes().to_vec(), why);
        let mut out = Outcome {
            left: vec![left("/a/foto.jpg", Why::Full)],
            missed: 1,
            ..Outcome::default()
        };
        let t = text();
        let [title, body] = uncarried(&out).unwrap();
        assert_eq!(title, t.uncarried[0]);
        assert_eq!(body, format!("foto.jpg: {}", t.why_full));
        (out.is_move, out.missed, out.done) = (true, 9, 3);
        let [title, body] = uncarried(&out).unwrap();
        assert_eq!(title, t.uncarried_many[1]);
        assert!(body.contains(&t.and_more.replace('*', "8")), "{body}");
        assert!(body.ends_with(t.unmoved_note));
        assert_eq!(uncarried(&Outcome::default()), None);
    }

    #[test]
    fn repeated_names_question_says_which_ones() {
        let names = [b"a.txt".to_vec(), b"b.txt".to_vec()];
        let [title, _] = clash(&names[..1], Path::new("/x/Fotos"));
        assert!(title.contains("a.txt") && title.contains("Fotos"));
        let [title, body] = clash(&names, Path::new("/"));
        assert!(title.contains('2') && title.contains('/'), "{title}");
        assert!(body.starts_with("a.txt\nb.txt\n"), "{body}");
    }

    fn folder(place: &str, name: &str) -> Row {
        Row {
            is_dir: true,
            ..file(place, name)
        }
    }

    #[test]
    fn what_is_in_a_chosen_folder_goes_with_it() {
        let rows = [
            folder("/casa", "fotos"),
            file("/casa/fotos/praia", "a.jpg"),
            file("/casa/fotos", "b.jpg"),
            file("/casa/fotos 2", "c.jpg"),
            file("/casa", "fotos.txt"),
            file("", "etc"),
        ];
        let left: Vec<_> = outermost(&rows).iter().map(|row| row.path()).collect();
        let wanted: [&[u8]; 4] = [
            b"/casa/fotos",
            b"/casa/fotos 2/c.jpg",
            b"/casa/fotos.txt",
            b"/etc",
        ];
        assert_eq!(left, wanted);
    }

    /// What goes to the Trash comes back. What is deleted for good does not, so it always asks.
    #[test]
    fn deleting_for_good_always_asks() {
        let rows: Vec<Row> = (0..7).map(|at| file("/a", &format!("{at}.txt"))).collect();
        assert_eq!(doubt(Action::Delete, &rows[..1]), None);
        let [title, body, _] = doubt(Action::Delete, &rows[..2]).unwrap();
        assert!(
            title.contains('2') && body.contains("0.txt\n1.txt"),
            "{body}"
        );
        let [_, body, _] = doubt(Action::Erase, &rows[..1]).unwrap();
        assert!(body.ends_with("\n\n0.txt"), "{body}");
        let [title, body, _] = doubt(Action::Erase, &rows).unwrap();
        assert!(title.contains('7') && body.contains("4.txt"), "{body}");
        assert!(!body.contains("5.txt") && body.ends_with(&text().and_more.replace('*', "2")));
    }

    #[test]
    fn renaming_never_writes_over_another() {
        let place = std::env::temp_dir().join(format!("snout-nome-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&place);
        std::fs::create_dir_all(&place).unwrap();
        for name in ["a.txt", "b.txt"] {
            std::fs::write(place.join(name), name).unwrap();
        }
        std::fs::hard_link(place.join("a.txt"), place.join("c.txt")).unwrap();
        let here = place.to_string_lossy().into_owned();
        let row = |name: &str| file(&here, name);
        // Not even when the two names belong to the same file.
        for taken in ["b.txt", "c.txt"] {
            let [_, body] = rename(&row("a.txt"), taken).unwrap_err();
            assert!(body.contains(taken), "{body}");
        }
        assert_eq!(
            std::fs::read_to_string(place.join("b.txt")).unwrap(),
            "b.txt"
        );
        for wrong in ["..", ".", "x/y", "../y", &"x".repeat(256)] {
            assert!(rename(&row("a.txt"), wrong).is_err(), "{wrong}");
        }
        rename(&row("a.txt"), "praia é.txt").unwrap();
        assert!(place.join("praia é.txt").exists() && !place.join("a.txt").exists());
        assert!(rename(&row("a.txt"), "z").unwrap_err()[1].contains(text().gone));
        std::fs::remove_dir_all(&place).unwrap();
    }

    /// On a FAT USB stick, renaming `foto` to `Foto` directly changes nothing and the system says it did.
    #[test]
    fn changing_only_the_case_goes_through_another_name() {
        let place = std::env::temp_dir().join(format!("snout-passos-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&place);
        std::fs::create_dir_all(&place).unwrap();
        let names = || {
            let all = std::fs::read_dir(&place).unwrap();
            let mut all: Vec<_> = all.map(|entry| entry.unwrap().file_name()).collect();
            all.sort();
            all
        };
        std::fs::write(place.join("foto"), "x").unwrap();
        in_two_steps(&place.join("foto"), &place.join("Foto")).unwrap();
        assert_eq!(names(), ["Foto"]);
        // If the second step fails, the item goes back to the name it had.
        std::fs::write(place.join("foto"), "y").unwrap();
        assert!(in_two_steps(&place.join("Foto"), &place.join("foto")).is_err());
        assert_eq!(names(), ["Foto", "foto"]);
        assert_eq!(std::fs::read_to_string(place.join("Foto")).unwrap(), "x");
        std::fs::remove_dir_all(&place).unwrap();
    }

    #[test]
    fn only_asks_when_it_is_a_lot() {
        let few: Vec<Row> = (0..15).map(|i| file("/a", &i.to_string())).collect();
        let many: Vec<Row> = (0..16).map(|i| file(&format!("/{i}"), "x")).collect();
        assert_eq!(doubt(Action::Open, &few), None);
        assert_eq!(doubt(Action::Reveal, &few), None);
        assert_eq!(doubt(Action::Copy, &many), None);
        assert!(doubt(Action::Open, &many).unwrap()[0].contains("16"));
        assert!(doubt(Action::Reveal, &many).unwrap()[0].contains("16"));
    }
}
