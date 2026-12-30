//! As abas: várias buscas na mesma janela, uma de cada vez.
//!
//! Só a da frente tem lista, no serviço e na tela. As outras são o que está em `Tab`, poucas centenas de bytes, e a busca é refeita quando a pessoa volta a uma delas. Isso leva milissegundos, e o que mudou no disco nesse meio tempo já aparece certo.

use crate::extras;
use snout::chosen::Selection;
use snout::how::Manners;
use snout::kind::Kind;
use snout::protocol::Row;
use snout::search::Order;
use snout::text::{plain, text};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Mais que isto numa janela e os nomes já não se leem. Quem precisa de mais abre outra janela.
const MOST: usize = 20;
/// Quantas fechadas dá para trazer de volta.
const MOST_CLOSED: usize = 10;
/// Até quantos itens escolhidos uma aba lembra. Para saber se ainda são os mesmos é preciso pedir todos ao serviço.
pub const MOST_KEPT: u32 = 1000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tabbing {
    New,
    Close,
    Reopen,
    Next,
    Previous,
}

/// O que estava escolhido numa aba que saiu da frente.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Kept {
    #[default]
    Nothing,
    /// Um item é reconhecido mesmo que tenha mudado um pouco de lugar.
    One(u32, Row),
    All,
    /// As posições, e uma marca de quem estava nelas. Se a lista mudou, são outros arquivos, e a escolha não volta.
    Many(Selection, u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub text: String,
    pub kind: Option<Kind>,
    /// Os jeitos de comparar ligados no menu. São da aba, como o filtro: duas podem olhar o mesmo texto de jeitos diferentes.
    pub manners: Manners,
    pub order: (Order, bool),
    /// A propriedade que a ordenava, se era por uma.
    pub by: extras::Order,
    /// O primeiro item que aparecia na tela.
    pub top: u32,
    pub kept: Kept,
}

impl Tab {
    /// Uma aba nova, que continua como a da frente no que não foi pedido.
    pub fn new(
        text: String,
        kind: Option<Kind>,
        manners: Manners,
        order: (Order, bool),
        by: extras::Order,
    ) -> Self {
        Self {
            manners: manners.before(&text),
            text,
            kind,
            order,
            by,
            top: 0,
            kept: Kept::Nothing,
        }
    }
}

/// O nome de uma aba: a busca ou, sem ela, o filtro.
pub fn name(search: &str, kind: Option<Kind>) -> String {
    match search.trim() {
        "" => plain(text().filters[kind.map_or(0, |kind| kind as usize + 1)]),
        search => search.to_owned(),
    }
}

/// A largura de cada aba para todas caberem.
pub fn share(room: i32, count: usize, most: i32) -> i32 {
    (room / count.max(1) as i32).min(most).max(1)
}

/// As abas que não estão na frente, na ordem da tira. A da frente não fica aqui, porque o estado dela é o da própria janela.
#[derive(Default)]
pub struct Shelf {
    others: Vec<Tab>,
    /// O lugar da que está na frente.
    pub at: usize,
    /// Da que fechou há mais tempo para a última, com o lugar que cada uma tinha.
    closed: Vec<(usize, Tab)>,
    /// O que pôr de volta quando a lista da busca com este número chegar.
    back: Option<(u64, u32, Kept)>,
}

impl Shelf {
    pub fn count(&self) -> usize {
        self.others.len() + 1
    }

    pub fn can(&self, how: Tabbing) -> bool {
        match how {
            Tabbing::New => self.count() < MOST,
            Tabbing::Close => true,
            Tabbing::Reopen => !self.closed.is_empty() && self.count() < MOST,
            Tabbing::Next | Tabbing::Previous => self.count() > 1,
        }
    }

    /// A aba neste lugar. `None` é a da frente.
    pub fn get(&self, at: usize) -> Option<&Tab> {
        match at.cmp(&self.at) {
            std::cmp::Ordering::Less => self.others.get(at),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => self.others.get(at - 1),
        }
    }

    /// Guarda a da frente para uma nova tomar o lugar, no fim da tira.
    pub fn open(&mut self, now: Tab) {
        self.others.insert(self.at, now);
        self.at = self.others.len();
    }

    /// Guarda a da frente e devolve a que passa a ocupar o lugar dela.
    pub fn go(&mut self, to: usize, now: Tab) -> Option<Tab> {
        if to == self.at || to >= self.count() {
            return None;
        }
        self.others.insert(self.at, now);
        self.at = to;
        Some(self.others.remove(to))
    }

    /// Fecha a da frente e devolve a que fica no lugar: a seguinte ou, sem ela, a anterior.
    pub fn close(&mut self, now: Tab) -> Option<Tab> {
        let last = self.others.len().checked_sub(1)?;
        self.remember(self.at, now);
        self.at = self.at.min(last);
        Some(self.others.remove(self.at))
    }

