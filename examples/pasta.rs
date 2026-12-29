//! Faz o papel do serviço com uma pasta comum, sem administrador. Serve para mexer na janela e para tirar as capturas do README sem mostrar os arquivos de ninguém.
//!
//! `cargo run --example pasta -- <pasta>` e, em outro terminal, `cargo run`. Ele lê a pasta uma vez só e não acompanha mudanças.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() -> std::io::Result<()> {
    windows::run()
}

#[cfg(windows)]
mod windows {
    use snout::build::{Builder, Entry};
    use snout::catalog::Catalog;
    use snout::index::VolumeInfo;
    use snout::journal::{
        CLOSE, Change, FILE_CREATE, FILE_DELETE, RENAME_NEW_NAME, RENAME_OLD_NAME,
    };
    use snout::pipe::Listener;
    use snout::protocol::{Alter, DiskInfo, PIPE, Standing};
    use snout::server::{Engine, Source};
    use std::fs::Metadata;
    use std::io;
    use std::path::{Component, Path, PathBuf};
    use std::time::UNIX_EPOCH;

    struct Folder {
        path: PathBuf,
        past: Vec<Change>,
        disks: Vec<DiskInfo>,
    }

    /// Discos inventados, um de cada jeito.
    fn invented() -> Vec<DiskInfo> {
        let letters = ['C', 'D', 'E', 'F'].into_iter().zip(Standing::ALL);
        let about = |(letter, standing)| DiskInfo {
            letter,
            serial: letter as u32,
            has_journal: true,
            standing,
        };
        letters.map(about).collect()
    }

    struct Walk {
        builder: Builder,
        next: u32,
        past: Vec<Change>,
    }

    impl Walk {
        /// `parent` nulo quer dizer a raiz, que é pasta de si mesma.
        fn push(&mut self, name: &str, parent: Option<u32>, data: &Metadata) -> u32 {
            self.next += 1;
            let at = self.builder.len() as u32;
            let entry = Entry {
                parent: parent.unwrap_or(at),
                is_dir: data.is_dir(),
                data: data.into(),
                volume: 0,
                record: self.next,
            };
            self.builder.push(name.as_bytes(), entry)
        }

        /// Uma pasta comum não tem diário, então o passado de cada arquivo é inventado: um foi criado, o outro ganhou este nome, outro veio da pasta de cima e o último apagou uma cópia.
        fn invent(&mut self, name: &str, parent: u32, above: u32, time: u32) {
            let old = format!("Cópia de {name}");
            let record = self.next;
            let mut add = |parent, name: &str, reason| {
                self.past.push(Change {
                    record,
                    sequence: 1,
                    parent,
                    reason: reason | CLOSE,
                    time,
                    is_dir: false,
                    name: name.into(),
                });
            };
            let (from, was) = match record % 4 {
                0 => return add(parent, name, FILE_CREATE),
                1 => return add(parent, &old, FILE_DELETE),
                2 => (parent, &old[..]),
                _ => (above, name),
            };
            add(from, was, RENAME_OLD_NAME);
            add(parent, name, RENAME_NEW_NAME);
        }

        /// `at` é a posição da pasta na lista, e `records` são o registro dela e o da pasta de cima.
        fn enter(&mut self, folder: &Path, at: u32, records: [u32; 2]) -> io::Result<()> {
            for item in std::fs::read_dir(folder)? {
                let item = item?;
                let data = item.metadata()?;
                let name = item.file_name().to_string_lossy().into_owned();
                let child = self.push(&name, Some(at), &data);
                if data.is_dir() && !data.is_symlink() {
                    self.enter(&item.path(), child, [self.next, records[0]])?;
                } else {
                    let since = data.modified()?.duration_since(UNIX_EPOCH);
                    let time = since.map_or(0, |since| since.as_secs() as u32);
                    self.invent(&name, records[0], records[1], time);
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
                past: Vec::new(),
            };
            let mut path = PathBuf::new();
            let mut at = None;
            for part in self.path.components() {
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
            walk.enter(&self.path, at, [walk.next, walk.next - 1])?;
            self.past = walk.past;
            walk.builder.volume(VolumeInfo {
                letter: 'C' as u32,
                ..Default::default()
            });
            walk.builder.finish(index)
        }

        fn follow(&mut self, _: &mut Catalog, _: bool) -> io::Result<bool> {
            Ok(true)
        }

        fn disks(&self, _: Option<&Catalog>) -> Vec<DiskInfo> {
            self.disks.clone()
        }

        fn alter(&mut self, alter: Alter) -> io::Result<()> {
            for disk in &mut self.disks {
                disk.standing = match alter {
                    Alter::LeaveOut(serial) if serial == disk.serial => Standing::Out,
                    Alter::TakeIn(serial) if serial == disk.serial => Standing::Reading,
                    Alter::Again if disk.standing != Standing::Out => Standing::Reading,
                    _ => continue,
                };
            }
            Ok(())
        }

        fn recent(&mut self, _: &VolumeInfo, read: &mut dyn FnMut(&[Change])) -> io::Result<()> {
            read(&self.past);
            Ok(())
        }
    }

    pub fn run() -> io::Result<()> {
        let folder = std::env::args_os()
            .nth(1)
            .ok_or_else(|| io::Error::other("uso: pasta <caminho completo>"))?;
        let index = std::env::temp_dir().join(format!("snout-pasta-{}.snout", std::process::id()));
        let mut listener = Listener::new(PIPE)?;
        let engine: &'static Engine<Folder> = Box::leak(Box::new(Engine::new(
            index,
            Folder {
                path: PathBuf::from(folder),
                past: Vec::new(),
                disks: invented(),
            },
            |text| println!("{text}"),
        )));
        std::thread::spawn(|| engine.run());
        loop {
            let mut stream = listener.accept()?;
            std::thread::spawn(move || engine.serve(&mut stream));
        }
    }
}
