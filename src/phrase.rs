//! O texto do campo de busca dividido em pedaços: os termos, e onde cada grupo abre e fecha.
//!
//! `<` e `>` não existem em nome de arquivo no Windows e sempre fazem grupo, como no Everything. Os parênteses existem em muitos nomes, como em `foto (1).jpg`, e só fazem grupo quando não há outra leitura: com um `|` entre eles, ou com mais de uma palavra e um `!` ou um `|` do lado de fora. Entre aspas nada disso vale.

use crate::fold::folded;
use crate::terms::{self, What};
use std::ops::Range;

/// Grupos dentro de grupos. Ninguém chega perto disso escrevendo, e sem um limite um texto feito só de `<` esgotaria a pilha.
const MAX_DEPTH: usize = 50;

#[derive(Debug, PartialEq)]
pub enum Piece {
    Term(Term),
    Open(Open),
    /// O lugar dele no texto, vazio quando a pessoa ainda não fechou o grupo.
    Close(Range<usize>),
}

/// O começo de um grupo. Os sinais valem para ele inteiro.
#[derive(Debug, PartialEq)]
pub struct Open {
    pub is_not: bool,
    pub is_or: bool,
    /// Do `!` até o `<`.
    place: Range<usize>,
}

impl Piece {
    /// Um `|` o liga ao que veio antes.
    pub fn is_or(&self) -> bool {
        match self {
            Self::Term(term) => term.is_or,
            Self::Open(open) => open.is_or,
            Self::Close(_) => false,
        }
    }