    /// Fecha uma que não está na frente.
    pub fn close_other(&mut self, at: usize) {
        let place = if at > self.at { at - 1 } else { at };
        let tab = self.others.remove(place);
        self.remember(at, tab);
        if at < self.at {
            self.at -= 1;
        }
    }

    fn remember(&mut self, at: usize, tab: Tab) {
        self.closed.push((at, tab));
        if self.closed.len() > MOST_CLOSED {
            self.closed.remove(0);
        }
    }

    /// Guarda a da frente e devolve a última que fechou, que volta para onde estava.
    pub fn reopen(&mut self, now: Tab) -> Option<Tab> {
        let (at, tab) = self.closed.pop()?;
        self.others.insert(self.at, now);
        self.at = at.min(self.others.len());
        Some(tab)
    }

    /// O lugar da próxima ou da anterior. Depois da última vem a primeira.
    pub fn beside(&self, is_next: bool) -> usize {
        let count = self.count();
        (self.at + if is_next { 1 } else { count - 1 }) % count
    }

    /// A aba que veio para a frente fez a busca com este número.
    pub fn expect(&mut self, serial: u64, top: u32, kept: Kept) {
        self.back = Some((serial, top, kept));
    }

    /// O que pôr de volta na lista que está na tela, se ela é de uma aba que voltou. Enquanto os arquivos ainda são lidos ela cresce, e os lugares de antes ainda não existem.
    pub fn due(&mut self, serial: u64, is_growing: bool) -> Option<(u32, Kept)> {
        let back = self.back.take_if(|back| back.0 == serial && !is_growing);
        back.map(|(_, top, kept)| (top, kept))
    }

    /// O que uma aba ia pôr de volta e ainda não pôs, porque a lista dela não chegou inteira.
    pub fn pending(&mut self, serial: u64) -> Option<(u32, Kept)> {
        let back = self.back.take().filter(|back| back.0 == serial);
        back.map(|(_, top, kept)| (top, kept))
    }
}

