//! Os termos da busca que o índice não sabe responder, porque dependem de abrir o arquivo: `conteúdo:contrato` e `largura:>1920`, por exemplo.
//!
//! O serviço nunca abre um arquivo em nome de alguém. Por isso o texto da busca é dividido aqui: o que o índice responde vai para ele, e o resto vira uma [`Expr`], que um processo da própria pessoa resolve olhando só o que já foi achado.

use crate::calendar::Calendar;
use crate::content::Coding;
use crate::fold::folded;
use crate::measure::{Measure, Test};
use crate::property;
use std::ops::Range;

/// Uma coisa que só se sabe abrindo o arquivo.
#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    /// Ter este texto dentro, já em minúsculas e sem acento.
    Content(Coding, Vec<u8>),
    /// Ter esta propriedade com um valor assim.
    Fact(String, Test),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Want(Want),
    Not(Box<Expr>),
    All(Vec<Expr>),
    Any(Vec<Expr>),
}

/// O que se sabe de um arquivo sobre uma exigência.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Known {
    /// Ainda não se olhou.
    Pending,
    /// Não há como saber: a pessoa não pode ler o arquivo, ou ele está só na nuvem. O contrário também não se sabe.
    Never,
    Yes,
    No,
}

impl Expr {
    /// O que já dá para dizer com o que se sabe até agora. Muitas vezes a resposta sai antes de olhar tudo.
    pub fn judge(&self, know: &mut dyn FnMut(&Want) -> Known) -> Known {
        let join = |all: &[Expr], ends: Known, know: &mut dyn FnMut(&Want) -> Known| {
            let mut out = if ends == Known::No {
                Known::Yes
            } else {
                Known::No
            };
            for part in all {
                match part.judge(know) {
                    end if end == ends => return ends,
                    Known::Pending => out = Known::Pending,
                    Known::Never if out != Known::Pending => out = Known::Never,
                    _ => {}
                }
            }
            out
        };
        match self {
            Self::Want(want) => know(want),
            Self::Not(inner) => match inner.judge(know) {
                Known::Yes => Known::No,
                Known::No => Known::Yes,
                other => other,
            },
            Self::All(all) => join(all, Known::No, know),
            Self::Any(any) => join(any, Known::Yes, know),
        }
    }

    /// Cada exigência que há aqui dentro.
    pub fn wants<'a>(&'a self, see: &mut dyn FnMut(&'a Want)) {
        match self {
            Self::Want(want) => see(want),
            Self::Not(inner) => inner.wants(see),
            Self::All(all) | Self::Any(all) => all.iter().for_each(|part| part.wants(see)),
        }
    }
}

