//! O que se faz com os itens escolhidos.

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

/// Até quantos programas e pastas se abrem sem perguntar.
pub const OPEN_FREELY: usize = 15;
pub const REVEAL_FREELY: usize = 10;
/// E quantos atalhos a área de trabalho ganha.
pub const LINK_FREELY: usize = 15;

/// O que perguntar antes de mexer em muita coisa de uma vez: título, explicação e botão.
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
        // Um só vai direto, como no Explorer. Com vários, parte deles pode nem estar na tela.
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

/// Quantos nomes uma pergunta mostra.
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

/// Um nome por linha, e quantos mais há.
fn names(rows: &[Row]) -> String {
    let mut names: Vec<String> = rows.iter().take(NAMES).map(short_name).collect();
    if let Some(more) = rows.len().checked_sub(NAMES).filter(|more| *more > 0) {
        names.push(text().and_more.replace('*', &line::number(more as u64)));
    }
    names.join("\n")
}

/// Os itens sem os que estão dentro de uma pasta também escolhida, que vão junto com ela.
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

/// Se dá para mudar o nome ou o lugar dele. A raiz é o próprio disco.
pub fn can_change(row: &Row) -> bool {
    !row.name.is_empty()
}

/// Por que o sistema não fez o que se pediu, pelo número do erro.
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

/// O título e a explicação para os itens que ficaram no lugar.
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
        // Aqui não há um nome novo para o disco recusar.
        Fault::Other(libc::EINVAL) => told(libc::EINVAL),
        Fault::Other(number) => reason(*number, ""),
    };
    let body = match left.len() {
        1 => format!("{why}\n\n{}", short_name(row)),
        _ => format!("{}: {why}", short_name(row)),
    };
    Some([title, body])
}

/// A pergunta para o que não tem para onde ir: a Lixeira não existe ou é onde ele já está. `None` se o que impede é outra coisa, que primeiro precisa ser entendida.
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

/// Como uma pasta se chama numa frase.
pub fn folder_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    line::shown(name.as_bytes())
}

/// O título e a explicação de uma pergunta sobre nomes que já existem no destino.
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

/// O título e a explicação para o que não foi copiado ou movido, se houve algum.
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

/// O título e a explicação para as datas que não mudaram.
pub fn undated(missed: &Missed) -> [String; 2] {
    let t = text();
    let body = match missed.count {
        1 => t.dates_failed_one.to_owned(),
        many => {
            let others = line::number(many as u64 - 1);
            t.dates_failed_many.replace('%', &others)
        }
    };
    // Aqui quem não deixa é o próprio item, e não a pasta dele.
    let why = match missed.error {
        libc::EACCES | libc::EPERM => t.why_not_mine.to_owned(),
        number => reason(number, &missed.name),
    };
    // O motivo entra antes do nome, que pode ter um # dele.
    let body = body.replace('#', &why).replacen('*', &missed.name, 1);
    [t.dates_failed.to_owned(), body]
}

/// A pasta da área de trabalho, que muda de nome com o idioma e fica escrita no arquivo que diz onde estão as pastas da pessoa.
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

/// Põe um atalho para cada item na área de trabalho. Devolve o título e a explicação quando algum não dá.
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

/// Troca o nome, sem passar por cima de outro item. Devolve o título e a explicação quando não dá.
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

/// Troca o nome no disco, sem passar por cima de ninguém.
pub fn shift_name(old: &Path, new: &Path) -> Result<(), i32> {
    let done = match trash::shift(old, new) {
        // Num pendrive, `Foto` e `foto` são o mesmo arquivo, e trocar só a letra não é passar por cima de ninguém.
        Err(error) if trash::number(&error) == libc::EEXIST && is_same(old, new) => {
            in_two_steps(old, new)
        }
        done => done,
    };
    done.map_err(|error| trash::number(&error))
}

/// Passa por um nome do meio. Para o sistema os dois são o mesmo item, e ir direto de um para o outro não faz nada e ainda diz que fez.
fn in_two_steps(old: &Path, new: &Path) -> io::Result<()> {
    let middle = old.with_file_name(format!(".snout-{}", std::process::id()));
    trash::shift(old, &middle)?;
    trash::shift(&middle, new).inspect_err(|_| _ = trash::shift(&middle, old))
}

