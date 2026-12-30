//! Como um termo é comparado: o que conta como igual, onde ele precisa começar e acabar e se olha o nome ou o caminho.
//!
//! Cada palavra daqui vale para um termo só, ou para um grupo inteiro, e várias podem vir juntas, como em `arquivo:maiusculas:Foto`.

use crate::fold::Form;
use crate::kind::Kind;
use crate::phrase;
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
    /// Só os itens deste tipo.
    pub kind: Option<Kind>,
    /// Só as raízes dos discos.
    pub is_root: bool,
    /// Só as pastas sem nada dentro.
    pub is_empty: bool,
}

/// Um jeito de comparar que a pessoa liga no menu, para a busca inteira.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manner {
    Case,
    Accents,
    Words,
    Path,
    Regex,
}

impl Manner {
    /// Cada um na posição do seu bit, que é o que vai pelo canal e fica guardado no registro.
    pub const ALL: [Self; 5] = [
        Self::Case,
        Self::Accents,
        Self::Words,
        Self::Path,
        Self::Regex,
    ];

    /// A palavra que faz o mesmo no texto da busca.
    fn word(self) -> &'static str {
        match self {
            Self::Case => "case:",
            Self::Accents => "diacritics:",
            Self::Words => "ww:",
            Self::Path => "path:",
            Self::Regex => "regex:",
        }
    }
}

/// Os que estão ligados, um bit para cada.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Manners(u8);

impl Manners {
    pub const NONE: Self = Self(0);

    /// `None` se houver algum que esta versão não conhece.
    pub fn new(bits: u8) -> Option<Self> {
        (bits >> Manner::ALL.len() == 0).then_some(Self(bits))
    }

    pub fn bits(self) -> u8 {
        self.0
    }

    pub fn has(self, manner: Manner) -> bool {
        self.0 >> manner as u8 & 1 == 1
    }

    pub fn with(self, manner: Manner) -> Self {
        Self(self.0 | 1 << manner as u8)
    }

    /// Com este ligado, se estava desligado, e o contrário.
    pub fn toggled(self, manner: Manner) -> Self {
        Self(self.0 ^ 1 << manner as u8)
    }

    pub fn each(self) -> impl Iterator<Item = Manner> {
        Manner::ALL.into_iter().filter(move |m| self.has(*m))
    }

    /// O que continua ligado quando chega uma busca pronta, de um favorito, de um exemplo ou de fora. O que ela precisa já está escrito nela, e o que estivesse ligado mudaria o que ela acha. Uma vazia ainda vai ser escrita, e fica com o jeito de antes.
    pub fn before(self, search: &str) -> Self {
        if search.trim().is_empty() {
            self
        } else {
            Self::NONE
        }
    }

    pub(crate) fn how(self) -> How {
        let words = self.has(Manner::Words).then_some(Edge::Word);
        How {
            case: self.has(Manner::Case),
            accents: self.has(Manner::Accents),
            start: words,
            end: words,
            path: self.has(Manner::Path).then_some(true),
            regex: self.has(Manner::Regex),
            ..Default::default()
        }
    }

    /// Uma busca que acha com o menu todo desligado o mesmo que `text` acha com estes ligados.
    pub fn spelled(self, text: &str) -> String {
        if self.0 == 0 || text.trim().is_empty() {
            return text.to_owned();
        }
        let words: String = self.each().map(Manner::word).collect();
        if self.has(Manner::Regex) {
            return format!("{words}\"{}\"", text.replace('"', r"\x22"));
        }
        let is_quoted = !text.matches('"').count().is_multiple_of(2);
        let quote = if is_quoted { "\"" } else { "" };
        let ends = phrase::missing_ends(text);
        format!("{words}<{text}{quote}{ends}>")
    }
}

/// O que uma palavra muda em [`How`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Twist {
    Case,
    Accents,
    Ascii,
    Words,
    Whole,
    Start,
    End,
    WordStart,
    WordEnd,
    Path,
    Regex,
    Files,
    Folders,
    Kind(Kind),
    Root,
    Empty,
}

