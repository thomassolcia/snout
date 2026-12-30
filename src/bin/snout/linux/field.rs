//! O que se escreve num campo de uma linha.

use std::borrow::Cow;
use std::ops::Range;

/// O que se faz com o texto, no menu do botão direito ou pelo teclado.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Typing {
    Undo,
    Cut,
    Copy,
    Paste,
    Clear,
    All,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Moment {
    text: String,
    caret: usize,
}

#[derive(Debug, Default)]
pub struct Field {
    pub text: String,
    pub caret: usize,
    /// Onde começou o trecho marcado, que vai até o cursor.
    pub anchor: usize,
    /// Quanto o texto já andou para o cursor caber.
    pub slid: f32,
    /// Quantas letras cabem nele, se há um limite.
    pub most: Option<usize>,
    /// Se é uma senha, que não aparece, não é copiada e não é dita por um leitor de tela.
    pub is_secret: bool,
    /// Como o texto era antes de cada mudança.
    past: Vec<Moment>,
    /// Se a última coisa feita foi escrever uma letra. Várias seguidas se desfazem juntas.
    is_typing: bool,
}

/// Quantas mudanças dá para desfazer.
const MOST: usize = 100;
/// O que aparece no lugar de cada letra de uma senha.
const DOT: &str = "•";

fn is_word(letter: char) -> bool {
    letter.is_alphanumeric() || letter == '_'
}

impl Field {
    /// Um campo que já nasce com texto, com um pedaço dele marcado.
    pub fn with(text: String, marked: Range<usize>) -> Self {
        Self {
            text,
            caret: marked.end,
            anchor: marked.start,
            ..Self::default()
        }
    }

    /// Um campo de senha.
    pub fn secret(most: usize) -> Self {
        Self {
            most: Some(most),
            is_secret: true,
            ..Self::default()
        }
    }

    /// O texto como ele aparece.
    pub fn seen(&self) -> Cow<'_, str> {
        if self.is_secret {
            DOT.repeat(self.text.chars().count()).into()
        } else {
            self.text.as_str().into()
        }
    }

    /// Onde fica, no que aparece, este lugar do texto.
    pub fn to_seen(&self, at: usize) -> usize {
        if self.is_secret {
            self.text[..at].chars().count() * DOT.len()
        } else {
            at
        }
    }

    /// O contrário: que lugar do texto é este do que aparece.
    pub fn real_at(&self, at: usize) -> usize {
        if !self.is_secret {
            return at;
        }
        let mut letters = self.text.char_indices();
        let letter = letters.nth(at / DOT.len());
        letter.map_or(self.text.len(), |(at, _)| at)
    }

    pub fn marked(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn chosen(&self) -> &str {
        &self.text[self.marked()]
    }

    pub fn go(&mut self, to: usize, keep: bool) {
        self.caret = to;
        self.is_typing = false;
        if !keep {
            self.anchor = to;
        }
    }

    /// Uma seta para o lado. Com um trecho marcado, ela só o solta na ponta dele.
    pub fn walk(&mut self, is_right: bool, keep: bool, by_word: bool) {
        let marked = self.marked();
        let to = match (is_right, by_word) {
            _ if !keep && !marked.is_empty() && !by_word => {
                if is_right {
                    marked.end
                } else {
                    marked.start
                }
            }
            (true, true) => self.next_word(),
            (true, false) => self.after(),
            (false, true) => self.word(),
            (false, false) => self.before(),
        };
        self.go(to, keep);
    }

    pub fn before(&self) -> usize {
        let mut letters = self.text[..self.caret].char_indices();
        letters.next_back().map_or(0, |(at, _)| at)
    }

    pub fn after(&self) -> usize {
        let next = self.text[self.caret..].chars().next();
        self.caret + next.map_or(0, char::len_utf8)
    }

    /// O começo da palavra que está antes do cursor.
    pub fn word(&self) -> usize {
        // Parar entre as palavras de uma senha diria onde elas estão.
        if self.is_secret {
            return 0;
        }
        let rest = self.text[..self.caret].trim_end();
        let space = rest.rfind(char::is_whitespace);
        space.map_or(0, |at| {
            at + rest[at..].chars().next().map_or(1, char::len_utf8)
        })
    }

    /// O começo da palavra seguinte.
    fn next_word(&self) -> usize {
        if self.is_secret {
            return self.text.len();
        }
        let rest = &self.text[self.caret..];
        let gap = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = rest[gap..].find(|c: char| !c.is_whitespace());
        self.caret + word.map_or(rest.len(), |at| gap + at)
    }

    /// Marca a palavra em que `at` está, como num duplo clique.
    pub fn mark_word(&mut self, at: usize) {
        if self.is_secret {
            return self.mark_all();
        }
        let first = self.text[at..].chars().next();
        let first = first.or(self.text[..at].chars().next_back());
        let is_same = |c: char| first.is_some_and(|first| is_word(c) == is_word(first));
        let end = self.text[at..].find(|c| !is_same(c));
        let start = self.text[..at].rfind(|c| !is_same(c));
        self.anchor = start.map_or(0, |start| {
            start + self.text[start..].chars().next().map_or(0, char::len_utf8)
        });
        self.caret = end.map_or(self.text.len(), |end| at + end);
        self.is_typing = false;
    }

    pub fn mark_all(&mut self) {
        (self.anchor, self.caret) = (0, self.text.len());
        self.is_typing = false;
    }

    fn keep(&mut self) {
        let now = Moment {
            text: self.text.clone(),
            caret: self.caret,
        };
        if self.past.len() == MOST {
            self.past.remove(0);
        }
        self.past.push(now);
    }

    /// Troca o trecho marcado por `text`. O que vem de fora pode ter linhas e tabulações, e aqui só há uma linha.
    pub fn put(&mut self, text: &str) {
        let marked = self.marked();
        let stay = self.text.chars().count() - self.text[marked.clone()].chars().count();
        let spare = self
            .most
            .map_or(usize::MAX, |most| most.saturating_sub(stay));
        let text: String = text
            .trim_end_matches(['\r', '\n'])
            .chars()
            .map(flat)
            .take(spare)
            .collect();
        if text.is_empty() && marked.is_empty() {
            return;
        }
        let is_letter = text.chars().count() == 1 && marked.is_empty();
        if !(is_letter && self.is_typing) {
            self.keep();
        }
        self.text.replace_range(marked.clone(), &text);
        self.go(marked.start + text.len(), false);
        self.is_typing = is_letter;
    }

    /// Apaga o trecho marcado ou, sem nenhum, o que há entre o cursor e `to`.
    pub fn erase(&mut self, to: usize) {
        if self.caret == self.anchor {
            self.anchor = to;
        }
        self.put("");
    }

    /// Troca tudo, com o cursor no fim. O que havia volta com o Ctrl+Z.
    pub fn write(&mut self, text: &str) {
        self.mark_all();
        self.put(text);
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(old) = self.past.pop() {
            self.text = old.text;
            self.go(old.caret, false);
        }
    }

    /// Se faz sentido agora. O que há para colar só se sabe perguntando a outro programa, e por isso a linha fica acesa.
    pub fn suits(&self, typing: Typing) -> bool {
        let marked = self.marked();
        match typing {
            Typing::Undo => self.can_undo(),
            Typing::Cut | Typing::Copy if self.is_secret => false,
            Typing::Cut | Typing::Copy | Typing::Clear => !marked.is_empty(),
            Typing::Paste => true,
            Typing::All => marked.len() < self.text.len(),
        }
    }
}

