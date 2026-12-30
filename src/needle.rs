//! Um texto procurado dentro de outro, do jeito que a busca pediu: no conteúdo de um arquivo ou numa propriedade dele.
//!
//! Sem pedir nada de especial, maiúsculas e acentos não contam e quem procura é o `memchr`. Só o que pede mais rigor passa por uma expressão.

use crate::fold::{Form, fold_into, folded};
use crate::how::{Edge, How};
use crate::protocol::{Reader, put_text};
use crate::regex::{Edges, Look, Memory, Place, Regex, is_letter};
use memchr::memmem::{self, Finder};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub struct Needle {
    text: String,
    form: Form,
    start: Option<Edge>,
    end: Option<Edge>,
    is_regex: bool,
}

const FORMS: [Form; 5] = [
    Form::Loose,
    Form::Case,
    Form::Accents,
    Form::Exact,
    Form::Ascii,
];
const EDGES: [Option<Edge>; 3] = [None, Some(Edge::Name), Some(Edge::Word)];

impl Needle {
    /// O primeiro `None` quer dizer que a expressão não faz sentido, e o de dentro que não há o que procurar.
    pub fn new(text: &str, how: &How) -> Option<Option<Self>> {
        let needle = Self {
            text: text.to_owned(),
            form: how.form(),
            start: how.start,
            end: how.end,
            is_regex: how.regex,
        };
        if needle.is_regex {
            Regex::new(text, needle.form)?;
            return Some((!text.is_empty()).then_some(needle));
        }
        // Um acento solto some na comparação, e procurar nada acharia tudo.
        let has_letters = text.chars().any(|c| needle.form.code(c.into()).is_some());
        if !has_letters {
            return Some(None);
        }
        if !needle.is_simple() {
            needle.regex()?;
        }
        Some(Some(needle))
    }

    /// O mesmo texto, que precisa ser tudo o que há.
    pub fn whole(self) -> Self {
        Self {
            start: Some(Edge::Name),
            end: Some(Edge::Name),
            ..self
        }
    }

    #[cfg(test)]
    pub fn text(&self) -> &str {
        &self.text
    }

    fn is_simple(&self) -> bool {
        !self.is_regex && self.form == Form::Loose && self.start.is_none() && self.end.is_none()
    }

    fn regex(&self) -> Option<Regex> {
        if self.is_regex {
            return Regex::new(&self.text, self.form);
        }
        let look = |edge, name, word, is_word: bool| match edge {
            Some(Edge::Name) => Some(name),
            // Onde o próprio texto já não é uma letra, a palavra acaba nele.
            Some(Edge::Word) if is_word => Some(word),
            _ => None,
        };
        let (first, last) = (
            self.text.starts_with(is_letter),
            self.text.ends_with(is_letter),
        );
        let edges = Edges {
            start: look(self.start, Look::Start, Look::WordStart, first),
            end: look(self.end, Look::End, Look::WordEnd, last),
        };
        Regex::literal(&self.text, edges, self.form)
    }

    /// Se ele está neste texto. `None` se a expressão deu trabalho demais para se saber.
    pub fn is_in(&self, text: &str) -> Option<bool> {
        if self.is_simple() {
            let (text, wanted) = (folded(text.as_bytes()), folded(self.text.as_bytes()));
            return Some(memmem::find(&text, &wanted).is_some());
        }
        let regex = self.regex()?;
        let mut shaped = Vec::new();
        regex.form().write(text.as_bytes(), &mut shaped);
        let is_found = regex.matches(&shaped, &mut Memory::default());
        (is_found || !regex.is_tired()).then_some(is_found)
    }

    pub(crate) fn encode(&self, out: &mut Vec<u8>) {
        let place = |edge| EDGES.iter().position(|e| *e == edge).unwrap_or(0) as u8;
        let form = FORMS.iter().position(|form| *form == self.form);
        out.extend([
            form.unwrap_or(0) as u8,
            place(self.start),
            place(self.end),
            self.is_regex as u8,
        ]);
        put_text(out, self.text.as_bytes());
    }

    pub(crate) fn decode(from: &mut Reader) -> Option<Self> {
        let (form, start, end) = (from.u8()?, from.u8()?, from.u8()?);
        Some(Self {
            form: *FORMS.get(form as usize)?,
            start: *EDGES.get(start as usize)?,
            end: *EDGES.get(end as usize)?,
            is_regex: from.u8()? != 0,
            text: String::from_utf8(from.text()?).ok()?,
        })
    }
}

