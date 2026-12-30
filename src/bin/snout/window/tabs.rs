//! As abas: várias buscas na mesma janela, uma de cada vez.
//!
//! Só a da frente tem lista, no serviço e na tela. As outras são o que está em `Tab`, poucas centenas de bytes, e a busca é refeita quando a pessoa volta a uma delas. Isso leva milissegundos, e o que mudou no disco nesse meio tempo já aparece certo.

use super::strip::Strip;
use super::{App, PATIENCE, send, warn_if};
use crate::extras;
use crate::start::Start;
use snout::chosen::Selection;
use snout::how::Manners;
use snout::kind::Kind;
use snout::pipe::wide;
use snout::protocol::Row;
use snout::search::Order;
use std::cell::{Cell, RefCell};
use std::hash::{DefaultHasher, Hash, Hasher};
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SC_CLOSE, SetWindowTextW, WM_SYSCOMMAND,
};

/// Mais que isto numa janela e os nomes já não se leem. Quem precisa de mais abre outra janela.
const MOST: usize = 20;
/// Quantas fechadas dá para trazer de volta.
const MOST_CLOSED: usize = 10;
/// Até quantos itens escolhidos uma aba lembra. Para saber se ainda são os mesmos é preciso pedir todos ao serviço.
const MOST_KEPT: u32 = 1000;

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
enum Kept {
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
    manners: Manners,
    order: (Order, bool),
    /// A propriedade que a ordenava, se era por uma.
    by: extras::Order,
    /// O primeiro item que aparecia na tela.
    top: u32,
    kept: Kept,
}

impl Tab {
    /// Uma aba nova. O que o pedido não diz continua como estava na da frente.
    fn new(start: &Start, manners: Manners, order: (Order, bool), by: extras::Order) -> Self {
        let is_asked = start.order.is_some() || start.by.is_some();
        Self {
            text: start.text.clone(),
            kind: start.kind,
            manners: manners.before(&start.text),
            order: start.order.unwrap_or(order),
            by: if is_asked { start.by.clone() } else { by },
            top: 0,
            kept: Kept::Nothing,
        }
    }
}

/// As abas que não estão na frente, na ordem da tira. A da frente não fica aqui, porque o estado dela é o da própria janela.
#[derive(Default)]
struct Shelf {
    others: Vec<Tab>,
    /// O lugar da que está na frente.
    at: usize,
    /// Da que fechou há mais tempo para a última, com o lugar que cada uma tinha.
    closed: Vec<(usize, Tab)>,
}

impl Shelf {
    fn count(&self) -> usize {
        self.others.len() + 1
    }

    /// A aba neste lugar. `None` é a da frente.
    fn get(&self, at: usize) -> Option<&Tab> {
        match at.cmp(&self.at) {
            std::cmp::Ordering::Less => self.others.get(at),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => self.others.get(at - 1),
        }
    }

    /// Guarda a da frente para uma nova tomar o lugar, no fim da tira.
    fn open(&mut self, now: Tab) {
        self.others.insert(self.at, now);
        self.at = self.others.len();
    }

    /// Guarda a da frente e devolve a que passa a ocupar o lugar dela.
    fn go(&mut self, to: usize, now: Tab) -> Option<Tab> {
        if to == self.at || to >= self.count() {
            return None;
        }
        self.others.insert(self.at, now);
        self.at = to;
        Some(self.others.remove(to))
    }

    /// Fecha a da frente e devolve a que fica no lugar: a seguinte ou, sem ela, a anterior.
    fn close(&mut self, now: Tab) -> Option<Tab> {
        let last = self.others.len().checked_sub(1)?;
        self.remember(self.at, now);
        self.at = self.at.min(last);
        Some(self.others.remove(self.at))
    }

    /// Fecha uma que não está na frente.
    fn close_other(&mut self, at: usize) {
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
    fn reopen(&mut self, now: Tab) -> Option<Tab> {
        let (at, tab) = self.closed.pop()?;
        self.others.insert(self.at, now);
        self.at = at.min(self.others.len());
        Some(tab)
    }

    /// O lugar da próxima ou da anterior. Depois da última vem a primeira.
    fn beside(&self, is_next: bool) -> usize {
        let count = self.count();
        (self.at + if is_next { 1 } else { count - 1 }) % count
    }
}

#[derive(Default)]
pub struct Tabs {
    shelf: RefCell<Shelf>,
    pub strip: Strip,
    /// O texto do campo está sendo trocado pelo da outra aba, e isso não é a pessoa escrevendo.
    is_moving: Cell<bool>,
    /// O que pôr de volta quando a lista da busca com este número chegar.
    back: RefCell<Option<(u64, u32, Kept)>>,
}

impl Tabs {
    pub fn count(&self) -> usize {
        self.shelf.borrow().count()
    }

    pub fn current(&self) -> usize {
        self.shelf.borrow().at
    }

    pub fn is_moving(&self) -> bool {
        self.is_moving.get()
    }

