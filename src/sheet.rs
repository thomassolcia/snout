//! A table in text: the lines of a CSV and the strings of a JSON.

/// A cell in quotes, if without them the spreadsheet would read it as two.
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

/// A JSON string, with the quotes. Without `is_utf8` everything that isn't ASCII goes by number, and then it arrives whole in any code page.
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

    /// A file name can contain the separator itself, and it must not become another column.
    #[test]
    fn name_with_separator_stays_in_one_cell() {
        assert_eq!(quoted("a;b.txt", ";"), "\"a;b.txt\"");
        assert_eq!(quoted("a;b.txt", ","), "a;b.txt");
        assert_eq!(quoted("a,b.txt", ","), "\"a,b.txt\"");
        assert_eq!(quoted("diz \"oi\"", ";"), "\"diz \"\"oi\"\"\"");
        assert_eq!(quoted("duas\nlinhas", ";"), "\"duas\nlinhas\"");
        assert_eq!(quoted(" a", ";"), "\" a\"");
        assert_eq!(quoted("a b", ";"), "a b");
    }

    #[test]
    fn json_escapes_what_it_must() {
        assert_eq!(json(r#"C:\a "b""#, true), r#""C:\\a \"b\"""#);
        assert_eq!(json("ação 🎉", true), "\"ação 🎉\"");
        assert_eq!(json("ã🎉\n", false), r#""\u00e3\ud83c\udf89\u000a""#);
    }
}