fn flat(letter: char) -> char {
    if letter.is_control() { ' ' } else { letter }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escrever_apagar_e_marcar() {
        let mut field = Field::default();
        field.put("aula de violão");
        field.erase(field.before());
        assert_eq!(field.text, "aula de violã");
        field.erase(field.before());
        assert_eq!(field.text, "aula de viol");
        field.erase(field.word());
        assert_eq!((field.text.as_str(), field.caret), ("aula de ", 8));
        field.erase(field.word());
        assert_eq!(field.text, "aula ");
        field.go(0, true);
        assert_eq!(field.marked(), 0..5);
        field.put("é");
        assert_eq!(
            (field.text.as_str(), field.caret, field.marked()),
            ("é", 2, 2..2)
        );
        field.go(0, false);
        assert_eq!((field.before(), field.after()), (0, 2));
        field.erase(field.after());
        assert_eq!((field.text.as_str(), field.after()), ("", 0));
    }

    #[test]
    fn campo_com_limite_so_aceita_o_que_cabe() {
        let mut field = Field {
            most: Some(5),
            ..Field::with("praia".into(), 5..5)
        };
        field.put("s");
        assert_eq!(field.text, "praia");
        // O que está marcado dá lugar ao que entra.
        field.go(0, true);
        field.put("férias de verão");
        assert_eq!((field.text.as_str(), field.caret), ("féria", 6));
    }

    #[test]
    fn letras_seguidas_se_desfazem_juntas() {
        let mut field = Field::default();
        for letter in ["f", "o", "t", "o"] {
            field.put(letter);
        }
        field.go(2, false);
        field.put("x");
        assert_eq!(field.text, "foxto");
        field.write("praia");
        field.undo();
        assert_eq!((field.text.as_str(), field.caret), ("foxto", 5));
        field.undo();
        assert_eq!(field.text, "foto");
        field.undo();
        assert_eq!(field.text, "");
        assert!(!field.can_undo());
        field.undo();
    }

    #[test]
    fn duplo_clique_marca_a_palavra() {
        let mut field = Field::default();
        field.put("ext:jpg violão.mkv");
        for (at, word) in [
            (0, "ext"),
            (3, ":"),
            (5, "jpg"),
            (9, "violão"),
            (field.text.len(), "mkv"),
        ] {
            field.mark_word(at);
            assert_eq!(field.chosen(), word, "{at}");
        }
        let mut empty = Field::default();
        empty.mark_word(0);
        assert_eq!(empty.chosen(), "");
    }

    #[test]
    fn setas_soltam_o_trecho_na_ponta_dele() {
        let mut field = Field::default();
        field.put("aula de violão");
        field.go(5, false);
        field.walk(true, true, true);
        assert_eq!(field.chosen(), "de ");
        field.walk(false, false, false);
        assert_eq!((field.caret, field.anchor), (5, 5));
        field.walk(true, false, true);
        field.walk(true, false, true);
        assert_eq!(field.caret, field.text.len());
        field.walk(false, false, true);
        assert_eq!(field.caret, 8);
    }

    #[test]
    fn colar_varias_linhas_vira_uma() {
        let mut field = Field::default();
        field.put("um\ndois\ttrês\r\n");
        assert_eq!(field.text, "um dois três");
        let undo = field.past.len();
        field.put("");
        assert_eq!(field.past.len(), undo);
    }
}
