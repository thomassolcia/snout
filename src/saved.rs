//! Uma lista guardada, respondendo como se fosse o serviço.
//!
//! Quem abre a lista é um programa da própria pessoa, com um motor igual ao do serviço e um canal em que só ela entra. Assim a busca, os filtros, as ordens e a seleção são os mesmos de sempre, e o serviço não lê arquivo de ninguém. O índice vai para um arquivo temporário, que some junto.
//!
//! Esse programa é sempre o `snout-cli`. A janela pede a ele, em vez de fazer sozinha, porque o motor aumentaria em um terço um programa que quase nunca o usaria.

use crate::catalog::Catalog;
use crate::efu;
use crate::pipe::Listener;
use crate::process::{Process, Talk};
use crate::protocol::{MAX_REPLY, read_message, write_message};
use crate::server::{Engine, Source};
use crate::text::text;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

/// O que faz o `snout-cli` atender uma lista para a janela, em vez de buscar.
pub const SERVE: &str = "--list";

const NAME: &str = "snout-lista-";
const DAY: Duration = Duration::from_secs(86_400);

struct Shelf {
    path: PathBuf,
    is_fresh: bool,
}

impl Source for Shelf {
    fn scan(&mut self, index: &Path) -> io::Result<()> {
        let base = self.path.parent().unwrap_or(Path::new(""));
        efu::index(&efu::read(&self.path)?, &base.to_string_lossy(), index)?;
        self.is_fresh = true;
        // O texto da lista e a montagem do índice passaram inteiros pela memória.
        crate::memory::give_back();
        Ok(())
    }

    fn follow(&mut self, catalog: &mut Catalog, _: bool) -> io::Result<bool> {
        if std::mem::take(&mut self.is_fresh) {
            catalog.hide(efu::HIDDEN);
        }
        Ok(true)
    }
}

pub struct Saved {
    engine: &'static Engine<Shelf>,
    index: PathBuf,
    pipe: String,
}

/// O que um programa que caiu não pôde apagar. Só o que é velho, porque outro pode estar escrevendo o dele agora, e um que ainda esteja aberto o Windows não apaga.
fn sweep(folder: &Path) {
    let Ok(all) = std::fs::read_dir(folder) else {
        return;
    };
    for item in all.flatten() {
        let is_ours = item.file_name().to_string_lossy().starts_with(NAME);
        let changed = item.metadata().and_then(|data| data.modified());
        let age = |at| SystemTime::now().duration_since(at).unwrap_or_default();
        if is_ours && changed.is_ok_and(|at| age(at) > DAY) {
            _ = std::fs::remove_file(item.path());
        }
    }
}

/// Por que a lista não abriu.
pub fn explain(path: &Path, error: &io::Error) -> String {
    if error.kind() != io::ErrorKind::InvalidData {
        return crate::panel::explain(error);
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    text().list_wrong.replace('*', &name)
}

impl Saved {
    /// Confere se o arquivo é uma lista e começa a atender. A leitura dela continua depois, e até lá quem perguntar ouve que o índice está sendo feito.
    pub fn open(path: &Path) -> io::Result<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let path = std::path::absolute(path)?;
        efu::check(&path)?;
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("{NAME}{}-{count}", std::process::id());
        let folder = std::env::temp_dir();
        sweep(&folder);
        let index = folder.join(format!("{name}.snout"));
        // Um processo antigo pode ter tido este mesmo número.
        match std::fs::remove_file(&index) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let pipe = format!(r"\\.\pipe\{name}");
        let mut listener = Listener::private(&pipe)?;
        let shelf = Shelf {
            path,
            is_fresh: false,
        };
        let engine: &'static Engine<Shelf> =
            Box::leak(Box::new(Engine::new(index.clone(), shelf, |_| {})));
        std::thread::spawn(|| engine.run());
        std::thread::spawn(move || {
            while let Ok(mut stream) = listener.accept() {
                std::thread::spawn(move || engine.serve(&mut stream));
            }
        });
        Ok(Self {
            engine,
            index,
            pipe,
        })
    }

    pub fn pipe(&self) -> &str {
        &self.pipe
    }
}

impl Drop for Saved {
    fn drop(&mut self) {
        self.engine.close();
        _ = std::fs::remove_file(&self.index);
    }
}

/// Uma lista atendida por outro processo, que termina quando isto sai de cena, mesmo que quem pediu caia.
pub struct Lent {
    pipe: String,
    _talk: Talk,
}

