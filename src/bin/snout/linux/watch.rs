//! Writes to standard error how long it took for the window to show up with the list, and between each key and its drawing, when `SNOUT_TIMING` says the time the program was launched, in nanoseconds. That is where the numbers in `docs/measurements.md` come from.

use super::screen::News;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub struct Watch {
    started: Option<u128>,
    is_shown: bool,
    typed: Option<Instant>,
}

impl Default for Watch {
    fn default() -> Self {
        let started = std::env::var("SNOUT_TIMING").ok();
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

    /// A frame went to the screen. `is_full` says whether the answer to the last search was already in it.
    pub fn drawn(&mut self, is_full: bool) {
        let Some(started) = self.started.filter(|_| is_full) else {
            return;
        };
        if !std::mem::replace(&mut self.is_shown, true) {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let passed = now.unwrap_or_default().as_nanos().saturating_sub(started);
            eprintln!("opened {:.1} ms", passed as f64 / 1e6);
        }
        if let Some(typed) = self.typed.take() {
            eprintln!("key {:.2} ms", typed.elapsed().as_secs_f64() * 1e3);
        }
    }
}
