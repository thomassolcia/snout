//! As colunas que a pessoa escolheu em "Mais colunas", guardadas no registro.
//!
//! Ficam numa lista à parte das preferências da janela, que têm um tamanho fixo e são lidas também por versões que não conhecem estas.

use crate::lists::{self, tidy};
use snout::property::{self, LONGEST};
use snout::text::text;
use std::io;

const NAME: &str = "MoreColumns";
/// Com mais do que isto a lista não caberia em tela nenhuma.
pub const MOST: usize = 16;
/// Larguras em pixels de uma tela a 100%.
pub const WIDE: i32 = 130;
const LEAST: i32 = 40;
const LARGEST: i32 = 4000;

#[derive(Clone, Debug, PartialEq)]
pub struct Extra {
    /// O nome da propriedade no Windows, ou um dos nossos.
    pub field: String,
    /// O título que o Windows deu a ela. Perguntar de novo a cada abertura traria o sistema de propriedades para dentro da janela.
    label: String,
    pub width: i32,
}

impl Extra {
    pub fn new(field: &str, label: &str) -> Self {
        Self {
            field: field.to_owned(),
            label: tidy(label),
            width: WIDE,
        }
    }

    pub fn title(&self) -> &str {
        property::own_name(text(), &self.field).unwrap_or(&self.label)
    }
}

/// A coluna que ordena a lista, e se é da maior para a menor.
pub type Order = Option<(String, bool)>;

pub fn load(key: &str) -> io::Result<(Vec<Extra>, Order)> {
    let mut out = Vec::new();
    let mut order = None;
    for line in lists::load(key, NAME)? {
        let mut parts = line.split('\t');
        let (Some(field), Some(width), Some(label)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let is_known = out.iter().any(|extra: &Extra| extra.field == field);
        if field.is_empty() || field.len() > LONGEST || is_known || out.len() == MOST {
            continue;
        }
        match parts.next() {
            Some("+") => order = Some((field.to_owned(), false)),
            Some("-") => order = Some((field.to_owned(), true)),
            _ => {}
        }
        out.push(Extra {
            width: width.parse().unwrap_or(WIDE).clamp(LEAST, LARGEST),
            ..Extra::new(field, label)
        });
    }
    Ok((out, order))
}

pub fn save(key: &str, extras: &[Extra], order: &Order) -> io::Result<()> {
    let line = |extra: &Extra| {
        let sign = match order {
            Some((field, false)) if *field == extra.field => "\t+",
            Some((field, true)) if *field == extra.field => "\t-",
            _ => "",
        };
        format!("{}\t{}\t{}{sign}", extra.field, extra.width, extra.label)
    };
    lists::save(key, NAME, &extras.iter().map(line).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    #[test]
    fn colunas_vao_e_voltam_pelo_registro() {
        let key = TestKey::new("colunas");
        assert_eq!(load(&key.0).unwrap(), (vec![], None));
        let mut extras = vec![
            Extra::new("System.Music.Artist", "Artistas\tparticipantes"),
            Extra::new(property::MD5, "x"),
        ];
        extras[1].width = 260;
        assert_eq!(extras[0].title(), "Artistas participantes");
        assert_eq!(extras[1].title(), "MD5");
        for order in [None, Some(false), Some(true)] {
            let order = order.map(|is_descending| (property::MD5.to_owned(), is_descending));
            save(&key.0, &extras, &order).unwrap();
            assert_eq!(load(&key.0).unwrap(), (extras.clone(), order));
        }
        save(&key.0, &[], &None).unwrap();
        assert_eq!(load(&key.0).unwrap(), (vec![], None));
    }

    #[test]
    fn linha_estragada_nao_leva_as_outras() {
        let key = TestKey::new("colunas-estragadas");
        let lines = [
            "System.Title\tlarga\tTítulo",
            "sem largura",
            "\t100\tVazia",
            "System.Title\t100\tDe novo",
            "System.Author\t9\tAutores\t-",
        ];
        lists::save(&key.0, NAME, &lines.map(str::to_owned)).unwrap();
        let (extras, order) = load(&key.0).unwrap();
        let read: Vec<_> = extras.iter().map(|e| (e.title(), e.width)).collect();
        assert_eq!(read, [("Título", WIDE), ("Autores", LEAST)]);
        assert_eq!(order, Some(("System.Author".to_owned(), true)));
        let many: Vec<String> = (0..50).map(|n| format!("A{n}\t100\ta")).collect();
        lists::save(&key.0, NAME, &many).unwrap();
        assert_eq!(load(&key.0).unwrap().0.len(), MOST);
    }
}