const NAMES: [(&str, Twist); 62] = [
    ("case", Twist::Case),
    ("matchcase", Twist::Case),
    ("maiusculas", Twist::Case),
    ("diacritics", Twist::Accents),
    ("matchdiacritics", Twist::Accents),
    ("acentos", Twist::Accents),
    ("ascii", Twist::Ascii),
    ("ww", Twist::Words),
    ("wholeword", Twist::Words),
    ("wholewords", Twist::Words),
    ("palavra", Twist::Words),
    ("wfn", Twist::Whole),
    ("wholefilename", Twist::Whole),
    ("exact", Twist::Whole),
    ("nomeinteiro", Twist::Whole),
    ("exato", Twist::Whole),
    ("startwith", Twist::Start),
    ("startswith", Twist::Start),
    ("comeca", Twist::Start),
    ("comecacom", Twist::Start),
    ("endwith", Twist::End),
    ("endswith", Twist::End),
    ("termina", Twist::End),
    ("terminacom", Twist::End),
    ("prefix", Twist::WordStart),
    ("prefixo", Twist::WordStart),
    ("suffix", Twist::WordEnd),
    ("sufixo", Twist::WordEnd),
    ("path", Twist::Path),
    ("matchpath", Twist::Path),
    ("caminho", Twist::Path),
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
    ("root", Twist::Root),
    ("raiz", Twist::Root),
    ("empty", Twist::Empty),
    ("vazia", Twist::Empty),
    ("audio", Twist::Kind(Kind::Audio)),
    ("video", Twist::Kind(Kind::Video)),
    ("pic", Twist::Kind(Kind::Picture)),
    ("picture", Twist::Kind(Kind::Picture)),
    ("imagem", Twist::Kind(Kind::Picture)),
    ("foto", Twist::Kind(Kind::Picture)),
    ("doc", Twist::Kind(Kind::Document)),
    ("document", Twist::Kind(Kind::Document)),
    ("documento", Twist::Kind(Kind::Document)),
    ("zip", Twist::Kind(Kind::Archive)),
    ("compressed", Twist::Kind(Kind::Archive)),
    ("compactado", Twist::Kind(Kind::Archive)),
    ("exe", Twist::Kind(Kind::Program)),
    ("program", Twist::Kind(Kind::Program)),
    ("programa", Twist::Kind(Kind::Program)),
    ("code", Twist::Kind(Kind::Code)),
    ("codigo", Twist::Kind(Kind::Code)),
];

#[cfg(test)]
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    NAMES.iter().map(|n| n.0)
}

