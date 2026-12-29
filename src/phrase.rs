//! O texto do campo de busca dividido em pedaços: os termos, e onde cada grupo abre e fecha.
//!
//! `<` e `>` não existem em nome de arquivo no Windows e sempre fazem grupo, como no Everything. Os parênteses existem em muitos nomes, como em `foto (1).jpg`, e só fazem grupo quando não há outra leitura: com um `|` entre eles, ou com mais de uma palavra e um `!` ou um `|` do lado de fora. Entre aspas nada disso vale.

use crate::fold::folded;
use crate::how::How;
use crate::terms::{self, Head, Kin, Same, What};
use std::cell::OnceCell;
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
    /// Ele fala de um parente do item. Com o que mais se pede do próprio item.
    pub kin: Option<(Kin, How)>,
    /// Do `!` até o `<`, ou até os dois-pontos de um `contém:`.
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

    /// Onde ele está no texto, com os sinais e as aspas.
    pub fn place(&self) -> &Range<usize> {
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
    /// Como ele é comparado, contando o que vale para o grupo em que está.
    pub how: How,
    /// Onde o valor começa, depois das palavras com `:`.
    start: usize,
    /// Veio com um `!` antes, e vale o contrário do que ele diz.
    pub is_not: bool,
    /// Um `|` o liga ao anterior, e basta um dos dois.
    pub is_or: bool,
    /// Onde ele está no texto, contando o `!` e as aspas.
    place: Range<usize>,
}

impl Term {
    /// O que vem depois das palavras com `:`, como foi escrito.
    pub fn raw(&self) -> &str {
        &self.text[self.start..]
    }

    /// O mesmo, já em minúsculas e sem acento.
    pub fn value(&self) -> String {
        let value = simple(self.raw());
        // Para o menu reconhecer o que ele mesmo escreve, seja como for que a pessoa o tenha escrito.
        self.same().map_or(value, Same::plain)
    }

    /// No que os repetidos deste termo são iguais. `None` se ele não fala disso, ou se não deu para entender.
    pub fn same(&self) -> Option<Same> {
        let is_repeated = matches!(
            self.what,
            Some(What::Repeated | What::Unique | What::Distinct)
        );
        let words = simple(&self.text[..self.start]).replace('-', "");
        let word = words.trim_end_matches(':').rsplit(':').next()?;
        is_repeated.then(|| Same::read(word, &simple(self.raw())))?
    }

    /// Se a palavra seguinte ainda faz parte deste termo, como em `tamanho:> 1 gb`.
    pub(crate) fn goes_on(&self, next: &str) -> bool {
        let is_open = self.text.ends_with([':', '>', '<', '=']) || self.text.ends_with("..");
        match self.what {
            Some(What::Size) => {
                let ends_in_number = self.text.ends_with(|c: char| c.is_ascii_digit());
                is_open || (ends_in_number && terms::is_unit(&simple(next)))
            }
            Some(What::Local(_)) => is_open || self.text.len() == self.start,
            Some(what) if what.compares() => is_open,
            Some(
                What::Inside
                | What::Under
                | What::CopyIn
                | What::CopiesFrom
                | What::CopiesUpTo
                | What::PerGroup
                | What::Count
                | What::Type
                | What::List,
            ) => self.text.len() == self.start,
            Some(What::Extension) => self.text.ends_with([':', ';', ',']),
            Some(What::Repeated | What::Unique | What::Distinct) => self.text.ends_with([';', ',']),
            _ => false,
        }
    }
}

pub(crate) fn simple(text: &str) -> String {
    String::from_utf8_lossy(&folded(text.as_bytes())).into_owned()
}

/// Separa nos espaços, nos `|` e nos grupos, menos dentro das aspas. Um `|` ou um `!` que ainda não tem nada do outro lado não aparece no resultado: a pessoa está no meio da frase. Todo grupo aberto tem o seu fim.
pub fn read(text: &str) -> Vec<Piece> {
    read_as(text, How::default())
}

