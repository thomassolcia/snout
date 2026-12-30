//! Compara o motor com o Everything que estiver aberto: mesmos itens, tamanhos, datas e quantidade de achados.
//!
//! `comparar everything` só conversa com o Everything e não precisa de administrador. Com buscas depois, mostra o que ele acha em cada uma, para ver como ele as entende. `comparar buscas <índice>` abre um índice já gravado, segue o diário e confere só as buscas, as da lista daqui ou as que vierem depois. `comparar tudo <índice>` abre um índice já gravado, segue o diário e faz a comparação completa, inclusive criando e apagando arquivos numa pasta de teste.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["everything"] => compare::everything_only(),
        ["everything", ref searches @ ..] => compare::ask(searches),
        ["buscas", index] => compare::searches(index, compare::WORDS),
        ["buscas", index, ref searches @ ..] => compare::searches(index, searches),
        ["tudo", index] => compare::all(index),
        _ => {
            eprintln!(
                "uso: comparar everything [busca...] | comparar buscas <índice> [busca...] | comparar tudo <índice>"
            );
            std::process::exit(2);
        }
    }
}

#[cfg(windows)]
mod everything {
    //! O protocolo de mensagens do Everything, publicado no SDK dele.

    use std::cell::RefCell;
    use std::io;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const QUERY2: usize = 18;
    const REPLY: u32 = 0x41;
    const FULL_PATH: u32 = 0x4;
    const SIZE: u32 = 0x10;
    const MODIFIED: u32 = 0x40;

