//! The installed programs that open a file. Each one describes itself in a `.desktop` file, and the type of each file comes from its name, by the same list the file manager uses.

use super::makers::data_folders;
use super::screen::link;
use snout::fold::folded;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub name: String,
    /// What opens this type of file when nobody chooses another.
    pub is_usual: bool,
    /// Whether it says it knows the type of the file.
    pub is_known: bool,
    exec: Vec<String>,
    icon: String,
    place: PathBuf,
    folder: Option<PathBuf>,
    needs_terminal: bool,
}

/// A group of the file, with the value of each key.
fn group<'a>(text: &'a str, name: &str) -> HashMap<&'a str, &'a str> {
    let mut lines = text.lines().map(str::trim);
    let is_it = |line: &str| line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) == Some(name);
    if !lines.any(is_it) {
        return HashMap::new();
    }
    let inside = lines.take_while(|line| !line.starts_with('['));
    let pairs = inside.filter(|line| !line.starts_with('#'));
    let pairs = pairs.filter_map(|line| line.split_once('='));
    pairs
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect()
}

fn list(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(';')
        .map(str::trim)
        .filter(|one| !one.is_empty())
}

/// A text back from the way the file writes it.
fn plain(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut letters = value.chars();
    while let Some(letter) = letters.next() {
        if letter != '\\' {
            out.push(letter);
            continue;
        }
        match letters.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => out.extend(['\\', other]),
            None => out.push('\\'),
        }
    }
    out
}