/// O texto da busca separado entre quem o responde.
#[derive(Debug, Default, PartialEq)]
pub struct Parts {
    /// O que vai para o serviço.
    pub rest: String,
    pub wants: Option<Expr>,
    /// O trecho que não deu para entender, e se foi por misturar os dois lados num `|`.
    pub unclear: Option<String>,
    pub is_mixed: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Name {
    Content(Coding),
    Fact(&'static str, Measure),
    /// `propriedade:System.Author:maria`, para as que não têm uma palavra só delas.
    Any,
}

const fn text(field: &'static str) -> Name {
    Name::Fact(field, Measure::Text)
}

const fn count(field: &'static str) -> Name {
    Name::Fact(field, Measure::Number)
}

/// Como em `terms.rs`, as palavras valem nas duas línguas, e são as do Everything onde ele tem uma.
const NAMES: [(&str, Name); 108] = [
    ("content", Name::Content(Coding::Any)),
    ("conteudo", Name::Content(Coding::Any)),
    ("utf8content", Name::Content(Coding::Utf8)),
    ("utf16content", Name::Content(Coding::Utf16)),
    ("utf16becontent", Name::Content(Coding::Utf16Big)),
    ("ansicontent", Name::Content(Coding::Ansi)),
    ("asciicontent", Name::Content(Coding::Ansi)),
    ("unicodecontent", Name::Content(Coding::Utf16)),
    ("propriedade", Name::Any),
    ("property", Name::Any),
    ("prop", Name::Any),
    ("runcount", count(property::RUNS)),
    ("aberturas", count(property::RUNS)),
    ("daterun", Name::Fact(property::LAST_RUN, Measure::Date)),
    ("dr", Name::Fact(property::LAST_RUN, Measure::Date)),
    ("aberto", Name::Fact(property::LAST_RUN, Measure::Date)),
    ("width", count(property::WIDTH)),
    ("largura", count(property::WIDTH)),
    ("height", count(property::HEIGHT)),
    ("altura", count(property::HEIGHT)),
    (
        "dimensions",
        Name::Fact(property::DIMENSIONS, Measure::Dimensions),
    ),
    (
        "dimensoes",
        Name::Fact(property::DIMENSIONS, Measure::Dimensions),
    ),
    ("bitdepth", count("System.Image.BitDepth")),
    ("profundidade", count("System.Image.BitDepth")),
    ("orientation", text("System.Photo.Orientation")),
    ("orientacao", text("System.Photo.Orientation")),
    ("camera", text("System.Photo.CameraModel")),
    ("cameramodel", text("System.Photo.CameraModel")),
    ("cameramaker", text("System.Photo.CameraManufacturer")),
    ("fabricante", text("System.Photo.CameraManufacturer")),
    ("lens", text("System.Photo.LensModel")),
    ("lente", text("System.Photo.LensModel")),
    ("iso", count("System.Photo.ISOSpeed")),
    ("aperture", count("System.Photo.FNumber")),
    ("fnumber", count("System.Photo.FNumber")),
    ("abertura", count("System.Photo.FNumber")),
    ("exposure", count("System.Photo.ExposureTime")),
    ("exposicao", count("System.Photo.ExposureTime")),
    ("focallength", count("System.Photo.FocalLength")),
    ("distanciafocal", count("System.Photo.FocalLength")),
    (
        "datetaken",
        Name::Fact("System.Photo.DateTaken", Measure::Date),
    ),
    ("dt", Name::Fact("System.Photo.DateTaken", Measure::Date)),
    (
        "tirada",
        Name::Fact("System.Photo.DateTaken", Measure::Date),
    ),
    (
        "duration",
        Name::Fact("System.Media.Duration", Measure::Duration),
    ),
    (
        "length",
        Name::Fact("System.Media.Duration", Measure::Duration),
    ),
    (
        "duracao",
        Name::Fact("System.Media.Duration", Measure::Duration),
    ),
    ("bitrate", Name::Fact(property::BITRATE, Measure::Bitrate)),
    (
        "taxadebits",
        Name::Fact(property::BITRATE, Measure::Bitrate),
    ),
    ("samplerate", count("System.Audio.SampleRate")),
    ("amostragem", count("System.Audio.SampleRate")),
    ("channels", count("System.Audio.ChannelCount")),
    ("canais", count("System.Audio.ChannelCount")),
    (
        "framerate",
        Name::Fact("System.Video.FrameRate", Measure::Frames),
    ),
    ("fps", Name::Fact("System.Video.FrameRate", Measure::Frames)),
    (
        "quadros",
        Name::Fact("System.Video.FrameRate", Measure::Frames),
    ),
    ("title", text("System.Title")),
    ("titulo", text("System.Title")),
    ("artist", text("System.Music.Artist")),
    ("artista", text("System.Music.Artist")),
    ("albumartist", text("System.Music.AlbumArtist")),
    ("artistadoalbum", text("System.Music.AlbumArtist")),
    ("album", text("System.Music.AlbumTitle")),
    ("composer", text("System.Music.Composer")),
    ("compositor", text("System.Music.Composer")),
    ("genre", text("System.Music.Genre")),
    ("genero", text("System.Music.Genre")),
    ("track", count("System.Music.TrackNumber")),
    ("faixa", count("System.Music.TrackNumber")),
    ("year", count("System.Media.Year")),
    ("ano", count("System.Media.Year")),
    ("director", text("System.Video.Director")),
    ("diretor", text("System.Video.Director")),
    ("comment", text("System.Comment")),
    ("comentario", text("System.Comment")),
    ("author", text("System.Author")),
    ("autor", text("System.Author")),
    ("subject", text("System.Subject")),
    ("assunto", text("System.Subject")),
    ("tags", text("System.Keywords")),
    ("tag", text("System.Keywords")),
    ("keywords", text("System.Keywords")),
    ("marcas", text("System.Keywords")),
    ("category", text("System.Category")),
    ("categoria", text("System.Category")),
    ("rating", count("System.SimpleRating")),
    ("estrelas", count("System.SimpleRating")),
    ("pages", count("System.Document.PageCount")),
    ("paginas", count("System.Document.PageCount")),
    ("words", count("System.Document.WordCount")),
    ("palavras", count("System.Document.WordCount")),
    ("slides", count("System.Document.SlideCount")),
    ("company", text("System.Company")),
    ("empresa", text("System.Company")),
    ("copyright", text("System.Copyright")),
    ("product", text("System.Software.ProductName")),
    ("produto", text("System.Software.ProductName")),
    ("description", text("System.FileDescription")),
    ("descricao", text("System.FileDescription")),
    ("version", text("System.FileVersion")),
    ("fileversion", text("System.FileVersion")),
    ("versao", text("System.FileVersion")),
    ("productversion", text("System.Software.ProductVersion")),
    ("versaodoproduto", text("System.Software.ProductVersion")),
    ("crc32", text(property::CRC32)),
    ("crc", text(property::CRC32)),
    ("md5", text(property::MD5)),
    ("sha1", text(property::SHA1)),
    ("sha256", text(property::SHA256)),
];

/// A propriedade que esta palavra pergunta, para pedi-la também como coluna. O traço não conta, porque na linha de comando é comum escrever `date-taken`.
pub fn field_of(word: &str) -> Option<&'static str> {
    let word = folded(word.replace('-', "").as_bytes());
    NAMES.iter().find_map(|name| match name.1 {
        Name::Fact(field, _) if name.0.as_bytes() == word => Some(field),
        _ => None,
    })
}

/// A palavra antes do `:` no começo deste texto, se for uma das daqui, e o tamanho dela com o `:`.
fn name_at(text: &str) -> Option<(Name, usize)> {
    let is_other = |c: char| !c.is_alphanumeric() && c != '-' && c != '_';
    let end = text
        .find(is_other)
        .filter(|end| text[*end..].starts_with(':'))?;
    let word = folded(&text.as_bytes()[..end]);
    let found = NAMES.iter().find(|name| name.0.as_bytes() == word)?;
    Some((found.1, end + 1))
}

/// Um termo ou um grupo, e quem o responde.
enum Node {
    /// Fica no texto que vai para o serviço.
    Other,
    /// `None` se a pessoa ainda não escreveu o valor.
    Local(Option<Expr>),
    /// Um pouco de cada, e aí nenhum dos dois lados consegue responder sozinho.
    Mixed(Range<usize>),
    /// O valor não faz sentido, como em `largura:azul`.
    Odd(Range<usize>),
}

struct Scan<'a> {
    text: &'a str,
    at: usize,
    calendar: &'a Calendar,
}

