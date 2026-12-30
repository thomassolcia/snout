//! Um serviço de faz de conta sobre uma pasta comum, para quem quer a janela ou o terminal funcionando sem ler os discos de ninguém. Ele lê a pasta uma vez só e não acompanha mudanças.

use snout::build::{Builder, Entry};
use snout::catalog::Catalog;
use snout::index::VolumeInfo;
use snout::pipe::Listener;
use snout::server::{Engine, Source};
use std::fs::Metadata;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
struct Folder(PathBuf);

struct Walk {
    builder: Builder,
    next: u32,
}

impl Walk {
    /// `parent` nulo quer dizer a raiz, que é pasta de si mesma.
    fn push(&mut self, name: &str, parent: Option<u32>, data: &Metadata) -> u32 {
        self.next += 1;
        let at = self.builder.len() as u32;
        let entry = Entry {
            parent: parent.unwrap_or(at),
            is_dir: data.is_dir(),
            size: if data.is_dir() { 0 } else { data.len() },
            modified: data.last_write_time() / 10_000_000,
            volume: 0,
            record: self.next,
        };
        self.builder.push(name.as_bytes(), entry)
    }

    fn enter(&mut self, folder: &Path, at: u32) -> io::Result<()> {
        for item in std::fs::read_dir(folder)? {
            let item = item?;
            let data = item.metadata()?;
            let child = self.push(&item.file_name().to_string_lossy(), Some(at), &data);
            if data.is_dir() && !data.is_symlink() {
                self.enter(&item.path(), child)?;
            }
        }
        Ok(())
    }
}

impl Source for Folder {
    fn scan(&mut self, index: &Path) -> io::Result<()> {
        let mut walk = Walk {
            builder: Builder::default(),
            next: 100,
        };
        let mut path = PathBuf::new();
        let mut at = None;
        for part in self.0.components() {
            path.push(part);
            match part {
                Component::Prefix(disk) => {
                    let disk = disk.as_os_str().to_string_lossy();
                    let data = std::fs::metadata(format!("{disk}\\"))?;
                    at = Some(walk.push(&disk, None, &data));
                }
                Component::Normal(name) => {
                    let data = std::fs::metadata(&path)?;
                    at = Some(walk.push(&name.to_string_lossy(), at, &data));
                }
                _ => {}
            }
        }
        let at = at.ok_or_else(|| io::Error::other("preciso do caminho completo da pasta"))?;
        walk.enter(&self.0, at)?;
        walk.builder.volume(VolumeInfo {
            letter: 'C' as u32,
            ..Default::default()
        });
        walk.builder.finish(index)
    }

    fn follow(&mut self, _: &mut Catalog, _: bool) -> io::Result<bool> {
        Ok(true)
    }
}

/// Atende neste canal até o processo acabar.
pub fn serve(folder: PathBuf, pipe: &str, log: fn(&str)) -> io::Result<()> {
    let name = pipe.rsplit('\\').next().unwrap_or_default();
    let index = std::env::temp_dir().join(format!("{name}-{}.snout", std::process::id()));
    let mut listener = Listener::new(pipe)?;
    let engine: &'static Engine<Folder> =
        Box::leak(Box::new(Engine::new(index, Folder(folder), log)));
    std::thread::spawn(|| engine.run());
    loop {
        let mut stream = listener.accept()?;
        std::thread::spawn(move || engine.serve(&mut stream));
    }
}