    thread_local! {
        static ANSWER: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct Item {
        pub path: String,
        pub is_dir: bool,
        pub size: u64,
        pub modified: u64,
    }

    pub struct Everything {
        window: HWND,
        target: HWND,
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    unsafe extern "system" fn receive(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if msg == WM_COPYDATA {
            // SAFETY: o Windows garante a estrutura e os bytes dela durante a mensagem.
            unsafe {
                let data = &*(l as *const COPYDATASTRUCT);
                if data.dwData == REPLY as usize {
                    let bytes =
                        std::slice::from_raw_parts(data.lpData.cast(), data.cbData as usize);
                    ANSWER.set(Some(bytes.to_vec()));
                    // Mensagem enviada é entregue sem que `GetMessageW` volte, então esta aqui serve só para acordá-lo.
                    PostMessageW(window, WM_APP, 0, 0);
                }
            }
            return 1;
        }
        // SAFETY: repassa os mesmos argumentos recebidos.
        unsafe { DefWindowProcW(window, msg, w, l) }
    }

    impl Everything {
        pub fn connect() -> io::Result<Self> {
            let class = wide("snout_comparar");
            // SAFETY: as cadeias terminam em zero e vivem até o fim das chamadas.
            unsafe {
                let info = WNDCLASSW {
                    lpfnWndProc: Some(receive),
                    lpszClassName: class.as_ptr(),
                    ..Default::default()
                };
                RegisterClassW(&info);
                let window = CreateWindowExW(
                    0,
                    class.as_ptr(),
                    class.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                );
                if window.is_null() {
                    return Err(io::Error::last_os_error());
                }
                // Rodando como administrador, a resposta de um programa comum seria barrada.
                ChangeWindowMessageFilterEx(
                    window,
                    WM_COPYDATA,
                    MSGFLT_ALLOW,
                    std::ptr::null_mut(),
                );
                let name = wide("EVERYTHING_TASKBAR_NOTIFICATION");
                let target = FindWindowW(name.as_ptr(), std::ptr::null());
                if target.is_null() {
                    return Err(io::Error::other("o Everything não está aberto"));
                }
                Ok(Self { window, target })
            }
        }

        fn ask(&self, text: &str, offset: u32, max: u32, columns: u32) -> io::Result<Vec<u8>> {
            let mut message: Vec<u8> = Vec::new();
            for word in [
                self.window as usize as u32,
                REPLY,
                0,
                offset,
                max,
                columns,
                1,
            ] {
                message.extend(word.to_le_bytes());
            }
            message.extend(wide(text).into_iter().flat_map(u16::to_le_bytes));
            let data = COPYDATASTRUCT {
                dwData: QUERY2,
                cbData: message.len() as u32,
                lpData: message.as_ptr() as *mut _,
            };
            ANSWER.set(None);
            // SAFETY: `SendMessageW` só volta depois que o destino copiou os dados. A resposta chega na nossa janela, nesta mesma thread.
            unsafe {
                SendMessageW(
                    self.target,
                    WM_COPYDATA,
                    self.window as usize,
                    &raw const data as isize,
                );
                let timer = SetTimer(self.window, 1, 10_000, None);
                let mut msg = MSG::default();
                while ANSWER.with_borrow(Option::is_none) {
                    if GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) <= 0 {
                        return Err(io::Error::last_os_error());
                    }
                    if msg.message == WM_TIMER {
                        return Err(io::Error::other("o Everything não respondeu em 10 s"));
                    }
                    DispatchMessageW(&msg);
                }
                KillTimer(self.window, timer);
            }
            Ok(ANSWER.take().unwrap())
        }

        pub fn count(&self, text: &str) -> io::Result<usize> {
            Ok(u32_at(&self.ask(text, 0, 0, FULL_PATH)?, 0) as usize)
        }

        /// Lista tudo em partes, para o Everything não precisar montar uma resposta gigante.
        pub fn list(&self, text: &str) -> io::Result<Vec<Item>> {
            const PART: u32 = 20_000;
            let mut out = Vec::new();
            loop {
                let bytes = self.ask(text, out.len() as u32, PART, FULL_PATH | SIZE | MODIFIED)?;
                let count = u32_at(&bytes, 4) as usize;
                for i in 0..count {
                    let flags = u32_at(&bytes, 20 + i * 8);
                    let at = u32_at(&bytes, 24 + i * 8) as usize;
                    let len = u32_at(&bytes, at) as usize;
                    let text = &bytes[at + 4..at + 4 + len * 2];
                    let units: Vec<u16> = text
                        .as_chunks()
                        .0
                        .iter()
                        .map(|b| u16::from_le_bytes(*b))
                        .collect();
                    let rest = at + 4 + (len + 1) * 2;
                    out.push(Item {
                        path: String::from_utf16_lossy(&units),
                        is_dir: flags & 1 != 0,
                        size: u64_at(&bytes, rest),
                        modified: u64_at(&bytes, rest + 8) / 10_000_000,
                    });
                }
                if count < PART as usize {
                    return Ok(out);
                }
            }
        }
    }

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    fn u64_at(b: &[u8], at: usize) -> u64 {
        u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
    }
}

#[cfg(windows)]
mod compare {
    use super::everything::{Everything, Item};
    use snout::build::short_time;
    use snout::catalog::Catalog;
    use snout::search::{Order, Query};
    use snout::volume::{Volume, index_volumes};
    use std::collections::{HashMap, HashSet};
    use std::fs;
    use std::io;
    use std::os::windows::fs::MetadataExt;
    use std::path::Path;
    use std::time::{Duration, Instant};

    pub const WORDS: &[&str] = &[
        "a",
        "e",
        "dll",
        "relatorio",
        "readme",
        "é",
        "ção",
        "foto",
        "index.js",
        "package json",
        "node_modules",
        "zzzzqqq",
        "windows",
        ".rs",
        "cargo toml",
        "\\system32\\",
        "src\\",
        "c:\\users\\",
        "d:",
        "microsoft dll",
        // O Everything só sabe o tamanho das pastas se alguém ligar essa opção nele, então a comparação é entre arquivos.
        "file: size:0",
        "file: size:<1kb",
        "file: size:>1gb",
        "file: size:>=1mb",
        "file: size:1mb..5mb",
        "file: dll size:>10mb",
        "file: dm:today",
        "file: dm:yesterday",
        "file: dm:2024",
        "file: dm:2024-06",
        "file: dm:<2020",
        "file: dm:>=2025-06-15",
        "file: dm:2024-02-01..2024-03-31",
        "dm:>=2025-06-15 size:>100mb file:",
        "*.jpg",
        "read*",
        "*.min.*",
        "file: ????.dll",
        "ext:jpg;png",
        "ext:doc*",
        "foto|video",
        "readme !md",
        "windows !dll|manifest",
        "!e",
        "!c:\\windows\\",
        "src\\*.rs",
        "\\src\\*\\*.rs",
        "c:\\windows\\*.exe",
        "node*\\ *.json",
        "file: size:>1gb|ext:iso",
        "folder:src|folder:docs",
        "file: dupe:name;size",
        "file: dll dupe:name;size",
        "file: dll dupe:name",
        "file: src\\ !dupe:name;size",
    ];

