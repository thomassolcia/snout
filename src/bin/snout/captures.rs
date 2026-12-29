//! Expressões regulares para trocar partes de um nome, com os grupos que a troca pode usar de volta.
//!
//! A expressão é da própria pessoa e os textos são nomes de arquivo, então aqui se tenta um caminho de cada vez, do jeito comum, com um limite de tentativas para uma expressão infeliz não travar a janela.

/// Quantas tentativas cada nome pode gastar.
const PATIENCE: u32 = 200_000;
const MAX_REPEAT: u32 = 1000;
const MAX_DEPTH: usize = 30;

type Span = Option<(usize, usize)>;

#[derive(Debug)]
enum Node {
    Char(char),
    Any,
    Set {
        parts: Vec<Part>,
        is_not: bool,
    },
    Start,
    End,
    Edge(bool),
    /// O número do grupo, se for um que guarda o que achou.
    Group(Box<Node>, Option<usize>),
    All(Vec<Node>),
    Either(Vec<Node>),
    Repeat {
        node: Box<Node>,
        least: u32,
        most: u32,
        is_lazy: bool,
    },
}

#[derive(Debug)]
enum Part {
    Range(char, char),
    /// `\d`, `\w` e `\s`, e os contrários deles.
    Class(char),
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Part {
    fn has(&self, c: char) -> bool {
        match self {
            Self::Range(first, last) => {
                let is_in = |c: char| (*first..=*last).contains(&c);
                is_in(c) || c.to_lowercase().any(is_in) || c.to_uppercase().any(is_in)
            }
            Self::Class('d') => c.is_ascii_digit(),
            Self::Class('D') => !c.is_ascii_digit(),
            Self::Class('w') => is_word(c),
            Self::Class('W') => !is_word(c),
            Self::Class('s') => c.is_whitespace(),
            Self::Class(_) => !c.is_whitespace(),
        }
    }
}

struct Parser<'a> {
    text: std::iter::Peekable<std::str::Chars<'a>>,
    groups: usize,
    depth: usize,
}

impl Parser<'_> {
    fn eat(&mut self, wanted: char) -> bool {
        self.text.next_if_eq(&wanted).is_some()
    }

    fn either(&mut self) -> Option<Node> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        let mut options = vec![self.all()?];
        while self.eat('|') {
            options.push(self.all()?);
        }
        self.depth -= 1;
        Some(if options.len() == 1 {
            options.pop()?
        } else {
            Node::Either(options)
        })
    }

    fn all(&mut self) -> Option<Node> {
        let mut out = Vec::new();
        while let Some(c) = self.text.next_if(|c| !matches!(c, '|' | ')')) {
            let node = self.one(c)?;
            out.push(self.repeat(node)?);
        }
        Some(Node::All(out))
    }

    fn one(&mut self, c: char) -> Option<Node> {
        Some(match c {
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '(' => {
                let group = if self.eat('?') {
                    // Só o grupo que não guarda nada.
                    self.eat(':').then_some(None)?
                } else {
                    self.groups += 1;
                    Some(self.groups)
                };
                let inside = self.either()?;
                self.eat(')').then(|| Node::Group(inside.into(), group))?
            }
            '[' => self.set()?,
            '*' | '+' | '?' => return None,
            '\\' => match self.text.next()? {
                c @ ('d' | 'D' | 'w' | 'W' | 's' | 'S') => Node::Set {
                    parts: vec![Part::Class(c)],
                    is_not: false,
                },
                'b' => Node::Edge(true),
                'B' => Node::Edge(false),
                c if c.is_ascii_alphanumeric() => return None,
                c => Node::Char(c),
            },
            c => Node::Char(c),
        })
    }

    fn set(&mut self) -> Option<Node> {
        let is_not = self.eat('^');
        let mut parts = Vec::new();
        loop {
            let first = match self.text.next()? {
                ']' if !parts.is_empty() => return Some(Node::Set { parts, is_not }),
                '\\' => match self.text.next()? {
                    c @ ('d' | 'D' | 'w' | 'W' | 's' | 'S') => {
                        parts.push(Part::Class(c));
                        continue;
                    }
                    c => c,
                },
                c => c,
            };
            let mut ahead = self.text.clone();
            let is_range = ahead.next() == Some('-') && ahead.next().is_some_and(|c| c != ']');
            let last = if is_range {
                self.text.next();
                match self.text.next()? {
                    '\\' => self.text.next()?,
                    c => c,
                }
            } else {
                first
            };
            if last < first {
                return None;
            }
            parts.push(Part::Range(first, last));
        }
    }

    fn repeat(&mut self, node: Node) -> Option<Node> {
        let (least, most) = match self.text.peek() {
            Some('*') => (0, u32::MAX),
            Some('+') => (1, u32::MAX),
            Some('?') => (0, 1),
            // Uma chave que não é repetição vale por ela mesma, porque é comum em nome de arquivo.
            Some('{') => match self.count() {
                Some(count) => count,
                None => return Some(node),
            },
            _ => return Some(node),
        };
        self.text.next();
        if least > most || least > MAX_REPEAT || (most != u32::MAX && most > MAX_REPEAT) {
            return None;
        }
        let is_lazy = self.eat('?');
        Some(Node::Repeat {
            node: node.into(),
            least,
            most,
            is_lazy,
        })
    }

    /// `{2}`, `{2,}` ou `{2,5}`, parando antes da chave que fecha.
    fn count(&mut self) -> Option<(u32, u32)> {
        let inside: String = self
            .text
            .clone()
            .skip(1)
            .take_while(|c| *c != '}')
            .collect();
        let after = self.text.clone().nth(inside.chars().count() + 1);
        let (least, most) = match inside.split_once(',') {
            Some((least, "")) => (least.parse().ok()?, u32::MAX),
            Some((least, most)) => (least.parse().ok()?, most.parse().ok()?),
            None => (inside.parse().ok()?, inside.parse().ok()?),
        };
        if after != Some('}') {
            return None;
        }
        self.text.nth(inside.chars().count());
        Some((least, most))
    }
}

