//! O que a janela lembra de uma vez para a outra: tamanho, colunas, ordem e o que se liga nos menus.
//!
//! São linhas `Nome=valor` num arquivo da pessoa. O filtro por tipo não entra: abrir o Snout com metade dos arquivos escondida pareceria defeito.

use super::line::{COLUMNS, FIRST_SHOWN, ORDERS, WIDTHS};
use crate::cells::Look;
use snout::design::{
    COLUMN_LEAST, FIRST_SIZE, LEAST_SIZE, MOST_WIDE, NAME_LEAST, PANE, PANE_LEAST,
};
use snout::how::Manners;
use snout::search::Order;
use snout::shelf;

const NAME: &str = "Window";
/// Os tamanhos do texto da lista, em porcentagem do normal, iguais aos do Windows.
const SIZES: [u32; 8] = [80, 90, 100, 115, 130, 150, 175, 200];
pub const NORMAL: u32 = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub size: (i32, i32),
    pub is_wide: bool,
    /// Um bit para cada coluna que aparece.
    pub shown: u32,
    /// Larguras em pixels de uma tela a 100%.
    pub widths: [i32; COLUMNS],
    pub order: Order,
    pub is_descending: bool,
    pub has_filters: bool,
    /// Se as buscas feitas são guardadas.
    pub keeps_history: bool,
    /// O que está ligado no menu Comparar os nomes.
    pub manners: Manners,
    /// O tamanho do texto da lista.
    pub text: u32,
    pub look: Look,
    /// Se o painel de visualização está aberto, e a largura dele numa tela a 100%.
    pub has_pane: bool,
    pub pane: i32,
    /// Se da última vez o sistema estava no tema escuro. A janela já abre com ele, em vez de piscar enquanto pergunta de novo.
    pub is_dark: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            size: FIRST_SIZE,
            is_wide: false,
            shown: FIRST_SHOWN,
            widths: WIDTHS,
            order: Order::Name,
            is_descending: false,
            has_filters: true,
            keeps_history: true,
            manners: Manners::NONE,
            text: NORMAL,
            look: Look::Details,
            has_pane: false,
            pane: PANE,
            is_dark: true,
        }
    }
}

/// O tamanho seguinte, para mais ou para menos, ou `None` no fim do caminho.
pub fn next_size(size: u32, is_larger: bool) -> Option<u32> {
    if is_larger {
        SIZES.into_iter().find(|next| *next > size)
    } else {
        SIZES.into_iter().rev().find(|next| *next < size)
    }
}

impl Settings {
    fn lines(&self) -> Vec<String> {
        let mut out = vec![
            format!("Wide={}", self.size.0),
            format!("High={}", self.size.1),
            format!("Maximized={}", u32::from(self.is_wide)),
            format!("Shown={}", self.shown),
            format!("Order={}", self.order as u32),
            format!("Descending={}", u32::from(self.is_descending)),
            format!("Filters={}", u32::from(self.has_filters)),
            format!("History={}", u32::from(self.keeps_history)),
            format!("Manners={}", self.manners.bits()),
            format!("Text={}", self.text),
            format!("Look={}", self.look as u32),
            format!("Pane={}", u32::from(self.has_pane)),
            format!("PaneWide={}", self.pane),
            format!("Dark={}", u32::from(self.is_dark)),
        ];
        let widths = self.widths.iter().enumerate();
        out.extend(widths.map(|(at, wide)| format!("Column{at}={wide}")));
        out
    }

