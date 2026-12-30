//! O que há numa tela em que se escreve, marca ou escolhe: a pasta de destino, os nomes novos, as datas. Quem a desenha é o `panel.rs`, e o que cada uma faz está em `window/forms.rs`.

use super::desk::Errand;
use super::field::Field;
use super::menu::Command;
use super::panel::Answer;
use super::programs::Program;
use super::window::{Board, Chooser, Disks, Shown, Site};
use snout::changes::News;
use snout::protocol::Row;
use std::ops::Range;

pub struct Input {
    pub title: &'static str,
    pub field: Field,
    /// Um botão ao lado do campo.
    pub side: Option<(&'static str, Answer)>,
    /// A largura dele, se não for a da tela.
    pub wide: Option<i32>,
}

impl Input {
    pub fn new(title: &'static str, text: String) -> Self {
        let end = text.len();
        Self {
            title,
            field: Field::with(text, 0..end),
            side: None,
            wide: None,
        }
    }
}

pub struct Check {
    pub label: String,
    pub is_on: bool,
    /// Se ele depende de outra coisa que falta, e por isso não muda agora.
    pub is_off: bool,
}

impl Check {
    pub fn new(label: &str, is_on: bool) -> Self {
        Self {
            label: label.to_owned(),
            is_on,
            is_off: false,
        }
    }
}

/// O que a segunda metade de uma linha é da primeira.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    /// Uma explicação.
    #[default]
    About,
    /// O nome que ela vai ter.
    Next,
    /// O mesmo nome.
    Same,
    /// Um nome que não vale, e por quê.
    Wrong(String),
}

