//! Como cada pessoa gosta da janela. Cada gosto é um valor só dele nas preferências, e quem deixou tudo como veio não tem nenhum.
//!
//! As janelas abertas ficam todas iguais: no Windows quem muda um gosto avisa as outras, e no Linux cada uma relê os seus quando volta para a frente.

use snout::prefs;
use snout::units::Units;
use std::io;

/// No Windows quem espera a tecla fora da janela também lê este. No Linux o ícone tem um arquivo só dele, com a tecla, e o gosto só empresta a linha do menu.
#[cfg(windows)]
const ICON: &str = snout::hotkey::ICON;
#[cfg(not(windows))]
const ICON: &str = "TrayIcon";

/// Os tamanhos do texto da lista, em centésimos do tamanho que a letra do sistema tem.
pub const SIZES: [u32; 8] = [80, 90, NORMAL, 115, 130, 150, 175, 200];
pub const NORMAL: u32 = 100;
const TEXT: &str = "TextSize";
const UNITS: &str = "SizeUnit";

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
    /// Uma linha sim, outra não, com o fundo um pouco diferente.
    Stripes,
    /// Um clique só já abre.
    OneClick,
    /// Clicar na coluna da pasta abre a pasta, e não o arquivo.
    OpenFolder,
    /// Sem nada escrito, a lista fica vazia em vez de mostrar tudo.
    HideAll,
    /// Fechar para o ícone ou minimizar também limpa o campo.
    Clear,
    MenuBar,
    Foot,
}

impl Taste {
    const ALL: [Self; 11] = [
        Self::Suggest,
        Self::Icon,
        Self::CloseToIcon,
        Self::Folders,
        Self::Stripes,
        Self::OneClick,
        Self::OpenFolder,
        Self::HideAll,
        Self::Clear,
        Self::MenuBar,
        Self::Foot,
    ];

    /// O nome nas preferências, e como ele vem de fábrica.
    fn about(self) -> (&'static str, bool) {
        match self {
            Self::Suggest => ("SuggestSearches", true),
            Self::Icon => (ICON, false),
            Self::CloseToIcon => ("CloseToTray", false),
            Self::Folders => ("FolderPane", false),
            Self::Stripes => ("StripedRows", false),
            Self::OneClick => ("SingleClick", false),
            Self::OpenFolder => ("FolderColumnOpens", false),
            Self::HideAll => ("HideWhenEmpty", false),
            Self::Clear => ("ClearOnClose", false),
            Self::MenuBar => ("MenuBar", true),
            Self::Foot => ("StatusBar", true),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tastes {
    /// O tamanho do texto da lista, sempre um dos que existem.
    pub text: u32,
    /// Como a coluna do tamanho escreve os números.
    pub units: Units,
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
        let units = prefs::number(key, UNITS).unwrap_or(0) as usize;
        Self {
            on: on.fold(0, |all, taste| all | 1 << taste as u32),
            units: *Units::ALL.get(units).unwrap_or(&Units::Automatic),
            // As preferências são da pessoa, e podem ter qualquer número.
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

    pub fn keep_units(key: &str, units: Units) -> io::Result<()> {
        prefs::keep(
            key,
            UNITS,
            (units != Units::Automatic).then_some(units as u32),
        )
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
    fn gostos_vao_e_voltam_das_preferencias() {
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
    fn unidade_vai_e_volta_e_uma_desconhecida_vira_a_automatica() {
        let key = &TestKey::new("gostos-unidade").0;
        for units in Units::ALL {
            Tastes::keep_units(key, units).unwrap();
            assert_eq!(Tastes::load(key).units, units);
        }
        Tastes::keep_units(key, Units::Automatic).unwrap();
        assert_eq!(prefs::number(key, UNITS), None);
        // O que uma versão mais nova possa ter escrito.
        prefs::keep(key, UNITS, Some(9)).unwrap();
        assert_eq!(Tastes::load(key).units, Units::Automatic);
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