    fn median(mut times: Vec<Duration>) -> f64 {
        times.sort_unstable();
        times[times.len() / 2].as_secs_f64() * 1000.0
    }

    fn timed(mut f: impl FnMut()) -> f64 {
        let run = |f: &mut dyn FnMut()| {
            let start = Instant::now();
            f();
            start.elapsed()
        };
        median((0..15).map(|_| run(&mut f)).collect())
    }

    pub fn ask(searches: &[&str]) -> io::Result<()> {
        let other = Everything::connect()?;
        for text in searches {
            let found = other.list(text)?;
            println!("{text}\n  {} itens", found.len());
            for item in found.iter().take(20) {
                println!("  {}", item.path);
            }
        }
        Ok(())
    }

    pub fn everything_only() -> io::Result<()> {
        let other = Everything::connect()?;
        println!("total: {}", other.count("")?);
        for word in WORDS {
            let count = other.count(word)?;
            let time = timed(|| _ = other.count(word));
            println!("{word:>16}: {count:>7} itens, {time:.2} ms");
        }
        let start = Instant::now();
        let all = other.list("")?;
        println!("listagem de {} itens em {:.2?}", all.len(), start.elapsed());
        for item in all.iter().step_by(all.len() / 5 + 1) {
            println!("  {item:?}");
        }
        Ok(())
    }

    type Rows = HashMap<String, (bool, u64, u32)>;

    fn rows(catalog: &Catalog) -> Rows {
        let hits = catalog.search(&Query::parse(""));
        let items = hits.page(0..hits.len());
        let mut out = Rows::with_capacity(items.len());
        for item in items {
            let (size, modified) = catalog.data(item);
            let path = String::from_utf8_lossy(&catalog.path(item)).into_owned();
            out.insert(path, (catalog.is_dir(item), size, modified));
        }
        out
    }

    fn follow(catalog: &mut Catalog, disks: &[Volume]) -> io::Result<()> {
        for (i, disk) in disks.iter().enumerate() {
            if !catalog.follow(i, disk)? {
                return Err(io::Error::other("o diário não cobre mais o índice"));
            }
        }
        Ok(())
    }

    fn sample<T: std::fmt::Debug>(title: &str, list: &[T]) {
        println!("  {title}: {}", list.len());
        for item in list.iter().step_by((list.len() / 12).max(1)).take(12) {
            println!("      {item:?}");
        }
    }

    pub fn searches(index: &str, words: &[&str]) -> io::Result<()> {
        let (mut catalog, _, disks) = open(Path::new(index))?;
        compare_searches(&mut catalog, &disks, &Everything::connect()?, words)
    }

    fn open(index: &Path) -> io::Result<(Catalog, Vec<char>, Vec<Volume>)> {
        let mut catalog = Catalog::open(index)?;
        let letters: Vec<char> = catalog
            .volumes()
            .iter()
            .filter_map(|v| char::from_u32(v.letter))
            .collect();
        let disks: Vec<Volume> = letters
            .iter()
            .map(|l| Volume::open(*l))
            .collect::<io::Result<_>>()?;
        let start = Instant::now();
        follow(&mut catalog, &disks)?;
        println!(
            "diário em dia em {:.2?}, {} mudanças",
            start.elapsed(),
            catalog.pending()
        );
        Ok((catalog, letters, disks))
    }

