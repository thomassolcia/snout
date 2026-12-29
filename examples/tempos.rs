//! Mede as buscas num índice já gravado, sem precisar de administrador nem de disco nenhum: `tempos <índice> [busca...]`. Serve para comparar duas versões do motor no mesmo índice.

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
        eprintln!("uso: tempos <índice> [busca...]");
        std::process::exit(2);
    };
    let catalog = Catalog::open(Path::new(index))?;
    let searches: Vec<&str> = match searches {
        [] => SEARCHES.to_vec(),
        some => some.iter().map(String::as_str).collect(),
    };
    let median = |f: &dyn Fn()| {
        let mut times: Vec<f64> = (0..21)
            .map(|_| {
                let start = Instant::now();
                f();
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        times[times.len() / 2]
    };
    println!("{} itens", catalog.view().items);
    for text in searches {
        let query = Query::parse(text);
        let found = catalog.search(&query).len();
        let time = median(&|| _ = catalog.search(&query).page(0..50));
        println!("{text:>24}: {found:>7} em {time:>6.2} ms");
    }
    let all = catalog.search(&Query::parse(""));
    for order in Order::ALL {
        let time = median(&|| _ = catalog.sorted(&all, order));
        println!("  ordenar tudo por {order:?}: {time:.1} ms");
    }
    Ok(())
}
