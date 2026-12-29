//! O que veio na linha de comando de quem abriu a janela, no jeito que ela entende.

use crate::start::{self, Start};
use snout::command::{Place, Sort, Wish};

pub fn start(wish: Wish) -> Start {
    // A ordem por uma propriedade depende das colunas que a pessoa escolheu, e aqui só valem as de sempre.
    let order = match wish.sort {
        Some((Sort::By(order), is_descending)) => Some((order, is_descending)),
        _ => None,
    };
    Start {
        text: wish.text,
        kind: wish.kind,
        order,
        place: match wish.place {
            Place::Here => start::Place::Here,
            Place::Tab => start::Place::Tab,
            Place::Window => start::Place::Window,
        },
        ..Start::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::command::read;
    use snout::kind::Kind;
    use snout::search::Order;

    #[test]
    fn linha_de_comando_vira_o_pedido_da_janela() {
        let asked = |line: &str| start(read(line).unwrap());
        assert_eq!(
            asked(r#""C:\Program Files\Snout\snout.exe""#),
            Start::default()
        );
        let line = r#"snout -path "C:\Meus dados" -filter imagens -sort size -new-window praia 🎉"#;
        assert_eq!(
            asked(line),
            Start {
                text: r#""C:\Meus dados\" praia 🎉"#.into(),
                kind: Some(Kind::Picture),
                order: Some((Order::Size, true)),
                place: start::Place::Window,
                options: false,
            }
        );
        assert_eq!(asked("snout -new-tab x").place, start::Place::Tab);
        assert_eq!(asked("snout -sort width x").order, None);
    }
}
