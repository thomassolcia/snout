//! A barra que separa as pastas num caminho, que muda de um sistema para outro.
//!
//! Compilar no Windows com `--cfg snout_unix` põe a barra do Linux no motor inteiro. É só para os testes: o que nele não depende do sistema pode ser conferido nos dois jeitos na mesma máquina.

/// No Linux tudo começa numa raiz só, que não tem nome, e `:` é uma letra como as outras.
pub const IS_UNIX: bool = cfg!(any(unix, snout_unix));
pub const SLASH: char = if IS_UNIX { '/' } else { '\\' };
pub const BYTE: u8 = SLASH as u8;
/// O que só existe num caminho, e nunca num nome.
pub const SIGNS: &[char] = if IS_UNIX { &['/'] } else { &[':', '\\'] };
/// Como começa o caminho de um servidor. No Linux ele não existe: uma pasta de rede fica dentro de outra qualquer.
const FAR: &str = r"\\";

/// Quantas letras do começo do caminho são as barras de um servidor.
pub fn far(path: &[u8]) -> usize {
    if !IS_UNIX && path.starts_with(FAR.as_bytes()) {
        FAR.len()
    } else {
        0
    }
}

/// Se quem escreveu isto começou pela raiz, e não por uma pasta qualquer: um servidor no Windows, a primeira barra no Linux.
pub fn is_rooted(text: &str) -> bool {
    text.starts_with(if IS_UNIX { "/" } else { FAR })
}

/// Se isto é uma pasta do Linux escrita inteira, como `/home/ana/`. No Windows a letra do disco já diz de onde o caminho começa.
pub fn is_whole_folder(text: &str) -> bool {
    IS_UNIX && text.len() > 1 && text.starts_with(SLASH) && text.ends_with(SLASH)
}

/// Os testes escrevem os caminhos e as buscas como no Windows. Daqui eles saem com a barra do sistema, e voltam para serem comparados.
#[cfg(test)]
pub(crate) mod test {
    use super::*;

    pub fn way(path: &str) -> String {
        path.replace('\\', SLASH.encode_utf8(&mut [0; 4]))
    }

    pub fn ways(paths: &[impl AsRef<str>]) -> Vec<String> {
        paths.iter().map(|path| way(path.as_ref())).collect()
    }

    pub fn back(path: Vec<u8>) -> String {
        String::from_utf8(path).unwrap().replace(SLASH, "\\")
    }

    /// Uma busca escrita para o Windows que pede a mesma coisa no Linux, onde `c:` é um nome como outro qualquer e a barra do começo é a raiz.
    pub fn ask(text: &str) -> String {
        if !IS_UNIX {
            return text.to_owned();
        }
        // Numa expressão o `|` é dela, e não da busca.
        let words = text.split_inclusive(' ').flat_map(|word| {
            let has_regex = word.contains("regex:");
            word.split_inclusive(move |c| !has_regex && "|<>".contains(c))
        });
        words.map(word).collect()
    }

    fn word(word: &str) -> String {
        let (not, bare) = match word.strip_prefix('!') {
            Some(bare) => ("!", bare),
            None => ("", word),
        };
        let start = bare.trim_end_matches([' ', '|', '<', '>']);
        if let Some(at) = bare.find("regex:") {
            let bare = bare.replace(r"\\", "/");
            let has_disk = ["^c:", "^d:"].iter().any(|disk| bare[at..].contains(disk));
            if has_disk && !bare.contains('/') {
                return format!("{not}{}", bare.replacen("regex:", "path:regex:", 1));
            }
            return format!("{not}{bare}");
        }
        if ["c:", "d:", "C:", "D:"].contains(&start) {
            return format!("{not}path:{bare}");
        }
        let has_wildcard = start.contains(['*', '?']);
        // `\a\` é qualquer pasta com esse nome, e no Linux `/a/` é só a que está na raiz.
        if !has_wildcard && start.len() > 1 && start.starts_with('\\') && start.ends_with('\\') {
            let (folder, rest) = bare.split_at(start.len());
            return format!("{not}{}**{rest}", way(folder.trim_start_matches('\\')));
        }
        let bare = if has_wildcard {
            bare.trim_start_matches('\\')
        } else {
            bare
        };
        format!("{not}{}", way(bare))
    }

    #[test]
    fn caminho_vai_e_volta() {
        assert_eq!(way(r"C:\a\b"), format!("C:{SLASH}a{SLASH}b"));
        assert_eq!(back(way(r"C:\a\b").into()), r"C:\a\b");
        let is_same = ask(r"\a\* !c: regex:\\a") == r"\a\* !c: regex:\\a";
        assert_eq!(is_same, !IS_UNIX);
        let wanted = if IS_UNIX { "a/**|b/" } else { r"\a\|b\" };
        assert_eq!(ask(r"\a\|b\"), wanted);
    }
}
