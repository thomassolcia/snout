//! Fica num programa só dele, porque os outros testes mexeriam na conta.
#![cfg(windows)]

use snout::memory::{give_back, usage};
use std::sync::Barrier;

const THREADS: u32 = 16;

/// Como numa busca grande: cada thread vai juntando os achados dela, e no fim vira uma lista só.
fn busy() -> usize {
    // Todas ao mesmo tempo, mesmo com o computador ocupado: uma depois da outra, elas usariam a mesma memória.
    let all = Barrier::new(THREADS as usize);
    let parts: Vec<Vec<u32>> = std::thread::scope(|scope| {
        let work = |start: u32| {
            let all = &all;
            move || {
                all.wait();
                let mut out = Vec::new();
                for item in start..start + 45_000 {
                    out.push(item);
                }
                out
            }
        };
        let threads: Vec<_> = (0..THREADS).map(|i| scope.spawn(work(i))).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    parts.concat().len()
}

#[test]
fn memoria_de_uma_busca_grande_volta_para_o_windows() {
    let start = usage().PrivateUsage;
    (0..5).for_each(|_| _ = busy());
    let stuck = usage().PrivateUsage.saturating_sub(start);
    give_back();
    let left = usage().PrivateUsage.saturating_sub(start);
    // Sem isto, um Windows que passasse a recolher sozinho faria o teste aprovar qualquer coisa.
    assert!(stuck > 500_000, "só {stuck} bytes ficaram presos");
    assert!(left < stuck / 3, "de {stuck} bytes presos sobraram {left}");
}