    fn compare_searches(
        catalog: &mut Catalog,
        disks: &[Volume],
        other: &Everything,
        words: &[&str],
    ) -> io::Result<()> {
        println!("\n== rapidez e quantidade de achados (mediana de 15)");
        for word in words {
            follow(catalog, disks)?;
            let query = Query::parse(word);
            let ours = catalog.search(&query).len();
            let theirs = other.count(word)?;
            let our_time = timed(|| _ = catalog.search(&query).page(0..50));
            let their_time = timed(|| _ = other.count(word));
            let mark = if ours == theirs { "" } else { "  <- difere" };
            println!(
                "{word:>16}: {ours:>7} em {our_time:>6.2} ms | Everything {theirs:>7} em {their_time:>6.2} ms{mark}"
            );
        }
        let hits = catalog.search(&Query::parse(""));
        for order in [Order::Path, Order::Size, Order::Modified] {
            let time = timed(|| _ = catalog.sorted(&hits, order));
            println!("  ordenar {} itens por {order:?}: {time:.1} ms", hits.len());
        }

        println!("\n== o que explica as quantidades diferentes");
        for word in words {
            let theirs = other.list(word)?;
            follow(catalog, disks)?;
            let hits = catalog.search(&Query::parse(word));
            if hits.len() == theirs.len() {
                continue;
            }
            let ours: HashSet<String> = hits
                .page(0..hits.len())
                .into_iter()
                .map(|i| String::from_utf8_lossy(&catalog.path(i)).into_owned())
                .collect();
            let theirs: HashSet<&str> = theirs
                .iter()
                .map(|i| i.path.trim_end_matches('\\'))
                .collect();
            let missing: Vec<&&str> = theirs.iter().filter(|p| !ours.contains(**p)).collect();
            let extra: Vec<&String> = ours
                .iter()
                .filter(|p| !theirs.contains(p.as_str()))
                .collect();
            let real: Vec<_> = missing.iter().filter(|p| on_disk(p).is_some()).collect();
            let ghosts: Vec<_> = extra.iter().filter(|p| on_disk(p).is_none()).collect();
            println!(
                "{word:>16}: só deles {} (existem no disco: {}), só nossos {} (não existem: {})",
                missing.len(),
                real.len(),
                extra.len(),
                ghosts.len()
            );
            real.iter()
                .take(5)
                .for_each(|p| println!("      falta {p}"));
            ghosts
                .iter()
                .take(5)
                .for_each(|p| println!("      sobra {p}"));
        }
        Ok(())
    }

    pub fn all(index: &str) -> io::Result<()> {
        let index = Path::new(index);
        let (mut catalog, letters, disks) = open(index)?;
        let other = Everything::connect()?;
        compare_searches(&mut catalog, &disks, &other, WORDS)?;

        println!("\n== itens, tamanhos e datas");
        follow(&mut catalog, &disks)?;
        let before = rows(&catalog);
        let theirs = other.list("")?;
        follow(&mut catalog, &disks)?;
        let after = rows(&catalog);
        compare(&before, &after, theirs);

        println!("\n== mudanças ao vivo");
        live(&mut catalog, &disks, index)?;

        println!("\n== índice acompanhado contra uma leitura nova do disco");
        let fresh_path = index.with_extension("novo-disco.snout");
        // Criados logo antes da leitura: parte deles ainda não deve estar gravada na MFT.
        let hurried = index.with_file_name("snout-teste-pressa");
        fs::create_dir_all(&hurried)?;
        for i in 0..500 {
            fs::write(hurried.join(format!("apressado-qzxk-{i}.txt")), "x")?;
        }
        let start = Instant::now();
        index_volumes(&fresh_path, &letters)?;
        println!("  leitura completa em {:.2?}", start.elapsed());
        let mut fresh = Catalog::open(&fresh_path)?;
        let count = |catalog: &Catalog| catalog.search(&Query::parse("apressado-qzxk")).len();
        let before = count(&fresh);
        let start = Instant::now();
        follow(&mut fresh, &disks)?;
        println!(
            "  arquivos criados logo antes: {before} de 500 na varredura, {} depois do diário ({:.2?}, {} mudanças)",
            count(&fresh),
            start.elapsed(),
            fresh.pending()
        );
        fs::remove_dir_all(&hurried)?;
        follow(&mut catalog, &disks)?;
        follow(&mut fresh, &disks)?;
        // Entre uma linha e outra acima o disco pode mudar, então a conferência usa o mesmo instante nos dois.
        follow(&mut catalog, &disks)?;
        same("antes da fusão", &rows(&catalog), &rows(&fresh));
        let start = Instant::now();
        catalog = catalog.merge(index)?;
        println!("  fusão em {:.2?}", start.elapsed());
        follow(&mut catalog, &disks)?;
        follow(&mut fresh, &disks)?;
        follow(&mut catalog, &disks)?;
        same("depois da fusão", &rows(&catalog), &rows(&fresh));
        drop(fresh);
        fs::remove_file(fresh_path)
    }