    /// O arquivo é da pessoa, e pode ter sido mexido ou vir de outra versão. O que não servir fica como de fábrica.
    fn read(lines: &[String]) -> Self {
        let mut out = Self::default();
        for line in lines {
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let Ok(value) = value.parse::<u32>() else {
                continue;
            };
            let number = value.min(MOST_WIDE * 4) as i32;
            match name {
                "Wide" => out.size.0 = number.max(LEAST_SIZE.0),
                "High" => out.size.1 = number.max(LEAST_SIZE.1),
                "Maximized" => out.is_wide = value != 0,
                // Sem o nome a lista não diz nada.
                "Shown" => out.shown = value & ((1 << COLUMNS) - 1) | 1,
                "Order" => {
                    let order = ORDERS.into_iter().chain([Order::Extension]);
                    let found = order.into_iter().find(|order| *order as u32 == value);
                    out.order = found.unwrap_or(out.order);
                }
                "Descending" => out.is_descending = value != 0,
                "Filters" => out.has_filters = value != 0,
                "History" => out.keeps_history = value != 0,
                "Manners" => {
                    let manners = u8::try_from(value).ok().and_then(Manners::new);
                    out.manners = manners.unwrap_or_default();
                }
                "Text" if SIZES.contains(&value) => out.text = value,
                "Look" => {
                    let look = Look::ALL.into_iter().find(|look| *look as u32 == value);
                    out.look = look.unwrap_or_default();
                }
                "Pane" => out.has_pane = value != 0,
                "PaneWide" => out.pane = number.clamp(PANE_LEAST, MOST_WIDE as i32),
                "Dark" => out.is_dark = value != 0,
                _ => {
                    let column = name.strip_prefix("Column").and_then(|n| n.parse().ok());
                    let wide = column.and_then(|at: usize| out.widths.get_mut(at));
                    if let Some(wide) = wide {
                        *wide = number.clamp(NAME_LEAST, MOST_WIDE as i32);
                    }
                }
            }
        }
        out.widths[0] = out.widths[0].max(COLUMN_LEAST);
        out
    }

    pub fn load(key: &str) -> Self {
        Self::read(&shelf::load(key, NAME).unwrap_or_default())
    }

    /// Não conseguir guardar não vale um aviso: a pessoa está fechando a janela, e não perdeu nada dela.
    pub fn save(&self, key: &str) {
        _ = shelf::save(key, NAME, &self.lines());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_que_se_guarda_volta_igual() {
        let mut settings = Settings {
            size: (900, 700),
            is_wide: true,
            shown: 0b1_0000_0111,
            order: Order::Extension,
            is_descending: true,
            has_filters: false,
            keeps_history: false,
            manners: Manners::new(3).unwrap(),
            text: 150,
            look: Look::Large,
            has_pane: true,
            pane: 444,
            is_dark: false,
            ..Settings::default()
        };
        settings.widths[4] = 222;
        assert_eq!(Settings::read(&settings.lines()), settings);
        let first = Settings::default();
        assert_eq!(Settings::read(&first.lines()), first);
    }

    #[test]
    fn arquivo_mexido_nao_estraga_a_janela() {
        let lines = [
            "Wide=1",
            "High=99999999",
            "Shown=0",
            "Order=77",
            "Manners=999",
            "Text=3",
            "Look=9",
            "PaneWide=1",
            "Column0=0",
            "Column4=9999999",
            "Column77=5",
            "Outra=1",
            "sem valor",
            "Wide=muito",
        ];
        let settings = Settings::read(&lines.map(str::to_owned));
        assert_eq!(settings.size.0, LEAST_SIZE.0);
        assert_eq!((settings.shown, settings.order), (1, Order::Name));
        assert_eq!((settings.manners, settings.text), (Manners::NONE, NORMAL));
        assert_eq!((settings.look, settings.pane), (Look::Details, PANE_LEAST));
        assert_eq!(settings.widths[0], COLUMN_LEAST);
        assert_eq!(settings.widths[4], MOST_WIDE as i32);
    }

    #[test]
    fn tamanho_do_texto_vai_ate_as_pontas_e_volta() {
        let mut size = NORMAL;
        while let Some(next) = next_size(size, true) {
            size = next;
        }
        assert_eq!(size, 200);
        while let Some(next) = next_size(size, false) {
            size = next;
        }
        assert_eq!(size, 80);
    }
}
