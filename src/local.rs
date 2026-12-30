//! The search terms the index cannot answer, because they depend on opening the file: `conteúdo:contrato` and `largura:>1920`, for example.
//!
//! The service never opens a file on anyone's behalf. So the search text is split here: what the index answers goes to the service, and the rest becomes an [`Expr`], which a process of the user's own resolves by looking only at what has already been found.

use crate::calendar::Calendar;
use crate::fold::folded;
use crate::how::{How, Manners};
use crate::measure::{Measure, Test};
use crate::needle::Needle;
use crate::phrase::{self, Open, Piece, Term};
use crate::property;
use crate::terms::{Local, What};
use std::ops::Range;

/// How to read the file's characters.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Coding {
    /// Work it out from the file itself, skip what is not text and open documents.
    #[default]
    Any,
    Ansi,
    Utf8,
    Utf16,
    /// With the two bytes of each character swapped.
    Utf16Big,
}

/// Something that can only be known by opening the file.
#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    /// Having this text inside.
    Content(Coding, Needle),
    /// Having this property with a value like this.
    Fact(String, Test),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Want(Want),
    Not(Box<Expr>),
    All(Vec<Expr>),
    Any(Vec<Expr>),
}

/// What is known about a file regarding a requirement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Known {
    /// Not looked at yet.
    Pending,
    /// There is no way to know: the user cannot read the file, or it is only in the cloud. The opposite is not known either.
    Never,
    Yes,
    No,
}

impl Expr {
    /// What can already be said with what is known so far. Often the answer comes out before looking at everything.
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

    /// Each requirement in here.
    pub fn wants<'a>(&'a self, see: &mut dyn FnMut(&'a Want)) {
        match self {
            Self::Want(want) => see(want),
            Self::Not(inner) => inner.wants(see),
            Self::All(all) | Self::Any(all) => all.iter().for_each(|part| part.wants(see)),
        }
    }
}

/// The search text split by who answers it.
#[derive(Debug, Default, PartialEq)]
pub struct Parts {
    /// What goes to the service.
    pub rest: String,
    pub wants: Option<Expr>,
    /// The stretch that could not be understood, and whether it was because it joins the two sides in a way neither of them answers.
    pub unclear: Option<String>,
    pub is_mixed: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Name {
    Content(Coding),
    Fact(&'static str, Measure),
    /// `propriedade:System.Author:maria`, for the ones that have no word of their own.
    Any,
}

const fn text(field: &'static str) -> Name {
    Name::Fact(field, Measure::Text)
}

const fn count(field: &'static str) -> Name {
    Name::Fact(field, Measure::Number)
}

/// As in `terms.rs`, the words work in both languages, and are Everything's where it has one.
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
    ("profundidadedecor", count("System.Image.BitDepth")),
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

/// The property this word asks about, to request it as a column too. The hyphen does not count, because on the command line people often write `date-taken`.
pub fn field_of(word: &str) -> Option<&'static str> {
    let word = folded(word.replace('-', "").as_bytes());
    NAMES.iter().find_map(|name| match name.1 {
        Name::Fact(field, _) if name.0.as_bytes() == word => Some(field),
        _ => None,
    })
}

#[cfg(test)]
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    NAMES.iter().map(|name| name.0)
}

/// What the grammar needs to know about the word, written in lowercase, without accents or hyphens. `None` if it does not belong here.
pub(crate) fn known(word: &str) -> Option<Local> {
    let at = NAMES.iter().position(|name| name.0 == word)?;
    Some(Local {
        at: at as u8,
        is_text: !matches!(NAMES[at].1, Name::Fact(_, measure) if measure.compares()),
        compares: match NAMES[at].1 {
            Name::Content(_) => false,
            Name::Fact(_, measure) => measure.compares(),
            Name::Any => true,
        },
    })
}

/// A term or a group, and who answers it.
enum Node {
    /// Stays as it is in the text that goes to the service.
    Other,
    /// `None` if the user has not written the value yet.
    Local(Option<Expr>),
    /// Both things together: the service answers this text, and of what it finds, what passes the requirement stays.
    Split(String, Option<Expr>),
    Wrong(Wrong),
}

