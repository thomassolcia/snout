//! Em que unidade a coluna do tamanho escreve. Quem sabe escrever cada uma no jeito da pessoa é o `format.rs`, no Windows, e o `line.rs` da janela, no Linux.

use std::sync::atomic::{AtomicU8, Ordering};

/// O rodapé, as dicas e os avisos ficam sempre na automática, porque ali o que importa é ler de relance.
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

/// A que vale agora, a mesma para todas as janelas do processo.
static LISTED: AtomicU8 = AtomicU8::new(0);

pub fn list_in(units: Units) {
    LISTED.store(units as u8, Ordering::Relaxed);
}

pub fn listed() -> Units {
    Units::ALL[LISTED.load(Ordering::Relaxed) as usize % Units::ALL.len()]
}
