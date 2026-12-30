//! A conta da rolagem: quais linhas aparecem e onde cada uma fica.

use std::ops::Range;

/// As linhas que aparecem com a lista rolada em `top` pontos, contando as cortadas nas pontas.
pub fn visible(top: f64, high: i32, row: i32) -> Range<u32> {
    let row = f64::from(row);
    (top / row) as u32..((top + f64::from(high)) / row).ceil() as u32
}

/// A distância da linha `at` até o topo da lista. A rolagem é arredondada antes, para duas linhas nunca ficarem mais perto uma da outra.
pub fn place(at: u32, top: f64, row: i32) -> i32 {
    (f64::from(at) * f64::from(row) - top.round()) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linhas_ficam_sempre_na_mesma_distancia() {
        for top in [0.0, 0.4, 13.5, 27.6, 15_086_190.37, 29_999_999.9] {
            for row in [28, 42] {
                let seen = visible(top, 486, row);
                assert!(place(seen.start, top, row) <= 0, "{top}");
                assert!(place(seen.end, top, row) >= 485, "{top}");
                for at in seen {
                    assert_eq!(place(at + 1, top, row) - place(at, top, row), row, "{top}");
                }
            }
        }
    }
}