/// What cannot be answered.
enum Wrong {
    /// A bit of each, and then neither side can do it alone.
    Mixed(Range<usize>),
    /// The value makes no sense, as in `largura:azul`.
    Odd(Range<usize>),
}

/// What a space separates: a term, a group or the ones a `|` joins.
struct Clause {
    place: Range<usize>,
    node: Node,
    /// Its last piece.
    last: usize,
}

struct Scan<'a> {
    text: &'a str,
    pieces: Vec<Piece>,
    at: usize,
    calendar: &'a Calendar,
    /// How many parentheses the read is inside.
    kins: usize,
    /// The first term that looks at the whole list, such as `repetidos:`, and the first that opens files.
    late: Option<Range<usize>>,
    local: Option<Range<usize>>,
}

/// This term depends on which others the search found, and the search only ends after the files are read.
fn is_late(what: What) -> bool {
    matches!(
        what,
        What::Repeated
            | What::Unique
            | What::Distinct
            | What::Copies
            | What::CopiesFrom
            | What::CopiesUpTo
            | What::CopyIn
            | What::PerGroup
            | What::Count
    )
}

impl Scan<'_> {
    /// Reads to the end of the text or of the group, and says where it ends.
    fn clauses(&mut self) -> (Vec<Clause>, usize) {
        let mut out: Vec<(Range<usize>, Vec<Node>, usize)> = Vec::new();
        let mut end = self.text.len();
        while let Some(piece) = self.pieces.get(self.at) {
            let (at, is_or, place) = (self.at, piece.is_or(), piece.place().clone());
            self.at += 1;
            let (place, node) = match piece {
                Piece::Close(place) => {
                    end = place.end;
                    break;
                }
                Piece::Term(_) => {
                    let node = self.term(at);
                    (place, node)
                }
                Piece::Open(_) => {
                    let (inner, end) = self.inside(at);
                    let place = place.start..end;
                    let node = self.group(at, inner, place.clone());
                    (place, node)
                }
            };
            match out.last_mut().filter(|_| is_or) {
                Some(last) => {
                    last.0.end = place.end;
                    last.1.push(node);
                    last.2 = self.at - 1;
                }
                None => out.push((place, vec![node], self.at - 1)),
            }
        }
        let join = |(place, nodes, last)| Clause {
            node: any(Range::clone(&place), nodes),
            place,
            last,
        };
        (out.into_iter().map(join).collect(), end)
    }

    fn inside(&mut self, at: usize) -> (Vec<Clause>, usize) {
        let is_kin = matches!(&self.pieces[at], Piece::Open(open) if open.kin.is_some());
        self.kins += is_kin as usize;
        let inside = self.clauses();
        self.kins -= is_kin as usize;
        inside
    }

    fn term(&mut self, at: usize) -> Node {
        let Piece::Term(term) = &self.pieces[at] else {
            return Node::Other;
        };
        let place = self.pieces[at].place();
        let Some(What::Local(local)) = term.what else {
            if self.kins == 0 && term.what.is_some_and(is_late) {
                self.late.get_or_insert(place.clone());
            }
            return Node::Other;
        };
        let name = NAMES[local.at as usize].1;
        // In `conteúdo:<a b>` the group is not the value, and searching for its names would be answering something else.
        if term.raw().is_empty()
            && let Some(Piece::Open(open)) = self.pieces.get(at + 1)
            && self.pieces[at + 1].place().start == place.end
            && open.kin.is_none()
        {
            return Node::Wrong(Wrong::Odd(place.start..self.end_of(at + 1)));
        }
        let Some(want) = read(name, term, self.calendar) else {
            return Node::Wrong(Wrong::Odd(place.clone()));
        };
        let Some(want) = want else {
            return Node::Local(None);
        };
        self.local.get_or_insert(place.clone());
        let (expr, asking) = (Expr::Want(want), term.how.asking());
        match (term.is_not, asking.is_empty()) {
            (false, true) => Node::Local(Some(expr)),
            (true, true) => Node::Local(Some(Expr::Not(Box::new(expr)))),
            (false, false) => Node::Split(asking, Some(expr)),
            (true, false) => Node::Wrong(Wrong::Mixed(place.clone())),
        }
    }

    /// Where the group this piece opens ends.
    fn end_of(&self, open: usize) -> usize {
        let mut depth = 0;
        for piece in &self.pieces[open..] {
            match piece {
                Piece::Open(_) => depth += 1,
                Piece::Close(_) => depth -= 1,
                Piece::Term(_) => {}
            }
            if depth == 0 {
                return piece.place().end;
            }
        }
        self.text.len()
    }

    fn group(&self, at: usize, inner: Vec<Clause>, place: Range<usize>) -> Node {
        let Piece::Open(Open { is_not, kin, .. }) = &self.pieces[at] else {
            return Node::Other;
        };
        if inner
            .iter()
            .all(|clause| matches!(clause.node, Node::Other))
        {
            return Node::Other;
        }
        let sum = match self.sum(inner) {
            Ok(sum) => sum,
            Err(wrong) => return Node::Wrong(wrong),
        };
        // The service is the one that knows what is in a folder, and it opens nothing.
        if kin.is_some() {
            return Node::Wrong(Wrong::Mixed(place));
        }
        match sum {
            (None, None) => Node::Local(None),
            (None, Some(expr)) if *is_not => Node::Local(Some(Expr::Not(Box::new(expr)))),
            (None, expr) => Node::Local(expr),
            (Some(_), Some(_)) if *is_not => Node::Wrong(Wrong::Mixed(place)),
            (Some(rest), expr) => {
                let open = self.pieces[at].place();
                let signs = &self.text[open.start..open.end - 1];
                Node::Split(format!("{signs}<{rest}>"), expr)
            }
        }
    }

    /// What these ask together: the text the service answers, if there is any, and the requirement. The error is the first one that cannot be answered.
    fn sum(&self, clauses: Vec<Clause>) -> Result<(Option<String>, Option<Expr>), Wrong> {
        let mut rest: Option<String> = None;
        let (mut wants, mut last) = (Vec::new(), None);
        for clause in clauses {
            let text = match clause.node {
                Node::Other => self.text[clause.place].to_owned(),
                Node::Local(expr) => {
                    wants.extend(expr);
                    continue;
                }
                Node::Split(text, expr) => {
                    wants.extend(expr);
                    text
                }
                Node::Wrong(wrong) => return Err(wrong),
            };
            rest = Some(match rest {
                None => text,
                Some(before) => {
                    // Without what was between the two, a `tamanho:1` would take the following `gb` for itself.
                    let next = text.split_whitespace().next().unwrap_or_default();
                    let is_open = |at: usize| match &self.pieces[at] {
                        Piece::Term(term) => term.goes_on(next),
                        _ => false,
                    };
                    if last.is_some_and(is_open) {
                        format!("<{before}> {text}")
                    } else {
                        format!("{before} {text}")
                    }
                }
            });
            last = Some(clause.last);
        }
        let wants = match wants.len() {
            0 | 1 => wants.pop(),
            _ => Some(Expr::All(wants)),
        };
        Ok((rest, wants))
    }
}