impl Twist {
    fn can_be_off(self) -> bool {
        !matches!(
            self,
            Self::Files | Self::Folders | Self::Kind(_) | Self::Root | Self::Empty
        )
    }
}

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
                // Não querer uma coisa destas se diz com `!`.
                if !twist.can_be_off() {
                    return None;
                }
                (twist, false)
            }
        };
        let edge = |edge| is_on.then_some(edge);
        match twist {
            Twist::Case => self.case = is_on,
            Twist::Accents => self.accents = is_on,
            Twist::Ascii => self.ascii = is_on,
            Twist::Words => (self.start, self.end) = (edge(Edge::Word), edge(Edge::Word)),
            Twist::Whole => (self.start, self.end) = (edge(Edge::Name), edge(Edge::Name)),
            Twist::Start => self.start = edge(Edge::Name),
            Twist::End => self.end = edge(Edge::Name),
            Twist::WordStart => self.start = edge(Edge::Word),
            Twist::WordEnd => self.end = edge(Edge::Word),
            Twist::Path => self.path = Some(is_on),
            Twist::Regex => self.regex = is_on,
            Twist::Files => self.only_folders = Some(false),
            Twist::Folders => self.only_folders = Some(true),
            Twist::Kind(kind) => self.kind = Some(kind),
            Twist::Root => self.is_root = true,
            Twist::Empty => self.is_empty = true,
        }
        Some(twist)
    }

    /// Já pede alguma coisa mesmo sem nada escrito depois.
    pub(crate) fn asks(&self) -> bool {
        self.only_folders.is_some() || self.kind.is_some() || self.is_root || self.is_empty
    }

    /// As palavras que pedem o mesmo que ele pede, sem as que só mudam a comparação.
    pub(crate) fn asking(&self) -> String {
        let mut out = String::new();
        let mut ask = |wanted: Twist| {
            let name = NAMES.iter().find(|n| n.1 == wanted);
            name.into_iter().for_each(|n| out += &format!("{}:", n.0));
        };
        match self.only_folders {
            Some(true) => ask(Twist::Folders),
            Some(false) => ask(Twist::Files),
            None => {}
        }
        self.kind
            .into_iter()
            .for_each(|kind| ask(Twist::Kind(kind)));
        if self.is_root {
            ask(Twist::Root);
        }
        if self.is_empty {
            ask(Twist::Empty);
        }
        out
    }

    /// O que continua valendo para o que uma pasta tem dentro.
    pub(crate) fn inside(self) -> Self {
        Self {
            only_folders: None,
            kind: None,
            is_root: false,
            is_empty: false,
            ..self
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jeitos_vao_e_voltam_pelos_bits() {
        for bits in 0..32 {
            let manners = Manners::new(bits).unwrap();
            assert_eq!(manners.bits(), bits);
            for manner in Manner::ALL {
                let other = manners.toggled(manner);
                assert_ne!(other.has(manner), manners.has(manner));
                assert_eq!(other.toggled(manner), manners);
            }
        }
        assert_eq!(Manners::new(32), None);
        assert_eq!(Manners::default(), Manners::NONE);
    }

    #[test]
    fn busca_guardada_diz_o_que_estava_ligado() {
        let spelled = |manners: &[Manner], text: &str| {
            let on = manners.iter().fold(Manners::NONE, |all, m| all.toggled(*m));
            on.spelled(text)
        };
        assert_eq!(spelled(&[], "a <b"), "a <b");
        assert_eq!(spelled(&[Manner::Case], "  "), "  ");
        assert_eq!(spelled(&[Manner::Case], "Foto a|b"), "case:<Foto a|b>");
        assert_eq!(
            spelled(&[Manner::Words, Manner::Path], "<a \"b c"),
            "ww:path:<<a \"b c\">>"
        );
        assert_eq!(
            spelled(&[Manner::Regex], "^\"a b\"$"),
            r#"regex:"^\x22a b\x22$""#
        );
    }

    #[test]
    fn busca_pronta_nao_herda_o_que_estava_ligado() {
        let on = Manners::NONE.toggled(Manner::Regex);
        assert_eq!(on.before(r"c:\fotos\"), Manners::NONE);
        assert_eq!(on.before(&on.spelled("^a b")), Manners::NONE);
        assert_eq!(on.before(""), on);
        assert_eq!(on.before("  "), on);
    }

    #[test]
    fn o_que_um_termo_pede_volta_a_ser_escrito() {
        for (name, twist) in NAMES {
            let mut how = How::default();
            how.twist(name);
            let mut again = How::default();
            for word in how.asking().split_terminator(':') {
                again.twist(word);
            }
            let is_asking = !twist.can_be_off();
            assert_eq!(how.asks(), is_asking, "{name}");
            assert_eq!(again == how, is_asking, "{name}");
        }
    }

    #[test]
    fn palavra_com_no_ou_sem_desliga() {
        let read = |names: &[&str]| {
            let mut how = How::default();
            let known = names.iter().all(|name| how.twist(name).is_some());
            known.then_some(how)
        };
        for off in ["nocase", "semmaiusculas", "nodiacritics", "noww", "nowfn"] {
            let on = off.trim_start_matches("no").trim_start_matches("sem");
            assert_ne!(read(&[on]), Some(How::default()), "{on}");
            assert_eq!(read(&[on, off]), Some(How::default()), "{off}");
        }
        assert_eq!(read(&["nopath"]).unwrap().path, Some(false));
        assert_eq!(read(&["nofile"]), None);
        assert_eq!(read(&["noaudio"]), None);
        assert_eq!(read(&["nosubfolders"]), None);
        assert_eq!(read(&["nothing"]), None);
    }
}
