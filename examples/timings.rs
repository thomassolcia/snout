//! Times the searches on an already saved index, without needing administrator or any disk: `tempos <índice> [busca...]`. It is for comparing two versions of the engine on the same index.

use snout::catalog::Catalog;
use snout::search::{Order, Query};
use std::path::Path;
use std::time::Instant;

const SEARCHES: &[&str] = &[
    "a",
    "e",
    "dll",
    "readme",
    "zzzzqqq",
    "package json",
    "foto|video",
    "windows !dll|manifest",
    "src\\",
    "c:\\users\\",
    "*.jpg",
    "src\\*.rs",
    "ext:jpg;png",
    "file: size:>1gb",
    "dm:2024",
    "dupe:name;size",
];

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((index, searches)) = args.split_first() else {
        eprintln!("usage: timings <index> [search...]");
        std::process::exit(2);
    };
    let catalog = Catalog::open(Path::new(index))?;
    let searches: Vec<&str> = match searches {
        [] => SEARCHES.to_vec(),
        some => some.iter().map(String::as_str).collect(),
    };
    // The best time is the one that depends least on what else the machine is doing.
    let best = |f: &dyn Fn()| {
        let times = (0..61).map(|_| {
            let start = Instant::now();
            f();
            start.elapsed().as_secs_f64() * 1000.0
        });
        times.fold(f64::MAX, f64::min)
    };
    println!("{} items", catalog.view().items);
    for text in searches {
        let query = Query::parse(text);
        let found = catalog.search(&query).len();
        let time = best(&|| _ = catalog.search(&query).page(0..50));
        println!("{text:>24}: {found:>7} in {time:>6.2} ms");
    }
    let all = catalog.search(&Query::parse(""));
    for order in Order::ALL {
        let time = best(&|| _ = catalog.sorted(&all, order));
        println!("  sorting everything by {order:?}: {time:.1} ms");
    }
    Ok(())
}