/// Uma linha da lista: o que ela é e, na outra metade, o que se sabe dela.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub name: String,
    pub more: String,
    pub state: State,
    /// Nas pontas da linha, na lista do que mudou por último: o que houve e quando.
    pub edges: Option<(&'static str, String)>,
    /// O sistema de arquivos de um disco e como ele está, na ponta direita.
    pub ends: Option<(String, &'static str)>,
    /// Se ela fica apagada, como um disco que saiu da busca.
    pub is_faint: bool,
    /// O atalho de um comando, na ponta direita, e se foi a pessoa que o escolheu.
    pub key: Option<String>,
    pub is_own: bool,
    /// Se está marcada, nas listas em que cada linha é uma caixa.
    pub check: Option<bool>,
    /// O símbolo da frente, e se a linha é de uma que está acima dela.
    pub sign: u16,
    pub is_inside: bool,
    /// O que um leitor de tela diz, onde o nome sozinho não basta.
    pub spoken: Option<String>,
}

#[derive(Default)]
pub struct List {
    pub items: Vec<Item>,
    /// A escolhida, nas telas em que se escolhe uma.
    pub at: Option<usize>,
    pub can_choose: bool,
    /// Os botões ao lado dela, de cima para baixo.
    pub beside: Vec<(&'static str, Answer)>,
    /// O que aparece no lugar dela quando está vazia.
    pub empty: &'static str,
    /// A primeira que aparece e quantas cabem.
    pub top: usize,
    pub room: usize,
}

impl List {
    pub fn roll(&mut self, by: isize) {
        let last = self.items.len().saturating_sub(self.room);
        self.top = self.top.saturating_add_signed(by).min(last);
    }

    /// Aponta outra linha, sem sair da lista, e rola até ela aparecer.
    pub fn point(&mut self, to: usize) {
        let Some(last) = self.items.len().checked_sub(1) else {
            return self.at = None;
        };
        let to = to.min(last);
        self.at = self.can_choose.then_some(to);
        // Antes de a tela ser montada ainda não se sabe quantas cabem.
        self.top = self
            .top
            .clamp((to + 1).saturating_sub(self.room.max(1)), to);
    }

    pub fn step(&mut self, by: isize) {
        if self.can_choose {
            let to = self.at.map_or(0, |at| at.saturating_add_signed(by));
            self.point(to);
        } else {
            self.roll(by);
        }
    }

    /// Troca o que há nela, com a mesma linha apontada se ela ainda existir.
    pub fn fill(&mut self, items: Vec<Item>) {
        self.items = items;
        self.roll(0);
        match self.at {
            Some(at) => self.point(at),
            None => self.at = (self.can_choose && !self.items.is_empty()).then_some(0),
        }
    }
}

/// O que vem depois do título, de cima para baixo.
pub enum Part {
    Line(String),
    /// O mesmo, em segundo plano.
    Note(String),
    Input(usize),
    /// Dois campos, um ao lado do outro.
    Pair(usize, usize),
    /// Duas caixas, lado a lado se couberem.
    Checks(usize, usize),
    Check(usize),
    List,
    /// O campo que recebe uma combinação de teclas, com o nome de quem ela é.
    Catch,
    News,
}

/// As Opções: uma folha por parte, e uma só à mostra.
#[derive(Default)]
pub struct Sheets {
    pub at: usize,
    pub all: Vec<Sheet>,
    /// O comando de cada caixa e de cada bolinha, na ordem de `Form::checks`.
    pub commands: Vec<Command>,
}

pub struct Sheet {
    pub name: &'static str,
    pub blocks: Vec<Block>,
}

/// Um pedaço de uma folha, com o título dele e quais das caixas são suas.
pub enum Block {
    Boxes(String, Range<usize>),
    /// Uma escolha entre várias.
    Choice(String, Range<usize>),
    /// O que tem uma tela só para si.
    Another {
        title: String,
        line: String,
        button: &'static str,
        command: Command,
    },
}

impl Block {
    pub fn title(&self) -> &str {
        match self {
            Self::Boxes(title, _) | Self::Choice(title, _) | Self::Another { title, .. } => title,
        }
    }
}

/// Para que é a tela.
pub enum Purpose {
    /// Uma pasta, escrita à mão onde o sistema não tem quem pergunte.
    Into(Errand),
    /// Um programa para abrir um arquivo, dos que há no computador.
    With {
        path: Vec<u8>,
        all: Vec<Program>,
    },
    /// As datas, com o que estava escrito quando a tela abriu.
    Dates {
        rows: Vec<Row>,
        before: [String; 2],
    },
    /// Os nomes de vários itens. `is_read` diz se deu para entender o que está escrito.
    Many {
        rows: Vec<Row>,
        is_read: bool,
    },
    /// As pastas fora da busca, com o caminho inteiro de cada uma.
    Without(Vec<String>),
    /// O que mudou por último, e as palavras da última pergunta feita ao serviço.
    Latest {
        news: Vec<News>,
        words: String,
    },
    /// As teclas dos comandos.
    Shortcuts(Board),
    /// As colunas com o que cada arquivo diz de si.
    Columns(Chooser),
    /// Os favoritos, com o nome, a ordem e a pasta de cada um.
    Organize(Shown),
    /// Os discos do índice.
    Drives(Disks),
    /// A busca pelo navegador.
    Web(Site),
    Options(Sheets),
}

pub struct Form {
    pub purpose: Purpose,
    pub title: String,
    pub wide: i32,
    pub parts: Vec<Part>,
    pub inputs: Vec<Input>,
    pub checks: Vec<Check>,
    pub list: List,
    /// O que há para dizer sobre o que está escrito, e se é um problema.
    pub news: (String, bool),
    /// Se já dá para apertar o botão principal.
    pub can: bool,
    /// Da direita para a esquerda, a partir do principal.
    pub buttons: Vec<(String, Answer)>,
}

impl Form {
    pub fn is_off(&self, answer: &Answer) -> bool {
        match answer {
            Answer::Give => !self.can,
            _ => match &self.purpose {
                Purpose::Drives(disks) => disks.is_off(self.list.at, answer),
                Purpose::Web(site) => site.is_off(answer),
                _ if *answer == Answer::Drop => self.list.at.is_none(),
                Purpose::Shortcuts(board) => board.is_off(answer),
                Purpose::Organize(shown) => shown.is_off(answer),
                _ => false,
            },
        }
    }

    pub fn text(&self, at: usize) -> &str {
        self.inputs.get(at).map_or("", |input| &input.field.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lista_rola_ate_a_linha_apontada() {
        let mut list = List {
            can_choose: true,
            room: 4,
            ..List::default()
        };
        list.step(1);
        assert_eq!(list.at, None);
        list.fill(vec![Item::default(); 10]);
        assert_eq!((list.at, list.top), (Some(0), 0));
        for _ in 0..5 {
            list.step(1);
        }
        assert_eq!((list.at, list.top), (Some(5), 2));
        list.step(100);
        assert_eq!((list.at, list.top), (Some(9), 6));
        list.step(-8);
        assert_eq!((list.at, list.top), (Some(1), 1));
        list.fill(vec![Item::default(); 3]);
        assert_eq!((list.at, list.top), (Some(1), 0));
        list.fill(Vec::new());
        assert_eq!((list.at, list.top), (None, 0));
        // Onde não se escolhe nada, as setas só rolam.
        list.can_choose = false;
        list.fill(vec![Item::default(); 10]);
        list.step(3);
        assert_eq!((list.at, list.top), (None, 3));
        list.roll(100);
        assert_eq!(list.top, 6);
    }
}
