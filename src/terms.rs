//! As palavras que valem no campo de busca, e a leitura das que falam de tamanho, de data, de extensão, de ser arquivo ou pasta e de ter um igual. Quem divide o texto em termos é [`crate::phrase`].
//!
//! `:` não existe em nome de arquivo, então `tamanho:` nunca atrapalha a busca de um nome. As palavras valem em português e em inglês, com o Windows em qualquer idioma: quem vem do Everything já escreve `size:` e `dm:`.

pub use crate::dates::dates;
use crate::fold::Form;
use crate::how::{How, Twist};
use crate::pattern::Pattern;
use crate::phrase::{self, Piece, simple};
use std::ops::Range;

/// O parentesco entre um item e o outro de que o termo fala.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kin {
    /// O que está direto numa pasta.
    Child,
    /// O que está nela, em qualquer nível.
    Descendant,
    /// A pasta em que o item está.
    Parent,
    /// Ela e todas as de cima.
    Ancestor,
    /// O que está na mesma pasta, menos o próprio item.
    Sibling,
}

impl Kin {
    /// A palavra mais comum de cada um.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Child => "contém",
            Self::Descendant => "descendente",
            Self::Parent => "pai",
            Self::Ancestor => "ancestral",
            Self::Sibling => "irmão",
        }
    }
}

/// O que contar entre os parentes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Within {
    All,
    Files,
    Folders,
}

/// Uma palavra da lista de [`crate::local`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Local {
    pub at: u8,
    /// O valor pode ser um texto, e aí uma expressão regular vale nele.
    pub is_text: bool,
    /// Ou um número ou uma data, com um sinal antes.
    pub compares: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Size,
    Modified,
    Created,
    Accessed,
    /// Quando o Snout viu a última mudança.
    Seen,
    Attributes,
    Files,
    Folders,
    Extension,
    Repeated,
    /// Arquivos que não têm outro igual.
    Unique,
    /// Só o primeiro de cada grupo de iguais.
    Distinct,
    /// Quantos iguais há ao todo: a conta, o mínimo e o máximo.
    Copies,
    CopiesFrom,
    CopiesUpTo,
    /// A pasta em que um dos iguais precisa estar.
    CopyIn,
    /// Quantos aparecem de cada grupo de iguais.
    PerGroup,
    /// Quantas letras o nome tem.
    Length,
    /// Quantas letras o caminho inteiro tem.
    Reach,
    /// Quantas pastas há acima do item.
    Depth,
    /// Só o que está direto numa pasta.
    Inside,
    /// Tudo o que há abaixo dela.
    Under,
    /// Itens que têm como parente o que o termo seguinte acha.
    Kin(Kin),
    /// Quantos parentes o item tem.
    Among(Kin, Within),
    /// Quantos dos achados aparecem.
    Count,
    /// O que a coluna Tipo diz.
    Type,
    /// Um nome entre vários.
    List,
    /// O que só se sabe abrindo o arquivo, e que por isso o serviço nunca responde.
    Local(Local),
    /// Uma palavra seguida de `:` que não é nenhuma das conhecidas. Nome nenhum tem isso, então só pode ser um engano.
    Unknown,
}

impl What {
    /// O valor é um número ou uma data, e o `<` e o `>` antes dele são comparações.
    pub(crate) fn compares(self) -> bool {
        matches!(
            self,
            Self::Size
                | Self::Modified
                | Self::Created
                | Self::Accessed
                | Self::Seen
                | Self::Length
                | Self::Reach
                | Self::Depth
                | Self::Among(..)
                | Self::Copies
                | Self::Local(Local { compares: true, .. })
        )
    }

    /// O valor pode ser uma expressão regular.
    pub(crate) fn takes_regex(self) -> bool {
        matches!(
            self,
            Self::Files | Self::Folders | Self::Local(Local { is_text: true, .. })
        )
    }
}

/// No que dois arquivos precisam ser iguais para um ser a repetição do outro, um bit para cada coisa.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Same(u16);

impl Same {
    pub const NAME: Self = Self(1);
    pub const SIZE: Self = Self(2);
    /// O nome sem a extensão.
    pub const PART: Self = Self(4);
    pub const EXTENSION: Self = Self(8);
    pub const MODIFIED: Self = Self(16);
    pub const CREATED: Self = Self(32);
    pub const ACCESSED: Self = Self(64);
    pub const ATTRIBUTES: Self = Self(128);
    /// A pasta em que os dois estão.
    pub const FOLDER: Self = Self(256);
    /// Tudo o que não sai do nome.
    pub const DATA: Self = Self(2 | 16 | 32 | 64 | 128 | 256);
    /// O nome e o tamanho, que é o que `repetidos:` compara sem mais nada escrito.
    pub const USUAL: Self = Self(1 | 2);

    /// Os primeiros são os que [`Same::plain`] escreve.
    const NAMES: [(&str, Self); 35] = [
        ("nome", Self::NAME),
        ("tamanho", Self::SIZE),
        ("parte", Self::PART),
        ("ext", Self::EXTENSION),
        ("data", Self::MODIFIED),
        ("criacao", Self::CREATED),
        ("acesso", Self::ACCESSED),
        ("atributos", Self::ATTRIBUTES),
        ("pasta", Self::FOLDER),
        ("path", Self::FOLDER),
        ("location", Self::FOLDER),
        ("name", Self::NAME),
        ("size", Self::SIZE),
        ("namepart", Self::PART),
        ("stem", Self::PART),
        ("nomesemextensao", Self::PART),
        ("extension", Self::EXTENSION),
        ("extensao", Self::EXTENSION),
        ("dm", Self::MODIFIED),
        ("date", Self::MODIFIED),
        ("datemodified", Self::MODIFIED),
        ("modificacao", Self::MODIFIED),
        ("modificado", Self::MODIFIED),
        ("dc", Self::CREATED),
        ("datecreated", Self::CREATED),
        ("criado", Self::CREATED),
        ("da", Self::ACCESSED),
        ("dateaccessed", Self::ACCESSED),
        ("acessado", Self::ACCESSED),
        ("attrib", Self::ATTRIBUTES),
        ("attribs", Self::ATTRIBUTES),
        ("attr", Self::ATTRIBUTES),
        ("attribute", Self::ATTRIBUTES),
        ("attributes", Self::ATTRIBUTES),
        ("atributo", Self::ATTRIBUTES),
    ];

    /// As palavras do Everything, que sem mais nada comparam só o nome.
    const BY_NAME: [&str; 6] = [
        "dupe",
        "finddupes",
        "duplicated",
        "duplicates",
        "unique",
        "distinct",
    ];

    pub fn has(self, one: Self) -> bool {
        self.0 & one.0 != 0
    }

    pub fn with(self, more: Self) -> Self {
        Self(self.0 | more.0)
    }

    fn named(name: &str) -> Option<Self> {
        Self::NAMES.iter().find(|n| n.0 == name).map(|n| n.1)
    }