/// The first `None` means the value could not be understood, and the inner one that the user has not written it yet.
fn read(name: Name, term: &Term, calendar: &Calendar) -> Option<Option<Want>> {
    let (value, how) = (term.raw(), &term.how);
    let fact = |field: &str, measure: Measure, value: &str| {
        let plain = How::default();
        // A checksum is always written the same way, and the way of comparing has nothing to change in it.
        let how = if property::is_sum(field) { &plain } else { how };
        let test = measure.read(value, how, calendar)?;
        Some(test.map(|test| Want::Fact(field.to_owned(), test)))
    };
    match name {
        Name::Content(coding) => {
            let needle = Needle::new(value, how)?;
            Some(needle.map(|needle| Want::Content(coding, needle)))
        }
        Name::Fact(field, measure) => fact(field, measure, value),
        Name::Any => {
            let Some(at) = value.find(['=', ':', '<', '>']) else {
                return Some(None);
            };
            let (field, value) = value.split_at(at);
            let value = value.strip_prefix([':', '=']).unwrap_or(value);
            let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-';
            if field.is_empty() || field.len() > property::LONGEST || !field.chars().all(is_plain) {
                return None;
            }
            fact(field, Measure::Any, value)
        }
    }
}

/// One of these is enough.
fn any(place: Range<usize>, mut nodes: Vec<Node>) -> Node {
    if nodes.len() == 1 {
        return nodes.remove(0);
    }
    let (mut wants, mut has_other, mut has_local) = (Vec::new(), false, false);
    // What the service answers has to be the same in all of them, as in `imagem:<largura:>1000|altura:>1000>`.
    let mut rests: Vec<String> = Vec::new();
    let mut count = 0;
    for node in nodes {
        match node {
            Node::Other => has_other = true,
            Node::Local(expr) => {
                has_local = true;
                count += expr.is_some() as usize;
                wants.extend(expr);
            }
            Node::Split(rest, Some(expr)) => {
                count += 1;
                rests.push(rest);
                wants.push(expr);
            }
            // What would open the files still has to be written, and what is already written belongs to the service.
            Node::Split(_, None) => (has_other, has_local) = (true, true),
            Node::Wrong(wrong) => return Node::Wrong(wrong),
        }
    }
    let is_shared = rests.len() == count && rests.iter().all(|rest| *rest == rests[0]);
    if has_other && (has_local || !rests.is_empty()) || !(rests.is_empty() || is_shared) {
        return Node::Wrong(Wrong::Mixed(place));
    }
    if !has_local && rests.is_empty() {
        return Node::Other;
    }
    let expr = match wants.len() {
        0 | 1 => wants.pop(),
        _ => Some(Expr::Any(wants)),
    };
    match rests.pop() {
        Some(rest) => Node::Split(rest, expr),
        None => Node::Local(expr),
    }
}