/// O mesmo, com um jeito de comparar que já vale para o texto inteiro. Se ele for o das expressões, o texto é uma só, com os espaços e tudo.
pub fn read_as(text: &str, how: How) -> Vec<Piece> {
    if how.regex {
        let term = Term {
            text: text.to_owned(),
            what: None,
            how,
            start: 0,
            is_not: false,
            is_or: false,
            place: 0..text.len(),
        };
        let has_term = !text.trim().is_empty();
        return has_term.then_some(Piece::Term(term)).into_iter().collect();
    }
    let mut reader = Reader {
        text,
        base: how,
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
            Bracket::Letter | Bracket::Child => None,
        });
    ends.collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Bracket {
    Angle,
    Round,
    /// Um parêntese que é parte de um nome. Lembrar dele faz o seu par também ser.
    Letter,
    /// Um `contém:` ou outro parentesco, que acaba sozinho depois do primeiro termo ou do primeiro grupo.
    Child,
}

#[derive(Default)]
struct Reader<'a> {
    text: &'a str,
    at: usize,
    out: Vec<Piece>,
    open: Vec<Bracket>,
    /// Como se compara fora dos grupos.
    base: How,
    /// Como se compara dentro de cada um dos grupos abertos, sem contar os parênteses que são letra.
    ways: Vec<How>,
    /// O que já se sabe do próximo pedaço: o `|`, o `!` e onde este começou.
    is_or: bool,
    is_not: bool,
    from: Option<usize>,
    /// Onde há um termo que só quem abre os arquivos responde. Só se procura quando aparece um parêntese.
    locals: OnceCell<Vec<usize>>,
}