    /// O que já diz uma palavra como `sizedupe` ou `dupesize`.
    fn implied(word: &str) -> Option<Self> {
        let rest = word.strip_suffix("dupe").or(word.strip_prefix("dupe"));
        Self::named(rest?)
    }

    /// O que a palavra `word` pede com este valor. `None` se ele não fizer sentido.
    pub(crate) fn read(word: &str, value: &str) -> Option<Self> {
        let known = |name: &str| Self::named(&name.replace('-', ""));
        let parts = value.split([';', ',']).filter(|part| !part.is_empty());
        let asked = parts
            .map(known)
            .try_fold(Self::default(), |all, one| Some(all.with(one?)))?;
        if let Some(implied) = Self::implied(word) {
            return (asked == Self::default()).then_some(implied);
        }
        Some(match asked {
            Self(0) if Self::BY_NAME.contains(&word) => Self::NAME,
            Self(0) => Self::USUAL,
            asked => asked,
        })
    }

    /// Sempre igual para o mesmo pedido, seja como for que ele tenha sido escrito.
    pub(crate) fn plain(self) -> String {
        let names = Self::NAMES[..9].iter().filter(|n| self.has(n.1));
        names.map(|n| n.0).collect::<Vec<_>>().join(";")
    }
}

const NAMES: [(&str, What); 110] = [
    ("tamanho", What::Size),
    ("size", What::Size),
    ("data", What::Modified),
    ("date", What::Modified),
    ("dm", What::Modified),
    ("ext", What::Extension),
    ("extensao", What::Extension),
    ("extension", What::Extension),
    ("repetidos", What::Repeated),
    ("repeated", What::Repeated),
    ("dupe", What::Repeated),
    ("finddupes", What::Repeated),
    ("duplicated", What::Repeated),
    ("duplicates", What::Repeated),
    ("duplicados", What::Repeated),
    ("unicos", What::Unique),
    ("unique", What::Unique),
    ("distintos", What::Distinct),
    ("distinct", What::Distinct),
    ("copias", What::Copies),
    ("dupemin", What::CopiesFrom),
    ("dupemax", What::CopiesUpTo),
    ("copiaem", What::CopyIn),
    ("dupefrom", What::CopyIn),
    ("porgrupo", What::PerGroup),
    ("dupecount", What::PerGroup),
    ("len", What::Length),
    ("namelen", What::Length),
    ("namelength", What::Length),
    ("filenamelen", What::Length),
    ("filenamelength", What::Length),
    ("comprimento", What::Length),
    ("fullpathlen", What::Reach),
    ("fullpathlength", What::Reach),
    ("pathandnamelen", What::Reach),
    ("pathandnamelength", What::Reach),
    ("pathnamelen", What::Reach),
    ("pathnamelength", What::Reach),
    ("comprimentodocaminho", What::Reach),
    ("depth", What::Depth),
    ("parents", What::Depth),
    ("parentcount", What::Depth),
    ("profundidade", What::Depth),
    ("nivel", What::Depth),
    ("parent", What::Inside),
    ("parentfullpath", What::Inside),
    ("pai", What::Inside),
    ("infolder", What::Inside),
    ("nosubfolders", What::Inside),
    ("napasta", What::Inside),
    ("dentro", What::Inside),
    ("semsubpastas", What::Inside),
    ("ancestor", What::Under),
    ("ancestral", What::Under),
    ("abaixo", What::Under),
    ("childcount", What::Among(Kin::Child, Within::All)),
    ("quantositens", What::Among(Kin::Child, Within::All)),
    ("itens", What::Among(Kin::Child, Within::All)),
    ("childfilecount", What::Among(Kin::Child, Within::Files)),
    ("quantosarquivos", What::Among(Kin::Child, Within::Files)),
    ("childfoldercount", What::Among(Kin::Child, Within::Folders)),
    ("quantaspastas", What::Among(Kin::Child, Within::Folders)),
    ("descendantcount", What::Among(Kin::Descendant, Within::All)),
    ("quantosabaixo", What::Among(Kin::Descendant, Within::All)),
    (
        "descendantfilecount",
        What::Among(Kin::Descendant, Within::Files),
    ),
    (
        "arquivosabaixo",
        What::Among(Kin::Descendant, Within::Files),
    ),
    (
        "descendantfoldercount",
        What::Among(Kin::Descendant, Within::Folders),
    ),
    (
        "pastasabaixo",
        What::Among(Kin::Descendant, Within::Folders),
    ),
    ("siblingcount", What::Among(Kin::Sibling, Within::All)),
    ("quantosirmaos", What::Among(Kin::Sibling, Within::All)),
    ("siblingfilecount", What::Among(Kin::Sibling, Within::Files)),
    ("arquivosirmaos", What::Among(Kin::Sibling, Within::Files)),
    (
        "siblingfoldercount",
        What::Among(Kin::Sibling, Within::Folders),
    ),
    ("pastasirmas", What::Among(Kin::Sibling, Within::Folders)),
    ("count", What::Count),
    ("maxcount", What::Count),
    ("maximo", What::Count),
    ("limite", What::Count),
    ("type", What::Type),
    ("tipo", What::Type),
    ("filelist", What::List),
    ("lista", What::List),
    ("nomes", What::List),
    ("datemodified", What::Modified),
    ("modificado", What::Modified),
    ("modificacao", What::Modified),
    ("dc", What::Created),
    ("datecreated", What::Created),
    ("created", What::Created),
    ("criacao", What::Created),
    ("criado", What::Created),
    ("da", What::Accessed),
    ("dateaccessed", What::Accessed),
    ("accessed", What::Accessed),
    ("acesso", What::Accessed),
    ("acessado", What::Accessed),
    ("rc", What::Seen),
    ("changed", What::Seen),
    ("recentchange", What::Seen),
    ("daterecentlychanged", What::Seen),
    ("recentlychanged", What::Seen),
    ("mudou", What::Seen),
    ("mudanca", What::Seen),
    ("attrib", What::Attributes),
    ("attribs", What::Attributes),
    ("attr", What::Attributes),
    ("attribute", What::Attributes),
    ("attributes", What::Attributes),
    ("atributo", What::Attributes),
    ("atributos", What::Attributes),
];

#[cfg(test)]
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    NAMES.iter().map(|n| n.0)
}

fn known(name: &str) -> Option<What> {
    let known = NAMES.iter().find(|n| n.0 == name).map(|n| n.1);
    known
        .or_else(|| local(name))
        .or_else(|| Same::implied(name).map(|_| What::Repeated))
}

#[cfg(windows)]
fn local(name: &str) -> Option<What> {
    crate::local::known(name).map(What::Local)
}

#[cfg(not(windows))]
fn local(_: &str) -> Option<What> {
    None
}