/// Quantos bytes do fim são o começo de uma letra que continua no pedaço seguinte.
pub fn cut_letter(raw: &[u8]) -> usize {
    let tail = &raw[raw.len().saturating_sub(3)..];
    let Some(at) = tail.iter().rposition(|b| *b >= 0xC0) else {
        return 0;
    };
    let wanted = match tail[at] {
        0xF0.. => 4,
        0xE0.. => 3,
        _ => 2,
    };
    let here = tail.len() - at;
    if here < wanted { here } else { 0 }
}

/// Um que passa por uma expressão, com o ponto em que ela está na linha de agora. Num texto grande, `^` e `$` são o começo e o fim de cada linha, e nada passa de uma para a outra.
struct Careful {
    at: usize,
    /// Se nada nele fala do começo ou do fim de uma linha. Só o leitor de PDFs do Linux pergunta.
    #[cfg_attr(not(any(unix, test)), expect(dead_code))]
    is_flat: bool,
    regex: Rc<Regex>,
    memory: Memory,
    place: Place,
}

/// Vários textos procurados numa passada só, com o arquivo chegando aos pedaços.
pub struct Hunt {
    simple: Vec<(usize, Finder<'static>)>,
    careful: Vec<Careful>,
    found: Vec<bool>,
    /// O fim do pedaço anterior, já na forma comparável, para um texto partido entre dois também ser achado.
    text: Vec<u8>,
    longest: usize,
    /// O começo de uma letra que ficou partida entre dois pedaços.
    cut: Vec<u8>,
}

impl Hunt {
    pub fn new(wanted: &[&Needle]) -> Self {
        let mut hunt = Self {
            simple: Vec::new(),
            careful: Vec::new(),
            found: vec![false; wanted.len()],
            text: Vec::new(),
            longest: 0,
            cut: Vec::new(),
        };
        for (at, needle) in wanted.iter().enumerate() {
            if needle.is_simple() {
                let text = folded(needle.text.as_bytes());
                hunt.longest = hunt.longest.max(text.len());
                hunt.simple.push((at, Finder::new(&text).into_owned()));
            } else if let Some(regex) = needle.regex() {
                let on_line = [needle.start, needle.end].contains(&Some(Edge::Name));
                hunt.careful.push(Careful {
                    at,
                    is_flat: !needle.is_regex && !on_line,
                    regex: regex.into(),
                    memory: Memory::default(),
                    place: Place::start(),
                });
            }
        }
        hunt
    }

    pub fn is_done(&self) -> bool {
        self.found.iter().all(|found| *found)
    }

    /// Outra procura pelos mesmos textos, para um arquivo em que o fim da linha não quer dizer nada. O que depende das linhas fica de fora dela.
    #[cfg(any(unix, test))]
    pub fn flat(&self) -> Self {
        let careful = self.careful.iter().filter(|one| one.is_flat);
        let careful = careful.map(|one| Careful {
            regex: one.regex.clone(),
            memory: Memory::default(),
            place: Place::start(),
            ..*one
        });
        Self {
            simple: self.simple.clone(),
            careful: careful.collect(),
            found: vec![false; self.found.len()],
            text: Vec::new(),
            longest: self.longest,
            cut: Vec::new(),
        }
    }

    /// Fica também com o que a outra achou.
    #[cfg(any(unix, test))]
    pub fn join(&mut self, other: &Self) {
        for (found, other) in self.found.iter_mut().zip(&other.found) {
            *found |= other;
        }
    }

    /// Mais um pedaço do texto. Devolve se ainda falta achar algum.
    pub fn see(&mut self, text: &[u8]) -> bool {
        let whole = text.len() - cut_letter(text);
        if self.cut.is_empty() {
            self.look(&text[..whole]);
        } else {
            let mut joined = std::mem::take(&mut self.cut);
            joined.extend(&text[..whole]);
            self.look(&joined);
        }
        self.cut.extend(&text[whole..]);
        !self.is_done()
    }

    fn look(&mut self, text: &[u8]) {
        if !self.simple.is_empty() {
            let old = self.text.len();
            self.text
                .drain(..old.saturating_sub(self.longest.saturating_sub(1)));
            // Quase todo texto grande é só de letras simples, e aí dá para baixar todas de uma vez.
            if text.is_ascii() {
                let start = self.text.len();
                self.text.extend(text);
                self.text[start..].make_ascii_lowercase();
            } else {
                fold_into(text, &mut self.text);
            }
            for (at, wanted) in &self.simple {
                let found = &mut self.found[*at];
                *found = *found || wanted.find(&self.text).is_some();
            }
        }
        let mut shaped = Vec::new();
        for one in &mut self.careful {
            if self.found[one.at] {
                continue;
            }
            let form = one.regex.form();
            let text = if form == Form::Exact {
                text
            } else {
                shaped.clear();
                form.write(text, &mut shaped);
                &shaped
            };
            self.found[one.at] = one.read(text);
        }
    }