pub fn is_same(a: &Path, b: &Path) -> bool {
    let of = |path: &Path| std::fs::symlink_metadata(path).map(|now| (now.dev(), now.ino()));
    let is_one = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|now| now.nlink() == 1);
    // Dois nomes do mesmo arquivo na mesma pasta também têm o mesmo número, e aí são dois mesmo.
    matches!((of(a), of(b)), (Ok(a), Ok(b)) if a == b) && (is_one(a) || a.is_dir())
}

/// As pastas em que os itens estão, sem repetir.
pub fn folders(rows: &[Row]) -> Vec<&[u8]> {
    let mut out: Vec<&[u8]> = rows.iter().map(|row| &row.folder[..]).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// O que copiar põe na área de transferência. `None` para as ações que não copiam nada.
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

/// O nome sem a extensão. O de uma pasta fica inteiro, porque o que vem depois do ponto também é nome.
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

/// As colunas que aparecem, com o título de cada uma. `more` são as que não vêm do índice, cada uma com o valor de cada linha. Uma planilha separa as colunas pela tabulação.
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

/// Chama um programa que continua depois de o Snout fechar, e avisa pelo `post` se ele disser que não deu.
fn launch(mut command: Command, post: &Post, name: String) -> io::Result<()> {
    command.stdin(Stdio::null()).stdout(Stdio::null());
    command.stderr(Stdio::null()).process_group(0);
    // A senha que nos pôs na frente era só nossa.
    command.env_remove("XDG_ACTIVATION_TOKEN");
    let mut child = command.spawn()?;
    let (post, start) = (post.clone(), Instant::now());
    // Alguém precisa esperar por ele, senão o processo morto fica na lista do sistema.
    std::thread::spawn(move || {
        let is_bad = child.wait().is_ok_and(|status| !status.success());
        if is_bad && start.elapsed() < PROMPT {
            post.send(News::Unopened(name));
        }
    });
    Ok(())
}

/// Abre no programa que a pessoa usa para aquilo, o mesmo que o gerenciador de arquivos usaria.
pub fn open(path: Vec<u8>, post: &Post) {
    let path = PathBuf::from(OsString::from_vec(path));
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = name.to_string_lossy().into_owned();
    // Um teste não abre nada na tela de quem o roda.
    let program = if cfg!(test) { "snout-nada" } else { "xdg-open" };
    let mut command = Command::new(program);
    command.arg(&path);
    if launch(command, post, name.clone()).is_err() {
        post.send(News::Unopened(name));
    }
}

/// Quanto um programa tem para dizer que não deu. Depois disso, fechar com erro é problema dele, e não de quem o abriu.
const PROMPT: Duration = Duration::from_secs(5);

/// Abre no programa que a pessoa escolheu.
pub fn open_with(program: &Program, path: &[u8], post: &Post) {
    let name = line::shown(path.rsplit(|b| *b == b'/').next().unwrap_or(path));
    let command = program.command(path, find_terminal());
    let is_open = command.is_some_and(|command| launch(command, post, name.clone()).is_ok());
    if !is_open {
        post.send(News::Unopened(name));
    }
}

/// Os terminais, do que respeita a escolha da pessoa para os que só estão instalados.
/// Com cada um, o que ele espera antes de um comando.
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

/// O terminal que mostra um programa sem janela.
fn find_terminal() -> Option<(PathBuf, &'static str)> {
    let mut all = TERMINALS.iter();
    all.find_map(|(name, flag)| Some((find(name)?, *flag)))
}

pub fn find(name: &str) -> Option<PathBuf> {
    let folders = std::env::var_os("PATH")?;
    let mut places = std::env::split_paths(&folders).map(|folder| folder.join(name));
    places.find(|path| path.is_file())
}

/// Um terminal na pasta do item, ou dentro dele, se for uma. Devolve se havia algum para abrir.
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
        // Alguns terminais só olham a variável, e não a pasta em que nasceram.
        command.current_dir(folder).env("PWD", folder);
        launch(command, post, line::shown(folder.as_os_str().as_bytes())).is_ok()
    })
}

/// Outra janela do Snout.
pub fn another(post: &Post) {
    if let Some(program) = super::myself() {
        _ = launch(Command::new(program), post, "Snout".to_owned());
    }
}

/// Abre outra janela com esta lista guardada.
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