/// Se o texto começa com uma palavra que só quem abre o arquivo responde.
pub(crate) fn is_local(text: &str) -> bool {
    // As palavras cabem com folga nisto, e um texto enorme sem nenhum espaço seria lido de novo a cada letra.
    let near = text.floor_char_boundary(100);
    matches!(
        head(&text[..near], How::default()).what,
        Some(What::Local(_))
    )
}

/// As palavras de parentesco. Sozinhas, elas valem para o termo ou o grupo seguinte. Com outra palavra grudada, como em `childsize:` ou `pai-data:`, é ela que diz o que olhar no parente.
const KINS: [(&str, Kin); 11] = [
    ("contem", Kin::Child),
    ("filho", Kin::Child),
    ("child", Kin::Child),
    ("descendente", Kin::Descendant),
    ("descendant", Kin::Descendant),
    ("pai", Kin::Parent),
    ("parent", Kin::Parent),
    ("ancestral", Kin::Ancestor),
    ("ancestor", Kin::Ancestor),
    ("irmao", Kin::Sibling),
    ("sibling", Kin::Sibling),
];

/// O parentesco de que uma palavra fala, e as palavras com `:` que ela põe antes do termo.
fn related(name: &str) -> Option<(Kin, String)> {
    // Uma palavra de verdade não chega à metade disto, e sem um limite uma feita só de `child` repetido esgotaria a pilha.
    if name.len() > 100 {
        return None;
    }
    let (rest, kin) = KINS
        .iter()
        .find_map(|(word, kin)| Some((name.strip_prefix(word)?, *kin)))?;
    let is_name = |rest: &str| ["", "name", "nome"].contains(&rest);
    let speaks = |rest: &str| {
        let what = known(rest).filter(|what| *what != What::Count);
        what.is_some() || How::default().twist(rest).is_some()
    };
    if is_name(rest) {
        return Some((kin, String::new()));
    }
    if speaks(rest) || related(rest).is_some() {
        return Some((kin, format!("{rest}:")));
    }
    // Só arquivos ou só pastas, e o que olhar neles, como em `childfilesize`.
    let sides = ["file", "folder", "arquivo", "pasta"];
    let (side, rest) = sides
        .iter()
        .find_map(|side| Some((side, rest.strip_prefix(side)?)))?;
    if is_name(rest) {
        return Some((kin, format!("{side}:")));
    }
    speaks(rest).then(|| (kin, format!("{side}:{rest}:")))
}

const UNITS: [(&str, u64); 10] = [
    ("", 1),
    ("b", 1),
    ("k", 1 << 10),
    ("kb", 1 << 10),
    ("m", 1 << 20),
    ("mb", 1 << 20),
    ("g", 1 << 30),
    ("gb", 1 << 30),
    ("t", 1 << 40),
    ("tb", 1 << 40),
];

/// O que as palavras do começo deste texto pedem.
#[derive(Default)]
pub(crate) struct Head {
    pub what: Option<What>,
    pub how: How,
    /// Onde elas acabam e o valor começa.
    pub len: usize,
    /// Num parentesco, as que ainda vêm antes do termo seguinte.
    pub then: String,
}

/// Lê as palavras com `:` do começo de um texto. `how` é o que já vale para o grupo em que ele está.
pub(crate) fn head(text: &str, how: How) -> Head {
    let mut head = Head {
        how,
        ..Default::default()
    };
    while let Some((name, len)) = name_at(&text[head.len..]) {
        let twist = head.how.twist(&name);
        let what = match twist {
            Some(Twist::Files) => Some(What::Files),
            Some(Twist::Folders) => Some(What::Folders),
            Some(_) => head.what,
            None => known(&name)
                .or_else(|| {
                    let (kin, then) = related(&name)?;
                    head.then = then;
                    Some(What::Kin(kin))
                })
                .or_else(|| {
                    // Uma letra só é um disco.
                    let is_word = name.len() > 1 && name.chars().all(char::is_alphanumeric);
                    (is_word && head.len == 0).then_some(What::Unknown)
                }),
        };
        if twist.is_none() && what.is_none() {
            break;
        }
        head.what = what;
        head.len += len;
        if twist.is_none() {
            break;
        }
    }
    head
}

/// A palavra antes do primeiro `:`, em minúsculas, sem acentos e sem hífens, e onde ela acaba.
fn name_at(text: &str) -> Option<(String, usize)> {
    let end = text.find(|c: char| c == ':' || c == '"' || c.is_whitespace())?;
    let name = text[end..].starts_with(':').then(|| &text[..end])?;
    Some((simple(name).replace('-', ""), end + 1))
}
/// Uma unidade de tamanho que pode vir depois de um espaço. As de uma letra só ficam de fora, porque também são nomes.
pub(crate) fn is_unit(text: &str) -> bool {
    text.len() == 2 && UNITS.iter().any(|u| u.0 == text)
}
/// Se maiúsculas e acentos não mudam o que este texto acha.
pub fn ignores_case(text: &str) -> bool {
    let pieces = phrase::read(text);
    let mut ways = pieces.iter().filter_map(|piece| match piece {
        Piece::Term(term) => Some(term.how),
        _ => None,
    });
    ways.all(|how| !how.regex && how.form() == Form::Loose)
}

/// Se é exatamente `term` o que o texto diz sobre `what`. Com `term` vazio, se ele não diz nada.
pub fn says(text: &str, what: What, term: &str) -> bool {
    let values = |text: &str| -> Vec<Option<String>> {
        let pieces = phrase::read(text);
        let is_within = within_child(&pieces);
        let is_or = |at: usize| pieces.get(at).is_some_and(Piece::is_or);
        let (mut depth, mut out) = (0, Vec::new());
        for (at, piece) in pieces.iter().enumerate() {
            if is_within[at] {
                continue;
            }
            match piece {
                Piece::Open(_) => depth += 1,
                Piece::Close(_) => depth -= 1,
                Piece::Term(term) if term.what == Some(what) => {
                    // Ao contrário, dentro de um grupo ou com outra opção ao lado, ele já não limita o que a linha do menu limita.
                    let is_plain = !term.is_not && depth == 0 && !is_or(at) && !is_or(at + 1);
                    out.push(is_plain.then(|| term.value()));
                }
                Piece::Term(_) => {}
            }
        }
        out
    };
    values(text) == values(term)
}

/// Os pedaços que estão num `contém:<…>`. Eles falam do que há nas pastas, e não do que está na lista.
fn within_child(pieces: &[Piece]) -> Vec<bool> {
    let mut depth = 0;
    let each = pieces.iter().map(|piece| {
        match piece {
            Piece::Open(open) if depth > 0 || open.kin.is_some() => depth += 1,
            Piece::Close(_) if depth > 0 => {
                depth -= 1;
                return true;
            }
            _ => {}
        }
        depth > 0
    });
    each.collect()
}