/// The command in words. Inside quotes, the backslash keeps the character that comes after it.
fn words(line: &str) -> Vec<String> {
    let (mut out, mut word) = (Vec::new(), None::<String>);
    let (mut is_in, mut letters) = (false, line.chars());
    while let Some(letter) = letters.next() {
        match letter {
            '"' => {
                is_in = !is_in;
                word.get_or_insert_default();
            }
            '\\' if is_in => word.get_or_insert_default().extend(letters.next()),
            ' ' | '\t' if !is_in => out.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    out.extend(word);
    out
}

/// The names of the user's language in these files, from the most exact to the most general: `pt_BR` and `pt`.
fn languages() -> Vec<String> {
    let of = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    let all = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(of);
    let all = all.unwrap_or_default();
    let whole = all.split(['.', '@']).next().unwrap_or_default();
    let short = whole.split('_').next().unwrap_or_default();
    let mut out = vec![whole.to_owned(), short.to_owned()];
    out.dedup();
    out.retain(|name| !name.is_empty());
    out
}

/// What the system files say about types.
#[derive(Default)]
struct Kinds {
    /// From what counts most to what counts least: the weight, the type and the name pattern.
    globs: String,
    parents: String,
    aliases: String,
}

/// Whether a name follows a pattern with `*`, `?` and `[…]`.
fn fits(name: &[u8], pattern: &[u8]) -> bool {
    match pattern {
        [] => name.is_empty(),
        [b'*', rest @ ..] => (0..=name.len()).any(|at| fits(&name[at..], rest)),
        [b'?', rest @ ..] => !name.is_empty() && fits(&name[1..], rest),
        [b'[', rest @ ..] => {
            let Some(end) = rest.iter().skip(1).position(|b| *b == b']') else {
                return name.first() == Some(&b'[') && fits(&name[1..], rest);
            };
            let (set, rest) = (&rest[..=end], &rest[end + 2..]);
            let Some(first) = name.first() else {
                return false;
            };
            let (is_not, set) = match set {
                [b'!' | b'^', set @ ..] => (true, set),
                set => (false, set),
            };
            let is_range = |w: &[u8]| w[1] == b'-' && (w[0]..=w[2]).contains(first);
            let has = set.contains(first) || set.windows(3).any(is_range);
            has != is_not && fits(&name[1..], rest)
        }
        [letter, rest @ ..] => name.first() == Some(letter) && fits(&name[1..], rest),
    }
}

impl Kinds {
    fn read(folders: &[PathBuf]) -> Self {
        let all = |name: &str| {
            let files = folders.iter().map(|folder| folder.join("mime").join(name));
            let files = files.filter_map(|path| fs::read_to_string(path).ok());
            files.collect::<Vec<_>>().join("\n")
        };
        Self {
            globs: all("globs2"),
            parents: all("subclasses"),
            aliases: all("aliases"),
        }
    }

    /// The type of a file by its name. The pattern with the greatest weight wins and, among equals, the longest.
    fn of(&self, name: &[u8]) -> Option<&str> {
        let small = name.to_ascii_lowercase();
        let mut best: Option<((u32, usize), &str)> = None;
        for line in self.globs.lines() {
            let mut parts = line.split(':');
            let (Some(weight), Some(kind), Some(glob)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let Ok(weight) = weight.parse() else { continue };
            let is_exact = parts.next().is_some_and(|flags| flags.contains("cs"));
            let place = (weight, glob.len());
            if best.is_some_and(|(best, _)| best >= place) {
                continue;
            }
            let name = if is_exact { name } else { &small };
            let is_it = match glob.strip_prefix('*') {
                Some(end) if !end.contains(['*', '?', '[']) => name.ends_with(end.as_bytes()),
                _ => fits(name, glob.as_bytes()),
            };
            if is_it {
                best = Some((place, kind));
            }
        }
        best.map(|(_, kind)| kind)
    }

    /// The type and the more general ones it is a case of, in order: an `.svg` is also XML, and XML is text.
    fn with_parents(&self, kind: &str) -> Vec<String> {
        let mut out = vec![kind.to_owned()];
        let mut at = 0;
        while let Some(this) = out.get(at).cloned() {
            at += 1;
            for line in self.parents.lines() {
                if let Some((child, parent)) = line.split_once(' ')
                    && child == this
                    && !out.iter().any(|kind| kind == parent)
                {
                    out.push(parent.to_owned());
                }
            }
        }
        let text = "text/plain";
        if kind.starts_with("text/") && !out.iter().any(|kind| kind == text) {
            out.push(text.to_owned());
        }
        out
    }

    /// The other names of these types. An old program may say it opens `application/x-pdf`.
    fn with_aliases(&self, kinds: &[String]) -> HashSet<String> {
        let mut out: HashSet<String> = kinds.iter().cloned().collect();
        for (alias, kind) in self.aliases.lines().filter_map(|l| l.split_once(' ')) {
            if kinds.iter().any(|one| one == kind) {
                out.insert(alias.to_owned());
            }
        }
        out
    }
}

/// What people and the system decided about a type, from the file that counts most to the one that counts least.
struct Choices {
    usual: Vec<String>,
    added: HashSet<String>,
    removed: HashSet<String>,
}

impl Choices {
    fn read(texts: &[String], kinds: &[String]) -> Self {
        let mut out = Self {
            usual: Vec::new(),
            added: HashSet::new(),
            removed: HashSet::new(),
        };
        // The exact type counts more than the general one, in any file.
        for kind in kinds {
            for text in texts {
                let of = |name| group(text, name).get(kind.as_str()).copied().unwrap_or("");
                let owned = |value| list(value).map(str::to_owned).collect::<Vec<_>>();
                out.usual.extend(owned(of("Default Applications")));
                for id in owned(of("Added Associations")) {
                    if !out.removed.contains(&id) {
                        out.added.insert(id);
                    }
                }
                for id in owned(of("Removed Associations")) {
                    if !out.added.contains(&id) {
                        out.removed.insert(id);
                    }
                }
            }
        }
        out
    }
}

/// The files these choices are in. A desktop environment may have its own, with its name in front.
fn choice_files(data: &[PathBuf]) -> Vec<PathBuf> {
    let of = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    let own = of("XDG_CONFIG_HOME").map(PathBuf::from);
    let own = own.or_else(|| Some(std::env::home_dir()?.join(".config")));
    let shared = of("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/xdg".to_owned());
    let shared = shared.split(':').map(PathBuf::from);
    let apps = data.iter().map(|folder| folder.join("applications"));
    let folders = own.into_iter().chain(shared).chain(apps);
    let desktops = of("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    let desktops: Vec<&str> = desktops.split(':').filter(|one| !one.is_empty()).collect();
    let mut out = Vec::new();
    for folder in folders {
        let named = desktops.iter().map(|one| format!("{one}-mimeapps.list"));
        out.extend(named.map(|name| folder.join(name)));
        out.push(folder.join("mimeapps.list"));
    }
    out
}

/// The `.desktop` files of a folder and of those inside it, with the name by which the rest of the system knows them.
fn entries(folder: &Path, before: &str, deep: u32, out: &mut Vec<(String, PathBuf)>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        let Some(name) = name.to_str() else { continue };
        if name.ends_with(".desktop") {
            out.push((format!("{before}{name}"), path));
        } else if deep > 0 && path.is_dir() {
            entries(&path, &format!("{before}{name}-"), deep - 1, out);
        }
    }
}

impl Program {
    /// A program that opens files, or nothing. `kinds` are the types of the file, with their other names.
    fn read(
        text: &str,
        place: &Path,
        kinds: &HashSet<String>,
        languages: &[String],
    ) -> Option<Self> {
        let all = group(text, "Desktop Entry");
        let of = |name: &str| all.get(name).copied().unwrap_or_default();
        if of("Type") != "Application" || of("Hidden") == "true" {
            return None;
        }
        let exec = words(&plain(of("Exec")));
        exec.first()?;
        let is_known = list(of("MimeType")).any(|kind| kinds.contains(kind));
        let takes_files = exec.iter().any(|word| {
            ["%f", "%F", "%u", "%U"]
                .iter()
                .any(|code| word.contains(code))
        });
        let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let is_here = |name: &str| list(of(name)).any(|one| desktops.split(':').any(|d| d == one));
        let is_foreign = !of("OnlyShowIn").is_empty() && !is_here("OnlyShowIn");
        let is_hidden = of("NoDisplay") == "true" || is_foreign || is_here("NotShowIn");
        // What does not show in the application menu only matters if it was made for this type.
        if !is_known && (is_hidden || !takes_files) {
            return None;
        }
        let test = plain(of("TryExec"));
        if !test.is_empty() && !is_there(&test) {
            return None;
        }
        let names = languages.iter().map(|one| format!("Name[{one}]"));
        let name = names.map(|name| of(&name)).find(|name| !name.is_empty());
        let folder = plain(of("Path"));
        Some(Self {
            name: plain(name.unwrap_or(of("Name"))),
            is_usual: false,
            is_known,
            exec,
            icon: plain(of("Icon")),
            place: place.to_owned(),
            folder: (!folder.is_empty()).then(|| folder.into()),
            needs_terminal: of("Terminal") == "true",
        })
    }

    /// Each word of the command with the file in place of the field codes.
    fn line(&self, path: &[u8]) -> Vec<OsString> {
        let mut out: Vec<OsString> = Vec::new();
        let mut has_file = false;
        for word in &self.exec {
            if word == "%i" {
                if !self.icon.is_empty() {
                    out.extend(["--icon".into(), self.icon.clone().into()]);
                }
                continue;
            }
            let (mut made, mut bytes) = (Vec::new(), word.bytes());
            let mut is_only_code = word.len() == 2 && word.starts_with('%');
            while let Some(byte) = bytes.next() {
                if byte != b'%' {
                    made.push(byte);
                    continue;
                }
                match bytes.next() {
                    Some(b'f' | b'F') => made.extend_from_slice(path),
                    Some(b'u' | b'U') => made.extend(link(path).into_bytes()),
                    Some(b'c') => made.extend_from_slice(self.name.as_bytes()),
                    Some(b'k') => made.extend_from_slice(self.place.as_os_str().as_bytes()),
                    Some(b'%') => made.push(b'%'),
                    // The other field codes are old and mean nothing anymore.
                    _ => continue,
                }
                is_only_code = false;
            }
            has_file |= ["%f", "%F", "%u", "%U"]
                .iter()
                .any(|code| word.contains(code));
            if !is_only_code {
                out.push(OsString::from_vec(made));
            }
        }
        if !has_file {
            out.push(OsStr::from_bytes(path).to_owned());
        }
        out
    }

    /// The command ready to open the file. `terminal` is what shows the programs that only have text.
    pub fn command(&self, path: &[u8], terminal: Option<(PathBuf, &str)>) -> Option<Command> {
        let mut line = self.line(path).into_iter();
        let mut command = match terminal.filter(|_| self.needs_terminal) {
            Some((program, flag)) => {
                let mut command = Command::new(program);
                command.args([flag].iter().filter(|flag| !flag.is_empty()));
                command
            }
            None if self.needs_terminal => return None,
            None => Command::new(line.next()?),
        };
        command.args(line);
        if let Some(folder) = &self.folder {
            command.current_dir(folder);
        }
        Some(command)
    }
}

fn is_there(name: &str) -> bool {
    if name.contains('/') {
        return Path::new(name).is_file();
    }
    super::actions::find(name).is_some()
}

/// The type of a file whose name does not say which it is: text, or anything.
fn kind_inside(path: &Path) -> &'static str {
    use std::io::Read;
    let mut start = Vec::new();
    let is_read = fs::File::open(path).and_then(|file| file.take(1024).read_to_end(&mut start));
    let is_text = |start: &[u8]| match str::from_utf8(start) {
        Ok(text) => !text.contains('\0'),
        // The read may have split the last character.
        Err(error) => error.error_len().is_none() && !start.contains(&0),
    };
    if is_read.is_ok() && is_text(&start) {
        "text/plain"
    } else {
        "application/octet-stream"
    }
}

/// Those that open this file: first the usual one, then those that know its type, and then the others, each group in name order.
pub fn find(path: &[u8]) -> Vec<Program> {
    let data = data_folders();
    let kinds = Kinds::read(&data);
    let place = Path::new(OsStr::from_bytes(path));
    let name = place.file_name().unwrap_or_default().as_bytes();
    let kind = kinds.of(name).unwrap_or_else(|| kind_inside(place));
    let line = kinds.with_parents(kind);
    let known = kinds.with_aliases(&line);
    let texts = choice_files(&data);
    let texts = texts
        .iter()
        .filter_map(|path| fs::read_to_string(path).ok());
    let choices = Choices::read(&texts.collect::<Vec<_>>(), &line);
    let mut found = Vec::new();
    for folder in &data {
        entries(&folder.join("applications"), "", 3, &mut found);
    }
    sorted(found, &known, &choices)
}

fn sorted(
    found: Vec<(String, PathBuf)>,
    kinds: &HashSet<String>,
    choices: &Choices,
) -> Vec<Program> {
    let languages = languages();
    let mut seen = HashSet::new();
    let mut all: Vec<(String, Program)> = Vec::new();
    for (id, path) in found {
        // The user's one comes before what the system has with the same name, and takes its place.
        if !seen.insert(id.clone()) {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let is_added = choices.added.contains(&id) || choices.usual.contains(&id);
        // One the user linked to this type counts even without saying it knows it.
        let program = Program::read(&text, &path, kinds, &languages);
        if let Some(mut program) = program {
            program.is_known |= is_added;
            program.is_known &= !choices.removed.contains(&id);
            all.push((id, program));
        }
    }
    let usual = choices.usual.iter();
    let usual = usual
        .filter_map(|id| all.iter().position(|(one, _)| one == id))
        .next();
    if let Some(at) = usual {
        all[at].1.is_usual = true;
    }
    let mut all: Vec<Program> = all.into_iter().map(|(_, program)| program).collect();
    all.sort_by_cached_key(|one| (!one.is_usual, !one.is_known, folded(one.name.as_bytes())));
    // Some programs have two files equal in everything, one for the menu and another for opening.
    all.dedup_by(|a, b| a.name == b.name && a.exec == b.exec);
    all
}

#[cfg(test)]
mod tests {
    use super::super::trash::tests::Room;
    use super::*;

    const GLOBS: &str = "# comentário\n80:application/x-especial:*.tar.gz\n50:application/gzip:*.gz\n50:application/x-tar:*.tar\n50:text/x-makefile:makefile\n50:image/svg+xml:*.svg\n50:application/x-sharedlib:*.so.[0-9]*\n50:text/x-c:*.C:cs\n50:text/x-csrc:*.c\n50:application/pdf:*.pdf\n";

    fn kinds() -> Kinds {
        Kinds {
            globs: GLOBS.to_owned(),
            parents: "image/svg+xml application/xml\napplication/xml text/plain\ntext/x-csrc text/plain\n".to_owned(),
            aliases: "application/x-pdf application/pdf\n".to_owned(),
        }
    }

    #[test]
    fn file_type_comes_from_the_name() {
        let kinds = kinds();
        for (name, kind) in [
            ("a.tar.gz", Some("application/x-especial")),
            ("a.gz", Some("application/gzip")),
            ("Makefile", Some("text/x-makefile")),
            ("FOTO.SVG", Some("image/svg+xml")),
            ("libx.so.6", Some("application/x-sharedlib")),
            ("libx.so.x", None),
            // A pattern that insists on capitals only matches with them.
            ("a.C", Some("text/x-c")),
            ("a.c", Some("text/x-csrc")),
            ("makefile.bak", None),
            ("nada", None),
        ] {
            assert_eq!(kinds.of(name.as_bytes()), kind, "{name}");
        }
        let line = kinds.with_parents("image/svg+xml");
        assert_eq!(line, ["image/svg+xml", "application/xml", "text/plain"]);
        assert_eq!(kinds.with_parents("text/x-makefile")[1], "text/plain");
        let known = kinds.with_aliases(&["application/pdf".to_owned()]);
        assert!(known.contains("application/x-pdf") && known.len() == 2);
    }

    #[test]
    fn name_pattern_is_understood() {
        for (name, pattern, is_it) in [
            ("a1", "a[0-9]", true),
            ("ax", "a[0-9]", false),
            ("ax", "a[!0-9]", true),
            ("a", "a?", false),
            ("abc", "a*c", true),
            ("ab", "a*c", false),
            ("a[", "a[", true),
        ] {
            let found = fits(name.as_bytes(), pattern.as_bytes());
            assert_eq!(found, is_it, "{name} {pattern}");
        }
    }

    fn program(exec: &str) -> Program {
        let text = format!(
            "[Desktop Entry]\nType=Application\nName=Um\nName[pt]=Um só\nIcon=um\nExec={exec}\nMimeType=image/png;\n\n[Desktop Action novo]\nExec=outro\nName=Outro\n"
        );
        let kinds = HashSet::from(["image/png".to_owned()]);
        let place = Path::new("/x/um.desktop");
        Program::read(&text, place, &kinds, &["pt_BR".to_owned(), "pt".to_owned()]).unwrap()
    }

    #[test]
    fn command_takes_the_file_in_place_of_the_field_code() {
        let line = |exec: &str| {
            let line = program(exec).line("/a b/ç.png".as_bytes());
            let line = line.into_iter().map(|word| word.into_string().unwrap());
            line.collect::<Vec<_>>()
        };
        assert_eq!(line("um %f"), ["um", "/a b/ç.png"]);
        assert_eq!(
            line("um --novo %U"),
            ["um", "--novo", "file:///a%20b/%C3%A7.png"]
        );
        assert_eq!(
            line("um --arquivo=%f %m -x"),
            ["um", "--arquivo=/a b/ç.png", "-x"]
        );
        // One that does not say where the file goes gets it at the end.
        assert_eq!(line("um 100%%"), ["um", "100%", "/a b/ç.png"]);
        assert_eq!(line("um %i %c %f")[1..4], ["--icon", "um", "Um só"]);
        let spaced = r#""/opt/Um Programa/um" "\\$x" %f"#;
        assert_eq!(line(spaced)[..2], ["/opt/Um Programa/um", "$x"]);
    }

    #[test]
    fn text_program_opens_inside_a_terminal() {
        let mut vi = program("vi %f");
        vi.needs_terminal = true;
        assert!(vi.command(b"/a", None).is_none());
        let shown = |command: Command| {
            let args = command
                .get_args()
                .map(|one| one.to_string_lossy().into_owned());
            let first = command.get_program().to_string_lossy().into_owned();
            [first].into_iter().chain(args).collect::<Vec<_>>()
        };
        let command = vi.command(b"/a", Some(("/usr/bin/xterm".into(), "-e")));
        assert_eq!(
            shown(command.unwrap()),
            ["/usr/bin/xterm", "-e", "vi", "/a"]
        );
        let command = vi.command(b"/a", Some(("/usr/bin/foot".into(), "")));
        assert_eq!(shown(command.unwrap()), ["/usr/bin/foot", "vi", "/a"]);
        let command = program("um %f").command(b"/a", Some(("/usr/bin/foot".into(), "")));
        assert_eq!(shown(command.unwrap()), ["um", "/a"]);
    }

    #[test]
    fn usual_one_comes_first_and_non_openers_do_not_come() {
        let room = Room::new("programas");
        let put = |id: &str, more: &str| {
            let text = format!("[Desktop Entry]\nType=Application\n{more}\n");
            room.put(id, &text)
        };
        put("eu/a.desktop", "Name=Meu\nExec=a %f");
        put("sys/a.desktop", "Name=Do sistema\nExec=a %f");
        put(
            "sys/z.desktop",
            "Name=Zebra\nExec=z %f\nMimeType=image/png;",
        );
        put("sys/b.desktop", "Name=Bola\nExec=b %f\nMimeType=image/png;");
        put("sys/c.desktop", "Name=Calculadora\nExec=c\n");
        put("sys/d.desktop", "Name=Escondido\nExec=d %f\nNoDisplay=true");
        put(
            "sys/e.desktop",
            "Name=Do tipo\nExec=e %f\nNoDisplay=true\nMimeType=image/png;",
        );
        put(
            "sys/f.desktop",
            "Name=Sumiu\nExec=f %f\nTryExec=/nao/existe",
        );
        put("sys/kde/g.desktop", "Name=Dentro\nExec=g %f");
        put("sys/h.desktop", "Name=Fora\nExec=h %f\nHidden=true");
        put(
            "sys/i.desktop",
            "Name=Tirado\nExec=i %f\nMimeType=image/png;",
        );
        let mut found = Vec::new();
        for folder in ["eu", "sys"] {
            entries(&room.0.join(folder), "", 3, &mut found);
        }
        assert!(found.iter().any(|(id, _)| id == "kde-g.desktop"));
        let kinds = ["image/png".to_owned()];
        let mine = "[Default Applications]\nimage/png=sumiu.desktop;z.desktop;\n[Removed Associations]\nimage/png=i.desktop;\n";
        let texts = [
            mine,
            "[Default Applications]\nimage/png=b.desktop\n[Added Associations]\nimage/png=i.desktop",
        ];
        let choices = Choices::read(&texts.map(str::to_owned), &kinds);
        let all = sorted(found, &HashSet::from(kinds), &choices);
        let names: Vec<_> = all.iter().map(|one| one.name.as_str()).collect();
        assert_eq!(
            names,
            ["Zebra", "Bola", "Do tipo", "Dentro", "Meu", "Tirado"]
        );
        assert!(all[0].is_usual && !all[1].is_usual);
        assert!(all[2].is_known && !all[3].is_known && !all[5].is_known);
    }

    #[test]
    fn file_without_extension_is_looked_at_inside() {
        let room = Room::new("dentro");
        assert_eq!(kind_inside(&room.put("a", "olá\n")), "text/plain");
        let raw = room.put("b", "");
        fs::write(&raw, [0x7F, b'E', 0, 1]).unwrap();
        assert_eq!(kind_inside(&raw), "application/octet-stream");
        // A character split at the end of the read does not make the text stop being text.
        fs::write(&raw, "a".to_owned() + &"ç".repeat(600)).unwrap();
        assert_eq!(kind_inside(&raw), "text/plain");
        assert_eq!(kind_inside(Path::new("/nada")), "application/octet-stream");
    }
}