impl Lent {
    /// `program` é o `snout-cli`. O erro é o mesmo que ele teve ao abrir a lista.
    pub fn open(program: &Path, path: &Path) -> io::Result<Self> {
        let mut talk = Process::talk(program, SERVE, false)?;
        let path: Vec<u8> = path
            .as_os_str()
            .encode_wide()
            .flat_map(u16::to_le_bytes)
            .collect();
        // Se ele já tiver caído, a resposta que não vem conta o mesmo que este erro.
        _ = write_message(&mut talk.to, &path);
        let answer = read_message(&mut talk.from, MAX_REPLY)?.unwrap_or_default();
        let (kind, rest) = answer.split_first().ok_or(io::ErrorKind::BrokenPipe)?;
        let wrong = || io::Error::from(io::ErrorKind::InvalidData);
        if *kind != 0 {
            let code = rest.try_into().map_or(0, i32::from_le_bytes);
            return Err(if code == 0 {
                wrong()
            } else {
                io::Error::from_raw_os_error(code)
            });
        }
        Ok(Self {
            pipe: String::from_utf8(rest.to_vec()).map_err(|_| wrong())?,
            _talk: talk,
        })
    }

    pub fn pipe(&self) -> &str {
        &self.pipe
    }
}

/// O outro lado de [`Lent`]: atende até quem pediu soltar a entrada.
pub fn serve() -> io::Result<()> {
    let (mut from, mut to) = (io::stdin().lock(), io::stdout().lock());
    let path = read_message(&mut from, MAX_REPLY)?.ok_or(io::ErrorKind::InvalidInput)?;
    let pairs = path.as_chunks().0.iter();
    let path: Vec<u16> = pairs.map(|pair| u16::from_le_bytes(*pair)).collect();
    match Saved::open(Path::new(&OsString::from_wide(&path))) {
        Ok(saved) => {
            write_message(&mut to, &[&[0], saved.pipe().as_bytes()].concat())?;
            to.flush()?;
            // Nada mais chega por aqui. O que se espera é o fim.
            from.read_to_end(&mut Vec::new())?;
        }
        Err(error) => {
            let code = error.raw_os_error().unwrap_or(0).to_le_bytes();
            write_message(&mut to, &[&[1], &code[..]].concat())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Search;
    use crate::search::Order;
    use crate::seek::seek;

    /// O formato do Everything traz a criação e os atributos, e as perguntas sobre eles valem numa lista como no computador.
    #[test]
    fn lista_guardada_responde_por_criacao_e_atributos() {
        let path = std::env::temp_dir().join(format!("snout-datas-{}.efu", std::process::id()));
        // 01/01/2020, 15/06/2024 e nada, em centenas de nanossegundos desde 1601.
        let rows = "Filename,Size,Date Modified,Date Created,Attributes\r\n\
                    X:\\a.txt,1,,132223536000000000,2\r\n\
                    X:\\b.txt,2,,133629120000000000,1\r\n\
                    X:\\c.txt,3,,,32\r\n";
        std::fs::write(&path, rows).unwrap();
        let saved = Saved::open(&path).unwrap();
        let find = |text: &str, order| {
            let search = Search {
                text: text.to_owned(),
                order,
                ..Default::default()
            };
            let mut found = seek(saved.pipe(), Path::new(""), search, None).unwrap();
            let names = found.page(0, 10).unwrap().into_iter();
            let names = names.map(|row| String::from_utf8(row.name).unwrap());
            names.collect::<Vec<_>>().join(" ")
        };
        for (text, wanted) in [
            ("dc:2020", "a.txt"),
            ("criado:2024-06", "b.txt"),
            ("criado:>2019", "a.txt b.txt"),
            ("criado:desconhecida", "c.txt"),
            ("attrib:h", "a.txt"),
            ("atributos:somenteleitura", "b.txt"),
            ("!attrib:h !attrib:r", "c.txt"),
            ("<dc:2020|attrib:r> !a", "b.txt"),
        ] {
            assert_eq!(find(text, Order::Name), wanted, "{text}");
        }
        assert_eq!(find("", Order::Created), "c.txt a.txt b.txt");
        drop(saved);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn lista_guardada_responde_como_o_servico_e_some_no_fim() {
        let folder = std::env::temp_dir();
        let path = folder.join(format!("snout-guardada-{}.efu", std::process::id()));
        std::fs::write(&path, "nome\r\n").unwrap();
        assert!(Saved::open(&path).is_err());
        let rows = "Filename,Size\r\nX:\\Fotos\\praia.jpg,10\r\nX:\\Fotos\\serra.jpg,5\r\n";
        std::fs::write(&path, rows).unwrap();
        let saved = Saved::open(&path).unwrap();
        // Nada aqui abre arquivos, e o disco nem existe.
        let find = |text: &str| {
            let search = Search {
                text: text.to_owned(),
                ..Default::default()
            };
            let mut found = seek(saved.pipe(), Path::new(""), search, None).unwrap();
            let names = found.page(0, 10).unwrap().into_iter();
            let names = names.map(|row| String::from_utf8(row.path()).unwrap());
            (names.collect::<Vec<_>>(), found.space)
        };
        let all = [r"X:\Fotos\praia.jpg", r"X:\Fotos\serra.jpg"];
        assert_eq!(find(""), (all.map(str::to_owned).into(), 15));
        assert_eq!(find("serra"), (vec![all[1].to_owned()], 5));
        let index = saved.index.clone();
        assert!(index.exists());
        drop(saved);
        assert!(!index.exists());
        std::fs::remove_file(&path).unwrap();
    }
}