/// Separates what the service answers from what requires opening the files to know.
pub fn divide(text: &str, manners: Manners, calendar: &Calendar) -> Parts {
    let mut scan = Scan {
        text,
        pieces: phrase::read_as(text, manners.how()),
        at: 0,
        calendar,
        kins: 0,
        late: None,
        local: None,
    };
    let (clauses, _) = scan.clauses();
    let places: Vec<Range<usize>> = clauses.iter().map(|clause| clause.place.clone()).collect();
    let is_other = |clause: &Clause| matches!(clause.node, Node::Other);
    if clauses.iter().all(is_other) {
        return Parts {
            rest: text.to_owned(),
            ..Default::default()
        };
    }
    let shown = |place: Range<usize>| text[place].trim_start_matches(['!', ' ']).trim_end();
    let wrong = |place, is_mixed| Parts {
        unclear: Some(shown(place).to_owned()),
        is_mixed,
        ..Default::default()
    };
    match scan.sum(clauses) {
        Err(Wrong::Mixed(place)) => wrong(place, true),
        Err(Wrong::Odd(place)) => wrong(place, false),
        Ok((_, Some(_))) if let (Some(late), Some(local)) = (&scan.late, &scan.local) => {
            // A term inside a group shows up with the whole group.
            let has =
                |place: &&Range<usize>| place.contains(&late.start) || place.contains(&local.start);
            let mut both = places.iter().filter(has);
            let first = both.next().unwrap_or(late);
            let last = both.next_back().unwrap_or(first);
            wrong(first.start..last.end, true)
        }
        Ok((rest, wants)) => Parts {
            rest: rest.unwrap_or_default(),
            wants,
            ..Default::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::how::{self, Manner};
    use crate::terms::{self, is_local};

    /// The text with the way of comparing around it, when it is not the usual one.
    fn shown(needle: &Needle, text: String) -> String {
        let how = format!("{needle:?}");
        if how.contains("is_regex: true") {
            format!("/{text}/")
        } else if how.contains("start: Some(Word), end: Some(Word)") {
            format!("Loose[{text}]")
        } else if how.contains("form: Case") {
            format!("Case:{text}")
        } else {
            text
        }
    }

    /// The requirement written one single way, for comparing.
    fn show(expr: &Expr) -> String {
        let many = |all: &[Expr], sign: &str| {
            let all: Vec<String> = all.iter().map(show).collect();
            format!("({})", all.join(sign))
        };
        match expr {
            Expr::Want(Want::Content(coding, needle)) => {
                let text = String::from_utf8(folded(needle.text().as_bytes())).unwrap();
                match coding {
                    Coding::Any => shown(needle, text),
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
        super::divide(text, Manners::NONE, &Calendar::now(Default::default()))
    }

    fn parts(text: &str) -> (String, String) {
        let parts = divide(text);
        assert_eq!(parts.unclear, None, "{text}");
        let wants = parts.wants.as_ref().map_or_else(String::new, show);
        (parts.rest, wants)
    }

    #[test]
    fn each_term_goes_to_whoever_can_answer_it() {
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
            // Groups.
            ("<content:a content:b>|content:c d", "d", "((a b)|c)"),
            ("!<content:a|content:b>", "", "!(a|b)"),
            ("(content:a | content:b) d", "d", "(a|b)"),
            ("<a|b> content:c", "<a|b>", "c"),
            ("<size:>1gb a> content:c", "<size:>1gb a>", "c"),
            ("foto (1).jpg content:c", "foto (1).jpg", "c"),
            // In quotes it is a text, not a term.
            ("\"content:a\" b", "\"content:a\" b", ""),
            (
                "c:\\\"program files\"\\x content:a",
                "c:\\\"program files\"\\x",
                "a",
            ),
            // The user is still writing.
            ("a content:", "a", ""),
            ("a !content:", "a", ""),
            ("a content:\"dua", "a", "dua"),
            ("content:a|", "", "a"),
            ("content:a|content:", "", "a"),
            ("content:\"\"", "", ""),
            ("", "", ""),
            // Properties.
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
            ("prop:System.Image.BitDepth>8", "", "System.Image.BitDepth"),
            ("largura:1280;1920 x", "x", "Snout.Width"),
            // A group with both sides joined by spaces splits apart.
            ("b <foto content:a>", "b <foto>", "a"),
            ("(foto content:a) b", "<foto> b", "a"),
            ("(x (y !content:a)) b", "<x <y>> b", "!a"),
            ("(content:a content:b)", "", "(a b)"),
            (
                "case:<foto content:a|content:b>",
                "case:<foto>",
                "(Case:a|Case:b)",
            ),
            ("<foto content:a", "<foto>", "a"),
            // What the term also asks of the file itself belongs to the service.
            ("file:content:a b", "arquivo: b", "a"),
            (
                "imagem:<largura:>1000|altura:>1000>",
                "imagem:<pic:>",
                "(Snout.Width|Snout.Height)",
            ),
            ("raiz:content:a|raiz:content:b", "root:", "(a|b)"),
            // Without what was in between, the first would take the second for itself.
            ("tamanho:1 <content:a> gb", "<tamanho:1> gb", "a"),
            ("ext: !content:a jpg", "<ext:> jpg", "!a"),
            // Each way of comparing reaches the text searched for.
            ("case:content:Foto ww:content:b", "", "(Case:foto Loose[b])"),
            ("regex:content:^a|b$ c", "c", "/^a|b$/"),
            ("content: \"a b\" c", "c", "a b"),
            // The ones that look at the whole list only get in the way when there is a file to open.
            ("repetidos: máximo:5", "repetidos: máximo:5", ""),
            ("contém:repetidos: content:a", "contém:repetidos:", "a"),
        ] {
            assert_eq!(parts(text), (rest.to_owned(), wants.to_owned()), "{text}");
        }
    }

    /// One side of the `|` is known only to the service and the other only to whoever opens the file, and neither can join them.
    #[test]
    fn alternative_mixing_both_is_not_understood() {
        for (text, wrong) in [
            ("foto|content:a", "foto|content:a"),
            ("x content:a | foto y", "content:a | foto"),
            ("b|<foto content:a>", "b|<foto content:a>"),
            ("!<foto content:a>", "<foto content:a>"),
            ("b !arquivo:content:a", "arquivo:content:a"),
            (
                "arquivo:content:a|imagem:content:b",
                "arquivo:content:a|imagem:content:b",
            ),
            (
                "<content:a|<foto largura:>10>>",
                "content:a|<foto largura:>10>",
            ),
            // The one that knows what is in a folder opens nothing.
            ("x contém:content:a", "contém:content:a"),
            ("contém:<foto content:a> x", "contém:<foto content:a>"),
            ("childwidth:>10", "childwidth:>10"),
            ("pai:<content:a|content:b>", "pai:<content:a|content:b>"),
            // These depend on which others the search found, and it only ends after the files are read.
            ("repetidos: foto content:a", "repetidos: foto content:a"),
            ("y content:a <x máximo:5> z", "content:a <x máximo:5>"),
            // Even without the value yet, it already would not work.
            ("foto|content:", "foto|content:"),
            ("b|<foto content:>", "b|<foto content:>"),
        ] {
            let parts = divide(text);
            assert_eq!(parts.unclear.as_deref(), Some(wrong), "{text}");
            assert!(parts.is_mixed, "{text}");
        }
    }

    #[test]
    fn meaningless_value_is_pointed_out() {
        for (text, wrong) in [
            ("foto largura:azul", "largura:azul"),
            ("a duração:\"dez minutos\" b", "duração:\"dez minutos\""),
            ("x|largura:azul", "largura:azul"),
            ("prop:\\=a", "prop:\\=a"),
            ("a !largura:azul", "largura:azul"),
            ("a <b largura:azul>", "largura:azul"),
            ("contém:largura:azul", "largura:azul"),
            ("regex:content:(a b", "regex:content:(a"),
            // The group is not the value, and without this it would be searched for in the names.
            ("a content:<b c> d", "content:<b c>"),
            ("content:<b", "content:<b"),
        ] {
            let parts = divide(text);
            assert_eq!(parts.unclear.as_deref(), Some(wrong), "{text}");
            assert!(!parts.is_mixed, "{text}");
        }
    }

    /// What the user turns on in the menu applies to the whole text.
    #[test]
    fn menu_setting_reaches_what_is_searched_in_the_file() {
        let divided = |manner: Manner, text: &str| {
            let calendar = Calendar::now(Default::default());
            super::divide(text, Manners::NONE.with(manner), &calendar)
        };
        let parts = divided(Manner::Case, "x content:Foto");
        assert_eq!(
            (&*parts.rest, show(&parts.wants.unwrap())),
            ("x", "Case:foto".into())
        );
        // A checksum has no case that matters.
        let parts = divided(Manner::Case, "md5:9E10");
        assert_eq!(parts.wants, divide("md5:9E10").wants);
        // With regular expressions on, the whole text is a single one.
        let text = "content:a b";
        let parts = divided(Manner::Regex, text);
        assert_eq!((&*parts.rest, parts.wants), (text, None));
    }

    /// A word that meant two things would depend on the order of the list.
    #[test]
    fn each_word_appears_once_and_as_it_is_looked_up() {
        for (at, (word, _)) in NAMES.iter().enumerate() {
            assert_eq!(folded(word.as_bytes()), word.as_bytes());
            assert!(NAMES[..at].iter().all(|other| other.0 != *word), "{word}");
            // Not one from here can also be one of those the service answers.
            assert!(is_local(&format!("{word}:x")), "{word}");
            assert!(!terms::names().any(|other| other == *word), "{word}");
            assert!(!how::names().any(|other| other == *word), "{word}");
        }
    }

    #[test]
    fn answer_comes_out_as_soon_as_it_can_be_known() {
        use Known::*;
        let judge = |text: &str, known: &[(&str, Known)]| {
            divide(text).wants.unwrap().judge(&mut |want| {
                let Want::Content(_, text) = want else {
                    unreachable!();
                };
                let found = known.iter().find(|k| k.0 == text.text());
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
        // About a file that cannot be read one also does not say that it lacks the text.
        assert_eq!(judge("!content:a", &[("a", Never)]), Never);
        assert_eq!(judge("!content:a", &[("a", No)]), Yes);
    }
}
