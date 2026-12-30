//! Fica num programa só dele, porque os outros testes mexeriam na conta.

use snout::memory::{give_back, usage};
use std::sync::Barrier;

const THREADS: u32 = 16;

/// Todas as threads ao mesmo tempo, mesmo com o computador ocupado: uma depois da outra, elas usariam a mesma memória.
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
fn memoria_de_uma_busca_grande_volta_para_o_windows() {
    // Como numa busca grande: cada thread vai juntando os achados dela, e no fim vira uma lista só.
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
    // Sem isto, um Windows que passasse a recolher sozinho faria o teste aprovar qualquer coisa.
    assert!(stuck > 500_000, "só {stuck} bytes ficaram presos");
    assert!(left < stuck / 3, "de {stuck} bytes presos sobraram {left}");
}

/// O nome da variável que faz este programa só medir, com ou sem o pedido.
#[cfg(all(unix, target_env = "gnu"))]
const MEASURE: &str = "SNOUT_MEDE_A_MEMORIA";

/// Quanto sobra depois de várias threads lerem pastas, com os nomes de cada uma guardados à parte.
#[cfg(all(unix, target_env = "gnu"))]
#[test]
fn memoria_de_muitas_threads_volta_para_o_linux() {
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
        println!("sobraram {}", usage().private.saturating_sub(start));
        return;
    }
    let left = |is_shared: &str| -> u64 {
        let me = std::env::current_exe().unwrap();
        let out = std::process::Command::new(me)
            .args(["--nocapture", "memoria_de_muitas_threads"])
            .env(MEASURE, is_shared)
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let line = text.lines().find_map(|l| l.split("sobraram ").nth(1));
        line.unwrap_or_else(|| panic!("{text}")).parse().unwrap()
    };
    let (spread, shared) = (left("0"), left("1"));
    // Sem isto, uma glibc que passasse a recolher tudo sozinha faria o teste aprovar qualquer coisa.
    assert!(spread > 1_000_000, "só {spread} bytes ficaram espalhados");
    assert!(shared < spread / 3, "de {spread} bytes sobraram {shared}");
}
