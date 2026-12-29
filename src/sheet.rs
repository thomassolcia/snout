//! Uma tabela em texto: as linhas de um CSV e as cadeias de um JSON.

/// Uma célula entre aspas, se sem elas a planilha a leria como duas.
pub fn quoted(cell: &str, between: &str) -> String {
    let is_risky = cell.contains(['"', '\r', '\n'])
        || cell.contains(between)
        || cell.starts_with(' ')
        || cell.ends_with(' ');
    if is_risky {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_owned()
    }
}

/// Um texto de JSON, com as aspas. Sem `is_utf8` tudo o que não é ASCII vai pelo número, e aí ele chega inteiro em qualquer página de código.
pub fn json(text: &str, is_utf8: bool) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_control() || !(is_utf8 || c.is_ascii()) => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out += &format!("\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O nome de um arquivo pode ter o próprio separador, e ele não pode virar outra coluna.
    #[test]
    fn nome_com_separador_continua_numa_celula_so() {
        assert_eq!(quoted("a;b.txt", ";"), "\"a;b.txt\"");
        assert_eq!(quoted("a;b.txt", ","), "a;b.txt");
        assert_eq!(quoted("a,b.txt", ","), "\"a,b.txt\"");
        assert_eq!(quoted("diz \"oi\"", ";"), "\"diz \"\"oi\"\"\"");
        assert_eq!(quoted("duas\nlinhas", ";"), "\"duas\nlinhas\"");
        assert_eq!(quoted(" a", ";"), "\" a\"");
        assert_eq!(quoted("a b", ";"), "a b");
    }

    #[test]
    fn json_escapa_o_que_precisa() {
        assert_eq!(json(r#"C:\a "b""#, true), r#""C:\\a \"b\"""#);
        assert_eq!(json("ação 🎉", true), "\"ação 🎉\"");
        assert_eq!(json("ã🎉\n", false), r#""\u00e3\ud83c\udf89\u000a""#);
    }
}
