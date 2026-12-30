//! A pasta que limita a busca, escrita no próprio campo como um caminho completo terminado em barra.
//!
//! Só conta como limite o caminho que está solto. Depois de um `!` ou ao lado de um `|` ele faz parte de alguma coisa que a pessoa montou, e dali não é lido nem trocado.

use std::ops::Range;

/// Os pedaços separados por espaços. O que está entre aspas não se separa.
fn pieces(text: &str) -> Vec<Range<usize>> {
    let (mut all, mut start, mut is_quoted) = (Vec::new(), None, false);
    for (at, c) in text.char_indices() {
        is_quoted ^= c == '"';
        if !is_quoted && c.is_whitespace() {
            all.extend(start.take().map(|start| start..at));
        } else {
            start.get_or_insert(at);
        }
    }
    all.extend(start.map(|start| start..text.len()));
    all
}

/// O caminho, se o pedaço for só o de uma pasta: de um disco ou de um servidor, e com a barra no fim.
fn read(piece: &str) -> Option<String> {
    let path = piece.replace('"', "");
    let is_disk =
        matches!(path.as_bytes(), [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic());
    let is_far = || {
        let names = path.strip_prefix(r"\\").map(|rest| rest.split('\\'));
        names.is_some_and(|names| names.take_while(|name| !name.is_empty()).count() >= 2)
    };
    let is_plain = path.ends_with('\\') && !path.contains(['*', '?', '|', '<', '>']);
    (is_plain && (is_disk || is_far())).then_some(path)
}

fn place(text: &str) -> Option<(Range<usize>, String)> {
    let all = pieces(text);
    (0..all.len()).find_map(|at| {
        let path = read(&text[all[at].clone()])?;
        let near = |at: Option<usize>| at.and_then(|at| all.get(at)).map(|p| &text[p.clone()]);
        let is_choice = near(at.checked_sub(1)).is_some_and(|old| old.ends_with('|'))
            || near(Some(at + 1)).is_some_and(|next| next.starts_with('|'));
        (!is_choice).then(|| (all[at].clone(), path))
    })
}

/// A pasta em que o texto prende a busca.
pub fn folder(text: &str) -> Option<String> {
    place(text).map(|(_, path)| path)
}

/// Se os dois limites são a mesma pasta. O Windows não separa maiúsculas de minúsculas.
pub fn is_same(a: Option<&str>, b: Option<&str>) -> bool {
    a.map(str::to_lowercase) == b.map(str::to_lowercase)
}

/// O texto com a busca presa em `path`, ou solta. O caminho fica no fim, como os outros limites, e com um espaço depois para dar para continuar escrevendo.
pub fn with(text: &str, path: Option<&str>) -> String {
    let mut out = text.to_owned();
    if let Some((old, _)) = place(text) {
        let after = out.split_off(old.end);
        out.truncate(old.start);
        out = match (out.trim_end(), after.trim_start()) {
            (before, "") => before.to_owned(),
            ("", after) => after.to_owned(),
            (before, after) => format!("{before} {after}"),
        };
    }
    let Some(path) = path else {
        if out != text && !out.is_empty() {
            out.push(' ');
        }
        return out;
    };
    // Aspas ainda abertas engoliriam o caminho.
    if out.matches('"').count() % 2 == 1 {
        out.push('"');
    }
    drop_loose_end(&mut out);
    if !out.is_empty() {
        out.push(' ');
    }
    // Entre aspas, um espaço ou um parêntese do nome é só mais uma letra dele.
    let is_simple = path
        .chars()
        .all(|c| c.is_alphanumeric() || r"\:._-".contains(c));
    let quote = if is_simple { "" } else { "\"" };
    format!("{out}{quote}{path}{quote} ")
}

/// Tira do fim o `|` e o `!` que não têm nada depois, porque passariam a valer para o caminho.
fn drop_loose_end(text: &mut String) {
    loop {
        let len = text
            .trim_end_matches(|c: char| c == '|' || c.is_whitespace())
            .len();
        text.truncate(len);
        let start = text.rfind([' ', '|']).map_or(0, |at| at + 1);
        if start == text.len() || text[start..].contains(|c| c != '!') {
            return;
        }
        text.truncate(start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::terms;

    #[test]
    fn so_um_caminho_completo_de_pasta_prende_a_busca() {
        let all = [
            (r"C:\", r"C:\"),
            (r"c:\fotos\", r"c:\fotos\"),
            (r"praia C:\fotos\ .jpg", r"C:\fotos\"),
            (r#"praia "C:\Meus arquivos\" .jpg"#, r"C:\Meus arquivos\"),
            (r#"C:\"Meus arquivos"\"#, r"C:\Meus arquivos\"),
            (r"\\nas\fotos\", r"\\nas\fotos\"),
            (r"\\nas\fotos\2024\", r"\\nas\fotos\2024\"),
        ];
        for (text, path) in all {
            assert_eq!(folder(text).as_deref(), Some(path), "{text}");
        }
        let none = [
            "",
            "praia",
            r"C:\fotos",
            r"fotos\",
            r"\fotos\",
            r"\\nas\",
            r"C:\*\",
            r"!C:\fotos\",
            r"C:\fotos\ | D:\fotos\",
            r"C:\fotos\| praia",
            r"<C:\fotos\ | praia>",
            r#""praia C:\fotos\ "#,
        ];
        for text in none {
            assert_eq!(folder(text), None, "{text}");
        }
    }

    #[test]
    fn pasta_nova_entra_no_lugar_da_antiga_e_o_resto_fica() {
        let docs = Some(r"C:\Docs\");
        assert_eq!(with("", docs), r"C:\Docs\ ");
        assert_eq!(with("praia .jpg", docs), r"praia .jpg C:\Docs\ ");
        assert_eq!(with(r"D:\a\ praia ", docs), r"praia C:\Docs\ ");
        assert_eq!(with(r"um D:\a\ dois", docs), r"um dois C:\Docs\ ");
        let spaced = Some(r"C:\Meus arquivos\");
        assert_eq!(with("a", spaced), r#"a "C:\Meus arquivos\" "#);
        let old = r#"a "C:\Meus arquivos\" b"#;
        assert_eq!(with(old, docs), r"a b C:\Docs\ ");
        assert_eq!(with(old, None), "a b ");
        assert_eq!(with(r"C:\Docs\ ", None), "");
        assert_eq!(with("praia ", None), "praia ");
        // Um parêntese fora das aspas poderia ser lido como outra coisa.
        assert_eq!(with("", Some(r"C:\a(1)\")), r#""C:\a(1)\" "#);
    }

    #[test]
    fn o_que_ficou_pela_metade_nao_se_junta_com_a_pasta() {
        let docs = Some(r"C:\Docs\");
        assert_eq!(with(r#""foto praia"#, docs), r#""foto praia" C:\Docs\ "#);
        assert_eq!(with("foto |", docs), r"foto C:\Docs\ ");
        assert_eq!(with("foto | !", docs), r"foto C:\Docs\ ");
        assert_eq!(with("!", docs), r"C:\Docs\ ");
        assert_eq!(with("foto!", docs), r"foto! C:\Docs\ ");
        assert_eq!(with("férias|", docs), r"férias C:\Docs\ ");
    }

    /// O que se escreve precisa ser lido de volta aqui e pela busca, com qualquer nome que o Windows aceite.
    #[test]
    fn o_que_se_escreve_e_o_que_a_busca_entende() {
        let names = [
            "a", "a b", "ação", "a (x86)", "!a", "a;b", "a&b", "a'b", "a,b", "x=1", "#1 [a]",
        ];
        for name in names {
            for root in [r"C:\", r"\\nas\fotos\"] {
                let path = format!(r"{root}{name}\");
                let text = with("praia", Some(&path));
                assert_eq!(folder(&text).as_ref(), Some(&path), "{text}");
                let all = terms::split(&text);
                assert_eq!(all.len(), 2, "{text}");
                assert_eq!(all[1].what, None, "{text}");
                assert!(!all[1].is_not && !all[1].is_or, "{text}");
            }
        }
    }

    #[test]
    fn mesma_pasta_com_outras_maiusculas() {
        assert!(is_same(Some(r"C:\Fotos\"), Some(r"c:\fotos\")));
        assert!(is_same(None, None));
        assert!(!is_same(Some(r"C:\"), None));
    }
}
