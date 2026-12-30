//! A pasta que limita a busca, escrita no próprio campo como um caminho completo terminado em barra.
//!
//! Só conta como limite o caminho que está solto. Dentro de um grupo, depois de um `!`, de uma palavra com `:` ou ao lado de um `|` ele faz parte de alguma coisa que a pessoa montou, e dali não é lido nem trocado. Quem separa o texto é a leitura da própria busca, para as duas nunca discordarem.

use snout::how::{How, Manner, Manners};
use snout::phrase::{self, Piece};
use snout::slash::{IS_UNIX, SLASH};
use snout::terms;
use std::ops::Range;

/// Se é só o caminho de uma pasta: de um disco ou de um servidor, e com a barra no fim. No Linux ele começa na raiz, e um `*` ou um `?` podem ser do nome dela.
fn is_folder(path: &str) -> bool {
    if IS_UNIX {
        return path.starts_with(SLASH) && path.ends_with(SLASH);
    }
    let is_disk =
        matches!(path.as_bytes(), [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic());
    let is_far = || {
        let names = path.strip_prefix(r"\\").map(|rest| rest.split('\\'));
        names.is_some_and(|names| names.take_while(|name| !name.is_empty()).count() >= 2)
    };
    let is_plain = path.ends_with('\\') && !path.contains(['*', '?', '|', '<', '>']);
    is_plain && (is_disk || is_far())
}

fn place(text: &str) -> Option<(Range<usize>, String)> {
    let pieces = phrase::read(text);
    let mut depth = 0;
    pieces.iter().enumerate().find_map(|(at, piece)| {
        let term = match piece {
            Piece::Open(_) => {
                depth += 1;
                return None;
            }
            Piece::Close(_) => {
                depth -= 1;
                return None;
            }
            Piece::Term(term) => term,
        };
        let is_choice = term.is_or || pieces.get(at + 1).is_some_and(Piece::is_or);
        let is_bare = term.what.is_none() && term.how == How::default();
        let is_loose = depth == 0 && is_bare && !is_choice && !term.is_not;
        (is_loose && is_folder(&term.text)).then(|| (piece.place().clone(), term.text.clone()))
    })
}

/// A pasta em que o texto prende a busca.
pub fn folder(text: &str) -> Option<String> {
    place(text).map(|(_, path)| path)
}

/// Se os dois limites são a mesma pasta. O Windows não separa maiúsculas de minúsculas, e o Linux separa.
pub fn is_same(a: Option<&str>, b: Option<&str>) -> bool {
    a == b || !IS_UNIX && a.map(str::to_lowercase) == b.map(str::to_lowercase)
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
    // Entre aspas, um espaço ou um parêntese do nome é só mais uma letra dele.
    let signs = if IS_UNIX { "/._-" } else { r"\:._-" };
    let is_simple = path
        .chars()
        .all(|c| c.is_alphanumeric() || signs.contains(c));
    let quote = if is_simple { "" } else { "\"" };
    terms::added(&out, &format!("{quote}{path}{quote}")) + " "
}

/// O mesmo, com o que está ligado para a busca inteira. Se forem as expressões, o campo todo é uma só, e o caminho seria um pedaço dela. Então ela passa a estar escrita no texto, e o que estava ligado sai.
pub fn held(text: &str, manners: Manners, path: Option<&str>) -> (String, Manners) {
    match path {
        Some(_) if manners.has(Manner::Regex) => {
            (with(&manners.spelled(text), path), Manners::NONE)
        }
        None if manners.has(Manner::Regex) => (text.to_owned(), manners),
        _ => (with(text, path), manners),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Os testes escrevem os caminhos como no Windows. No Linux o disco e o servidor viram pastas da raiz.
    fn way(text: &str) -> String {
        if !IS_UNIX {
            return text.to_owned();
        }
        let mut out = text.replace(r"\\nas", "/nas");
        for disk in ["C", "c", "D", "E"] {
            out = out.replace(&format!(r"{disk}:\"), &format!("/{disk}/"));
        }
        out.replace('\\', "/")
    }

    fn with(text: &str, path: Option<&str>) -> String {
        super::with(&way(text), path.map(way).as_deref())
    }

    fn held(text: &str, manners: Manners, path: Option<&str>) -> (String, Manners) {
        super::held(&way(text), manners, path.map(way).as_deref())
    }

    fn folder(text: &str) -> Option<String> {
        super::folder(&way(text))
    }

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
            (r"<praia|video> C:\fotos\", r"C:\fotos\"),
            (r"C:\fotos\ (praia|video) !.jpg", r"C:\fotos\"),
            (r"<praia D:\a\ >|video C:\fotos\", r"C:\fotos\"),
            (r"regex:^img C:\fotos\ tamanho:> 1 mb", r"C:\fotos\"),
        ];
        for (text, path) in all {
            assert_eq!(folder(text), Some(way(path)), "{text}");
        }
        let none = [
            "",
            "praia",
            r"C:\fotos",
            r"fotos\",
            r"!C:\fotos\",
            r"C:\fotos\ | D:\fotos\",
            r"C:\fotos\| praia",
            r"<C:\fotos\ | praia>",
            r#""praia C:\fotos\ "#,
            r"<praia C:\fotos\ >",
            r"<praia C:\fotos\ >|video",
            r"!<C:\fotos\ >",
            r"(praia C:\fotos\ )|video",
            r"foto|<praia> C:\fotos\ |video",
            r"dentro: C:\fotos\",
            r"maiusculas:C:\fotos\",
            r"regex:C:\fotos\",
            r"contém: C:\fotos\",
        ];
        for text in none {
            assert_eq!(folder(text), None, "{text}");
        }
        // No Linux não há servidor, tudo começa na barra e um nome pode ter um `*`.
        for text in [r"\fotos\", r"\\nas\", r"C:\*\"] {
            assert_eq!(folder(text).is_some(), IS_UNIX, "{text}");
        }
    }

    #[test]
    fn pasta_nova_entra_no_lugar_da_antiga_e_o_resto_fica() {
        let docs = Some(r"C:\Docs\");
        assert_eq!(with("", docs), way(r"C:\Docs\ "));
        assert_eq!(with("praia .jpg", docs), way(r"praia .jpg C:\Docs\ "));
        assert_eq!(with(r"D:\a\ praia ", docs), way(r"praia C:\Docs\ "));
        assert_eq!(with(r"um D:\a\ dois", docs), way(r"um dois C:\Docs\ "));
        let spaced = Some(r"C:\Meus arquivos\");
        assert_eq!(with("a", spaced), way(r#"a "C:\Meus arquivos\" "#));
        let old = r#"a "C:\Meus arquivos\" b"#;
        assert_eq!(with(old, docs), way(r"a b C:\Docs\ "));
        assert_eq!(with(old, None), way("a b "));
        assert_eq!(with(r"C:\Docs\ ", None), way(""));
        assert_eq!(with("praia ", None), way("praia "));
        // Um parêntese fora das aspas poderia ser lido como outra coisa.
        assert_eq!(with("", Some(r"C:\a(1)\")), way(r#""C:\a(1)\" "#));
    }

    #[test]
    fn o_que_ficou_pela_metade_nao_se_junta_com_a_pasta() {
        let docs = Some(r"C:\Docs\");
        assert_eq!(
            with(r#""foto praia"#, docs),
            way(r#""foto praia" C:\Docs\ "#)
        );
        assert_eq!(with("foto |", docs), way(r"foto C:\Docs\ "));
        assert_eq!(with("foto | !", docs), way(r"foto C:\Docs\ "));
        assert_eq!(with("!", docs), way(r"C:\Docs\ "));
        assert_eq!(with("foto!", docs), way(r"foto! C:\Docs\ "));
        assert_eq!(with("férias|", docs), way(r"férias C:\Docs\ "));
        assert_eq!(with("<foto|praia", docs), way(r"<foto|praia> C:\Docs\ "));
        assert_eq!(with("(foto|mar", docs), way(r"(foto|mar) C:\Docs\ "));
        // Estes tomariam o caminho para si, então ele vai na frente.
        assert_eq!(with("tamanho:", docs), way(r"C:\Docs\ tamanho: "));
        assert_eq!(with("foto contém:", docs), way(r"C:\Docs\ foto contém: "));
    }

    /// O resto do texto continua dizendo o mesmo, seja o que for, e a pasta é lida de volta e sai sem levar nada junto.
    #[test]
    fn pasta_entra_e_sai_do_meio_de_qualquer_busca() {
        let all = [
            "praia",
            "foto|video",
            "foto | video praia",
            "!foto",
            "<foto praia>|video",
            "(foto praia) | video !.jpg",
            r#""nota fiscal" ext:pdf"#,
            r#"regex:"^img \d+" mar"#,
            r"regex:^(a|b)\d+$",
            "tamanho:> 1 gb",
            "contém:<*.rs !teste>",
            r"dentro:c:\fotos",
            "maiusculas:<Foto|Praia>",
            "foto (1).jpg",
        ];
        let read = |text: &str| -> Vec<String> {
            let pieces = phrase::read(text);
            let show = |piece: &Piece| match piece {
                Piece::Term(t) => format!(
                    "{} {:?} {:?} {} {}",
                    t.text, t.what, t.how, t.is_not, t.is_or
                ),
                Piece::Open(open) => format!("{} {} {:?}", open.is_not, open.is_or, open.kin),
                Piece::Close(_) => ">".to_owned(),
            };
            pieces.iter().map(show).collect()
        };
        for text in all {
            for path in [r"C:\Docs\", r"D:\a (b)\!c d\"] {
                let long = with(text, Some(path));
                assert_eq!(folder(&long), Some(way(path)), "{long}");
                let (now, old) = (read(&long), read(&way(text)));
                assert_eq!(now.len(), old.len() + 1, "{long}");
                assert_eq!(now[..old.len()], old, "{long}");
                assert_eq!(with(&long, None).trim_end(), way(text), "{long}");
                assert_eq!(
                    with(&long, Some(r"E:\")),
                    with(text, Some(r"E:\")),
                    "{long}"
                );
            }
        }
    }

    /// O que se escreve precisa ser lido de volta aqui e pela busca, com qualquer nome que o Windows aceite.
    #[test]
    fn o_que_se_escreve_e_o_que_a_busca_entende() {
        let names = [
            "a", "a b", "ação", "a (x86)", "!a", "a;b", "a&b", "a'b", "a,b", "x=1", "#1 [a]",
        ];
        let only_here = ["quem?", "a*", "a|b", "<a>", "a:b", "ext:x"];
        let more = only_here.iter().filter(|_| IS_UNIX);
        for name in names.iter().chain(more) {
            for root in [r"C:\", r"\\nas\fotos\"] {
                let path = way(&format!(r"{root}{name}\"));
                let text = with("praia", Some(&path));
                assert_eq!(folder(&text).as_ref(), Some(&path), "{text}");
                let all = phrase::read(&text);
                assert_eq!(all.len(), 2, "{text}");
                let Piece::Term(last) = &all[1] else {
                    panic!("{text}")
                };
                assert_eq!((&last.text, last.what), (&path, None), "{text}");
                assert_eq!(last.how, How::default(), "{text}");
                assert!(!last.is_not && !last.is_or, "{text}");
            }
        }
    }

    #[test]
    fn expressao_no_campo_inteiro_continua_valendo_dentro_da_pasta() {
        let (regex, case) = (Manner::Regex, Manner::Case);
        let on = |all: &[Manner]| all.iter().fold(Manners::NONE, |now, m| now.toggled(*m));
        let docs = Some(r"C:\Docs\");
        let now = held(r"^img (a|b)\\", on(&[regex, case]), docs);
        assert_eq!(now.0, way(r#"case:regex:"^img (a|b)\\" C:\Docs\ "#));
        assert_eq!(now.1, Manners::NONE);
        assert_eq!(folder(&now.0), docs.map(way));
        assert_eq!(
            held("", on(&[regex]), docs),
            (way(r"C:\Docs\ "), Manners::NONE)
        );
        // Sem pasta nenhuma para pôr, a expressão fica como está.
        let bare = held(r"C:\\Docs\\", on(&[regex]), None);
        assert_eq!(bare, (way(r"C:\\Docs\\"), on(&[regex])));
        let other = held("Praia", on(&[case]), docs);
        assert_eq!(other, (way(r"Praia C:\Docs\ "), on(&[case])));
    }

    #[test]
    fn mesma_pasta_com_outras_maiusculas() {
        let is_one = is_same(Some(r"C:\Fotos\"), Some(r"c:\fotos\"));
        assert_eq!(is_one, !IS_UNIX);
        assert!(is_same(None, None));
        assert!(!is_same(Some(r"C:\"), None));
    }
}
