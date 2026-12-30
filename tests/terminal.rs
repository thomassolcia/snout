//! The real `snout-cli`, talking to a pretend service over a folder created for this.

#![cfg(all(windows, debug_assertions))]

#[path = "common/folder.rs"]
mod folder;

use snout::protocol::Search;
use snout::saved::Lent;
use snout::seek::seek;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_snout-cli");

struct Place {
    folder: PathBuf,
    pipe: String,
}

impl Place {
    fn new(name: &str) -> Self {
        let name = format!("snout-terminal-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(&name);
        _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("sub pasta")).unwrap();
        let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        std::fs::copy(samples.join("photo.jpg"), folder.join("praia.jpg")).unwrap();
        std::fs::write(folder.join("ação.txt"), "a nota fiscal da ação").unwrap();
        std::fs::write(folder.join("vazio.txt"), "").unwrap();
        std::fs::write(folder.join(r"sub pasta\nota.txt"), "x".repeat(5000)).unwrap();
        Self {
            // The index paths are the disk's, and the temporary folder may have come with the short name.
            folder: std::fs::canonicalize(folder).unwrap(),
            pipe: format!(r"\\.\pipe\{name}"),
        }
    }

    fn serve(self) -> Self {
        let (folder, pipe) = (self.path("").into(), self.pipe.clone());
        std::thread::spawn(move || folder::serve(folder, &pipe, |_| {}).unwrap());
        while !Path::new(&self.pipe).exists() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self
    }