/// O que fecha um grupo.
type End = Option<char>;

impl Scan<'_> {
    fn left(&self) -> &str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.left().chars().next()
    }

    fn skip_spaces(&mut self) {
        self.at = self.text.len() - self.left().trim_start().len();
    }

    /// Lê até o fim do texto ou do grupo. Cada exigência vem com o lugar dela no texto; as que um `|` liga são uma só.
    fn clauses(&mut self, end: End) -> Vec<(Range<usize>, Node)> {
        let mut out: Vec<(Range<usize>, Vec<Node>)> = Vec::new();
        let (mut is_or, mut is_not, mut start) = (false, false, None);
        loop {
            self.skip_spaces();
            let Some(c) = self.peek() else {
                break;
            };
            let here = self.at;
            if Some(c) == end {
                self.at += 1;
                break;
            }
            match c {
                '|' => {
                    self.at += 1;
                    (is_or, is_not, start) = (!out.is_empty(), false, None);
                    continue;
                }
                '!' => {
                    self.at += 1;
                    start.get_or_insert(here);
                    is_not = !is_not;
                    continue;
                }
                _ => {}
            }
            let node = match self.node(c, end) {
                Node::Local(Some(expr)) if is_not => Node::Local(Some(Expr::Not(Box::new(expr)))),
                node => node,
            };
            let place = start.take().unwrap_or(here)..self.at;
            match out.last_mut().filter(|_| is_or) {
                Some(last) => {
                    last.0.end = place.end;
                    last.1.push(node);
                }
                None => out.push((place, vec![node])),
            }
            (is_or, is_not) = (false, false);
        }
        let join = |(place, nodes)| (Range::clone(&place), any(place, nodes));
        out.into_iter().map(join).collect()
    }

    fn node(&mut self, first: char, end: End) -> Node {
        let close = match first {
            '<' => Some('>'),
            // O parêntese é uma letra comum em nome de arquivo. Aqui ele só junta quando vem antes de um termo destes.
            '(' if self.opens_group() => Some(')'),
            _ => None,
        };
        if close.is_some() {
            let start = self.at;
            self.at += 1;
            let inner = self.clauses(close);
            return all(
                start..self.at,
                inner.into_iter().map(|clause| clause.1).collect(),
            );
        }
        if let Some((name, len)) = name_at(self.left()) {
            let start = self.at;
            self.at += len;
            self.skip_spaces();
            let mut value = self.value(end);
            // Como em `largura:> 1920`, do jeito que `tamanho:` também aceita.
            if value.ends_with(['>', '<', '=']) {
                self.skip_spaces();
                value += &self.value(end);
            }
            return match read(name, &value, self.calendar) {
                Some(want) => Node::Local(want.map(Expr::Want)),
                None => Node::Odd(start..self.at),
            };
        }
        self.value(end);
        Node::Other
    }

    fn opens_group(&self) -> bool {
        let inner = |c: char| "(<!".contains(c) || c.is_whitespace();
        name_at(self.left().trim_start_matches(inner)).is_some()
    }

    /// Uma palavra, ou o que está entre aspas. As aspas saem, e uma que não fecha vai até o fim.
    fn value(&mut self, end: End) -> String {
        let mut out = String::new();
        let (mut is_quoted, mut before) = (false, ' ');
        while let Some(c) = self.peek() {
            // Em `<tamanho:>1gb a>` o primeiro `>` é uma comparação.
            let is_sign = c == '>' && [':', '<', '>', '='].contains(&before);
            let is_end = c.is_whitespace() || c == '|' || (Some(c) == end && !is_sign);
            if is_end && !is_quoted {
                break;
            }
            self.at += c.len_utf8();
            before = c;
            match c {
                '"' => is_quoted = !is_quoted,
                _ => out.push(c),
            }
        }
        out
    }
}

