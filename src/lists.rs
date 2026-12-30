//! Listas de textos, guardadas junto das preferências: o histórico, os favoritos e as pastas fora da busca.

use crate::protocol::{MAX_WITHOUT, MAX_WITHOUT_TEXT};
use crate::shelf;
pub use crate::shelf::{load, save};
use std::io;

/// Onde ficam as pastas que a pessoa não quer ver nas buscas.
pub const EXCLUDED: &str = "Excluded";

/// Elas, na ordem em que foram tiradas da busca. O serviço recusa uma lista maior que o limite, e aí nenhuma busca funcionaria.
pub fn excluded(key: &str) -> io::Result<Vec<String>> {
    let mut folders = load(key, EXCLUDED)?;
    folders.truncate(MAX_WITHOUT);
    while folders.iter().map(String::len).sum::<usize>() > MAX_WITHOUT_TEXT {
        folders.pop();
    }
    Ok(folders)
}

/// O texto numa linha só e sem espaços sobrando nas pontas.
pub fn tidy(text: &str) -> String {
    text.replace(char::is_control, " ").trim().to_owned()
}

/// Um lugar para guardar listas só de um teste, que some com ele. Não fica atrás de `cfg(test)` porque os testes da janela também a usam, e para eles esta é uma biblioteca comum.
pub struct TestKey(pub String);

impl TestKey {
    pub fn new(what: &str) -> Self {
        Self(shelf::spare(&format!(
            "snout-teste-{what}-{}",
            std::process::id()
        )))
    }

    /// Põe em `name` alguma coisa que não é uma lista.
    pub fn spoil(&self, name: &str) {
        shelf::spoil(&self.0, name).unwrap();
    }
}

impl Drop for TestKey {
    fn drop(&mut self) {
        shelf::forget(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lista_guardada_vai_e_volta() {
        let key = TestKey::new("lista");
        assert_eq!(load(&key.0, "A").unwrap(), [""; 0]);
        save(&key.0, "A", &[]).unwrap();
        for list in [
            vec!["um".to_owned()],
            vec!["ação 🎉".to_owned(), "a\tb".to_owned()],
            vec!["x".repeat(1024); 40],
        ] {
            save(&key.0, "A", &list).unwrap();
            assert_eq!(load(&key.0, "A").unwrap(), list);
            assert_eq!(load(&key.0, "B").unwrap(), [""; 0]);
        }
        save(&key.0, "A", &[]).unwrap();
        assert_eq!(load(&key.0, "A").unwrap(), [""; 0]);
    }

    #[test]
    fn o_que_nao_e_lista_da_erro_em_vez_de_parecer_vazio() {
        let key = TestKey::new("estragada");
        key.spoil("A");
        assert!(load(&key.0, "A").is_err());
    }

    #[test]
    fn texto_vira_uma_linha_so() {
        assert_eq!(tidy("  foto\tpraia\r\n"), "foto praia");
        assert_eq!(tidy("a\0b"), "a b");
        assert_eq!(tidy(" \t "), "");
    }
}
