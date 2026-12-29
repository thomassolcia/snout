//! Como cada pessoa gosta da janela. Cada gosto é um valor só dele no registro, e quem deixou tudo como veio não tem nenhum.
//!
//! As janelas abertas ficam todas iguais: quem muda um gosto grava e avisa, e cada uma relê os seus.

use snout::prefs;
use std::io;

/// Os tamanhos do texto da lista, em centésimos do tamanho que a letra do Windows tem.
const SIZES: [u32; 8] = [80, 90, NORMAL, 115, 130, 150, 175, 200];
pub const NORMAL: u32 = 100;
const TEXT: &str = "TextSize";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tastes {
    /// O tamanho do texto da lista, sempre um dos que existem.
    pub text: u32,
}

impl Tastes {
    pub fn load(key: &str) -> Self {
        let text = prefs::number(key, TEXT).unwrap_or(NORMAL);
        Self {
            // O registro é da pessoa, e pode ter qualquer número.
            text: *SIZES
                .iter()
                .min_by_key(|size| size.abs_diff(text))
                .unwrap_or(&NORMAL),
        }
    }

    pub fn keep_text(key: &str, size: u32) -> io::Result<()> {
        prefs::keep(key, TEXT, (size != NORMAL).then_some(size))
    }
}

/// O tamanho vizinho, ou `None` na ponta.
pub fn next_size(size: u32, is_larger: bool) -> Option<u32> {
    if is_larger {
        SIZES.into_iter().find(|s| *s > size)
    } else {
        SIZES.into_iter().rfind(|s| *s < size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    #[test]
    fn tamanhos_andam_um_por_vez_e_param_nas_pontas() {
        assert_eq!(next_size(NORMAL, true), Some(115));
        assert_eq!(next_size(NORMAL, false), Some(90));
        assert_eq!(next_size(200, true), None);
        assert_eq!(next_size(80, false), None);
        assert!(SIZES.is_sorted_by(|a, b| a < b));
    }

    #[test]
    fn gostos_vao_e_voltam_do_registro() {
        let key = &TestKey::new("gostos").0;
        assert_eq!(Tastes::load(key).text, NORMAL);
        Tastes::keep_text(key, 150).unwrap();
        assert_eq!(Tastes::load(key).text, 150);
        // Um número que nenhuma versão grava vira o mais próximo dos que existem.
        prefs::keep(key, TEXT, Some(4_000_000_000)).unwrap();
        assert_eq!(Tastes::load(key).text, 200);
        Tastes::keep_text(key, NORMAL).unwrap();
        assert_eq!(prefs::number(key, TEXT), None);
    }
}