    pub(crate) fn place(&self) -> &Range<usize> {
        match self {
            Self::Term(term) => &term.place,
            Self::Open(open) => &open.place,
            Self::Close(place) => place,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Term {
    /// Como a pessoa escreveu, sem as aspas e sem os espaços que ficaram no meio de um tamanho ou de uma data.
    pub text: String,
    pub what: Option<What>,
    /// Veio com um `!` antes, e vale o contrário do que ele diz.
    pub is_not: bool,
    /// Um `|` o liga ao anterior, e basta um dos dois.
    pub is_or: bool,
    /// Onde ele está no texto, contando o `!` e as aspas.
    place: Range<usize>,
}

impl Term {
    /// O que vem depois do `:`, já em minúsculas e sem acento.
    pub fn value(&self) -> String {
        let text = simple(&self.text);
        let value = text.split_once(':').filter(|_| self.what.is_some());
        let value = value.map_or(text.clone(), |(_, value)| value.to_owned());
        match self.what {
            Some(What::Repeated) => terms::one_way(&value, text.starts_with(terms::DUPE)),
            _ => value,
        }
    }

    /// Se a palavra seguinte ainda faz parte deste termo, como em `tamanho:> 1 gb`.
    fn goes_on(&self, next: &str) -> bool {
        let is_open = self.text.ends_with([':', '>', '<', '=']) || self.text.ends_with("..");
        match self.what {
            Some(What::Size) => {
                let ends_in_number = self.text.ends_with(|c: char| c.is_ascii_digit());
                is_open || (ends_in_number && terms::is_unit(&simple(next)))
            }
            Some(What::Modified) => is_open,
            Some(What::Extension) => self.text.ends_with([':', ';', ',']),
            Some(What::Repeated) => self.text.ends_with([';', ',']),
            _ => false,
        }
    }
}

pub(crate) fn simple(text: &str) -> String {
    String::from_utf8_lossy(&folded(text.as_bytes())).into_owned()
}

/// Separa nos espaços, nos `|` e nos grupos, menos dentro das aspas. Um `|` ou um `!` que ainda não tem nada do outro lado não aparece no resultado: a pessoa está no meio da frase. Todo grupo aberto tem o seu fim.
pub fn read(text: &str) -> Vec<Piece> {
    let mut reader = Reader {
        text,
        ..Default::default()
    };
    reader.run();
    reader.out
}

/// Os termos de um texto que não tem grupo nenhum.
#[cfg(test)]
pub(crate) fn terms(text: &str) -> Vec<Term> {
    let terms = read(text).into_iter().map(|piece| match piece {
        Piece::Term(term) => term,
        other => panic!("{text}: {other:?}"),
    });
    terms.collect()
}

/// O que falta escrever no fim para fechar os grupos abertos.
pub(crate) fn missing_ends(text: &str) -> String {
    let mut reader = Reader {
        text,
        ..Default::default()
    };
    reader.read_all();
    let ends = reader
        .open
        .iter()
        .rev()
        .filter_map(|bracket| match bracket {
            Bracket::Angle => Some('>'),
            Bracket::Round => Some(')'),
            Bracket::Letter => None,
        });
    ends.collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Bracket {
    Angle,
    Round,
    /// Um parêntese que é parte de um nome. Lembrar dele faz o seu par também ser.
    Letter,
}

#[derive(Default)]
struct Reader<'a> {
    text: &'a str,
    at: usize,
    out: Vec<Piece>,
    open: Vec<Bracket>,
    /// O que já se sabe do próximo pedaço: o `|`, o `!` e onde este começou.
    is_or: bool,
    is_not: bool,
    from: Option<usize>,
}

impl Reader<'_> {
    fn run(&mut self) {
        self.read_all();
        let end = self.text.len();
        while let Some(bracket) = self.open.pop() {
            if bracket != Bracket::Letter {
                self.out.push(Piece::Close(end..end));
            }
        }
    }

    fn next(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn read_all(&mut self) {
        while let Some(letter) = self.next() {
            match letter {
                _ if letter.is_whitespace() => self.at += letter.len_utf8(),
                '|' => {
                    self.at += 1;
                    self.forget_signs();
                    let last = self.out.last();
                    self.is_or = last.is_some_and(|last| !matches!(last, Piece::Open(_)));
                }
                '!' => {
                    self.from.get_or_insert(self.at);
                    self.is_not = !self.is_not;
                    self.at += 1;
                }
                '<' if self.depth() < MAX_DEPTH => self.enter(Bracket::Angle),
                '(' if self.is_group() && self.depth() < MAX_DEPTH => self.enter(Bracket::Round),
                '>' if self.open.contains(&Bracket::Angle) => self.leave(Bracket::Angle),
                ')' if self.open.last() == Some(&Bracket::Round) => self.leave(Bracket::Round),
                _ => self.term(),
            }
        }
    }

    fn depth(&self) -> usize {
        self.open.iter().filter(|b| **b != Bracket::Letter).count()
    }

    fn forget_signs(&mut self) {
        (self.is_or, self.is_not, self.from) = (false, false, None);
    }

    fn enter(&mut self, bracket: Bracket) {
        let start = self.from.unwrap_or(self.at);
        self.at += 1;
        self.out.push(Piece::Open(Open {
            is_not: self.is_not,
            is_or: self.is_or,
            place: start..self.at,
        }));
        self.open.push(bracket);
        self.forget_signs();
    }

    fn leave(&mut self, bracket: Bracket) {
        while let Some(last) = self.open.pop().filter(|last| *last != bracket) {
            // Um parêntese que não fechou acaba junto com o grupo de fora.
            if last == Bracket::Round {
                self.out.push(Piece::Close(self.at..self.at));
            }
        }
        self.out.push(Piece::Close(self.at..self.at + 1));
        self.at += 1;
        self.forget_signs();
    }

    /// Se o parêntese que começa aqui junta termos, em vez de ser parte de um nome.
    fn is_group(&self) -> bool {
        let rest = &self.text[self.at + 1..];
        let (mut depth, mut is_quoted) = (1, false);
        let (mut has_option, mut has_words, mut end) = (false, false, None);
        for (at, letter) in rest.char_indices() {
            match letter {
                '"' => is_quoted = !is_quoted,
                _ if is_quoted => {}
                '(' => depth += 1,
                ')' => depth -= 1,
                '|' => has_option = true,
                _ => has_words |= letter.is_whitespace(),
            }
            if depth == 0 {
                end = Some(at + 1);
                break;
            }
        }
        // Ainda sem o fim, só o `|` diz que é um grupo.
        let Some(end) = end else {
            return has_option;
        };
        let after = &rest[end..];
        let is_apart = after
            .chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || matches!(c, '|' | '>' | ')'));
        let has_sign = self.is_not || self.is_or || after.trim_start().starts_with('|');
        is_apart && (has_option || (has_words && has_sign))
    }

    fn term(&mut self) {
        let start = self.from.unwrap_or(self.at);
        let what = terms::name_at(&self.text[self.at..]);
        let mut term = Term {
            text: String::new(),
            what,
            is_not: self.is_not,
            is_or: self.is_or,
            place: start..start,
        };
        self.forget_signs();
        self.word(&mut term);
        loop {
            let rest = &self.text[self.at..];
            let next = rest.trim_start();
            let bare = next.trim_start_matches(['<', '>', '=']);
            let signs = next.len() - bare.len();
            let is_end = |c: char| c.is_whitespace() || "|\"<>)!".contains(c);
            let len = signs + bare.find(is_end).unwrap_or(bare.len());
            let compares = term.what.is_some_and(What::compares);
            if len == 0 || (signs > 0 && !compares) || !term.goes_on(&next[..len]) {
                break;
            }
            self.at += rest.len() - next.len();
            self.word(&mut term);
        }
        term.place.end = self.at;
        // Aspas sem nada dentro não pedem nada.
        if !term.text.is_empty() {
            self.out.push(Piece::Term(term));
        }
    }

    /// Lê até onde a palavra acaba. A primeira letra é sempre dela.
    fn word(&mut self, term: &mut Term) {
        let start = self.at;
        while let Some(letter) = self.next() {
            // Em `tamanho:>1gb` ele compara, e não fecha grupo nenhum.
            let is_sign = term.what.is_some_and(What::compares)
                && term.text.ends_with([':', '<', '>', '=', '!']);
            match letter {
                '"' => {
                    let rest = &self.text[self.at + 1..];
                    let len = rest.find('"');
                    term.text.push_str(&rest[..len.unwrap_or(rest.len())]);
                    self.at += 1 + len.map_or(rest.len(), |len| len + 1);
                    continue;
                }
                '(' => self.open.push(Bracket::Letter),
                ')' if self.open.last() == Some(&Bracket::Letter) => _ = self.open.pop(),
                _ if self.at == start => {}
                '|' => break,
                '<' | '>' if is_sign => {}
                '<' => break,
                '>' if self.open.contains(&Bracket::Angle) => break,
                ')' if self.open.last() == Some(&Bracket::Round) => break,
                _ if letter.is_whitespace() => break,
                _ => {}
            }
            term.text.push(letter);
            self.at += letter.len_utf8();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Os pedaços como ficariam escritos do jeito mais simples, com tudo separado por espaços.
    fn plain(text: &str) -> String {
        let show = |piece: Piece| {
            let sign = |is_or, is_not| {
                let (or, not) = (if is_or { "| " } else { "" }, if is_not { "!" } else { "" });
                format!("{or}{not}")
            };
            match piece {
                Piece::Term(t) => format!("{}{}", sign(t.is_or, t.is_not), t.text),
                Piece::Open(o) => format!("{}<", sign(o.is_or, o.is_not)),
                Piece::Close(_) => ">".to_owned(),
            }
        };
        read(text)
            .into_iter()
            .map(show)
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn grupos_em_qualquer_espacamento() {
        for (text, wanted) in [
            ("<a b>|c", "< a b > | c"),
            ("< a b > | c", "< a b > | c"),
            ("a <b|c>d", "a < b | c > d"),
            ("!<a b>", "!< a b >"),
            ("a|!<b c>", "a | !< b c >"),
            ("<a <b|c>>|d", "< a < b | c > > | d"),
            ("<\"a > b\" c>", "< a > b c >"),
            ("<tamanho:>1gb>", "< tamanho:>1gb >"),
            ("<tamanho:<1gb|a>", "< tamanho:<1gb | a >"),
            ("<tamanho: > 1 gb>", "< tamanho:>1gb >"),
            ("tamanho:<1gb <a|b>", "tamanho:<1gb < a | b >"),
            ("<data:>=2024>", "< data:>=2024 >"),
            // A pessoa ainda não terminou de escrever.
            ("<a b", "< a b >"),
            ("<a |> b", "< a > b"),
            ("<|a> !", "< a >"),
            ("<a !> b", "< a > b"),
            ("<<a", "< < a > >"),
            ("<>", "< >"),
            // Sem um grupo aberto é uma letra, que nenhum nome tem.
            ("a>", "a>"),
            ("> a", "> a"),
        ] {
            assert_eq!(plain(text), wanted, "{text}");
        }
    }

    #[test]
    fn parenteses_sao_grupo_so_quando_nao_podem_ser_nome() {
        for (text, wanted) in [
            ("foto (praia|neve)", "foto < praia | neve >"),
            ("(a b)|c", "< a b > | c"),
            ("c | (a b)", "c | < a b >"),
            ("!(a b)", "!< a b >"),
            ("((a|b) c)|d", "< < a | b > c > | d"),
            ("<a (b|c)>", "< a < b | c > >"),
            ("<a (b|c> d", "< a < b | c > > d"),
            ("(a|b", "< a | b >"),
            // Aqui eles são do nome.
            ("foto (1).jpg", "foto (1).jpg"),
            ("foto (1)", "foto (1)"),
            ("foto !(1)", "foto !(1)"),
            ("(1)|(2)", "(1) | (2)"),
            ("foto (1).jpg|foto (2).jpg", "foto (1).jpg | foto (2).jpg"),
            (
                "contrato (versão final).docx",
                "contrato (versão final).docx",
            ),
            ("contrato (versão final)", "contrato (versão final)"),
            ("a(b|c)", "a(b | c)"),
            ("(a", "(a"),
            ("a)", "a)"),
            ("(\"a|b\")", "(a|b)"),
            ("(foto (1)|b)", "< foto (1) | b >"),
            ("<foto (1> b", "< foto (1 > b"),
        ] {
            assert_eq!(plain(text), wanted, "{text}");
        }
    }

    #[test]
    fn aspas_encostadas_sao_o_mesmo_termo() {
        for (text, wanted) in [
            ("c:\\\"program files\"\\git", "c:\\program files\\git"),
            ("\"a b\"c", "a bc"),
            ("a \"\" b", "a b"),
            ("a\"b|c\"|d", "ab|c | d"),
            ("\"nota fis", "nota fis"),
        ] {
            assert_eq!(plain(text), wanted, "{text}");
        }
    }

    /// Qualquer texto termina de ser lido, com cada grupo fechado uma vez e cada pedaço no seu lugar.
    #[test]
    fn todo_texto_tem_leitura() {
        let letters = ['a', ' ', '|', '!', '<', '>', '(', ')', '"', ':', 'é'];
        let mut texts = vec![String::new()];
        for _ in 0..5 {
            let longer = texts
                .iter()
                .flat_map(|t| letters.map(|l| format!("{t}{l}")));
            texts = longer.collect();
        }
        texts.push("<".repeat(5000));
        texts.push("(".repeat(5000) + "|");
        texts.push("tamanho:".to_owned() + &"<".repeat(5000));
        for text in texts {
            let (mut depth, mut end) = (0, 0);
            for piece in read(&text) {
                match &piece {
                    Piece::Open(_) => depth += 1,
                    Piece::Close(_) => depth -= 1,
                    Piece::Term(term) => assert!(!term.text.is_empty(), "{text}"),
                }
                let place = piece.place();
                assert!((0..=MAX_DEPTH as i32).contains(&depth), "{text}");
                assert!(place.start >= end && place.end <= text.len(), "{text}");
                assert!(text.is_char_boundary(place.start) && text.is_char_boundary(place.end));
                end = place.end;
            }
            assert_eq!(depth, 0, "{text}");
        }
    }
}
