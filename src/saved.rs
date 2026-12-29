//! Uma lista guardada, respondendo como se fosse o serviço.
//!
//! Quem abre a lista é o próprio programa que vai mostrá-la, com um motor igual ao do serviço e um canal em que só a pessoa entra. Assim a busca, os filtros, as ordens e a seleção são os mesmos de sempre, e o serviço não lê arquivo de ninguém. O índice vai para um arquivo temporário, que some junto.

use crate::catalog::Catalog;
use crate::efu;
use crate::pipe::Listener;
use crate::server::{Engine, Source};
use crate::text::text;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Search;
    use crate::seek::seek;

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
