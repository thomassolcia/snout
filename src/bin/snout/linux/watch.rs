//! Escreve na saída de erros quanto tempo passou até a janela aparecer com a lista e entre cada tecla e o desenho dela, quando `SNOUT_MEDE` diz a hora em que o programa foi chamado, em nanossegundos. É de onde saem os números de `docs/linux.md`.

use super::screen::News;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub struct Watch {
    started: Option<u128>,
    is_shown: bool,
    typed: Option<Instant>,
}

impl Default for Watch {
    fn default() -> Self {
        let started = std::env::var("SNOUT_MEDE").ok();
        Self {
            started: started.and_then(|value| value.parse().ok()),
            is_shown: false,
            typed: None,
        }
    }
}

impl Watch {
    pub fn heard(&mut self, news: &News) {
        if self.started.is_some() && matches!(news, News::Key { is_down: true, .. }) {
            self.typed = Some(Instant::now());
        }
    }

    /// Um quadro foi para a tela. `is_full` diz se nele já estava a resposta da última busca.
    pub fn drawn(&mut self, is_full: bool) {
        let Some(started) = self.started.filter(|_| is_full) else {
            return;
        };
        if !std::mem::replace(&mut self.is_shown, true) {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let passed = now.unwrap_or_default().as_nanos().saturating_sub(started);
            eprintln!("abriu {:.1} ms", passed as f64 / 1e6);
        }
        if let Some(typed) = self.typed.take() {
            eprintln!("tecla {:.2} ms", typed.elapsed().as_secs_f64() * 1e3);
        }
    }
}
