//! As contas da grade de miniaturas, iguais no Windows e no Linux.

use snout::design::{SMALL, TIGHT};
#[cfg(windows)]
use std::ops::Range;

/// Folga em volta do que há na célula, e entre uma célula e outra.
pub const INSIDE: i32 = SMALL;
pub const BETWEEN: i32 = TIGHT;

/// Como a lista mostra os itens.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Look {
    #[default]
    Details,
    Medium,
    Large,
    Huge,
}

/// O lado da miniatura e o do ícone de quem não tem uma, em pixels deste monitor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sides {
    pub picture: i32,
    pub icon: i32,
}

impl Look {
    pub const ALL: [Self; 4] = [Self::Details, Self::Medium, Self::Large, Self::Huge];

    pub fn is_grid(self) -> bool {
        self != Self::Details
    }

    /// O lado da miniatura e o do ícone, a 100%.
    pub fn sides(self) -> Sides {
        let (picture, icon) = match self {
            Self::Details | Self::Medium => (96, 64),
            Self::Large => (160, 96),
            Self::Huge => (256, 128),
        };
        Sides { picture, icon }
    }

    /// O tamanho vizinho, para a roda do mouse.
    pub fn next(self, is_larger: bool) -> Self {
        let at = self as usize;
        let to = if is_larger {
            at + 1
        } else {
            at.saturating_sub(1)
        };
        Self::ALL[to.min(Self::ALL.len() - 1)]
    }
}

/// As medidas da grade, em pixels deste monitor.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cells {
    pub columns: u32,
    /// De um item ao seguinte, na linha e na coluna.
    pub wide: i32,
    pub tall: i32,
    /// A altura do que se vê de um item. O resto até `tall` é intervalo.
    pub body: i32,
    pub picture: i32,
    pub line: i32,
}

impl Cells {
    /// `room` é a largura da lista, e `line` a altura de uma linha de texto. As colunas dividem entre si o que sobra dos lados.
    pub fn new(sides: Sides, room: i32, line: i32, scale: impl Fn(i32) -> i32) -> Self {
        let least = sides.picture + scale(INSIDE + BETWEEN) * 2;
        let columns = (room / least).max(1);
        let body = sides.picture + scale(INSIDE) * 3 + line * 2;
        Self {
            columns: columns as u32,
            wide: (room / columns).max(least),
            tall: body + scale(BETWEEN) * 2,
            body,
            picture: sides.picture,
            line,
        }
    }

    /// Os itens que aparecem com a lista rolada até `top`. No Linux a rolagem passa do que cabe num `i32`, e quem faz esta conta e a de baixo é o `linux/roll.rs`.
    #[cfg(windows)]
    pub fn visible(&self, top: i32, tall: i32, total: u32) -> Range<u32> {
        let row = |y: i32| (y.max(0) / self.tall) as u32;
        let end = (row(top + tall.max(1) - 1) + 1).saturating_mul(self.columns);
        row(top).saturating_mul(self.columns).min(total)..end.min(total)
    }

    /// Quantos itens passam em uma página, sem perder a fileira de vista.
    #[cfg(windows)]
    pub fn page(&self, tall: i32) -> u32 {
        (tall / self.tall).max(1) as u32 * self.columns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colunas_dividem_a_largura_e_nunca_somem() {
        let sides = Look::Medium.sides();
        for room in [0, 50, 120, 383, 1084, 2543] {
            let cells = Cells::new(sides, room, 15, |n| n);
            assert!(cells.columns >= 1);
            let used = cells.columns as i32 * cells.wide;
            assert!(used <= room.max(cells.wide), "{room}: {used}");
            // O controle do Windows refaz esta divisão, e tem de chegar ao mesmo número de colunas.
            assert_eq!((room / cells.wide).max(1), cells.columns as i32, "{room}");
        }
    }

    #[test]
    fn roda_do_mouse_para_nas_pontas() {
        assert_eq!(Look::Details.next(false), Look::Details);
        assert_eq!(Look::Details.next(true), Look::Medium);
        assert_eq!(Look::Large.next(true), Look::Huge);
        assert_eq!(Look::Huge.next(true), Look::Huge);
        assert_eq!(Look::Medium.next(false), Look::Details);
    }
}