    pub fn can(&self, how: Tabbing) -> bool {
        let shelf = self.shelf.borrow();
        match how {
            Tabbing::New => shelf.count() < MOST,
            Tabbing::Close => true,
            Tabbing::Reopen => !shelf.closed.is_empty() && shelf.count() < MOST,
            Tabbing::Next | Tabbing::Previous => shelf.count() > 1,
        }
    }

    /// O que pôr de volta na lista que está na tela, se ela é de uma aba que voltou. Enquanto os arquivos ainda são lidos ela cresce, e os lugares de antes ainda não existem.
    fn due(&self, serial: u64, is_growing: bool) -> Option<(u32, Kept)> {
        let mut back = self.back.borrow_mut();
        let back = back.take_if(|back| back.0 == serial && !is_growing);
        back.map(|(_, top, kept)| (top, kept))
    }

    /// O que uma aba ia pôr de volta e ainda não pôs, porque a lista dela não chegou inteira.
    fn pending(&self, serial: u64) -> Option<(u32, Kept)> {
        let back = self.back.take().filter(|back| back.0 == serial);
        back.map(|(_, top, kept)| (top, kept))
    }

    /// A busca e o filtro de uma aba. `None` é a da frente.
    pub fn read<T>(&self, at: usize, with: impl FnOnce(Option<&Tab>) -> T) -> T {
        with(self.shelf.borrow().get(at))
    }
}

/// Uma marca de quem são estes itens, na ordem em que estão.
fn print(rows: &[Row]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for row in rows {
        (&row.folder, &row.name).hash(&mut hasher);
    }
    hasher.finish()
}

impl App {
    pub fn tab(&self, how: Tabbing) {
        if !self.tabs.can(how) {
            return warn_if(true);
        }
        match how {
            Tabbing::New => self.new_tab(&Start::default()),
            Tabbing::Close => self.close_tab(self.tabs.current()),
            Tabbing::Reopen => self.swap_tab(Shelf::reopen),
            Tabbing::Next | Tabbing::Previous => {
                let to = self.tabs.shelf.borrow().beside(how == Tabbing::Next);
                self.go_to_tab(to);
            }
        }
    }

    pub fn new_tab(&self, start: &Start) {
        let by = self.extra_order.borrow().clone();
        let new = Tab::new(start, self.manners.get(), self.order.get(), by);
        self.swap_tab(|shelf, now| {
            shelf.open(now);
            Some(new)
        });
        // Uma aba nova pede uma busca nova.
        self.focus_search();
    }

    pub fn go_to_tab(&self, to: usize) {
        self.swap_tab(|shelf, now| shelf.go(to, now));
    }

    /// As setas com o teclado na tira, onde ele continua depois da troca.
    pub fn step_tab(&self, is_next: bool) {
        let to = self.tabs.shelf.borrow().beside(is_next);
        self.go_to_tab(to);
        if let Some(strip) = self.strip_stop() {
            // SAFETY: a janela é nossa.
            unsafe { SetFocus(strip) };
        }
    }

    /// Fecha uma aba. Fechar a única é o mesmo que apertar o X da janela.
    pub fn close_tab(&self, at: usize) {
        if self.tabs.count() == 1 {
            // SAFETY: a janela é nossa.
            unsafe { PostMessageW(self.window, WM_SYSCOMMAND, SC_CLOSE as usize, 0) };
        } else if at == self.tabs.current() {
            self.swap_tab(Shelf::close);
        } else if at < self.tabs.count() {
            self.tabs.shelf.borrow_mut().close_other(at);
            self.show_strip();
        }
    }

    /// Troca a aba da frente pela que `pick` devolver depois de guardar o estado da janela.
    fn swap_tab(&self, pick: impl FnOnce(&mut Shelf, Tab) -> Option<Tab>) {
        self.close_hints();
        let in_list = self.end_rename();
        let now = self.as_tab();
        let next = pick(&mut self.tabs.shelf.borrow_mut(), now);
        let Some(next) = next else { return };
        self.mark_filter(next.kind);
        self.manners.set(next.manners);
        self.take_order(next.order, next.by);
        self.tabs.is_moving.set(true);
        // Assim o Ctrl+Z também esquece o texto da outra aba, que aqui não quer dizer nada.
        // SAFETY: o campo é nosso e o texto termina em zero.
        unsafe { SetWindowTextW(self.edit, wide(&next.text).as_ptr()) };
        self.tabs.is_moving.set(false);
        send(self.edit, EM_SETSEL, i32::MAX as usize, i32::MAX as isize);
        self.search();
        let back = (self.serial.get(), next.top, next.kept);
        self.tabs.back.replace(Some(back));
        self.show_strip();
        // Quem estava na lista continua nela, e quem estava em qualquer outro lugar volta ao campo.
        // SAFETY: as janelas são nossas.
        unsafe { SetFocus(if in_list { self.list } else { self.edit }) };
    }

    /// Termina a edição de um nome, que ficaria aberta em cima de outra lista. Devolve se o teclado estava na lista.
    fn end_rename(&self) -> bool {
        let is_renaming = self.renaming.borrow().is_some();
        // SAFETY: a janela é nossa.
        unsafe {
            if is_renaming {
                SetFocus(self.list);
            }
            GetFocus() == self.list
        }
    }