/// O que se sabe de um item, para quem não tem um gerenciador de arquivos que mostre isso.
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
    fn copiar_leva_o_arquivo_e_o_caminho() {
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
    fn nome_sem_extensao_nao_some() {
        assert_eq!(stem(&file("/a", ".bashrc")), ".bashrc");
        assert_eq!(stem(&file("/a", "a.tar.gz")), "a.tar");
        let folder = Row {
            is_dir: true,
            ..file("/a", "versão 1.2")
        };
        assert_eq!(stem(&folder), "versão 1.2");
    }

    #[test]
    fn tabela_tem_as_colunas_que_aparecem() {
        let more = [("Autores".to_owned(), vec!["Ana\ne Bia".to_owned()])];
        let table = table(&[file("/a", "x\ty.txt")], 0b1001, &more);
        let lines: Vec<Vec<&str>> = table.lines().map(|l| l.split('\t').collect()).collect();
        assert_eq!(lines[0], [&line::title(0), &line::title(3), "Autores"]);
        assert_eq!(lines[1], ["x y.txt", &line::size(1536), "Ana e Bia"]);
    }

    #[test]
    fn area_de_trabalho_vem_do_arquivo_das_pastas() {
        let home = Path::new("/home/ana");
        let of = |list: &str| desktop(home, list);
        let list = "# comentário\nXDG_DESKTOP_DIR=\"$HOME/Área de trabalho\"\nXDG_X=\"y\"\n";
        assert_eq!(of(list), home.join("Área de trabalho"));
        assert_eq!(
            of("XDG_DESKTOP_DIR=\"/dados/mesa\"\n"),
            Path::new("/dados/mesa")
        );
        // Quem não quer uma pasta para ela aponta a própria pasta pessoal.
        assert_eq!(of("XDG_DESKTOP_DIR=\"$HOME/\""), home.join(""));
        for empty in ["", "XDG_DESKTOP_DIR=\"mesa\"", "XDG_DESKTOP_DIR=mesa"] {
            assert_eq!(of(empty), home.join("Desktop"));
        }
    }

    #[test]
    fn atalho_aponta_para_o_item_e_nao_apaga_outro() {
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
    fn o_que_nao_foi_copiado_e_dito_pelo_nome() {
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
    fn pergunta_dos_nomes_repetidos_diz_quais_sao() {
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
    fn o_que_esta_numa_pasta_escolhida_vai_com_ela() {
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

    /// O que vai para a lixeira volta. O que é excluído de vez não, e por isso sempre se pergunta.
    #[test]
    fn excluir_de_vez_sempre_pergunta() {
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
    fn trocar_o_nome_nunca_passa_por_cima_de_outro() {
        let place = std::env::temp_dir().join(format!("snout-nome-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&place);
        std::fs::create_dir_all(&place).unwrap();
        for name in ["a.txt", "b.txt"] {
            std::fs::write(place.join(name), name).unwrap();
        }
        std::fs::hard_link(place.join("a.txt"), place.join("c.txt")).unwrap();
        let here = place.to_string_lossy().into_owned();
        let row = |name: &str| file(&here, name);
        // Nem quando os dois nomes são do mesmo arquivo.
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

    /// Num pendrive em FAT, trocar `foto` por `Foto` direto não muda nada e o sistema diz que mudou.
    #[test]
    fn trocar_so_as_maiusculas_passa_por_outro_nome() {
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
        // Se o segundo passo não dá, o item volta ao nome que tinha.
        std::fs::write(place.join("foto"), "y").unwrap();
        assert!(in_two_steps(&place.join("Foto"), &place.join("foto")).is_err());
        assert_eq!(names(), ["Foto", "foto"]);
        assert_eq!(std::fs::read_to_string(place.join("Foto")).unwrap(), "x");
        std::fs::remove_dir_all(&place).unwrap();
    }

    #[test]
    fn so_pergunta_quando_e_muita_coisa() {
        let few: Vec<Row> = (0..15).map(|i| file("/a", &i.to_string())).collect();
        let many: Vec<Row> = (0..16).map(|i| file(&format!("/{i}"), "x")).collect();
        assert_eq!(doubt(Action::Open, &few), None);
        assert_eq!(doubt(Action::Reveal, &few), None);
        assert_eq!(doubt(Action::Copy, &many), None);
        assert!(doubt(Action::Open, &many).unwrap()[0].contains("16"));
        assert!(doubt(Action::Reveal, &many).unwrap()[0].contains("16"));
    }
}
