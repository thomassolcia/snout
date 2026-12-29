//! Como cada pessoa gosta da janela. Cada gosto é um valor só dele no registro, e quem deixou tudo como veio não tem nenhum.
//!
//! As janelas abertas ficam todas iguais: quem muda um gosto grava e avisa, e cada uma relê os seus.

use snout::{hotkey, prefs};
use std::io;

/// Os tamanhos do texto da lista, em centésimos do tamanho que a letra do Windows tem.
const SIZES: [u32; 8] = [80, 90, NORMAL, 115, 130, 150, 175, 200];
pub const NORMAL: u32 = 100;
const TEXT: &str = "TextSize";

/// O que se liga e desliga.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Taste {
    /// Mostrar as buscas do histórico que começam com o que está sendo digitado.
    Suggest,
    /// O ícone perto do relógio.
    Icon,
    /// Fechar só esconde a última janela, que volta pelo ícone como estava.
    CloseToIcon,
    /// A árvore de pastas ao lado da lista.
    Folders,
}

impl Taste {
    const ALL: [Self; 4] = [Self::Suggest, Self::Icon, Self::CloseToIcon, Self::Folders];

    /// O nome no registro, e como ele vem de fábrica.
    fn about(self) -> (&'static str, bool) {
        match self {
            Self::Suggest => ("SuggestSearches", true),
            Self::Icon => (hotkey::ICON, false),
            Self::CloseToIcon => ("CloseToTray", false),
            Self::Folders => ("FolderPane", false),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tastes {
    /// O tamanho do texto da lista, sempre um dos que existem.
    pub text: u32,
    /// Um bit para cada `Taste`.
    on: u32,
}

impl Tastes {
    pub fn load(key: &str) -> Self {
        let text = prefs::number(key, TEXT).unwrap_or(NORMAL);
        let on = Taste::ALL.into_iter().filter(|taste| {
            let (name, factory) = taste.about();
            prefs::number(key, name).map_or(factory, |value| value != 0)
        });
        Self {
            on: on.fold(0, |all, taste| all | 1 << taste as u32),
            // O registro é da pessoa, e pode ter qualquer número.
            text: *SIZES
                .iter()
                .min_by_key(|size| size.abs_diff(text))
                .unwrap_or(&NORMAL),
        }
    }

    pub fn has(self, taste: Taste) -> bool {
        self.on >> taste as u32 & 1 == 1
    }

    pub fn keep(key: &str, taste: Taste, is_on: bool) -> io::Result<()> {
        let (name, factory) = taste.about();
        prefs::keep(key, name, (is_on != factory).then_some(is_on as u32))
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

    #[test]
    fn cada_gosto_liga_e_desliga_sozinho_e_o_de_fabrica_nao_fica_guardado() {
        let key = &TestKey::new("gostos-ligados").0;
        for taste in Taste::ALL {
            let factory = Tastes::load(key);
            let (name, is_on) = taste.about();
            assert_eq!(factory.has(taste), is_on);
            Tastes::keep(key, taste, !is_on).unwrap();
            let now = Tastes::load(key);
            for other in Taste::ALL {
                assert_eq!(now.has(other) != factory.has(other), other == taste);
            }
            Tastes::keep(key, taste, is_on).unwrap();
            assert_eq!(prefs::number(key, name), None);
        }
        let names: std::collections::HashSet<_> = Taste::ALL.map(|t| t.about().0).into();
        assert_eq!(names.len(), Taste::ALL.len());
    }
}
