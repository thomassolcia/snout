//! Como um termo é comparado: o que conta como igual, onde ele precisa começar e acabar e se olha o nome ou o caminho.
//!
//! Cada palavra daqui vale para um termo só, ou para um grupo inteiro, e várias podem vir juntas, como em `arquivo:maiusculas:Foto`.

use crate::fold::Form;
use crate::regex::{Edges, Look};

/// Uma beirada do termo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// O começo ou o fim do nome, ou do caminho.
    Name,
    /// O começo ou o fim de uma palavra.
    Word,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct How {
    pub case: bool,
    pub accents: bool,
    pub ascii: bool,
    pub start: Option<Edge>,
    pub end: Option<Edge>,
    /// Sem dizer nada, quem decide é o próprio termo: com uma `\` ou um `:`, ele é um caminho.
    pub path: Option<bool>,
    pub regex: bool,
    /// Só pastas, ou só arquivos.
    pub only_folders: Option<bool>,
}

/// O que uma palavra muda em [`How`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Twist {
    Regex,
    Files,
    Folders,
}

const NAMES: [(&str, Twist); 10] = [
    ("regex", Twist::Regex),
    ("expressao", Twist::Regex),
    ("arquivo", Twist::Files),
    ("arquivos", Twist::Files),
    ("file", Twist::Files),
    ("files", Twist::Files),
    ("pasta", Twist::Folders),
    ("pastas", Twist::Folders),
    ("folder", Twist::Folders),
    ("folders", Twist::Folders),
];

impl How {
    /// Aplica a palavra, escrita em minúsculas e sem acento. `None` se ela não for daqui.
    pub(crate) fn twist(&mut self, name: &str) -> Option<Twist> {
        let find = |name: &str| NAMES.iter().find(|n| n.0 == name).map(|n| n.1);
        let (twist, is_on) = match find(name) {
            Some(twist) => (twist, true),
            None => {
                let rest = name
                    .strip_prefix("no")
                    .or_else(|| name.strip_prefix("sem"))?;
                let twist = find(rest)?;
                // Não querer arquivo nem pasta se diz com `!`.
                if matches!(twist, Twist::Files | Twist::Folders) {
                    return None;
                }
                (twist, false)
            }
        };
        match twist {
            Twist::Regex => self.regex = is_on,
            Twist::Files => self.only_folders = Some(false),
            Twist::Folders => self.only_folders = Some(true),
        }
        Some(twist)
    }

    /// A forma em que os nomes são comparados com o termo.
    pub fn form(&self) -> Form {
        match (self.ascii, self.case) {
            (true, false) => Form::Ascii,
            (true, true) => Form::Exact,
            _ => Form::new(self.case, self.accents),
        }
    }

    /// Onde um termo escrito assim precisa começar e acabar. Com um curinga ele vale pelo nome inteiro, a menos que se peça outra coisa.
    pub fn edges(&self, has_wildcard: bool, is_path: bool) -> Edges {
        let has_side = self.start != self.end || self.start == Some(Edge::Name);
        if has_wildcard && !has_side {
            let start = if is_path {
                Look::PartStart
            } else {
                Look::Start
            };
            return Edges {
                start: Some(start),
                end: Some(Look::End),
            };
        }
        let look = |edge, name, word| match edge {
            Edge::Name => name,
            Edge::Word => word,
        };
        Edges {
            start: self.start.map(|e| look(e, Look::Start, Look::WordStart)),
            end: self.end.map(|e| look(e, Look::End, Look::WordEnd)),
        }
    }
}