/// O que se leva de uma tentativa para a seguinte.
struct Walk<'a> {
    text: &'a [char],
    groups: Vec<Span>,
    left: u32,
}

type Next<'n> = &'n mut dyn FnMut(&mut Walk, usize) -> bool;

fn same(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// Se o texto a partir de `at` serve para `node`, e o que vem depois dele serve para `next`.
fn walk(node: &Node, state: &mut Walk, at: usize, next: Next) -> bool {
    if state.left == 0 {
        return false;
    }
    state.left -= 1;
    let here = state.text.get(at).copied();
    let is_here = match node {
        Node::Char(c) => here.is_some_and(|h| same(h, *c)),
        Node::Any => here.is_some(),
        Node::Set { parts, is_not } => {
            here.is_some_and(|h| parts.iter().any(|part| part.has(h)) != *is_not)
        }
        Node::Start => return at == 0 && next(state, at),
        Node::End => return here.is_none() && next(state, at),
        Node::Edge(wanted) => {
            let before = at.checked_sub(1).map(|at| state.text[at]);
            let is_edge = before.is_some_and(is_word) != here.is_some_and(is_word);
            return is_edge == *wanted && next(state, at);
        }
        Node::Group(inside, None) => return walk(inside, state, at, next),
        Node::Group(inside, Some(group)) => {
            return walk(inside, state, at, &mut |state, end| {
                let old = state.groups[*group].replace((at, end));
                next(state, end) || {
                    state.groups[*group] = old;
                    false
                }
            });
        }
        Node::All(nodes) => return walk_all(nodes, state, at, next),
        Node::Either(options) => {
            return options.iter().any(|option| walk(option, state, at, next));
        }
        Node::Repeat { .. } => return walk_again(node, 0, state, at, next),
    };
    is_here && next(state, at + 1)
}

fn walk_all(nodes: &[Node], state: &mut Walk, at: usize, next: Next) -> bool {
    match nodes {
        [] => next(state, at),
        [first, rest @ ..] => walk(first, state, at, &mut |state, at| {
            walk_all(rest, state, at, next)
        }),
    }
}

fn walk_again(repeat: &Node, done: u32, state: &mut Walk, at: usize, next: Next) -> bool {
    let Node::Repeat {
        node,
        least,
        most,
        is_lazy,
    } = repeat
    else {
        return false;
    };
    let is_enough = done >= *least;
    if is_enough && *is_lazy && next(state, at) {
        return true;
    }
    let goes_on = done < *most
        && walk(node, state, at, &mut |state, end| {
            // Uma volta que não andou se repetiria para sempre.
            (end > at || !is_enough) && walk_again(repeat, done + 1, state, end, next)
        });
    goes_on || (is_enough && !*is_lazy && next(state, at))
}

#[derive(Debug)]
pub struct Regex {
    node: Node,
    groups: usize,
}

impl Regex {
    /// `None` se a expressão está errada ou usa o que não existe aqui, como `\1` e `(?=`.
    pub fn new(text: &str) -> Option<Self> {
        let mut parser = Parser {
            text: text.chars().peekable(),
            groups: 0,
            depth: 0,
        };
        let node = parser.either()?;
        parser.text.peek().is_none().then_some(Self {
            node,
            groups: parser.groups,
        })
    }

    /// Onde a expressão aparece primeiro a partir de `from`: o trecho todo e depois cada grupo.
    fn find(&self, state: &mut Walk, from: usize) -> Option<Vec<Span>> {
        for at in from..=state.text.len() {
            state.groups = vec![None; self.groups + 1];
            let mut end = at;
            if walk(&self.node, state, at, &mut |_, to| {
                end = to;
                true
            }) {
                state.groups[0] = Some((at, end));
                return Some(std::mem::take(&mut state.groups));
            }
        }
        None
    }

    /// Troca todas as vezes em que ela aparece. Em `with`, `$1` é o primeiro grupo, `$0` é o trecho todo e `$$` é um cifrão.
    pub fn replace(&self, text: &str, with: &str) -> String {
        let letters: Vec<char> = text.chars().collect();
        let mut state = Walk {
            text: &letters,
            groups: Vec::new(),
            left: PATIENCE,
        };
        let (mut out, mut from) = (String::new(), 0);
        while let Some(groups) = self.find(&mut state, from) {
            let Some((start, end)) = groups[0] else { break };
            out.extend(&letters[from..start]);
            let mut with = with.chars().peekable();
            while let Some(c) = with.next() {
                if c != '$' {
                    out.push(c);
                    continue;
                }
                let number = with.next_if(char::is_ascii_digit);
                match number.and_then(|n| n.to_digit(10)) {
                    Some(n) => {
                        let span = groups.get(n as usize).copied().flatten();
                        out.extend(span.map_or(&[][..], |(from, to)| &letters[from..to]));
                    }
                    None => {
                        with.next_if_eq(&'$');
                        out.push('$');
                    }
                }
            }
            from = end;
            if start == end {
                // Um trecho vazio não anda sozinho.
                let Some(letter) = letters.get(end) else {
                    return out;
                };
                out.push(*letter);
                from += 1;
            }
        }
        out.extend(&letters[from.min(letters.len())..]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grupos_voltam_no_lugar_pedido() {
        for (find, with, text, wanted) in [
            (r"(\d+)-(\w+)", "$2 $1", "12-praia", "praia 12"),
            ("o", "0", "foto novo", "f0t0 n0v0"),
            (r"^(\w)", "x$1", "foto", "xfoto"),
            (r"\s+", "_", "a  b c", "a_b_c"),
            ("(a|b)+", "[$1]", "xaby", "x[b]y"),
            ("a*?b", "-", "aab ab", "- -"),
            (r"\d{4}", "ano", "de 2024 a 2025", "de ano a ano"),
            (r"\d{2,3}", "n", "1 12 123 1234", "1 n n n4"),
            (r"[^\w ]", "", "a!b (c)", "ab c"),
            ("[a-c]x", "-", "Ax bx dx", "- - dx"),
            ("(foto)?-", "$1", "-foto-", "foto"),
            ("x*", "-", "abc", "-a-b-c-"),
            ("$", " fim", "nome", "nome fim"),
            (r"\bde\b", "do", "de dedo de", "do dedo do"),
            (r"\(.*\)", "$$1", "a (1) b", "a $1 b"),
            ("(?:ab)+(c)", "$1$2", "ababc", "c"),
            ("{x}", "y", "a{x}", "ay"),
            ("PRAIA", "mar", "praia Praia", "mar mar"),
            ("[]]", "-", "a]b", "a-b"),
        ] {
            let regex = Regex::new(find).unwrap_or_else(|| panic!("{find}"));
            assert_eq!(regex.replace(text, with), wanted, "{find} em {text}");
        }
    }

    #[test]
    fn expressao_errada_e_recusada() {
        for wrong in [
            "(", ")", "(a", "a)", "[a", "*a", "+", "a**", r"\", r"(a)\1", "(?=a)", "[z-a]",
            "a{3,2}", "a{2000}",
        ] {
            assert!(Regex::new(wrong).is_none(), "{wrong}");
        }
        assert!(Regex::new(&"(".repeat(5000)).is_none());
    }

    /// Esta levaria séculos.
    #[test]
    fn expressao_infeliz_desiste_em_vez_de_travar() {
        let start = std::time::Instant::now();
        let name = "a".repeat(200);
        let regex = Regex::new("(a+)+b").unwrap();
        assert_eq!(regex.replace(&name, "x"), name);
        assert!(start.elapsed().as_secs() < 5);
    }
}