    /// Quais foram achados. `None` se algum não foi e a expressão dele cansou antes do fim: aí não se sabe.
    pub fn end(mut self) -> Option<Vec<bool>> {
        let cut = std::mem::take(&mut self.cut);
        self.look(&cut);
        for one in &mut self.careful {
            let found = &mut self.found[one.at];
            *found = *found || one.end_line(&[]);
            if !*found && one.regex.is_tired() {
                return None;
            }
        }
        Some(self.found)
    }
}

impl Careful {
    fn read(&mut self, mut text: &[u8]) -> bool {
        while let Some(end) = memchr::memchr2(b'\n', b'\r', text) {
            if self.end_line(&text[..end]) {
                return true;
            }
            text = &text[end + 1..];
        }
        self.place = self.regex.read(text, &self.place, &mut self.memory);
        self.place == Place::Found
    }

    fn end_line(&mut self, text: &[u8]) -> bool {
        let place = std::mem::replace(&mut self.place, Place::start());
        self.regex.matches_from(text, &place, &mut self.memory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::how::Edge::*;

    fn needle(text: &str, how: How) -> Needle {
        let needle = Needle::new(text, &how).unwrap_or_else(|| panic!("{text}"));
        needle.unwrap_or_else(|| panic!("{text} não pede nada"))
    }

    fn all() -> [(
        &'static str,
        How,
        &'static [&'static str],
        &'static [&'static str],
    ); 9] {
        let how = How::default();
        [
            ("ação", how, &["Uma ACAO", "ação"], &["ato"]),
            ("Ação", How { case: true, ..how }, &["a Acao"], &["ação"]),
            (
                "ação",
                How {
                    accents: true,
                    ..how
                },
                &["AÇÃO"],
                &["acao"],
            ),
            (
                "ÁGUA",
                How { ascii: true, ..how },
                &["Água"],
                &["agua", "água"],
            ),
            (
                "rio",
                How {
                    start: Some(Word),
                    end: Some(Word),
                    ..how
                },
                &["o rio.", "rio", "a_RIO_b"],
                &["trio", "rios"],
            ),
            (
                "rio",
                How {
                    start: Some(Word),
                    ..how
                },
                &["os rios"],
                &["trio"],
            ),
            (
                "rio",
                How {
                    start: Some(Name),
                    end: Some(Name),
                    ..how
                },
                &["Rio"],
                &["o rio", "rio "],
            ),
            // Um curinga aqui é só uma letra.
            ("a*b", How { case: true, ..how }, &["a*b"], &["axb"]),
            (
                r"^nota \d+$",
                How { regex: true, ..how },
                &["Nota 12"],
                &["nota 12 ", "uma nota 12"],
            ),
        ]
    }

    #[test]
    fn cada_jeito_acha_o_que_promete_num_texto_curto() {
        for (text, how, yes, no) in all() {
            let needle = needle(text, how);
            for (texts, wanted) in [(yes, true), (no, false)] {
                for given in texts {
                    assert_eq!(needle.is_in(given), Some(wanted), "{text} em {given}");
                }
            }
            let mut raw = Vec::new();
            needle.encode(&mut raw);
            assert_eq!(Needle::decode(&mut Reader(&raw)), Some(needle));
        }
        assert_eq!(
            Needle::new(
                "(a",
                &How {
                    regex: true,
                    ..How::default()
                }
            ),
            None
        );
        assert_eq!(Needle::new("", &How::default()), Some(None));
        assert_eq!(Needle::new("\u{301}", &How::default()), Some(None));
    }

    /// Onde um pedaço acaba e o outro começa é acaso, e não pode mudar o que se acha.
    #[test]
    fn pedacos_de_qualquer_tamanho_dao_a_mesma_resposta() {
        for (text, how, yes, no) in all() {
            let needle = needle(text, how);
            for (texts, wanted) in [(yes, true), (no, false)] {
                for given in texts {
                    let page = format!("primeira é\r\n{given}\nfim");
                    for size in 1..=page.len() {
                        let mut hunt = Hunt::new(&[&needle]);
                        for piece in page.as_bytes().chunks(size) {
                            hunt.see(piece);
                        }
                        assert_eq!(hunt.end(), Some(vec![wanted]), "{text} em {given}, {size}");
                    }
                }
            }
        }
    }

    /// Uma expressão que cansou não sabe se o texto está lá, e dizer que não está seria mentira.
    #[test]
    fn expressao_cansada_nao_responde_que_nao_tem() {
        let how = How {
            regex: true,
            ..How::default()
        };
        let needle = needle("a.b", how);
        let mut hunt = Hunt::new(&[&needle]);
        hunt.careful[0].regex.tire();
        hunt.see(b"nada");
        assert_eq!(hunt.end(), None);
    }
}