    fn path(&self, name: &str) -> String {
        let folder = self.folder.to_str().unwrap().trim_start_matches(r"\\?\");
        format!(r"{folder}\{name}")
            .trim_end_matches('\\')
            .to_owned()
    }

    /// The code it ended with and what it wrote. The folders left out of the search of whoever runs the tests don't count.
    fn ask(&self, words: &[&str]) -> (i32, String) {
        let done = Command::new(PROGRAM)
            .args(["-utf8", "-all", "-path", &self.path("")])
            .args(words)
            .env("SNOUT_TEST_PIPE", &self.pipe)
            .output()
            .unwrap();
        let said = if done.stdout.is_empty() {
            done.stderr
        } else {
            done.stdout
        };
        (
            done.status.code().unwrap(),
            String::from_utf8(said).unwrap(),
        )
    }

    fn lines(&self, words: &[&str]) -> Vec<String> {
        let (code, text) = self.ask(words);
        assert_eq!(code, 0, "{words:?}: {text}");
        text.lines().map(str::to_owned).collect()
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn terminal_search_answers_like_the_window() {
    let place = Place::new("busca").serve();
    let files = ["ação.txt", "praia.jpg", "vazio.txt"].map(|name| place.path(name));
    let nota = place.path(r"sub pasta\nota.txt");
    let all = [&files[0], &nota, &files[1], &files[2]].map(String::as_str);
    assert_eq!(place.lines(&["arquivo:"]), all);
    assert_eq!(
        place.lines(&["-sort", "size", "-n", "1", "arquivo:"]),
        [nota.as_str()]
    );
    let page = ["-offset", "1", "-n", "2", "/a-d"];
    assert_eq!(place.lines(&page), all[1..3]);
    assert_eq!(place.lines(&["-filter", "imagem"]), files[1..2]);
    assert_eq!(place.lines(&["-get-result-count", "/a-d"]), ["4"]);
    let size = place.lines(&["-get-total-size", "ext:txt"]);
    assert_eq!(size, [(5000 + "a nota fiscal da ação".len()).to_string()]);

    // A search that finds nothing is only an error to whoever said it is.
    assert_eq!(place.ask(&["não existe"]), (0, String::new()));
    assert_eq!(place.ask(&["não existe", "-no-result-error"]).0, 9);
    assert_eq!(place.ask(&["-cor"]).0, 6);
    assert_eq!(place.ask(&["largura:azul"]).0, 6);

    let sheet = place.lines(&["-csv", "-columns", "name,size", "ext:txt"]);
    let sizes = ["name,size", "ação.txt,23", "nota.txt,5000", "vazio.txt,0"];
    assert_eq!(sheet, sizes);
    let to = place.path("lista.csv");
    assert_eq!(
        place.ask(&["-export-csv", &to, "-name", "vazio"]),
        (0, String::new())
    );
    assert_eq!(
        std::fs::read_to_string(&to).unwrap(),
        "\u{feff}name\r\nvazio.txt\r\n"
    );
}

#[test]
fn terminal_opens_the_files_when_the_search_asks() {
    let place = Place::new("dentro").serve();
    let photo = place.path("praia.jpg");
    assert_eq!(
        place.lines(&["conteúdo:nota fiscal"]),
        [place.path("ação.txt")]
    );
    assert_eq!(place.lines(&["width:48"]), [photo.as_str()]);
    assert_eq!(place.lines(&["-get-result-count", "width:48"]), ["1"]);
    // The ones that don't have the property go to the end, and the columns go along with each row.
    let sorted = place.lines(&["-sort", "width", "-csv", "-name", "-width", "/a-d"]);
    assert_eq!(sorted[..2], ["name,Snout.Width", "praia.jpg,48"]);
    assert_eq!(sorted.len(), 5);
    let json = place.lines(&["-json", "-name", "-md5", "vazio"]).concat();
    let empty = "d41d8cd98f00b204e9800998ecf8427e";
    assert_eq!(
        json,
        format!("[{{\"name\":\"vazio.txt\",\"Snout.MD5\":\"{empty}\"}}]")
    );
}

#[test]
fn saved_list_answers_without_the_service_and_the_disk() {
    let place = Place::new("lista").serve();
    let list = place.path("lista.efu");
    assert_eq!(
        place.ask(&["-export-efu", &list, "/a-d"]),
        (0, String::new())
    );
    let raw = std::fs::read_to_string(&list).unwrap();
    // Everything reads the first column by name, and the UTF-8 mark would stick to it.
    assert!(raw.starts_with("Filename,Size,"), "{raw}");
    let before = place.lines(&["-csv", "/a-d"]);
    std::fs::remove_file(place.path("praia.jpg")).unwrap();
    let ask = |words: &[&str]| {
        let done = Command::new(PROGRAM)
            .args(["-utf8", "-filelist", &list])
            .args(words)
            .env("SNOUT_TEST_PIPE", r"\\.\pipe\canal-que-nao-existe")
            .output()
            .unwrap();
        let text = String::from_utf8([done.stdout, done.stderr].concat()).unwrap();
        (done.status.code().unwrap(), text)
    };
    let (code, text) = ask(&["-csv"]);
    assert_eq!(
        (code, text.lines().collect::<Vec<_>>()),
        (0, before.iter().map(|l| &**l).collect())
    );
    assert_eq!(
        ask(&["-get-result-count", "ext:jpg"]),
        (0, "1\r\n".to_owned())
    );
    std::fs::write(&list, "qualquer coisa").unwrap();
    let (code, text) = ask(&[]);
    assert!(code == 1 && text.contains("lista.efu"), "{text}");
}

/// The window doesn't have the search engine, and asks `snout-cli` to serve its list.
#[test]
fn list_of_a_window_is_served_until_it_closes() {
    let place = Place::new("emprestada");
    let list = place.folder.join("lista ação.efu");
    std::fs::write(
        &list,
        "Filename,Size\r\nX:\\praia.jpg,10\r\nX:\\serra.png,5\r\n",
    )
    .unwrap();
    let lent = Lent::open(Path::new(PROGRAM), &list).unwrap();
    let find = |text: &str| {
        let search = Search {
            text: text.to_owned(),
            ..Default::default()
        };
        seek(lent.pipe(), Path::new(""), search, None).map(|found| (found.total, found.space))
    };
    assert_eq!(find("").ok(), Some((2, 15)));
    assert_eq!(find("ext:png").ok(), Some((1, 5)));
    let name = lent.pipe().rsplit('\\').next().unwrap();
    let index = std::env::temp_dir().join(format!("{name}.snout"));
    assert!(index.exists());
    drop(lent);
    let start = std::time::Instant::now();
    while index.exists() {
        assert!(start.elapsed().as_secs() < 20, "the process did not end");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // The reason it didn't open arrives whole to whoever asked.
    let kind = |path: &Path| Lent::open(Path::new(PROGRAM), path).err().unwrap().kind();
    assert_eq!(kind(&place.folder.join("outra.efu")), ErrorKind::NotFound);
    std::fs::write(&list, "qualquer coisa").unwrap();
    assert_eq!(kind(&list), ErrorKind::InvalidData);
}

#[test]
fn without_service_it_says_so_and_ends() {
    let place = Place::new("sozinho");
    let (code, said) = place.ask(&["foto"]);
    assert_eq!(code, 8);
    assert!(said.contains("Snout"), "{said}");
    let help = Command::new(PROGRAM).arg("-help").output().unwrap();
    assert!(help.status.success() && help.stdout.len() > 500);
}
