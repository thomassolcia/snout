//! The service and the command line of the engine.

#[cfg(windows)]
use snout::{
    client,
    protocol::{Alter, PIPE},
    service,
};

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["index", index, ref letters @ ..] if !letters.is_empty() => cli::index(index, letters),
        ["search", index, ref words @ ..] => cli::search(index, &words.join(" ")),
        ["watch", index] => cli::watch(index),
        ["install"] => cli::install(),
        ["uninstall"] => cli::uninstall(),
        ["serve", folder] => service::attend_here(std::path::Path::new(folder)),
        ["disks"] => cli::disks(),
        ["leave-out", serial] => cli::alter(serial, Alter::LeaveOut),
        ["take-in", serial] => cli::alter(serial, Alter::TakeIn),
        ["rebuild"] => client::alter(PIPE, Alter::Again),
        [service::ARGUMENT] => service::run(),
        _ => {
            eprintln!("{}", cli::USAGE);
            return std::process::ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            // The uninstaller reads this code to say what happened. An ExitCode only goes up to 255.
            std::process::exit(snout::setup::code(&e))
        }
    }
}

#[cfg(unix)]
fn main() -> std::process::ExitCode {
    use snout::protocol::Alter;
    use std::io::ErrorKind;
    use std::process::ExitCode;

    const USAGE: &str = "usage:
  snout-service serve <folder>       keep the index in this folder and answer searches (administrator)
  snout-service disks                list the mounted disks and how each one stands in the search
  snout-service leave-out <folder>   take the disk mounted there out of everyone's search (administrator)
  snout-service take-in <folder>     put it back (administrator)
  snout-service rebuild              compare every disk with the index again (administrator)";

    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let words: Vec<_> = args.iter().map(|word| word.to_str()).collect();
    let result = match words[..] {
        [Some("serve"), _] => {
            snout::linux::service::attend(std::path::Path::new(&args[1]), snout::protocol::PIPE)
        }
        [Some("disks")] => disks(),
        [Some("leave-out"), _] => alter(Alter::LeaveOut(disk(&args[1]))),
        [Some("take-in"), _] => alter(Alter::TakeIn(disk(&args[1]))),
        [Some("rebuild")] => alter(Alter::Again),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let Err(e) = result else {
        return ExitCode::SUCCESS;
    };
    eprintln!("error: {e}");
    match e.kind() {
        _ if e.raw_os_error() == Some(NOT_HERE) => {
            eprintln!("no disk of the search is mounted there: see snout-service disks")
        }
        _ if e.raw_os_error() == Some(IN_USE) => {
            eprintln!("it is the only disk left in the search")
        }
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
            eprintln!("the Snout service is not running")
        }
        ErrorKind::PermissionDenied => eprintln!("only the administrator can do this: try sudo"),
        ErrorKind::InvalidInput => eprintln!("this kernel is too old: it has to be at least 5.9"),
        ErrorKind::AddrInUse => eprintln!("another Snout service is already answering"),
        _ => {}
    }
    // The window reads this number to say why it failed. From 126 on the one speaking is `pkexec`, which sits between it and us.
    let number = e.raw_os_error().filter(|number| (1..126).contains(number));
    ExitCode::from(number.unwrap_or(libc::EIO) as u8)
}

#[cfg(unix)]
use snout::linux::tree::{IN_USE, NOT_HERE};

/// The number of the disk mounted at this folder, with or without the trailing slash.
#[cfg(unix)]
fn disk(point: &std::ffi::OsStr) -> u32 {
    use std::os::unix::ffi::OsStrExt;
    let raw = point.as_bytes();
    let point = raw.strip_suffix(b"/").filter(|raw| !raw.is_empty());
    snout::linux::mounts::number(point.unwrap_or(raw))
}

#[cfg(unix)]
fn alter(what: snout::protocol::Alter) -> std::io::Result<()> {
    snout::client::alter(&pipe(), what)
}

/// The service's channel. A test talks to its own service, not to this computer's.
#[cfg(unix)]
fn pipe() -> String {
    let other = std::env::var("SNOUT_TEST_PIPE").ok();
    let other = other.filter(|_| cfg!(debug_assertions));
    other.unwrap_or_else(|| snout::protocol::PIPE.to_owned())
}

#[cfg(unix)]
fn disks() -> std::io::Result<()> {
    use snout::linux::mounts::{Mounts, number};
    use std::io::Write;
    let mounts = Mounts::read(&std::fs::read("/proc/self/mountinfo")?);
    // Without the service it is still possible to say which ones they are.
    let known = snout::client::disks(&pipe()).unwrap_or_default();
    let mut out = std::io::stdout().lock();
    for mount in mounts.used {
        let mut known = known.iter();
        let this = known.find(|disk| disk.serial == number(&mount.point));
        let standing = this.map_or("-".to_owned(), |disk| {
            format!("{:?}", disk.standing).to_lowercase()
        });
        write!(out, "{:<8} {standing:<8} ", mount.kind)?;
        out.write_all(&mount.point)?;
        writeln!(out)?;
    }
    Ok(())
}

