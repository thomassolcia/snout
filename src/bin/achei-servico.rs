//! O serviço do Windows e a linha de comando do motor.

#[cfg(windows)]
use achei::service;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["indexar", index, ref letters @ ..] if !letters.is_empty() => cli::index(index, letters),
        ["buscar", index, ref words @ ..] => cli::search(index, &words.join(" ")),
        ["acompanhar", index] => cli::watch(index),
        ["instalar"] => cli::install(),
        ["remover"] => cli::uninstall(),
        ["atender", folder] => service::attend_here(std::path::Path::new(folder)),
        [service::ARGUMENT] => service::run(),
        _ => {
            eprintln!("{}", cli::USAGE);
            return std::process::ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("erro: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("o achei lê a MFT do NTFS e só funciona no Windows");
}

#[cfg(windows)]
mod cli {
    use achei::catalog::Catalog;
    use achei::search::{Order, Query};
    use achei::volume::{Volume, index_volumes};
    use std::io::{self, BufRead, Write};
    use std::path::Path;
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::time::{Duration, Instant};

    pub const USAGE: &str = "uso:
  achei-servico instalar                       copia para Arquivos de Programas e liga o serviço (administrador)
  achei-servico remover                        desfaz a instalação (administrador)
  achei-servico atender <pasta>                faz o papel do serviço neste terminal (administrador)
  achei-servico indexar <índice> <letras...>   lê os volumes e grava o índice (administrador)
  achei-servico buscar <índice> <termos...>    procura no índice gravado
  achei-servico acompanhar <índice>            segue as mudanças e responde buscas pela entrada (administrador)
                                               :ordem nome|caminho|tamanho|data   :memoria   :fundir   :sair";

    const SHOWN: usize = 20;
    /// Acima disso as mudanças em memória pesam mais que o custo de gravar um índice novo.
    const MERGE_AT: usize = 50_000;

    fn letter(text: &str) -> io::Result<char> {
        let mut chars = text.trim_end_matches([':', '\\']).chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii_alphabetic() => Ok(c.to_ascii_uppercase()),
            _ => Err(io::Error::other(format!(
                "\"{text}\" não é uma letra de unidade"
            ))),
        }
    }

    pub fn install() -> io::Result<()> {
        let folder = achei::service::install()?;
        println!("instalado em {} e ligado", folder.display());
        Ok(())
    }

    pub fn uninstall() -> io::Result<()> {
        achei::service::uninstall()?;
        println!("serviço, programas e índice removidos");
        Ok(())
    }

    pub fn index(index: &str, letters: &[&str]) -> io::Result<()> {
        let letters: Vec<char> = letters
            .iter()
            .map(|l| letter(l))
            .collect::<io::Result<_>>()?;
        let start = Instant::now();
        index_volumes(Path::new(index), &letters)?;
        let catalog = Catalog::open(Path::new(index))?;
        let v = catalog.view();
        println!(
            "{} itens ({} pastas, {} arquivos) em {:.2?}, índice de {:.1} MB",
            v.items,
            v.folders,
            v.items - v.folders,
            start.elapsed(),
            std::fs::metadata(index)?.len() as f64 / 1e6,
        );
        print_memory();
        Ok(())
    }

    fn answer(catalog: &Catalog, text: &str, order: Order) -> io::Result<()> {
        let start = Instant::now();
        let hits = catalog.search(&Query::parse(text));
        let shown = if order == Order::Name {
            hits.page(0..SHOWN)
        } else {
            catalog
                .sorted(&hits, order)
                .into_iter()
                .rev()
                .take(SHOWN)
                .collect()
        };
        let time = start.elapsed();
        let mut out = io::stdout().lock();
        for item in shown {
            out.write_all(&catalog.path(item))?;
            writeln!(out, "  [{}]", catalog.data(item).0)?;
        }
        writeln!(out, "{} itens em {time:.2?}", hits.len())
    }

    pub fn search(index: &str, text: &str) -> io::Result<()> {
        answer(&Catalog::open(Path::new(index))?, text, Order::Name)
    }

    pub fn watch(index: &str) -> io::Result<()> {
        let path = Path::new(index);
        let mut catalog = Catalog::open(path)?;
        let letters: Vec<char> = catalog
            .volumes()
            .iter()
            .filter_map(|v| char::from_u32(v.letter))
            .collect();
        let disks: Vec<Volume> = letters
            .iter()
            .map(|l| Volume::open(*l))
            .collect::<io::Result<_>>()?;
        let (send, receive) = channel();
        std::thread::spawn(move || {
            for line in io::stdin().lock().lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        let mut order = Order::Name;
        loop {
            let line = match receive.recv_timeout(Duration::from_secs(1)) {
                Ok(line) => Some(line),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            };
            for (i, disk) in disks.iter().enumerate() {
                if !catalog.follow(i, disk)? {
                    println!(
                        "o diário de {}: não cobre mais o índice, lendo tudo de novo",
                        letters[i]
                    );
                    drop(catalog);
                    index_volumes(path, &letters)?;
                    catalog = Catalog::open(path)?;
                    break;
                }
            }
            if catalog.pending() > MERGE_AT {
                catalog = catalog.merge(path)?;
            }
            match line.as_deref().map(|l| l.trim_start_matches('\u{feff}')) {
                None => {}
                Some(":sair") => return Ok(()),
                Some(":memoria") => {
                    println!("{} mudanças em memória", catalog.pending());
                    print_memory();
                }
                Some(":fundir") => {
                    let start = Instant::now();
                    catalog = catalog.merge(path)?;
                    println!("fusão em {:.2?}", start.elapsed());
                }
                Some(":ordem nome") => order = Order::Name,
                Some(":ordem caminho") => order = Order::Path,
                Some(":ordem tamanho") => order = Order::Size,
                Some(":ordem data") => order = Order::Modified,
                Some(text) if text.starts_with(':') => println!("{USAGE}"),
                Some(text) => answer(&catalog, text, order)?,
            }
        }
    }

    fn print_memory() {
        use windows_sys::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut info = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        // SAFETY: a versão estendida começa com os mesmos campos, e `cb` informa o tamanho dela.
        let ok = unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&raw mut info).cast::<PROCESS_MEMORY_COUNTERS>(),
                size,
            )
        };
        if ok != 0 {
            let mb = |n: usize| n as f64 / 1e6;
            println!(
                "memória: {:.1} MB privada, {:.1} MB em uso, pico privado de {:.1} MB",
                mb(info.PrivateUsage),
                mb(info.WorkingSetSize),
                mb(info.PeakPagefileUsage),
            );
        }
    }
}