/// O primeiro `None` quer dizer que não deu para entender o valor, e o de dentro que a pessoa ainda não o escreveu.
fn read(name: Name, value: &str, calendar: &Calendar) -> Option<Option<Want>> {
    let fact = |field: &str, measure: Measure, value: &str| {
        let test = measure.read(value, calendar)?;
        Some(test.map(|test| Want::Fact(field.to_owned(), test)))
    };
    match name {
        Name::Content(coding) => {
            let text = folded(value.as_bytes());
            Some((!text.is_empty()).then_some(Want::Content(coding, text)))
        }
        Name::Fact(field, measure) => fact(field, measure, value),
        Name::Any => {
            let Some((field, value)) = value.split_once(['=', ':']) else {
                return Some(None);
            };
            let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-';
            if field.is_empty() || field.len() > property::LONGEST || !field.chars().all(is_plain) {
                return None;
            }
            fact(field, Measure::Any, value)
        }
    }
}

fn any(place: Range<usize>, nodes: Vec<Node>) -> Node {
    join(place, nodes, Expr::Any)
}

fn all(place: Range<usize>, nodes: Vec<Node>) -> Node {
    join(place, nodes, Expr::All)
}

fn join(place: Range<usize>, mut nodes: Vec<Node>, make: fn(Vec<Expr>) -> Expr) -> Node {
    if nodes.len() == 1 {
        return nodes.remove(0);
    }
    let mut out = Vec::new();
    let (mut has_other, mut has_local) = (false, false);
    for node in nodes {
        match node {
            Node::Other => has_other = true,
            Node::Local(expr) => {
                has_local = true;
                out.extend(expr);
            }
            Node::Mixed(place) => return Node::Mixed(place),
            Node::Odd(place) => return Node::Odd(place),
        }
    }
    match (has_other, has_local) {
        (true, true) => Node::Mixed(place),
        (_, false) => Node::Other,
        _ => Node::Local(match out.len() {
            0 | 1 => out.pop(),
            _ => Some(make(out)),
        }),
    }
}