/// O mesmo texto com `term` no lugar do que ele dizia sobre `what`. Vazio só tira.
pub fn replaced(text: &str, what: What, term: &str) -> String {
    let mut out = angled(text, what);
    while let Some(place) = place_of(&out, what) {
        let after = out.split_off(place.end);
        out.truncate(place.start);
        if after.starts_with(['>', ')']) {
            out.truncate(out.trim_end().len());
        }
        let is_apart = out.is_empty() || out.ends_with(' ');
        out.push_str(if is_apart { after.trim_start() } else { &after });
    }
    if !term.is_empty() {
        return added(&out, term);
    }
    out.truncate(out.trim_end().len());
    if out.matches('"').count().is_multiple_of(2) {
        drop_loose_end(&mut out);
    }
    out
}

/// O mesmo texto com mais um termo, que vale para ele inteiro. O que ficou pela metade é fechado ou sai, para não passar a valer para o termo novo.
pub fn added(text: &str, term: &str) -> String {
    let mut out = text.to_owned();
    if text.matches('"').count().is_multiple_of(2) {
        drop_loose_end(&mut out);
    } else {
        // Com uma aspa ainda aberta, ele cairia dentro dela.
        out.push('"');
    }
    out.push_str(&phrase::missing_ends(&out));
    if out.is_empty() {
        return term.to_owned();
    }
    let at_end = format!("{out} {term}");
    let own = out.len() + 1..at_end.len();
    // Um `tamanho:` sem o número ou um `contém:` sem o termo tomaria para si o que viesse depois.
    let pieces = phrase::read(&at_end);
    let last = pieces.last();
    if last.is_some_and(|last| matches!(last, Piece::Term(_)) && *last.place() == own) {
        at_end
    } else {
        format!("{term} {out}")
    }
}

/// O mesmo texto com `<` e `>` nos grupos que falam de `what`. Sem um dos termos, os parênteses deles poderiam virar parte de um nome.
fn angled(text: &str, what: What) -> String {
    let mut out = text.to_owned();
    // Os grupos abertos: onde começam e se já apareceu o termo.
    let mut open: Vec<(usize, bool)> = Vec::new();
    let pieces = phrase::read(text);
    let is_within = within_child(&pieces);
    for (piece, is_within) in pieces.iter().zip(is_within) {
        match piece {
            Piece::Open(_) => open.push((piece.place().end - 1, false)),
            Piece::Term(term) if term.what == Some(what) && !is_within => {
                open.iter_mut().for_each(|group| group.1 = true);
            }
            Piece::Close(end) => {
                if let Some((start, true)) = open.pop() {
                    out.replace_range(start..start + 1, "<");
                    let shown = if end.is_empty() { "" } else { ">" };
                    out.replace_range(end.clone(), shown);
                }
            }
            Piece::Term(_) => {}
        }
    }
    out
}

/// O que tirar do texto para ele deixar de falar de `what`: o próximo termo ou o grupo que ficou sem nada, com o `|` que o ligava a um vizinho.
fn place_of(text: &str, what: What) -> Option<Range<usize>> {
    let is_link = |c: char| c == '|' || c.is_whitespace();
    let pieces = phrase::read(text);
    let is_within = within_child(&pieces);
    let is_empty_group = |at: usize| {
        !is_within[at]
            && matches!(pieces[at], Piece::Open(_))
            && matches!(pieces[at + 1], Piece::Close(_))
    };
    let (at, len) = pieces.iter().enumerate().find_map(|(at, piece)| {
        let is_wanted =
            !is_within[at] && matches!(piece, Piece::Term(term) if term.what == Some(what));
        (is_wanted.then_some((at, 1))).or_else(|| is_empty_group(at).then_some((at, 2)))
    })?;
    let (mut start, mut end) = (pieces[at].place().start, pieces[at + len - 1].place().end);
    if pieces[at].is_or() {
        start = text[..start].trim_end_matches(is_link).len();
    } else if pieces.get(at + len).is_some_and(Piece::is_or) {
        end = text.len() - text[end..].trim_start_matches(is_link).len();
    }
    Some(start..end)
}
/// Tira o `|` e o `!` do fim que não têm nada depois, porque eles passariam a valer para o que fosse escrito ali.
fn drop_loose_end(text: &mut String) {
    let is_edge = |c: char| c == '|' || c == '"' || c.is_whitespace();
    loop {
        text.truncate(
            text.trim_end_matches(|c: char| c == '|' || c.is_whitespace())
                .len(),
        );
        let last = text.rsplit(is_edge).next().unwrap_or_default();
        if last.is_empty() || !last.trim_start_matches('!').is_empty() {
            return;
        }
        text.truncate(text.len() - last.len());
    }
}

/// Os valores que um termo aceita, em faixas que não contam o próprio fim. A primeira fica à mão, porque quase sempre é a única e ela é conferida em cada item do computador.
#[derive(Clone, Debug, PartialEq)]
pub struct Limits(Range<u64>, Vec<Range<u64>>);

impl Limits {
    /// `None` sem nenhuma faixa.
    fn new(mut ranges: Vec<Range<u64>>) -> Option<Self> {
        (!ranges.is_empty()).then(|| Self(ranges.remove(0), ranges))
    }

    #[inline]
    pub fn has(&self, value: u64) -> bool {
        self.0.contains(&value) || self.1.iter().any(|range| range.contains(&value))
    }
}

/// Lê uma lista de valores separados por `;`, em que basta um servir, e um `!` ou `!=` antes de cada um para valer o contrário. Abaixo de `least` nada serve. As respostas são as de [`between`].
pub(crate) fn limits(
    value: &str,
    least: u64,
    point: impl Fn(&str) -> Option<Point>,
) -> Option<Option<Limits>> {
    let mut out = Vec::new();
    for part in value.split(';') {
        let rest = part.strip_prefix("!=").or_else(|| part.strip_prefix('!'));
        let Some(range) = between(rest.unwrap_or(part), &point)? else {
            continue;
        };
        if rest.is_some() {
            out.extend([least..range.start, range.end..u64::MAX]);
        } else if range == (0..1) {
            // É o próprio zero que se quer.
            out.push(range);
        } else {
            out.push(range.start.max(least)..range.end);
        }
    }
    Some(Limits::new(out))
}

/// Um número inteiro, como em `comprimento:>200`. As respostas são as de [`sizes`].
pub fn counts(value: &str) -> Option<Option<Limits>> {
    limits(value, 0, |text| {
        let (value, _) = number(text).filter(|n| n.1 == 0)?;
        let exact = value..value.saturating_add(1);
        Some(Point {
            shown: exact.clone(),
            exact,
        })
    })
}

/// Um valor escrito, como `10mb` ou `06/2024`.
pub struct Point {
    /// Para comparar com `>` e `<` e para as pontas de uma faixa.
    pub exact: Range<u64>,
    /// Para o valor sozinho.
    pub shown: Range<u64>,
}