    /// Tipo, tamanho e data como o Windows informa agora. É o juiz quando os dois índices discordam.
    fn on_disk(path: &str) -> Option<(bool, u64, u32)> {
        let path = if path.len() == 2 {
            format!("{path}\\")
        } else {
            path.to_owned()
        };
        let data = fs::symlink_metadata(path).ok()?;
        Some((
            data.is_dir(),
            data.file_size(),
            short_time(data.last_write_time() / 10_000_000),
        ))
    }

    fn verdict<T: PartialEq>(title: &str, rows: impl Iterator<Item = (T, T, Option<T>)>) {
        let (mut ours, mut theirs, mut none, mut gone) = (0, 0, 0, 0);
        for (our, their, truth) in rows {
            match truth {
                None => gone += 1,
                Some(t) if t == our => ours += 1,
                Some(t) if t == their => theirs += 1,
                Some(_) => none += 1,
            }
        }
        println!(
            "    {title}: nós certos {ours}, Everything certo {theirs}, nenhum {none}, sem acesso {gone}"
        );
    }

    fn compare(before: &Rows, after: &Rows, theirs: Vec<Item>) {
        let mut only_theirs = Vec::new();
        let mut sizes = Vec::new();
        let mut dates = Vec::new();
        let mut seen = HashSet::with_capacity(theirs.len());
        let (mut folders, mut equal) = (0, 0);
        for item in &theirs {
            let path = item.path.trim_end_matches('\\');
            seen.insert(path);
            folders += item.is_dir as usize;
            let ours = [before.get(path), after.get(path)];
            let any = |f: &dyn Fn(&(bool, u64, u32)) -> bool| ours.iter().flatten().any(|r| f(r));
            if ours.iter().all(Option::is_none) {
                only_theirs.push((path, item.is_dir));
                continue;
            }
            let modified = short_time(item.modified);
            let same_size = any(&|r| r.1 == item.size);
            let same_date = any(&|r| r.2 == modified);
            equal += (same_size && same_date && any(&|r| r.0 == item.is_dir)) as usize;
            if !same_size {
                sizes.push((path, item.is_dir, ours[1].or(ours[0]).unwrap().1, item.size));
            }
            if !same_date {
                dates.push((path, item.is_dir, ours[1].or(ours[0]).unwrap().2, modified));
            }
        }
        let only_ours: Vec<(&String, bool)> = after
            .iter()
            .filter(|(path, _)| before.contains_key(*path) && !seen.contains(path.as_str()))
            .map(|(path, r)| (path, r.0))
            .collect();
        println!(
            "  nosso: {} itens; Everything: {} ({folders} pastas)",
            after.len(),
            theirs.len()
        );
        println!("  idênticos em caminho, tipo, tamanho e data: {equal}");
        sample("só no Everything", &only_theirs);
        let real: Vec<_> = only_theirs
            .iter()
            .filter(|i| on_disk(i.0).is_some())
            .collect();
        sample("  desses, os que existem no disco", &real);
        sample("só no nosso", &only_ours);
        let ghosts: Vec<_> = only_ours
            .iter()
            .filter(|i| on_disk(i.0).is_none())
            .collect();
        sample("  desses, os que não existem no disco", &ghosts);
        sample("tamanho diferente (nosso, deles)", &sizes);
        println!(
            "    dos quais pastas: {}",
            sizes.iter().filter(|s| s.1).count()
        );
        sample("data diferente (nossa, deles)", &dates);
        println!(
            "    dos quais pastas: {}",
            dates.iter().filter(|s| s.1).count()
        );
        let files = sizes.iter().filter(|s| !s.1);
        verdict(
            "tamanho de arquivos",
            files.map(|s| (s.2, s.3, on_disk(s.0).map(|d| d.1))),
        );
        let (folders, files): (Vec<_>, Vec<_>) = dates.iter().partition(|d| d.1);
        let judge = |list: Vec<&(&str, bool, u32, u32)>| {
            list.into_iter()
                .map(|d| (d.2, d.3, on_disk(d.0).map(|t| t.2)))
                .collect::<Vec<_>>()
        };
        verdict("data de arquivos", judge(files).into_iter());
        verdict("data de pastas", judge(folders).into_iter());
    }

