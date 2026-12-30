//! O que se escreve no campo de busca.

#[derive(Debug, Default)]
pub struct Field {
    pub text: String,
    pub caret: usize,
    /// Onde começou o trecho marcado, que vai até o cursor.
    pub anchor: usize,
}

impl Field {
    pub fn marked(&self) -> std::ops::Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn go(&mut self, to: usize, keep: bool) {
        self.caret = to;
        if !keep {
            self.anchor = to;
        }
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
        let rest = self.text[..self.caret].trim_end();
        let space = rest.rfind(char::is_whitespace);
        space.map_or(0, |at| {
            at + rest[at..].chars().next().map_or(1, char::len_utf8)
        })
    }

    /// Troca o trecho marcado por `text`.
    pub fn put(&mut self, text: &str) {
        let marked = self.marked();
        self.text.replace_range(marked.clone(), text);
        self.go(marked.start + text.len(), false);
    }

    /// Apaga o trecho marcado ou, sem nenhum, o que há entre o cursor e `to`.
    pub fn erase(&mut self, to: usize) {
        if self.caret == self.anchor {
            self.anchor = to;
        }
        self.put("");
    }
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
}