#[cfg(windows)]
mod cli {
    use snout::catalog::Catalog;
    use snout::changes::{Latest, REASONS};
    use snout::client;
    use snout::protocol::{Alter, MAX_NEWS, PIPE};
    use snout::search::{Order, Query};
    use snout::volume::{Volume, index_volumes};
    use std::io::{self, BufRead, Write};
    use std::path::Path;
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::time::{Duration, Instant};

    pub const USAGE: &str = "usage:
  snout-service install                      copy to Program Files and start the service (administrator)
  snout-service uninstall                    undo the installation (administrator)
  snout-service serve <folder>               act as the service in this terminal (administrator)
  snout-service disks                        list the disks the service knows, with their numbers
  snout-service leave-out <number>           take a disk out of everyone's search (administrator)
  snout-service take-in <number>             put it back (administrator)
  snout-service rebuild                      read every disk again (administrator)
  snout-service index <index> <letters...>   read the volumes and write the index (administrator)
  snout-service search <index> <terms...>    search a written index
  snout-service watch <index>                follow changes and answer searches typed here (administrator)
                                             :order name|path|size|date   :news [words...]   :memory   :merge   :quit";

    const SHOWN: usize = 20;
    /// Above this the changes in memory weigh more than the cost of saving a new index.
    const MERGE_AT: usize = 50_000;

    fn letter(text: &str) -> io::Result<char> {
        let mut chars = text.trim_end_matches([':', '\\']).chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii_alphabetic() => Ok(c.to_ascii_uppercase()),
            _ => Err(io::Error::other(format!(
                "\"{text}\" is not a drive letter"
            ))),
        }
    }

    pub fn install() -> io::Result<()> {
        let folder = snout::setup::install_from_here()?;
        println!("installed in {} and running", folder.display());
        Ok(())
    }

    pub fn uninstall() -> io::Result<()> {
        snout::setup::uninstall()?;
        println!("service, programs and index removed");
        Ok(())
    }

    pub fn disks() -> io::Result<()> {
        for disk in client::disks(PIPE)? {
            let standing = format!("{:?}", disk.standing).to_lowercase();
            let way = if disk.has_journal {
                "journal"
            } else {
                "folders"
            };
            println!("{}: {:08X}  {way:<8} {standing}", disk.letter, disk.serial);
        }
        Ok(())
    }

    pub fn alter(serial: &str, what: impl Fn(u32) -> Alter) -> io::Result<()> {
        let serial = u32::from_str_radix(serial, 16)
            .map_err(|_| io::Error::other(format!("\"{serial}\" is not the number of a disk")))?;
        client::alter(PIPE, what(serial))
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
            "{} items ({} folders, {} files) in {:.2?}, {:.1} MB index",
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
        writeln!(out, "{} items in {time:.2?}", hits.len())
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
                        "the {}: journal no longer covers the index, reading everything again",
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
                Some(":quit") => return Ok(()),
                Some(":memory") => {
                    println!("{} changes in memory", catalog.pending());
                    print_memory();
                }
                Some(":merge") => {
                    let start = Instant::now();
                    catalog = catalog.merge(path)?;
                    println!("merged in {:.2?}", start.elapsed());
                }
                Some(":order name") => order = Order::Name,
                Some(":order path") => order = Order::Path,
                Some(":order size") => order = Order::Size,
                Some(":order date") => order = Order::Modified,
                Some(":order created") => order = Order::Created,
                Some(":order accessed") => order = Order::Accessed,
                Some(":order changed") => order = Order::Seen,
                Some(":order attributes") => order = Order::Attributes,
                Some(text) if text.starts_with(":news") => {
                    let start = Instant::now();
                    let latest = Latest::read(&catalog, |volume, read| {
                        let at = letters.iter().position(|l| *l as u32 == volume.letter);
                        at.map_or(Ok(()), |at| disks[at].recent(REASONS, read))
                    });
                    let news = latest.tell(&text[5..], &[], MAX_NEWS as usize, |_| true);
                    let time = start.elapsed();
                    for one in news.iter().take(SHOWN) {
                        let folder = String::from_utf8_lossy(&one.folder);
                        let name = String::from_utf8_lossy(&one.name);
                        println!("{:?}  {folder}\\{name}", one.event);
                    }
                    println!("{} changes in {time:.2?}", news.len());
                }
                Some(text) if text.starts_with(':') => println!("{USAGE}"),
                Some(text) => answer(&catalog, text, order)?,
            }
        }
    }

    fn print_memory() {
        let info = snout::memory::usage();
        let mb = |n: usize| n as f64 / 1e6;
        println!(
            "memory: {:.1} MB private, {:.1} MB in use, private peak {:.1} MB",
            mb(info.PrivateUsage),
            mb(info.WorkingSetSize),
            mb(info.PeakPagefileUsage),
        );
    }
}