/// Os lugares do texto, fora das aspas, em que começa um termo desses.
fn locals(text: &str) -> Vec<usize> {
    let (mut out, mut is_quoted, mut before) = (Vec::new(), false, ' ');
    for (at, letter) in text.char_indices() {
        let is_start = before.is_whitespace() || "(<!|".contains(before);
        if is_start && !is_quoted && terms::is_local(&text[at..]) {
            out.push(at);
        }
        is_quoted ^= letter == '"';
        before = letter;
    }
    out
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
                    self.end_children();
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
                '<' | '(' if self.starts_group() => self.enter(self.how()),
                '>' if self.open.contains(&Bracket::Angle) => self.leave(Bracket::Angle),
                ')' if self.is_in_round() => self.leave(Bracket::Round),
                _ => self.term(),
            }
        }
    }

    /// Se um `)` aqui fecha um grupo.
    fn is_in_round(&self) -> bool {
        let mut open = self.open.iter().rev();
        open.find(|bracket| **bracket != Bracket::Child) == Some(&Bracket::Round)
    }

    /// Fecha os `contém:` que já têm o que pedir, ou que já não vão ter.
    fn end_children(&mut self) {
        let last = |open: &[Bracket]| open.iter().rposition(|b| *b != Bracket::Letter);
        while let Some(at) = last(&self.open).filter(|at| self.open[*at] == Bracket::Child) {
            self.open.truncate(at);
            self.ways.pop();
            self.out.push(Piece::Close(self.at..self.at));
        }
    }

    /// Como se compara no grupo em que a leitura está.
    fn how(&self) -> How {
        self.ways.last().copied().unwrap_or(self.base)
    }

    fn starts_group(&self) -> bool {
        let is_bracket = match self.next() {
            Some('<') => true,
            Some('(') => self.is_group(),
            _ => false,
        };
        is_bracket && self.ways.len() < MAX_DEPTH
    }

    fn forget_signs(&mut self) {
        (self.is_or, self.is_not, self.from) = (false, false, None);
    }

    /// Abre o grupo que começa aqui. `how` vale para tudo o que há nele.
    fn enter(&mut self, how: How) {
        let start = self.from.unwrap_or(self.at);
        let is_angle = self.next() == Some('<');
        self.at += 1;
        self.ways.push(how);
        self.out.push(Piece::Open(Open {
            is_not: self.is_not,
            is_or: self.is_or,
            kin: None,
            place: start..self.at,
        }));
        self.open.push(if is_angle {
            Bracket::Angle
        } else {
            Bracket::Round
        });
        self.forget_signs();
    }

    fn leave(&mut self, bracket: Bracket) {
        while let Some(last) = self.open.pop().filter(|last| *last != bracket) {
            // Um parêntese que não fechou acaba junto com o grupo de fora.
            if last != Bracket::Letter {
                self.out.push(Piece::Close(self.at..self.at));
                self.ways.pop();
            }
        }
        self.ways.pop();
        self.out.push(Piece::Close(self.at..self.at + 1));
        self.at += 1;
        self.end_children();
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
        // Nome nenhum tem o `:` de um `conteúdo:`, então os parênteses em volta de um não são parte de um nome.
        let locals = self.locals.get_or_init(|| locals(self.text));
        let next = locals.partition_point(|at| *at <= self.at);
        let until = self.at + 1 + end.unwrap_or(rest.len());
        if locals.get(next).is_some_and(|at| *at < until) {
            return true;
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
        let head = terms::head(&self.text[self.at..], self.how());
        let words = self.text[self.at..self.at + head.len].to_owned();
        self.at += head.len;
        self.rest(start, words, head);
    }

    /// O que vem depois das palavras com `:`. Elas podem não estar no texto, quando é uma de parentesco que as põe ali.
    fn rest(&mut self, start: usize, words: String, head: Head) {
        let kin = match head.what {
            Some(What::Kin(kin)) => Some(kin),
            // Elas esperam um caminho. Antes de um grupo, o que vem é como a pasta precisa ser.
            Some(What::Inside) if self.starts_group() => Some(Kin::Parent),
            Some(What::Under) if self.starts_group() => Some(Kin::Ancestor),
            _ => None,
        };
        if let Some(kin) = kin
            && self.ways.len() < MAX_DEPTH
        {
            self.ways.push(head.how.inside());
            self.open.push(Bracket::Child);
            self.out.push(Piece::Open(Open {
                is_not: self.is_not,
                is_or: self.is_or,
                kin: Some((kin, head.how)),
                place: start..self.at,
            }));
            self.forget_signs();
            if !head.then.is_empty() {
                let (start, mut words) = (self.at, head.then);
                let mut next = terms::head(&words, self.how());
                if matches!(next.what, None | Some(What::Files | What::Folders)) {
                    // Estas ainda podem vir juntas de outras, como em `childfile:tamanho:0`.
                    let more = terms::head(&self.text[self.at..], next.how);
                    words += &self.text[self.at..self.at + more.len];
                    self.at += more.len;
                    next = Head {
                        what: more.what.or(next.what),
                        len: words.len(),
                        ..more
                    };
                }
                self.rest(start, words, next);
            }
            return;
        }
        let is_whole_group = matches!(head.what, None | Some(What::Files | What::Folders));
        if head.len > 0 && is_whole_group && !head.how.regex && self.starts_group() {
            // As palavras antes de um grupo valem para tudo o que há nele.
            self.from = Some(start);
            return self.enter(head.how);
        }
        let mut term = Term {
            text: words,
            what: head.what,
            how: head.how,
            start: head.len,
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
            let is_quoted = matches!(term.what, Some(What::Local(_))) && next.starts_with('"');
            let is_over = len == 0 && !is_quoted;
            if is_over || (signs > 0 && !compares) || !term.goes_on(&next[..len]) {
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
        self.end_children();
    }

    /// Lê até onde a palavra acaba. A primeira letra é sempre dela.
    fn word(&mut self, term: &mut Term) {
        if term.how.regex && term.what.is_none_or(What::takes_regex) {
            return self.expression(term);
        }
        let start = self.at;
        while let Some(letter) = self.next() {
            // Em `tamanho:>1gb` ele compara, e não fecha grupo nenhum.
            let is_sign = term.what.is_some_and(What::compares)
                && term.text.ends_with([':', '<', '>', '=', '!', ';']);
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
                _ if self.at == start && term.text.is_empty() => {}
                '|' => break,
                '<' | '>' if is_sign => {}
                '<' => break,
                '>' if self.open.contains(&Bracket::Angle) => break,
                ')' if self.is_in_round() => break,
                _ if letter.is_whitespace() => break,
                _ => {}
            }
            term.text.push(letter);
            self.at += letter.len_utf8();
        }
    }

    /// Lê uma expressão regular, que vai até o próximo espaço. O `|` e os parênteses são dela, e só acaba antes disso o sinal que fecha um grupo de fora.
    fn expression(&mut self, term: &mut Term) {
        let (mut round, mut angle) = (0, 0);
        let (mut is_quoted, mut is_escaped) = (false, false);
        while let Some(letter) = self.next() {
            let is_sign = !is_quoted && !is_escaped;
            match letter {
                '"' => {
                    is_quoted = !is_quoted;
                    self.at += 1;
                    continue;
                }
                _ if letter.is_whitespace() && !is_quoted => break,
                '(' if is_sign => round += 1,
                ')' if is_sign && round > 0 => round -= 1,
                ')' if is_sign && self.is_in_round() => break,
                '<' if is_sign => angle += 1,
                '>' if is_sign && angle > 0 => angle -= 1,
                '>' if is_sign && self.open.contains(&Bracket::Angle) => break,
                _ => {}
            }
            is_escaped = letter == '\\' && !is_escaped;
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
                Piece::Open(o) => {
                    let child = if o.kin.is_some() { "contém:" } else { "" };
                    format!("{}{child}<", sign(o.is_or, o.is_not))
                }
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

    #[test]
    fn expressao_vai_ate_o_espaco() {
        for (text, wanted) in [
            ("regex:^a$|^b$ c", "regex:^a$|^b$ | c".replace(" | c", " c")),
            ("regex:(a|b)(c) d|e", "regex:(a|b)(c) d | e".into()),
            ("<regex:a|b>|c", "< regex:a|b > | c".into()),
            ("<regex:(?<x>a)>", "< regex:(?<x>a) >".into()),
            (r"<regex:a\>b>", r"< regex:a\>b >".into()),
            ("(regex:(a|b)|x)|c", "< regex:(a|b)|x > | c".into()),
            ("regex:\"a b\"c d", "regex:a bc d".into()),
            ("!regex:!a", "!regex:!a".into()),
            ("arquivo:regex:a|b", "arquivo:regex:a|b".into()),
            // Sem nada colado nela, a palavra ainda espera o que vem depois.
            ("regex: a|b", "regex: a | b".into()),
        ] {
            assert_eq!(plain(text), wanted, "{text}");
        }
    }

    #[test]
    fn palavras_se_empilham_e_valem_para_o_grupo() {
        let read = |text: &str| -> Vec<(String, How)> {
            let pieces = read(text).into_iter();
            let terms = pieces.filter_map(|piece| match piece {
                Piece::Term(term) => Some((term.raw().to_owned(), term.how)),
                _ => None,
            });
            terms.collect()
        };
        let plain = How::default();
        let file = How {
            only_folders: Some(false),
            ..plain
        };
        let both = How {
            regex: true,
            ..file
        };
        let one = |text: &str, how| (text.to_owned(), how);
        assert_eq!(read("arquivo:regex:A b"), [one("A", both), one("b", plain)]);
        assert_eq!(read("RegEx:file:A"), [one("A", both)]);
        assert_eq!(
            read("file:<a regex:b <c>> d"),
            [
                one("a", file),
                one("b", both),
                one("c", file),
                one("d", plain)
            ]
        );
        assert_eq!(read("file:(a|b)"), [one("a", file), one("b", file)]);
        assert_eq!(read("file:(a) b"), [one("(a)", file), one("b", plain)]);
        assert_eq!(read("file:size:>1"), [one(">1", file)]);
        assert_eq!(read("regex:noregex:a"), [one("a", plain)]);
        let pieces = super::read("a !file:<b>");
        let Piece::Open(open) = &pieces[1] else {
            panic!("{pieces:?}");
        };
        assert!(open.is_not);
        assert_eq!(open.place, 2..9);
    }

    #[test]
    fn palavra_desconhecida_nao_vira_nome() {
        let what = |text: &str| terms(text)[0].what;
        for text in ["tamnho:>1gb", "http://a", "foo:", "a1:b"] {
            assert_eq!(what(text), Some(What::Unknown), "{text}");
        }
        for text in ["c:", r"c:\a", r"src\a:b", "\"foo:b\"", "é", ":a"] {
            assert_eq!(what(text), None, "{text}");
        }
        assert_eq!(what("Tama-nho:1"), Some(What::Size));
    }

    /// Qualquer texto termina de ser lido, com cada grupo fechado uma vez e cada pedaço no seu lugar.
    #[test]
    fn contem_leva_o_primeiro_termo_ou_grupo() {
        for (text, wanted) in [
            ("contém:a b", "contém:< a > b"),
            ("child: a b", "contém:< a > b"),
            ("child:<a b> c", "contém:< < a b > > c"),
            ("child:!<a|b>|c", "contém:< !< a | b > > | c"),
            ("a|!child:!\"x y\"z", "a | !contém:< !x yz >"),
            ("child:child:a b", "contém:< contém:< a > > b"),
            ("child:tamanho:<1gb b", "contém:< tamanho:<1gb > b"),
            ("child:arquivo:<a b> c", "contém:< < a b > > c"),
            ("child:(a|b) c", "contém:< < a | b > > c"),
            ("child:foto (1) b", "contém:< foto > (1) b"),
            ("child:(1 b", "contém:< (1 > b"),
            ("<child:a>|b", "< contém:< a > > | b"),
            ("(child:a|b)|c", "< contém:< a > | b > | c"),
            ("childsize:<1gb b", "contém:< size:<1gb > b"),
            ("child-size:> 1 gb b", "contém:< size:>1gb > b"),
            ("pai-data:hoje|a", "contém:< data:hoje > | a"),
            ("!siblingfile:a b", "!contém:< file:a > b"),
            ("child-file:<a b> c", "contém:< < a b > > c"),
            ("childfile:tamanho:0 b", "contém:< file:tamanho:0 > b"),
            ("ancestorchildfile:a b", "contém:< contém:< file:a > > b"),
            ("parent:<a|b> c", "contém:< < a | b > > c"),
            ("ancestor:(a|b) c", "contém:< < a | b > > c"),
            ("parent:a b", "parent:a b"),
            ("dentro: c:\\a b", "dentro:c:\\a b"),
            ("dupe-from: c:\\a b", "dupe-from:c:\\a b"),
            // Ainda sem o que pedir.
            ("child:", "contém:< >"),
            ("childsize:", "contém:< size: >"),
            ("childsize: > a", "contém:< size:>a >"),
            ("child:|a", "contém:< > | a"),
            ("<child:> a", "< contém:< > > a"),
            ("(child:|b)|c", "< contém:< > | b > | c"),
        ] {
            assert_eq!(plain(text), wanted, "{text}");
        }
        let read = read("case:raiz:contém:a b");
        let Piece::Open(open) = &read[0] else {
            panic!("{read:?}");
        };
        let how = open.kin.unwrap().1;
        assert!(how.is_root && how.case);
        assert_eq!(open.place, 0.."case:raiz:contém:".len());
        let hows = read.iter().filter_map(|piece| match piece {
            Piece::Term(term) => Some((term.how.is_root, term.how.case)),
            _ => None,
        });
        assert_eq!(hows.collect::<Vec<_>>(), [(false, true), (false, false)]);
    }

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
        texts.push("child:".repeat(5000));
        texts.push("child:<".repeat(5000));
        texts.push("child".repeat(5000) + ":a");
        texts.push("ancestorchild:parentsibling:".repeat(3000));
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
