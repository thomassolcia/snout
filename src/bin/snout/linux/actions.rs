//! O que se faz com os itens escolhidos.

use super::line::{self, COLUMNS};
use super::menu::Action;
use super::screen::{Clip, News, Post};
use snout::protocol::Row;
use snout::text::{plain, text};
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Até quantos programas e pastas se abrem sem perguntar.
pub const OPEN_FREELY: usize = 15;
pub const REVEAL_FREELY: usize = 10;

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
        _ => None,
    }
}

/// As pastas em que os itens estão, sem repetir.
pub fn folders(rows: &[Row]) -> Vec<&[u8]> {
    let mut out: Vec<&[u8]> = rows.iter().map(|row| &row.folder[..]).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// O que copiar põe na área de transferência. `None` para as ações que não copiam nada.
pub fn clip(action: Action, rows: &[Row], shown: u32) -> Option<Clip> {
    let paths = || rows.iter().map(Row::path);
    let each = |of: &dyn Fn(&Row) -> String| rows.iter().map(of).collect::<Vec<_>>().join("\n");
    let path = |row: &Row| String::from_utf8_lossy(&row.path()).into_owned();
    let text = match action {
        Action::Cut | Action::Copy | Action::CopyPath => each(&path),
        Action::CopyName => each(&|row| line::shown(&row.name)),
        Action::CopyFolder => each(&|row| line::shown(&row.folder)),
        Action::CopyStem => each(&stem),
        Action::CopyTable => table(rows, shown),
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

/// As colunas que aparecem, com o título de cada uma. Uma planilha separa as colunas pela tabulação.
fn table(rows: &[Row], shown: u32) -> String {
    let columns: Vec<usize> = (0..COLUMNS).filter(|at| shown >> at & 1 != 0).collect();
    let titles = columns.iter().map(|at| line::title(*at));
    let mut out = titles.collect::<Vec<_>>().join("\t");
    for row in rows {
        let cells = columns.iter().map(|at| line::cell(row, *at));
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
    let mut child = command.spawn()?;
    let post = post.clone();
    // Alguém precisa esperar por ele, senão o processo morto fica na lista do sistema.
    std::thread::spawn(move || {
        if child.wait().is_ok_and(|status| !status.success()) {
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
    let mut command = Command::new("xdg-open");
    command.arg(&path);
    if launch(command, post, name.clone()).is_err() {
        post.send(News::Unopened(name));
    }
}

/// Os terminais, do que respeita a escolha da pessoa para os que só estão instalados.
const TERMINALS: [&str; 12] = [
    "xdg-terminal-exec",
    "x-terminal-emulator",
    "ptyxis",
    "kgx",
    "gnome-terminal",
    "konsole",
    "xfce4-terminal",
    "mate-terminal",
    "foot",
    "alacritty",
    "kitty",
    "xterm",
];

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
    let names = chosen.as_deref().into_iter().chain(TERMINALS);
    names.filter_map(find).any(|program| {
        let mut command = Command::new(program);
        // Alguns terminais só olham a variável, e não a pasta em que nasceram.
        command.current_dir(folder).env("PWD", folder);
        launch(command, post, line::shown(folder.as_os_str().as_bytes())).is_ok()
    })
}

/// Outra janela do Snout.
pub fn another(post: &Post) {
    if let Ok(program) = std::env::current_exe() {
        _ = launch(Command::new(program), post, "Snout".to_owned());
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
        let clip = |action| super::clip(action, &rows, 0b1001).unwrap();
        let copied = clip(Action::Copy);
        assert_eq!(copied.text, "/a/x y.txt\n/etc");
        assert_eq!(copied.files, [b"/a/x y.txt".to_vec(), b"/etc".to_vec()]);
        assert!(!copied.is_cut && clip(Action::Cut).is_cut);
        assert_eq!(clip(Action::CopyPath).text, copied.text);
        assert!(clip(Action::CopyPath).files.is_empty());
        assert_eq!(clip(Action::CopyName).text, "x y.txt\netc");
        assert_eq!(clip(Action::CopyFolder).text, "/a\n/");
        assert_eq!(clip(Action::CopyStem).text, "x y\netc");
        assert_eq!(super::clip(Action::Open, &rows, 1), None);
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
        let table = table(&[file("/a", "x\ty.txt")], 0b1001);
        let lines: Vec<Vec<&str>> = table.lines().map(|l| l.split('\t').collect()).collect();
        assert_eq!(lines[0], [line::title(0), line::title(3)]);
        assert_eq!(lines[1], ["x y.txt", &line::size(1536)]);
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