/// Uma marca de quem são estes itens, na ordem em que estão.
pub fn print(rows: &[Row]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for row in rows {
        (&row.folder, &row.name).hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::how::Manner;

    const BY_NAME: (Order, bool) = (Order::Name, false);

    fn tab(text: &str) -> Tab {
        Tab::new(text.to_owned(), None, Manners::NONE, BY_NAME, None)
    }

    /// A estante e o texto da aba que está na janela.
    struct Window(Shelf, String);

    impl Window {
        fn with(texts: &[&str]) -> Self {
            let mut out = Self(Shelf::default(), texts[0].into());
            for text in &texts[1..] {
                out.0.open(tab(&out.1));
                out.1 = (*text).into();
            }
            out
        }

        fn swap(&mut self, pick: impl FnOnce(&mut Shelf, Tab) -> Option<Tab>) -> bool {
            let next = pick(&mut self.0, tab(&self.1));
            let is_some = next.is_some();
            if let Some(next) = next {
                self.1 = next.text;
            }
            is_some
        }

        /// A tira como a pessoa a vê, com a da frente entre colchetes.
        fn seen(&self) -> String {
            let name = |at| match self.0.get(at) {
                Some(tab) => tab.text.clone(),
                None => format!("[{}]", self.1),
            };
            (0..self.0.count()).map(name).collect::<Vec<_>>().join(" ")
        }
    }

    #[test]
    fn abas_abrem_no_fim_e_trocam_de_lugar_com_a_da_frente() {
        let mut window = Window::with(&["a"]);
        assert_eq!(window.seen(), "[a]");
        assert!(!window.swap(|shelf, now| shelf.go(0, now)));
        window = Window::with(&["a", "b", "c"]);
        assert_eq!(window.seen(), "a b [c]");
        assert!(window.swap(|shelf, now| shelf.go(0, now)));
        assert_eq!(window.seen(), "[a] b c");
        assert!(window.swap(|shelf, now| shelf.go(1, now)));
        assert_eq!(window.seen(), "a [b] c");
        // O lugar em que já está e um que não existe não mudam nada.
        assert!(!window.swap(|shelf, now| shelf.go(1, now)));
        assert!(!window.swap(|shelf, now| shelf.go(3, now)));
        assert_eq!(window.seen(), "a [b] c");
    }

    #[test]
    fn proxima_e_anterior_dao_a_volta() {
        let mut window = Window::with(&["a", "b", "c"]);
        assert_eq!(window.0.beside(true), 0);
        assert_eq!(window.0.beside(false), 1);
        window.swap(|shelf, now| shelf.go(0, now));
        assert_eq!(window.0.beside(false), 2);
        assert_eq!(Window::with(&["a"]).0.beside(true), 0);
    }

    #[test]
    fn fechar_deixa_a_seguinte_e_reabrir_devolve_ao_lugar() {
        let mut window = Window::with(&["a", "b", "c", "d"]);
        window.swap(|shelf, now| shelf.go(1, now));
        assert!(window.swap(Shelf::close));
        assert_eq!(window.seen(), "a [c] d");
        window.0.close_other(0);
        assert_eq!(window.seen(), "[c] d");
        window.0.close_other(1);
        assert_eq!(window.seen(), "[c]");
        // A única não se fecha por aqui: quem fecha é a janela.
        assert!(!window.swap(Shelf::close));
        for expected in ["c [d]", "[a] c d", "a [b] c d"] {
            assert!(window.swap(Shelf::reopen));
            assert_eq!(window.seen(), expected);
        }
        assert!(!window.swap(Shelf::reopen));
        // A última da tira deixa a anterior.
        window.swap(|shelf, now| shelf.go(3, now));
        assert!(window.swap(Shelf::close));
        assert_eq!(window.seen(), "a b [c]");
    }

    /// Um jeito de comparar esconde arquivos, então ele não pode passar de uma aba para outra sem a pessoa pedir, nem se perder no caminho.
    #[test]
    fn cada_aba_guarda_o_seu_jeito_de_comparar() {
        let on = |manner| Manners::NONE.toggled(manner);
        let (regex, case) = (on(Manner::Regex), on(Manner::Case));
        let mut shelf = Shelf::default();
        // A da frente tem as expressões ligadas. A nova começa igual, e a pessoa muda.
        let first = Tab::new(String::new(), None, regex, BY_NAME, None);
        assert_eq!(first.manners, regex);
        shelf.open(first);
        let second = Tab::new(String::new(), None, case, BY_NAME, None);
        let back = shelf.go(0, second).unwrap();
        assert_eq!(back.manners, regex);
        let back = shelf.go(1, back).unwrap();
        assert_eq!(back.manners, case);
        let left = shelf.close(back).unwrap();
        assert_eq!(left.manners, regex);
        assert_eq!(shelf.reopen(left).unwrap().manners, case);
    }

    #[test]
    fn so_as_ultimas_fechadas_voltam() {
        let mut window = Window::with(&["a", "b"]);
        for _ in 0..MOST_CLOSED + 5 {
            window.swap(Shelf::close);
            window.0.open(tab(&window.1));
            window.1 = "b".into();
        }
        assert_eq!(window.0.closed.len(), MOST_CLOSED);
    }

    #[test]
    fn escolha_da_aba_espera_a_leitura_dos_arquivos_terminar() {
        let mut tabs = Shelf::default();
        tabs.expect(7, 40, Kept::All);
        // A lista de outra busca e a que ainda está crescendo não gastam o que está guardado.
        assert_eq!(tabs.due(6, false), None);
        assert_eq!(tabs.due(7, true), None);
        assert_eq!(tabs.due(7, false), Some((40, Kept::All)));
        assert_eq!(tabs.due(7, false), None);
        // Quem troca de aba no meio da leitura também não perde.
        tabs.expect(8, 40, Kept::All);
        assert_eq!(tabs.due(8, true), None);
        assert_eq!(tabs.pending(8), Some((40, Kept::All)));
        tabs.expect(9, 40, Kept::All);
        assert_eq!(tabs.pending(10), None);
        assert_eq!(tabs.pending(9), None, "o de outra busca não fica guardado");
    }

    #[test]
    fn marca_muda_com_os_itens_e_com_a_ordem_deles() {
        let row = |folder: &str, name: &str| Row {
            folder: folder.into(),
            name: name.into(),
            ..Row::default()
        };
        let (a, b) = (row("C:\\x", "a"), row("C:\\x", "b"));
        let both = print(&[a.clone(), b.clone()]);
        assert_eq!(both, print(&[a.clone(), b.clone()]));
        assert_ne!(both, print(&[b, a.clone()]));
        assert_ne!(print(&[row("C:\\xa", "")]), print(&[a]));
    }
    #[test]
    fn abas_encolhem_para_caber() {
        assert_eq!(share(1000, 2, 200), 200);
        assert_eq!(share(1000, 5, 200), 200);
        assert_eq!(share(1000, 8, 200), 125);
        assert_eq!(share(0, 3, 200), 1);
        for count in 1..=MOST {
            assert!(share(500, count, 200) * count as i32 <= 500);
        }
    }

    #[test]
    fn aba_tem_o_nome_da_busca_ou_do_filtro() {
        assert_eq!(name(" foto praia ", Some(Kind::Picture)), "foto praia");
        assert_eq!(name("", None), plain(text().filters[0]));
        let picture = plain(text().filters[Kind::Picture as usize + 1]);
        assert_eq!(name("  ", Some(Kind::Picture)), picture);
    }
}