    fn same(title: &str, a: &Rows, b: &Rows) {
        let mut diff: Vec<String> = Vec::new();
        for (path, row) in a {
            if b.get(path) != Some(row) {
                diff.push(format!(
                    "{path}: acompanhado {row:?}, disco {:?}",
                    b.get(path)
                ));
            }
        }
        diff.extend(
            b.keys()
                .filter(|p| !a.contains_key(*p))
                .map(|p| format!("{p}: só no disco")),
        );
        let missing = a.keys().filter(|p| !b.contains_key(*p)).count()
            + b.keys().filter(|p| !a.contains_key(*p)).count();
        println!(
            "  {title}: {} itens contra {}, {missing} só em um dos dois",
            a.len(),
            b.len()
        );
        sample("diferenças", &diff);
    }

    fn live(catalog: &mut Catalog, disks: &[Volume], index: &Path) -> io::Result<()> {
        let base = index.with_file_name("snout-teste-vivo");
        let mut check =
            |title: &str, name: &str, expected: Option<(&Path, u64)>| -> io::Result<()> {
                let start = Instant::now();
                follow(catalog, disks)?;
                let hits = catalog.search(&Query::parse(name));
                let time = start.elapsed();
                let found: Vec<(String, u64)> = hits
                    .page(0..10)
                    .into_iter()
                    .map(|i| {
                        (
                            String::from_utf8_lossy(&catalog.path(i)).into_owned(),
                            catalog.data(i).0,
                        )
                    })
                    .collect();
                let wanted: Vec<(String, u64)> = expected
                    .iter()
                    .map(|(p, size)| (p.display().to_string(), *size))
                    .collect();
                let verdict = if found == wanted { "ok" } else { "FALHOU" };
                println!("  {verdict}: {title} ({time:.2?})");
                if found != wanted {
                    println!("      esperado {wanted:?}\n      achado   {found:?}");
                }
                Ok(())
            };
        fs::create_dir_all(base.join("pasta-qzx-um"))?;
        fs::create_dir_all(base.join("pasta-qzx-dois"))?;
        let first = base.join("pasta-qzx-um").join("arquivo-qzxw.txt");
        fs::write(&first, "0123456789")?;
        check("criar", "arquivo-qzxw", Some((&first, 10)))?;
        fs::write(&first, vec![b'x'; 5000])?;
        check("gravar mais", "arquivo-qzxw", Some((&first, 5000)))?;
        let second = first.with_file_name("renomeado-qzxw.txt");
        fs::rename(&first, &second)?;
        check("renomear: nome antigo some", "arquivo-qzxw", None)?;
        check(
            "renomear: nome novo aparece",
            "renomeado-qzxw",
            Some((&second, 5000)),
        )?;
        let third = base.join("pasta-qzx-dois").join("renomeado-qzxw.txt");
        fs::rename(&second, &third)?;
        check(
            "mover para outra pasta",
            "renomeado-qzxw",
            Some((&third, 5000)),
        )?;
        let folder = base.join("pasta-qzx-tres");
        fs::rename(base.join("pasta-qzx-dois"), &folder)?;
        let moved = folder.join("renomeado-qzxw.txt");
        check(
            "renomear a pasta de cima",
            "renomeado-qzxw",
            Some((&moved, 5000)),
        )?;
        check("tamanho da pasta", "pasta-qzx-tres", Some((&folder, 5000)))?;
        check(
            "buscar pelo caminho novo",
            "qzx-tres\\renomeado",
            Some((&moved, 5000)),
        )?;
        fs::hard_link(&moved, folder.join("outro-qzxy.txt"))?;
        check(
            "hard link",
            "outro-qzxy",
            Some((&folder.join("outro-qzxy.txt"), 5000)),
        )?;
        fs::remove_file(folder.join("outro-qzxy.txt"))?;
        check("apagar o hard link", "outro-qzxy", None)?;
        check(
            "o original continua",
            "renomeado-qzxw",
            Some((&moved, 5000)),
        )?;
        fs::remove_dir_all(&base)?;
        check("apagar tudo", "-qzx", None)?;
        Ok(())
    }
}