/// O que `value` aceita, do primeiro número até antes do segundo. O primeiro `None` quer dizer que não deu para entender, e o de dentro que a pessoa ainda não escreveu o valor.
pub fn between(value: &str, point: impl Fn(&str) -> Option<Point>) -> Option<Option<Range<u64>>> {
    if let Some((from, to)) = value.split_once("..") {
        let read = |text: &str| match text {
            "" => Some(None),
            text => point(text).map(|p| Some(p.exact)),
        };
        return Some(match (read(from)?, read(to)?) {
            (None, None) => None,
            (Some(from), None) => Some(from.start..u64::MAX),
            (None, Some(to)) => Some(0..to.end),
            (Some(a), Some(b)) => Some(a.start.min(b.start)..a.end.max(b.end)),
        });
    }
    let rest = value.trim_start_matches(['>', '<', '=']);
    let sign = &value[..value.len() - rest.len()];
    if !["", "=", "==", ">", ">=", "<", "<="].contains(&sign) {
        return None;
    }
    if rest.is_empty() {
        return Some(None);
    }
    let Point { exact, shown } = point(rest)?;
    Some(Some(match sign {
        ">" => exact.end..u64::MAX,
        ">=" => exact.start..u64::MAX,
        "<" => 0..exact.start,
        "<=" => 0..exact.end,
        "=" | "==" => exact,
        _ => shown,
    }))
}

/// Os algarismos, e quantos deles vêm depois da vírgula. Um separador seguido de três algarismos é de milhar, como a lista mostra.
pub fn number(text: &str) -> Option<(u64, u32)> {
    let groups: Vec<&str> = text
        .trim_end_matches(['.', ','])
        .split(['.', ','])
        .collect();
    let is_plain = |g: &&str| !g.is_empty() && g.bytes().all(|b| b.is_ascii_digit());
    if !groups.iter().all(is_plain) {
        return None;
    }
    let has_thousands =
        groups[0] != "0" && groups[0].len() <= 3 && groups[1..].iter().all(|g| g.len() == 3);
    let decimals = match groups[..] {
        [_] => 0,
        _ if has_thousands => 0,
        [_, decimals] => decimals.len() as u32,
        _ => return None,
    };
    Some((groups.concat().parse().ok()?, decimals))
}

/// As faixas de tamanho do Explorer e do Everything, cada uma até o seu limite e a partir do anterior.
const SIZES: [(&str, &str, u64); 7] = [
    ("vazio", "empty", 0),
    ("minusculo", "tiny", 10 << 10),
    ("pequeno", "small", 100 << 10),
    ("medio", "medium", 1 << 20),
    ("grande", "large", 16 << 20),
    ("enorme", "huge", 128 << 20),
    ("gigantesco", "gigantic", u64::MAX - 1),
];

fn size(text: &str) -> Option<Point> {
    if let Some(at) = SIZES.iter().position(|s| s.0 == text || s.1 == text) {
        let start = at.checked_sub(1).map_or(0, |before| SIZES[before].2 + 1);
        let exact = start..SIZES[at].2 + 1;
        return Some(Point {
            shown: exact.clone(),
            exact,
        });
    }
    let at = text.find(|c: char| c.is_alphabetic());
    let (digits, unit) = text.split_at(at.unwrap_or(text.len()));
    let unit = UNITS.iter().find(|u| u.0 == unit)?.1 as u128;
    let (digits, decimals) = number(digits)?;
    let scale = 10u128.checked_pow(decimals)?;
    let short = |n: u128| u64::try_from(n).unwrap_or(u64::MAX);
    let value = digits as u128 * unit / scale;
    // Meia casa para cada lado: `10mb` acha tudo o que, arredondado, é 10 MB.
    let half = unit / scale / 2;
    let exact = short(value)..short(value + 1);
    Some(Point {
        shown: if half == 0 {
            exact.clone()
        } else {
            short(value.saturating_sub(half))..short(value + half)
        },
        exact,
    })
}

/// As extensões pedidas, separadas por `;` ou por vírgula. A resposta segue a de [`sizes`].
pub fn extensions(value: &str) -> Option<Option<Vec<Pattern>>> {
    let bare = |text| {
        let after = ["*.", "."]
            .iter()
            .find_map(|dot| str::strip_prefix(text, dot));
        after.unwrap_or(text)
    };
    let parts = value.split([';', ',']).map(bare).filter(|e| !e.is_empty());
    let parts: Vec<&str> = parts.collect();
    // Extensão é só o que vem depois do último ponto: `tar.gz` nunca acharia nada.
    if parts
        .iter()
        .any(|e| e.contains(['.', '\\', '/', ':', '<', '>', '=']))
    {
        return None;
    }
    let found = parts.into_iter().map(Pattern::new).collect();
    Some(Some(found).filter(|found: &Vec<Pattern>| !found.is_empty()))
}