/// Separa o que o serviço responde do que é preciso abrir os arquivos para saber.
pub fn divide(text: &str, calendar: &Calendar) -> Parts {
    let mut scan = Scan {
        text,
        at: 0,
        calendar,
    };
    let clauses = scan.clauses(None);
    if clauses.iter().all(|clause| matches!(clause.1, Node::Other)) {
        return Parts {
            rest: text.to_owned(),
            ..Default::default()
        };
    }
    let mut out = Parts::default();
    let mut wants = Vec::new();
    for (place, node) in clauses {
        match node {
            Node::Other => {
                if !out.rest.is_empty() {
                    out.rest.push(' ');
                }
                out.rest.push_str(&text[place]);
            }
            Node::Local(expr) => wants.extend(expr),
            Node::Mixed(place) => {
                out.is_mixed |= out.unclear.is_none();
                out.unclear.get_or_insert(text[place].to_owned());
            }
            Node::Odd(place) => {
                out.unclear.get_or_insert(text[place].to_owned());
            }
        }
    }
    out.wants = match wants.len() {
        0 | 1 => wants.pop(),
        _ => Some(Expr::All(wants)),
    };
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A exigência escrita de um jeito só, para comparar.
    fn show(expr: &Expr) -> String {
        let many = |all: &[Expr], sign: &str| {
            let all: Vec<String> = all.iter().map(show).collect();
            format!("({})", all.join(sign))
        };
        match expr {
            Expr::Want(Want::Content(coding, text)) => {
                let text = String::from_utf8_lossy(text);
                match coding {
                    Coding::Any => text.into_owned(),
                    other => format!("{other:?}:{text}"),
                }
            }
            Expr::Want(Want::Fact(field, _)) => field.clone(),
            Expr::Not(inner) => format!("!{}", show(inner)),
            Expr::All(all) => many(all, " "),
            Expr::Any(any) => many(any, "|"),
        }
    }

    fn divide(text: &str) -> Parts {
        super::divide(text, &Calendar::now(Default::default()))
    }

    fn parts(text: &str) -> (String, String) {
        let parts = divide(text);
        assert_eq!(parts.unclear, None, "{text}");
        let wants = parts.wants.as_ref().map_or_else(String::new, show);
        (parts.rest, wants)
    }

    #[test]
    fn cada_termo_vai_para_quem_sabe_responder() {
        for (text, rest, wants) in [
            ("foto ext:jpg", "foto ext:jpg", ""),
            ("  foto   |  x ", "  foto   |  x ", ""),
            ("content:contrato", "", "contrato"),
            ("Conteúdo:AÇÃO ext:txt", "ext:txt", "acao"),
            ("a conteudo:\"duas palavras\" b", "a b", "duas palavras"),
            ("content: solto resto", "resto", "solto"),
            ("content:a content:b", "", "(a b)"),
            ("content:a|content:b c", "c", "(a|b)"),
            ("content:a | content:b | content:c", "", "(a|b|c)"),
            ("x !content:a", "x", "!a"),
            ("!!content:a", "", "a"),
            ("utf8content:a utf16content:b", "", "(Utf8:a Utf16:b)"),
            ("ansicontent:a", "", "Ansi:a"),
            // Grupos.
            ("<content:a content:b>|content:c d", "d", "((a b)|c)"),
            ("!<content:a|content:b>", "", "!(a|b)"),
            ("(content:a | content:b) d", "d", "(a|b)"),
            ("<a|b> content:c", "<a|b>", "c"),
            ("<size:>1gb a> content:c", "<size:>1gb a>", "c"),
            ("foto (1).jpg content:c", "foto (1).jpg", "c"),
            // Entre aspas é um texto, e não um termo.
            ("\"content:a\" b", "\"content:a\" b", ""),
            (
                "c:\\\"program files\"\\x content:a",
                "c:\\\"program files\"\\x",
                "a",
            ),
            // A pessoa ainda está escrevendo.
            ("a content:", "a", ""),
            ("a !content:", "a", ""),
            ("a content:\"dua", "a", "dua"),
            ("content:a|", "", "a"),
            ("content:a|content:", "", "a"),
            ("content:\"\"", "", ""),
            ("", "", ""),
            // Propriedades.
            ("Largura:>1920 ext:jpg", "ext:jpg", "Snout.Width"),
            ("largura:> 1920 ext:jpg", "ext:jpg", "Snout.Width"),
            ("a largura:", "a", ""),
            ("a largura:>", "a", ""),
            (
                "artist:\"pink floyd\" content:x",
                "",
                "(System.Music.Artist x)",
            ),
            ("!artista:queen", "", "!System.Music.Artist"),
            ("prop:System.Author=maria", "", "System.Author"),
            ("propriedade:System.Author:maria", "", "System.Author"),
            ("prop:System.Author", "", ""),
            ("md5:9e107d9d", "", "Snout.MD5"),
            ("aberturas:>3 aberto:hoje", "", "(Snout.Runs Snout.LastRun)"),
        ] {
            assert_eq!(parts(text), (rest.to_owned(), wants.to_owned()), "{text}");
        }
    }

    /// Um lado do `|` só o serviço sabe e o outro só quem abre o arquivo, e nenhum dos dois consegue juntar.
    #[test]
    fn opcao_que_mistura_os_dois_nao_e_entendida() {
        for (text, wrong) in [
            ("foto|content:a", "foto|content:a"),
            ("x content:a | foto y", "content:a | foto"),
            ("b <foto content:a>", "<foto content:a>"),
        ] {
            let parts = divide(text);
            assert_eq!(parts.unclear.as_deref(), Some(wrong), "{text}");
            assert!(parts.is_mixed, "{text}");
        }
    }

    #[test]
    fn valor_sem_sentido_e_apontado() {
        for (text, wrong) in [
            ("foto largura:azul", "largura:azul"),
            ("a duração:\"dez minutos\" b", "duração:\"dez minutos\""),
            ("x|largura:azul", "largura:azul"),
            ("prop:\\=a", "prop:\\=a"),
        ] {
            let parts = divide(text);
            assert_eq!(parts.unclear.as_deref(), Some(wrong), "{text}");
            assert!(!parts.is_mixed, "{text}");
        }
    }

    /// Uma palavra que valesse duas coisas dependeria da ordem da lista.
    #[test]
    fn cada_palavra_aparece_uma_vez_e_do_jeito_que_e_procurada() {
        for (at, (word, _)) in NAMES.iter().enumerate() {
            assert_eq!(folded(word.as_bytes()), word.as_bytes());
            assert!(NAMES[..at].iter().all(|other| other.0 != *word), "{word}");
        }
    }

    #[test]
    fn resposta_sai_assim_que_da_para_saber() {
        use Known::*;
        let judge = |text: &str, known: &[(&str, Known)]| {
            divide(text).wants.unwrap().judge(&mut |want| {
                let Want::Content(_, text) = want else {
                    unreachable!();
                };
                let found = known.iter().find(|k| k.0.as_bytes() == text);
                found.map_or(Pending, |k| k.1)
            })
        };
        let all = "content:a content:b";
        assert_eq!(judge(all, &[("a", No)]), No);
        assert_eq!(judge(all, &[("a", Yes)]), Pending);
        assert_eq!(judge(all, &[("a", Yes), ("b", Yes)]), Yes);
        assert_eq!(judge(all, &[("a", Never)]), Pending);
        assert_eq!(judge(all, &[("a", Never), ("b", No)]), No);
        assert_eq!(judge(all, &[("a", Never), ("b", Yes)]), Never);
        let any = "content:a|content:b";
        assert_eq!(judge(any, &[("a", Yes)]), Yes);
        assert_eq!(judge(any, &[("a", No)]), Pending);
        assert_eq!(judge(any, &[("a", No), ("b", No)]), No);
        // De um arquivo que não dá para ler também não se diz que ele não tem o texto.
        assert_eq!(judge("!content:a", &[("a", Never)]), Never);
        assert_eq!(judge("!content:a", &[("a", No)]), Yes);
    }
}
