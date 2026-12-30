//! It is in a program of its own, because the other tests would disturb the count.

use snout::memory::{give_back, usage};
use std::sync::Barrier;

const THREADS: u32 = 16;

/// All threads at the same time, even with the computer busy: one after the other, they would use the same memory.
fn together<T: Send>(work: impl Fn(u32) -> T + Sync) -> Vec<T> {
    let all = Barrier::new(THREADS as usize);
    let run = |i| {
        all.wait();
        work(i)
    };
    std::thread::scope(|scope| {
        let run = &run;
        let threads: Vec<_> = (0..THREADS).map(|i| scope.spawn(move || run(i))).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    })
}

#[cfg(windows)]
#[test]
fn memory_of_a_big_search_goes_back_to_windows() {
    // As in a big search: each thread gathers its hits, and at the end they become a single list.
    let busy = || {
        let parts = together(|start| {
            let mut out = Vec::new();
            for item in start..start + 45_000 {
                out.push(item);
            }
            out
        });
        parts.concat().len()
    };
    let start = usage().PrivateUsage;
    (0..5).for_each(|_| _ = busy());
    let stuck = usage().PrivateUsage.saturating_sub(start);
    give_back();
    let left = usage().PrivateUsage.saturating_sub(start);
    // Without this, a Windows that started collecting on its own would make the test pass anything.
    assert!(stuck > 500_000, "only {stuck} bytes were stuck");
    assert!(left < stuck / 3, "of {stuck} stuck bytes {left} were left");
}

/// The name of the variable that makes this program only measure, with or without the request.
#[cfg(all(unix, target_env = "gnu"))]
const MEASURE: &str = "SNOUT_MEASURE_MEMORY";

/// How much is left after several threads read folders, with each one's names kept apart.
#[cfg(all(unix, target_env = "gnu"))]
#[test]
fn memory_of_many_threads_goes_back_to_linux() {
    if let Some(is_shared) = std::env::var_os(MEASURE) {
        if is_shared == "1" {
            snout::memory::share_one_heap();
        }
        let start = usage().private;
        for _ in 0..5 {
            together(|i| {
                let names = (0..9000).map(|at| format!("um arquivo qualquer {i} {at}.txt"));
                names.collect::<Vec<_>>().len()
            });
        }
        give_back();
        println!("{} were left", usage().private.saturating_sub(start));
        return;
    }
    let left = |is_shared: &str| -> u64 {
        let me = std::env::current_exe().unwrap();
        let out = std::process::Command::new(me)
            .args(["--nocapture", "memory_of_many_threads"])
            .env(MEASURE, is_shared)
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let line = text
            .lines()
            .find_map(|l| l.strip_suffix(" were left")?.rsplit(' ').next());
        line.unwrap_or_else(|| panic!("{text}")).parse().unwrap()
    };
    let (spread, shared) = (left("0"), left("1"));
    // Without this, a glibc that started collecting everything on its own would make the test pass anything.
    assert!(spread > 1_000_000, "only {spread} bytes were spread out");
    assert!(shared < spread / 3, "of {spread} bytes {shared} were left");
}
