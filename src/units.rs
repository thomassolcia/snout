//! In which unit the size column writes. What knows how to write each one the user's way is `format.rs`, on Windows, and the window's `line.rs`, on Linux.

use std::sync::atomic::{AtomicU8, Ordering};

/// The status bar, the tooltips and the notices are always automatic, because what matters there is reading at a glance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Units {
    Automatic,
    Bytes,
    Kilo,
    Mega,
}

impl Units {
    pub const ALL: [Self; 4] = [Self::Automatic, Self::Bytes, Self::Kilo, Self::Mega];
}

/// The one in effect now, the same for all the windows of the process.
static LISTED: AtomicU8 = AtomicU8::new(0);

pub fn list_in(units: Units) {
    LISTED.store(units as u8, Ordering::Relaxed);
}

pub fn listed() -> Units {
    Units::ALL[LISTED.load(Ordering::Relaxed) as usize % Units::ALL.len()]
}