/// Os limites de tamanho, em bytes. `None` se não deu para entender, e `Some(None)` se ainda falta o valor.
pub fn sizes(value: &str) -> Option<Option<Limits>> {
    limits(value, 0, size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::{self, Calendar, Habits};
    use crate::phrase::terms as split;
    use crate::search::Query;

    const KB: u64 = 1 << 10;
    const MB: u64 = 1 << 20;
    const GB: u64 = 1 << 30;
    const MAX: u64 = u64::MAX;

    #[test]
    fn tamanhos_escritos_de_varios_jeitos() {
        let cases = [
            (">1gb", GB + 1..MAX),
            (">=1gb", GB..MAX),
            ("<1mb", 0..MB),
            ("<=1mb", 0..MB + 1),
            ("=1mb", MB..MB + 1),
            ("0", 0..1),
            ("500", 500..501),
            ("500b", 500..501),
            (">1,5g", GB * 3 / 2 + 1..MAX),
            (">1.5gb", GB * 3 / 2 + 1..MAX),
            (">0.125kb", 129..MAX),
            (">1.000kb", 1000 * KB + 1..MAX),
            (">1,048,576", MB + 1..MAX),
            ("1mb..5mb", MB..5 * MB + 1),
            ("5mb..1mb", MB..5 * MB + 1),
            ("1.5mb..2mb", MB * 3 / 2..2 * MB + 1),
            ("1mb..", MB..MAX),
            ("..5kb", 0..5 * KB + 1),
            (">9999999999tb", MAX..MAX),
            // Sozinho, vale o que a coluna mostraria.
            ("10mb", 10 * MB - MB / 2..10 * MB + MB / 2),
            ("0kb", 0..KB / 2),
            // Enquanto a pessoa ainda digita o número.
            (">1.", 2..MAX),
        ];
        for (text, wanted) in cases {
            assert_eq!(sizes(text), Some(Limits::new(vec![wanted])), "{text}");
        }
        let two = |a, b| Some(Limits::new(vec![a, b]));
        assert_eq!(sizes("!=0"), two(0..0, 1..MAX));
        assert_eq!(sizes("!1mb..2mb"), two(0..MB, 2 * MB + 1..MAX));
        assert_eq!(sizes("0;>=1gb"), two(0..1, GB..MAX));
        assert_eq!(sizes("vazio;medium"), two(0..1, 100 * KB + 1..MB + 1));
        let above = 128 * MB + 1..MAX;
        assert_eq!(sizes(">enorme"), Some(Limits::new(vec![above])));
        for text in ["", ">", "<=", ".."] {
            assert_eq!(sizes(text), Some(None), "{text}");
        }
        for text in [
            "abc",
            ">1xb",
            "1mbb",
            "><1",
            "=>1",
            "-1",
            "1..x",
            "1,2,3",
            ">1mb..2mb",
            "mb",
            "1 0",
        ] {
            assert_eq!(sizes(text), None, "{text}");
        }
    }

    /// Segunda-feira, 28/12/2026, em Greenwich.
    fn calendar(month_first: bool) -> Calendar {
        let habits = Habits {
            month_first,
            week_start: 6,
        };
        let today = calendar::day(2026, 12, 28).unwrap();
        Calendar::fixed(today, habits)
    }

    fn at(year: i64, month: i64, day: i64) -> u64 {
        calendar::day(year, month, day).unwrap() as u64 * 86_400
    }

    #[test]
    fn datas_escritas_de_varios_jeitos() {
        let tomorrow = at(2026, 12, 29);
        let june = at(2024, 6, 1)..at(2024, 7, 1);
        let one = at(2024, 6, 15)..at(2024, 6, 16);
        let cases = [
            ("hoje", at(2026, 12, 28)..tomorrow),
            ("yesterday", at(2026, 12, 27)..at(2026, 12, 28)),
            ("semana", at(2026, 12, 27)..at(2027, 1, 3)),
            ("mes", at(2026, 12, 1)..at(2027, 1, 1)),
            ("year", at(2026, 1, 1)..at(2027, 1, 1)),
            ("1dia", at(2026, 12, 28)..tomorrow),
            ("7dias", at(2026, 12, 22)..tomorrow),
            ("30d", at(2026, 11, 29)..tomorrow),
            ("<30days", 1..at(2026, 11, 29)),
            ("2024", at(2024, 1, 1)..at(2025, 1, 1)),
            ("06/2024", june.clone()),
            ("6/2024", june.clone()),
            ("2024-06", june.clone()),
            ("2024-06-15", one.clone()),
            ("15/06/2024", one.clone()),
            ("15.6.2024", one.clone()),
            ("15/06/24", one.clone()),
            ("15/06/99", at(1999, 6, 15)..at(1999, 6, 16)),
            ("15/06/", at(2026, 6, 15)..at(2026, 6, 16)),
            ("28/12", at(2026, 12, 28)..tomorrow),
            ("29/12", at(2025, 12, 29)..at(2025, 12, 30)),
            ("29/02", at(2024, 2, 29)..at(2024, 3, 1)),
            (">2024", at(2025, 1, 1)..MAX),
            (">=2024", at(2024, 1, 1)..MAX),
            ("<2024", 1..at(2024, 1, 1)),
            ("<=06/2024", 1..at(2024, 7, 1)),
            ("2024..2025", at(2024, 1, 1)..at(2026, 1, 1)),
            ("06/2024..", at(2024, 6, 1)..MAX),
            ("..15.06.2024", 1..at(2024, 6, 16)),
        ];
        for (text, wanted) in cases {
            let found = dates(text, &calendar(false));
            assert_eq!(found, Some(Limits::new(vec![wanted])), "{text}");
        }
        // Antes de 1970 o índice não tem data nenhuma.
        let old = dates("1960", &calendar(false)).flatten().unwrap();
        assert!(old.0.is_empty());
        // Um arquivo sem data também não é "de outro dia".
        let other = dates("!hoje", &calendar(false)).flatten().unwrap();
        assert!(!other.has(0) && other.has(1) && !other.has(at(2026, 12, 28)));
        for text in ["", ">=", ".."] {
            assert_eq!(dates(text, &calendar(false)), Some(None), "{text}");
        }
        for text in [
            "amanha",
            "5",
            "31/02/2024",
            "13/2024",
            "2024-13",
            "20245",
            "1/2/3/4",
            "0dias",
            "7x",
            "06/15/2024",
            "//",
            "+5/06/2024",
            "2024/6/2024",
            "15/06/202",
        ] {
            assert_eq!(dates(text, &calendar(false)), None, "{text}");
        }
    }

    #[test]
    fn dia_e_mes_seguem_a_regiao() {
        let first = |text, month_first| {
            let found = dates(text, &calendar(month_first));
            found.unwrap().unwrap().0.start
        };
        assert_eq!(first("06/07/2024", false), at(2024, 7, 6));
        assert_eq!(first("06/07/2024", true), at(2024, 6, 7));
        assert_eq!(first("06/07", true), at(2026, 6, 7));
        // Com o ano na frente não há dúvida.
        assert_eq!(first("2024-07-06", true), at(2024, 7, 6));
    }

    fn texts(text: &str) -> Vec<(String, Option<What>)> {
        split(text).into_iter().map(|t| (t.text, t.what)).collect()
    }

    #[test]
    fn termos_se_juntam_ate_o_valor_acabar() {
        let one = |text: &str, what| vec![(text.to_owned(), what)];
        let size = Some(What::Size);
        for text in [
            "tamanho:>1gb",
            "tamanho: >1gb",
            "tamanho:> 1gb",
            "tamanho: > 1 gb",
        ] {
            assert_eq!(texts(text), one("tamanho:>1gb", size), "{text}");
        }
        assert_eq!(texts("SIZE:1 MB"), one("SIZE:1MB", size));
        assert_eq!(texts("data: hoje"), one("data:hoje", Some(What::Modified)));
        let two = |a: &str, what, b: &str| vec![(a.to_owned(), what), (b.to_owned(), None)];
        assert_eq!(texts("tamanho:>1 a"), two("tamanho:>1", size, "a"));
        assert_eq!(texts("tamanho:>1gb gb"), two("tamanho:>1gb", size, "gb"));
        assert_eq!(texts("tamanho: \"mb\""), two("tamanho:", size, "mb"));
        assert_eq!(
            texts("arquivo: contrato"),
            two("arquivo:", Some(What::Files), "contrato")
        );
        // Entre aspas é nome, e um disco continua sendo um disco.
        assert_eq!(texts("\"data:hoje  x\""), one("data:hoje  x", None));
        assert_eq!(texts("d: a"), two("d:", None, "a"));
        assert_eq!(split("Data:Mês")[0].value(), "mes");
        assert_eq!(texts("  "), []);
        let list = Some(What::Extension);
        assert_eq!(texts("ext: jpg; png"), one("ext:jpg;png", list));
        assert_eq!(texts("Extensão:PDF a"), two("Extensão:PDF", list, "a"));
        assert_eq!(texts("tamanho: !a"), two("tamanho:", size, "a"));
        assert_eq!(texts("tamanho:|1"), two("tamanho:", size, "1"));
    }

    /// Os termos como ficariam escritos do jeito mais simples, com tudo separado por espaços.
    fn read(text: &str) -> String {
        let show = |t: phrase::Term| {
            let (or, not) = (
                if t.is_or { "| " } else { "" },
                if t.is_not { "!" } else { "" },
            );
            format!("{or}{not}{}", t.text)
        };
        split(text)
            .into_iter()
            .map(show)
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn opcoes_e_negacao_em_qualquer_espacamento() {
        for (text, wanted) in [
            ("a|b", "a | b"),
            ("a |b| c", "a | b | c"),
            ("a b|\"c d\" e", "a b | c d e"),
            ("\"a|b\" !c", "a|b !c"),
            ("!a|!b", "!a | !b"),
            ("!\"a b\"", "!a b"),
            ("! a", "!a"),
            ("!!a", "a"),
            ("!!!a", "!a"),
            // No meio do nome ele é só uma letra.
            ("oi! a!b", "oi! a!b"),
            ("\"!a\"", "!a"),
            // A pessoa ainda não terminou de escrever.
            ("a|", "a"),
            ("a !", "a"),
            ("a | !", "a"),
            ("|a", "a"),
            ("a||b", "a | b"),
            ("! | a", "a"),
            ("|", ""),
        ] {
            assert_eq!(read(text), wanted, "{text}");
        }
        assert!(!split("\"!a\"")[0].is_not);
        assert_eq!(split("!Tamanho:>1GB|x")[0].value(), ">1gb");
    }

    #[test]
    fn extensoes_escritas_de_varios_jeitos() {
        let found = |text: &str| -> Option<Vec<Pattern>> { extensions(text).unwrap() };
        let made = |list: &[&str]| Some(list.iter().map(|e| Pattern::new(e)).collect());
        assert_eq!(found("jpg"), made(&["jpg"]));
        assert_eq!(found(".jpg;png,*.gif;"), made(&["jpg", "png", "gif"]));
        assert_eq!(found("doc*"), made(&["doc*"]));
        for text in ["", ";", ".", "*."] {
            assert_eq!(extensions(text), Some(None), "{text}");
        }
        for text in ["tar.gz", "a\\b", "jpg;c:", ">1"] {
            assert_eq!(extensions(text), None, "{text}");
        }
    }

    /// A referência cita cada palavra que a busca aceita, e tudo o que ela mostra é entendido.
    #[test]
    fn referencia_esta_em_dia() {
        let page = include_str!("../docs/busca.md").replace("\\|", "|");
        let codes: Vec<&str> = page.split('`').skip(1).step_by(2).collect();
        let known = NAMES.iter().map(|n| n.0).chain(crate::how::names());
        let known = known.chain(KINS.iter().map(|n| n.0));
        #[cfg(windows)]
        let known = known.chain(crate::local::names());
        for name in known {
            let is_cited = |code: &&str| name_at(code).is_some_and(|(cited, _)| cited == name);
            assert!(codes.iter().any(is_cited), "{name}");
        }
        for line in page.lines().filter(|line| line.starts_with("| `")) {
            let mut examples = line
                .split(" | ")
                .next()
                .unwrap()
                .split('`')
                .skip(1)
                .step_by(2);
            assert!(examples.clone().count() > 0, "{line}");
            let wrong = examples.find(|text| {
                // O que depende de abrir os arquivos não chega ao serviço.
                #[cfg(windows)]
                let parts = {
                    let now = Calendar::now(Habits::default());
                    crate::local::divide(text, crate::how::Manners::NONE, &now)
                };
                #[cfg(windows)]
                if parts.unclear.is_some() {
                    return true;
                }
                #[cfg(windows)]
                let text = &*parts.rest;
                // Os exemplos com o caminho inteiro são do Windows. No Linux ele começa na raiz.
                let text = crate::slash::test::ask(text).replace("d:/", "/");
                Query::parse(&text).unclear().is_some()
            });
            assert_eq!(wrong, None);
        }
    }

    #[test]
    fn palavra_de_parentesco_se_junta_com_as_outras() {
        let read = |name: &str| related(&simple(name).replace('-', ""));
        for (name, kin, then) in [
            ("child", Kin::Child, ""),
            ("contém", Kin::Child, ""),
            ("Child-Name", Kin::Child, ""),
            ("sibling-file-name", Kin::Sibling, "file:"),
            ("child-file-name", Kin::Child, "file:"),
            ("child-filename", Kin::Child, "file:"),
            ("child-folder", Kin::Child, "folder:"),
            ("childfilesize", Kin::Child, "file:size:"),
            ("child-folder-dm", Kin::Child, "folder:dm:"),
            ("child-filelist", Kin::Child, "filelist:"),
            ("pai-tamanho", Kin::Parent, "tamanho:"),
            ("parent-path", Kin::Parent, "path:"),
            ("parent-date-created", Kin::Parent, "datecreated:"),
            ("ancestor-attributes", Kin::Ancestor, "attributes:"),
            ("ancestor-sibling-folder", Kin::Ancestor, "siblingfolder:"),
            ("irmão-imagem", Kin::Sibling, "imagem:"),
            ("descendente-arquivo", Kin::Descendant, "arquivo:"),
        ] {
            assert_eq!(read(name), Some((kin, then.to_owned())), "{name}");
        }
        for name in [
            "paisagem",
            "parental",
            "parentalrating",
            "childish",
            "contemplar",
            "filefolder",
            "childcount5",
            "childmaxcount",
            "pai1",
            "",
        ] {
            assert_eq!(read(name), None, "{name}");
        }
        // As que já queriam dizer outra coisa continuam com ela.
        for (name, what) in [
            ("parents:", What::Depth),
            ("parentcount:", What::Depth),
            ("parent:", What::Inside),
            ("childcount:", What::Among(Kin::Child, Within::All)),
        ] {
            assert_eq!(head(name, How::default()).what, Some(what), "{name}");
        }
    }

    #[test]
    fn contagens_escritas_de_varios_jeitos() {
        for (text, has, has_not) in [
            ("5", &[5][..], &[4, 6][..]),
            (">5", &[6, 1 << 40], &[5]),
            ("<=2", &[0, 2], &[3]),
            ("2..4", &[2, 4], &[1, 5]),
            ("!=0", &[1, 9], &[0]),
            ("!2..4", &[1, 5], &[2, 4]),
            ("1;>=7", &[1, 7, 8], &[0, 2, 6]),
            ("1;", &[1], &[0, 2]),
        ] {
            let limits = counts(text).unwrap().unwrap();
            assert!(has.iter().all(|n| limits.has(*n)), "{text}");
            assert!(!has_not.iter().any(|n| limits.has(*n)), "{text}");
        }
        for text in ["", ">", "!", ";"] {
            assert_eq!(counts(text), Some(None), "{text}");
        }
        for text in ["a", "1kb", "1;a", "-1", "!!1"] {
            assert_eq!(counts(text), None, "{text}");
        }
    }

    #[test]
    fn repetidos_escritos_de_varios_jeitos() {
        let read = |text: &str| {
            let terms = split(text);
            assert_eq!(terms.len(), 1, "{text}");
            assert_eq!(terms[0].what, Some(What::Repeated), "{text}");
            terms[0].same()
        };
        for text in [
            "repetidos:",
            "Repeated:",
            "repetidos:nome;tamanho",
            "repetidos:nome; tamanho",
            "dupe:name;size",
            "dupe:SIZE,name",
        ] {
            assert_eq!(read(text), Some(Same::NAME.with(Same::SIZE)), "{text}");
        }
        for text in ["dupe:", "dupe:name", "repetidos:nome", "repetidos:nome;"] {
            assert_eq!(read(text), Some(Same::NAME), "{text}");
        }
        for text in [
            "sizedupe:",
            "size-dupe:",
            "dupe-size:",
            "dupe:size",
            "repetidos:tamanho",
        ] {
            assert_eq!(read(text), Some(Same::SIZE), "{text}");
        }
        assert_eq!(read("namepartdupe:"), Some(Same::PART));
        let both = Same::NAME.with(Same::MODIFIED);
        assert_eq!(read("repetidos:data;nome"), Some(both));
        assert_eq!(read("dupe:name;dm"), Some(both));
        for text in ["repetidos:foto", "dupe:size;foto", "sizedupe:name"] {
            assert_eq!(read(text), None, "{text}");
        }
        // O nome procurado vem depois do espaço, sem se juntar a ele.
        let what = Some(What::Repeated);
        assert_eq!(
            texts("repetidos: foto"),
            [("repetidos:".to_owned(), what), ("foto".to_owned(), None)]
        );
        assert!(says(
            "a dupe:name;size",
            What::Repeated,
            "repetidos:nome;tamanho"
        ));
        assert!(!says("a dupe:", What::Repeated, "repetidos:"));
        assert_eq!(replaced("a repetidos: b", What::Repeated, ""), "a b");
    }

    #[test]
    fn o_que_o_texto_ja_diz() {
        let size = |text, term| says(text, What::Size, term);
        assert!(size("a SIZE: > 1 GB", "tamanho:>1gb"));
        assert!(size("a data:hoje", ""));
        assert!(!size("a", "tamanho:0"));
        assert!(!size("tamanho:0", ""));
        assert!(!size("tamanho:>1gb tamanho:<2gb", "tamanho:>1gb"));
        assert!(!size("\"tamanho:0\"", "tamanho:0"));
        assert!(says("data:mes", What::Modified, "data:mês"));
        for text in ["!tamanho:0", "tamanho:0|a", "a | tamanho:0"] {
            assert!(!size(text, "tamanho:0") && !size(text, ""), "{text}");
        }
        assert!(size("a|b tamanho:0 !c", "tamanho:0"));
        for text in ["<tamanho:0>", "<tamanho:0|a>", "!<a tamanho:0>"] {
            assert!(!size(text, "tamanho:0") && !size(text, ""), "{text}");
        }
        assert!(size("<a|b> tamanho:0", "tamanho:0"));
        // O que se pede de dentro das pastas não limita a lista.
        for text in ["contém:tamanho:0", "child:<a size:0>"] {
            assert!(size(text, "") && !size(text, "tamanho:0"), "{text}");
        }
    }

    #[test]
    fn trocar_um_termo_preserva_o_resto() {
        let size = |text, term| replaced(text, What::Size, term);
        assert_eq!(size("", "tamanho:0"), "tamanho:0");
        assert_eq!(size("foto", "tamanho:0"), "foto tamanho:0");
        assert_eq!(size("a tamanho:> 1 gb b", "size:0"), "a b size:0");
        assert_eq!(size("size:1mb a tamanho:2mb", ""), "a");
        assert_eq!(size("a data:hoje", "tamanho:0"), "a data:hoje tamanho:0");
        assert_eq!(size("\"x  y\" size:1", ""), "\"x  y\"");
        assert_eq!(size("\"nota fis", "size:0"), "\"nota fis\" size:0");
        assert_eq!(size("ação size:1 é", "size:2"), "ação é size:2");
        // O termo do menu sempre limita a busca, sem herdar um `!` ou um `|` que era do antigo.
        assert_eq!(size("a !size:1 b", "size:2"), "a b size:2");
        assert_eq!(size("a | size:1", "size:2"), "a size:2");
        assert_eq!(size("size:1|a", "size:2"), "a size:2");
        assert_eq!(size("a|size:1|b c", "size:2"), "a|b c size:2");
        assert_eq!(size("size:1 | size:3 | b", ""), "b");
        assert_eq!(size("a size:1 | size:3 | b", ""), "a b");
        assert_eq!(size("a | size:1 | size:3 b", ""), "a b");
        assert_eq!(size("a | ! size:1", ""), "a");
        // Nem um que ficou solto no fim.
        assert_eq!(size("a |", "size:2"), "a size:2");
        assert_eq!(size("\"a\" !", "size:2"), "\"a\" size:2");
        assert_eq!(size("oi!", "size:2"), "oi! size:2");
        assert_eq!(size("\"a |", "size:2"), "\"a |\" size:2");
    }

    #[test]
    fn trocar_um_termo_dentro_de_um_grupo() {
        let size = |text, term| replaced(text, What::Size, term);
        assert_eq!(size("<a size:1>|b", "size:2"), "<a>|b size:2");
        assert_eq!(size("<size:1|a> b", ""), "<a> b");
        assert_eq!(size("<size:1> b", "size:2"), "b size:2");
        assert_eq!(size("a|<size:1>", ""), "a");
        assert_eq!(size("a !<<size:>1gb> size:1>", ""), "a");
        assert_eq!(size("(size:1|foto (1)) b", ""), "<foto (1)> b");
        assert_eq!(size("(a|b) size:1", ""), "(a|b)");
        // O termo novo vale para tudo, e não só para o grupo que ainda estava aberto.
        assert_eq!(size("x|<a b", "size:2"), "x|<a b> size:2");
        assert_eq!(size("x|(a|<b c |", "size:2"), "x|(a|<b c>) size:2");
        assert_eq!(size("a <", "size:2"), "a size:2");
        assert_eq!(size("child:<a size:1", "size:2"), "child:<a size:1> size:2");
        assert_eq!(size("child:size:1 size:3", "size:2"), "child:size:1 size:2");
        assert_eq!(size("child:<> size:3", ""), "child:<>");
        assert_eq!(size("foto (1", "size:2"), "foto (1 size:2");
    }
}
