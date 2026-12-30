//! Compares the engine with whatever Everything is open: same items, sizes, dates and number of hits.
//!
//! `comparar everything` only talks to Everything and does not need administrator. With searches after it, shows what it finds for each one, to see how it understands them. `comparar buscas <índice>` opens an already saved index, follows the journal and checks only the searches, those of the list here or the ones that come after. `comparar tudo <índice>` opens an already saved index, follows the journal and does the full comparison, including creating and deleting files in a test folder.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["everything"] => compare::everything_only(),
        ["everything", ref searches @ ..] => compare::ask(searches),
        ["searches", index] => compare::searches(index, compare::WORDS),
        ["searches", index, ref searches @ ..] => compare::searches(index, searches),
        ["all", index] => compare::all(index),
        _ => {
            eprintln!(
                "usage: compare everything [search...] | compare searches <index> [search...] | compare all <index>"
            );
            std::process::exit(2);
        }
    }
}

#[cfg(windows)]
mod everything {
    //! Everything's message protocol, published in its SDK.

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
            // SAFETY: Windows guarantees the structure and its bytes during the message.
            unsafe {
                let data = &*(l as *const COPYDATASTRUCT);
                if data.dwData == REPLY as usize {
                    let bytes =
                        std::slice::from_raw_parts(data.lpData.cast(), data.cbData as usize);
                    ANSWER.set(Some(bytes.to_vec()));
                    // A sent message is delivered without `GetMessageW` returning, so this one is only there to wake it.
                    PostMessageW(window, WM_APP, 0, 0);
                }
            }
            return 1;
        }
        // SAFETY: passes on the same arguments it received.
        unsafe { DefWindowProcW(window, msg, w, l) }
    }

    impl Everything {
        pub fn connect() -> io::Result<Self> {
            let class = wide("snout_compare");
            // SAFETY: the strings are zero-terminated and live until the calls end.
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
                // Running as administrator, the reply from an ordinary program would be blocked.
                ChangeWindowMessageFilterEx(
                    window,
                    WM_COPYDATA,
                    MSGFLT_ALLOW,
                    std::ptr::null_mut(),
                );
                let name = wide("EVERYTHING_TASKBAR_NOTIFICATION");
                let target = FindWindowW(name.as_ptr(), std::ptr::null());
                if target.is_null() {
                    return Err(io::Error::other("Everything is not open"));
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
            // SAFETY: `SendMessageW` only returns after the target has copied the data. The reply arrives at our window, on this same thread.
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
                        return Err(io::Error::other("Everything did not answer in 10 s"));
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

        /// Lists everything in parts, so Everything does not have to build one giant reply.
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
        // Everything only knows the size of folders if someone turns that option on in it, so the comparison is between files.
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
            println!("{text}\n  {} items", found.len());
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
            println!("{word:>16}: {count:>7} items, {time:.2} ms");
        }
        let start = Instant::now();
        let all = other.list("")?;
        println!("listed {} items in {:.2?}", all.len(), start.elapsed());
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
                return Err(io::Error::other("the journal no longer covers the index"));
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
            "journal caught up in {:.2?}, {} changes",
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
        println!("\n== speed and number of results (median of 15)");
        for word in words {
            follow(catalog, disks)?;
            let query = Query::parse(word);
            let ours = catalog.search(&query).len();
            let theirs = other.count(word)?;
            let our_time = timed(|| _ = catalog.search(&query).page(0..50));
            let their_time = timed(|| _ = other.count(word));
            let mark = if ours == theirs { "" } else { "  <- differs" };
            println!(
                "{word:>16}: {ours:>7} in {our_time:>6.2} ms | Everything {theirs:>7} in {their_time:>6.2} ms{mark}"
            );
        }
        let hits = catalog.search(&Query::parse(""));
        for order in [Order::Path, Order::Size, Order::Modified] {
            let time = timed(|| _ = catalog.sorted(&hits, order));
            println!("  sorting {} items by {order:?}: {time:.1} ms", hits.len());
        }

        println!("\n== what explains the different counts");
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
                "{word:>16}: only theirs {} (on the disk: {}), only ours {} (not on the disk: {})",
                missing.len(),
                real.len(),
                extra.len(),
                ghosts.len()
            );
            real.iter()
                .take(5)
                .for_each(|p| println!("      missing {p}"));
            ghosts
                .iter()
                .take(5)
                .for_each(|p| println!("      extra {p}"));
        }
        Ok(())
    }

    pub fn all(index: &str) -> io::Result<()> {
        let index = Path::new(index);
        let (mut catalog, letters, disks) = open(index)?;
        let other = Everything::connect()?;
        compare_searches(&mut catalog, &disks, &other, WORDS)?;

        println!("\n== items, sizes and dates");
        follow(&mut catalog, &disks)?;
        let before = rows(&catalog);
        let theirs = other.list("")?;
        follow(&mut catalog, &disks)?;
        let after = rows(&catalog);
        compare(&before, &after, theirs);

        println!("\n== live changes");
        live(&mut catalog, &disks, index)?;

        println!("\n== followed index against a fresh read of the disk");
        let fresh_path = index.with_extension("new-disk.snout");
        // Created right before the read: some of them should not be written to the MFT yet.
        let hurried = index.with_file_name("snout-test-rush");
        fs::create_dir_all(&hurried)?;
        for i in 0..500 {
            fs::write(hurried.join(format!("hurried-qzxk-{i}.txt")), "x")?;
        }
        let start = Instant::now();
        index_volumes(&fresh_path, &letters)?;
        println!("  full read in {:.2?}", start.elapsed());
        let mut fresh = Catalog::open(&fresh_path)?;
        let count = |catalog: &Catalog| catalog.search(&Query::parse("hurried-qzxk")).len();
        let before = count(&fresh);
        let start = Instant::now();
        follow(&mut fresh, &disks)?;
        println!(
            "  files created just before: {before} of 500 in the scan, {} after the journal ({:.2?}, {} changes)",
            count(&fresh),
            start.elapsed(),
            fresh.pending()
        );
        fs::remove_dir_all(&hurried)?;
        follow(&mut catalog, &disks)?;
        follow(&mut fresh, &disks)?;
        // Between one line above and the other the disk can change, so the check uses the same instant for both.
        follow(&mut catalog, &disks)?;
        same("before the merge", &rows(&catalog), &rows(&fresh));
        let start = Instant::now();
        catalog = catalog.merge(index)?;
        println!("  merged in {:.2?}", start.elapsed());
        follow(&mut catalog, &disks)?;
        follow(&mut fresh, &disks)?;
        follow(&mut catalog, &disks)?;
        same("after the merge", &rows(&catalog), &rows(&fresh));
        drop(fresh);
        fs::remove_file(fresh_path)
    }

    /// Type, size and date as Windows reports them now. It is the judge when the two indexes disagree.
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
            "    {title}: we are right {ours}, Everything is right {theirs}, neither {none}, no access {gone}"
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
            "  ours: {} items; Everything: {} ({folders} folders)",
            after.len(),
            theirs.len()
        );
        println!("  same path, type, size and date: {equal}");
        sample("only in Everything", &only_theirs);
        let real: Vec<_> = only_theirs
            .iter()
            .filter(|i| on_disk(i.0).is_some())
            .collect();
        sample("  of these, the ones that exist on the disk", &real);
        sample("only in ours", &only_ours);
        let ghosts: Vec<_> = only_ours
            .iter()
            .filter(|i| on_disk(i.0).is_none())
            .collect();
        sample(
            "  of these, the ones that do not exist on the disk",
            &ghosts,
        );
        sample("different size (ours, theirs)", &sizes);
        println!(
            "    of which folders: {}",
            sizes.iter().filter(|s| s.1).count()
        );
        sample("different date (ours, theirs)", &dates);
        println!(
            "    of which folders: {}",
            dates.iter().filter(|s| s.1).count()
        );
        let files = sizes.iter().filter(|s| !s.1);
        verdict(
            "size of files",
            files.map(|s| (s.2, s.3, on_disk(s.0).map(|d| d.1))),
        );
        let (folders, files): (Vec<_>, Vec<_>) = dates.iter().partition(|d| d.1);
        let judge = |list: Vec<&(&str, bool, u32, u32)>| {
            list.into_iter()
                .map(|d| (d.2, d.3, on_disk(d.0).map(|t| t.2)))
                .collect::<Vec<_>>()
        };
        verdict("date of files", judge(files).into_iter());
        verdict("date of folders", judge(folders).into_iter());
    }

    fn same(title: &str, a: &Rows, b: &Rows) {
        let mut diff: Vec<String> = Vec::new();
        for (path, row) in a {
            if b.get(path) != Some(row) {
                diff.push(format!("{path}: followed {row:?}, disk {:?}", b.get(path)));
            }
        }
        diff.extend(
            b.keys()
                .filter(|p| !a.contains_key(*p))
                .map(|p| format!("{p}: only on the disk")),
        );
        let missing = a.keys().filter(|p| !b.contains_key(*p)).count()
            + b.keys().filter(|p| !a.contains_key(*p)).count();
        println!(
            "  {title}: {} items against {}, {missing} in only one of the two",
            a.len(),
            b.len()
        );
        sample("differences", &diff);
    }

    fn live(catalog: &mut Catalog, disks: &[Volume], index: &Path) -> io::Result<()> {
        let base = index.with_file_name("snout-test-live");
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
                let verdict = if found == wanted { "ok" } else { "FAILED" };
                println!("  {verdict}: {title} ({time:.2?})");
                if found != wanted {
                    println!("      expected {wanted:?}\n      found    {found:?}");
                }
                Ok(())
            };
        fs::create_dir_all(base.join("folder-qzx-one"))?;
        fs::create_dir_all(base.join("folder-qzx-two"))?;
        let first = base.join("folder-qzx-one").join("file-qzxw.txt");
        fs::write(&first, "0123456789")?;
        check("create", "file-qzxw", Some((&first, 10)))?;
        fs::write(&first, vec![b'x'; 5000])?;
        check("write more", "file-qzxw", Some((&first, 5000)))?;
        let second = first.with_file_name("renamed-qzxw.txt");
        fs::rename(&first, &second)?;
        check("rename: the old name goes away", "file-qzxw", None)?;
        check(
            "rename: the new name appears",
            "renamed-qzxw",
            Some((&second, 5000)),
        )?;
        let third = base.join("folder-qzx-two").join("renamed-qzxw.txt");
        fs::rename(&second, &third)?;
        check(
            "move to another folder",
            "renamed-qzxw",
            Some((&third, 5000)),
        )?;
        let folder = base.join("folder-qzx-three");
        fs::rename(base.join("folder-qzx-two"), &folder)?;
        let moved = folder.join("renamed-qzxw.txt");
        check(
            "rename the folder above",
            "renamed-qzxw",
            Some((&moved, 5000)),
        )?;
        check(
            "size of the folder",
            "folder-qzx-three",
            Some((&folder, 5000)),
        )?;
        check(
            "search by the new path",
            "qzx-three\\renamed",
            Some((&moved, 5000)),
        )?;
        fs::hard_link(&moved, folder.join("other-qzxy.txt"))?;
        check(
            "hard link",
            "other-qzxy",
            Some((&folder.join("other-qzxy.txt"), 5000)),
        )?;
        fs::remove_file(folder.join("other-qzxy.txt"))?;
        check("delete the hard link", "other-qzxy", None)?;
        check("the original stays", "renamed-qzxw", Some((&moved, 5000)))?;
        fs::remove_dir_all(&base)?;
        check("delete everything", "-qzx", None)?;
        Ok(())
    }
}