    /// O estado da janela, para a aba voltar igual.
    fn as_tab(&self) -> Tab {
        let is_here = self.view.borrow().serial == self.serial.get();
        if is_here {
            self.settle();
        }
        let pending = self.tabs.pending(self.serial.get());
        let (top, kept) = match pending {
            Some(back) if !is_here || self.is_untouched() => back,
            _ if is_here => (self.first_shown(), self.kept()),
            _ => (0, Kept::Nothing),
        };
        Tab {
            text: self.asked.borrow().clone(),
            kind: self.kind.get(),
            manners: self.manners.get(),
            order: self.order.get(),
            by: self.extra_order.borrow().clone(),
            top,
            kept,
        }
    }

    fn kept(&self) -> Kept {
        let selection = self.selection.borrow().clone();
        let many = selection.items.len();
        if many == 0 {
            return Kept::Nothing;
        }
        if let Some((at, row)) = &*self.only.borrow() {
            return Kept::One(*at, row.clone());
        }
        let (total, list) = (self.view.borrow().total, self.view.borrow().list);
        if many == total {
            return Kept::All;
        }
        let rows = (many <= MOST_KEPT)
            .then(|| self.client.take(list, &selection.items, PATIENCE))
            .flatten();
        rows.map_or(Kept::Nothing, |rows| Kept::Many(selection, print(&rows)))
    }

    /// Se a pessoa ainda não rolou a lista nem escolheu nada nela.
    fn is_untouched(&self) -> bool {
        self.first_shown() == 0 && self.selection.borrow().items.is_empty()
    }

    /// A lista da busca nova chegou inteira: se ela é de uma aba que voltou, põe a rolagem e a escolha como estavam.
    pub fn restore_tab(&self) {
        let (serial, list, total) = {
            let view = self.view.borrow();
            (view.serial, view.list, view.total)
        };
        let Some((top, kept)) = self.tabs.due(serial, self.is_growing()) else {
            return;
        };
        // Durante uma leitura longa a pessoa pode ter escolhido outra coisa, e é essa que vale.
        if total == 0 || !self.is_untouched() {
            return;
        }
        self.scroll_to(top.min(total - 1));
        match kept {
            Kept::Nothing => {}
            Kept::One(at, row) => {
                let at = at.min(total - 1);
                self.need(at as i32, at as i32);
                let place = self.view.borrow().find(at, &row);
                if place.is_some() {
                    self.select(place);
                }
            }
            Kept::All => self.select_all(),
            Kept::Many(selection, mark) => {
                let rows = self.client.take(list, &selection.items, PATIENCE);
                if rows.is_some_and(|rows| print(&rows) == mark) {
                    self.choose(&selection);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::how::Manner;

    const BY_NAME: (Order, bool) = (Order::Name, false);

    fn asks(text: &str) -> Start {
        Start {
            text: text.into(),
            ..Start::default()
        }
    }

    fn tab(text: &str) -> Tab {
        Tab::new(&asks(text), Manners::NONE, BY_NAME, None)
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
        let first = Tab::new(&asks(""), regex, BY_NAME, None);
        assert_eq!(first.manners, regex);
        shelf.open(first);
        let second = Tab::new(&asks(""), case, BY_NAME, None);
        let back = shelf.go(0, second).unwrap();
        assert_eq!(back.manners, regex);
        let back = shelf.go(1, back).unwrap();
        assert_eq!(back.manners, case);
        let left = shelf.close(back).unwrap();
        assert_eq!(left.manners, regex);
        assert_eq!(shelf.reopen(left).unwrap().manners, case);
    }

    #[test]
    fn aba_nova_continua_a_da_frente_so_no_que_nao_foi_pedido() {
        let (regex, by_size) = (Manners::NONE.toggled(Manner::Regex), (Order::Size, true));
        let empty = Tab::new(&Start::default(), regex, by_size, None);
        assert_eq!((empty.manners, empty.order), (regex, by_size));
        // Como expressão, a barra do caminho quereria dizer outra coisa.
        let ready = Tab::new(&asks(r"c:\fotos\"), regex, by_size, None);
        assert_eq!((ready.manners, ready.order), (Manners::NONE, by_size));
        let start = Start {
            order: Some(BY_NAME),
            ..Start::default()
        };
        assert_eq!(Tab::new(&start, regex, by_size, None).order, BY_NAME);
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
        let tabs = Tabs::default();
        let leave = |serial| _ = tabs.back.replace(Some((serial, 40, Kept::All)));
        leave(7);
        // A lista de outra busca e a que ainda está crescendo não gastam o que está guardado.
        assert_eq!(tabs.due(6, false), None);
        assert_eq!(tabs.due(7, true), None);
        assert_eq!(tabs.due(7, false), Some((40, Kept::All)));
        assert_eq!(tabs.due(7, false), None);
        // Quem troca de aba no meio da leitura também não perde.
        leave(8);
        assert_eq!(tabs.due(8, true), None);
        assert_eq!(tabs.pending(8), Some((40, Kept::All)));
        leave(9);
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
}
