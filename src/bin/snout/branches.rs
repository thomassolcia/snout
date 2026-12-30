//! O que a árvore de pastas tem de igual no Windows e no Linux. Como cada um lê um nível está em `window/branches.rs` e em `linux/branches.rs`.

use crate::reader::fit;

/// Quantas pastas cabem num nível. O resto vira uma linha que diz quantas são, porque ninguém acha nada rolando milhares delas.
pub const MOST: usize = 5000;
/// Até quantas pastas por nível se abre uma a uma para saber se há outras dentro, e quantas entradas se olha em cada. Passou disso, supõe-se que há.
pub const PEEKS: usize = 300;
pub const GLANCE: usize = 2000;

/// Uma pasta de um nível da árvore.
#[derive(Clone, Debug, PartialEq)]
pub struct Branch {
    pub name: String,
    /// Se há outras pastas dentro dela.
    pub opens: bool,
}

/// Quanto rolar para uma linha que vai de `start` a `end` caber em `room`. Sem lugar para ela inteira, vale o começo.
pub fn aside(start: i32, end: i32, room: i32) -> i32 {
    if start < 0 {
        start
    } else {
        (end - room).clamp(0, start)
    }
}

/// Quanto ocupam a árvore e o painel do arquivo, cada um de um lado da lista. Numa janela estreita demais para os três quem some é a árvore, porque a pasta escolhida continua escrita no campo.
pub fn share(
    room: i32,
    tree: Option<i32>,
    pane: Option<i32>,
    [tree_least, pane_least, list]: [i32; 3],
) -> [i32; 2] {
    let beside = if pane.is_some() { pane_least } else { 0 };
    let tree = tree.filter(|_| room >= tree_least + beside + list);
    let aside = if tree.is_some() { tree_least } else { 0 };
    let pane = pane.map_or(0, |wanted| fit(wanted, room - aside, pane_least, list));
    let tree = tree.map_or(0, |wanted| fit(wanted, room - pane, tree_least, list));
    [tree, pane]
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::design::*;

    const LEASTS: [i32; 3] = [TREE_LEAST, PANE_LEAST, LIST_LEAST];

    #[test]
    fn os_tres_dividem_a_janela_e_a_arvore_e_a_primeira_a_sair() {
        let sides = |room, tree, pane| share(room, tree, pane, LEASTS);
        assert_eq!(sides(1100, None, None), [0, 0]);
        assert_eq!(sides(1100, Some(240), None), [240, 0]);
        assert_eq!(sides(1100, Some(240), Some(320)), [240, 320]);
        assert_eq!(sides(1100, None, Some(900)), [0, 780]);
        // Quem foi puxado demais cede, e a lista fica com o mínimo dela.
        assert_eq!(sides(1100, Some(900), None), [780, 0]);
        assert_eq!(sides(1100, Some(900), Some(320)), [460, 320]);
        assert_eq!(sides(1100, Some(240), Some(900)), [160, 620]);
        // Na menor janela a árvore cabe com a lista, mas não com os dois.
        let least = LEAST_SIZE.0;
        assert_eq!(sides(least, Some(240), None), [240, 0]);
        assert_eq!(sides(least, Some(240), Some(200)), [0, 200]);
        for room in least..2000 {
            for (tree, pane) in [(Some(240), None), (Some(700), Some(320)), (None, Some(500))] {
                let [left, right] = sides(room, tree, pane);
                assert!(
                    room - left - right >= LIST_LEAST,
                    "{room}: {left} e {right}"
                );
                assert!(left == 0 || left >= TREE_LEAST);
                assert!(right == 0 || right >= PANE_LEAST);
            }
        }
        const { assert!(TREE_WIDE >= TREE_LEAST && MOST_WIDE as i32 > TREE_WIDE) };
    }

    #[test]
    fn linha_funda_rola_para_o_lado_ate_o_nome_aparecer() {
        assert_eq!(aside(10, 100, 200), 0);
        assert_eq!(aside(150, 260, 200), 60);
        // O nome não cabe inteiro, e o começo dele é que interessa.
        assert_eq!(aside(150, 900, 200), 150);
        // De volta a uma linha rasa, que ficou para trás à esquerda.
        assert_eq!(aside(-90, 40, 200), -90);
        assert_eq!(aside(-90, 900, 200), -90);
    }
}
