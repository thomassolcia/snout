//! Quem lê o arquivo que o painel de visualização mostra, igual no Windows e no Linux. O que muda é como cada sistema abre uma imagem ou um texto.
//!
//! Tudo é lido numa thread só, que esquece o pedido anterior quando chega outro. Quem desce a lista com a seta passa por dezenas de arquivos, e só interessa o último.

use snout::fold::folded;
use snout::kind::{Kind, extension};
use snout::protocol::Row;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Quanto de um arquivo de texto aparece. Dá umas mil linhas, e com muito mais que isso o painel fica lento.
pub const START: usize = 64 * 1024;
/// Quanto esperar antes de um tipo demorado, para quem está só passando por ele.
const PASSING: Duration = Duration::from_millis(150);

/// O arquivo, o tamanho em que ele vai aparecer e a página, se tiver páginas.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub row: Row,
    pub room: (i32, i32),
    /// O lado do ícone de quem não tem imagem.
    pub icon: i32,
    pub page: u32,
}

/// Por que o arquivo não aparece por dentro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// Não há nada para mostrar de uma pasta.
    Folder,
    /// Está só na nuvem, e mostrar seria baixar.
    #[cfg(windows)]
    Away,
    Empty,
    Unknown,
}

/// O tipo do item, para decidir como olhar dentro dele.
pub fn kind(row: &Row) -> Kind {
    Kind::of(row.is_dir, &folded(extension(&row.name)))
}

fn is_pdf(row: &Row) -> bool {
    extension(&row.name).eq_ignore_ascii_case(b"pdf")
}

/// Se vale esperar um pouco antes de abrir este.
fn is_slow(row: &Row) -> bool {
    is_pdf(row) || kind(row) == Kind::Video
}

/// Se um byte destes não aparece em nenhum arquivo de texto. O ESC fica de fora da conta por causa das cores nos registros de alguns programas.
pub fn is_odd(byte: u8) -> bool {
    matches!(byte, 0..=8 | 14..=26 | 28..=31)
}

/// A largura que o painel pode ter numa janela com `room` de largura, sem espremer a lista.
pub fn fit(wanted: i32, room: i32, least: i32, list: i32) -> i32 {
    wanted.min(room - list).max(least)
}

/// O que a janela e a thread dividem.
struct Desk<F> {
    wanted: Option<Wish>,
    done: Option<(Wish, F)>,
    is_closed: bool,
}

type Shared<F> = (Mutex<Desk<F>>, Condvar);

pub struct Reader<F>(Arc<Shared<F>>);

impl<F: Send + 'static> Reader<F> {
    /// `load` lê um arquivo, e pode demorar. `around` recebe o trabalho inteiro da thread, para quem precisa preparar alguma coisa antes e desfazer depois. `notify` é chamado de lá quando há o que buscar com [`Reader::take`].
    pub fn start(
        load: impl Fn(&Wish) -> F + Send + 'static,
        around: impl FnOnce(&mut dyn FnMut()) + Send + 'static,
        notify: impl Fn() + Send + 'static,
    ) -> Self {
        let desk = Desk {
            wanted: None,
            done: None,
            is_closed: false,
        };
        let shared = Arc::new((Mutex::new(desk), Condvar::new()));
        let theirs = shared.clone();
        std::thread::spawn(move || around(&mut || work(&theirs, &load, &notify)));
        Self(shared)
    }

    /// Troca o pedido. O que ainda não começou é esquecido.
    pub fn ask(&self, wish: Option<Wish>) {
        let (desk, changed) = &*self.0;
        let mut desk = desk.lock().unwrap();
        desk.wanted = wish;
        desk.done = None;
        changed.notify_all();
    }

    pub fn take(&self) -> Option<(Wish, F)> {
        self.0.0.lock().unwrap().done.take()
    }
}

impl<F> Drop for Reader<F> {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().is_closed = true;
        self.0.1.notify_all();
    }
}

fn work<F>(shared: &Shared<F>, load: &impl Fn(&Wish) -> F, notify: &impl Fn()) {
    let (desk, changed) = shared;
    let mut now = desk.lock().unwrap();
    while !now.is_closed {
        let Some(wish) = now.wanted.take() else {
            now = changed.wait(now).unwrap();
            continue;
        };
        if is_slow(&wish.row) {
            let is_same = |now: &mut Desk<F>| now.wanted.is_none() && !now.is_closed;
            now = changed.wait_timeout_while(now, PASSING, is_same).unwrap().0;
            if now.wanted.is_some() || now.is_closed {
                continue;
            }
        }
        drop(now);
        let found = load(&wish);
        now = desk.lock().unwrap();
        // Quem pediu outro no meio do caminho não quer mais este.
        if now.wanted.is_none() && !now.is_closed {
            now.done = Some((wish, found));
            notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::design::{FIRST_SIZE, LEAST_SIZE, LIST_LEAST, PANE, PANE_LEAST};
    use std::sync::mpsc::{Receiver, channel};

    fn wish(name: &str) -> Wish {
        Wish {
            row: Row {
                name: name.into(),
                size: 1,
                ..Default::default()
            },
            room: (120, 90),
            icon: 48,
            page: 0,
        }
    }

    /// Uma thread com um leitor de mentira, que só anda quando o teste deixa.
    fn slow() -> (Reader<()>, Receiver<Vec<u8>>, impl Fn(), Receiver<()>) {
        let ((began, hear), (go, may)) = (channel(), channel());
        let (told, notice) = channel();
        let load = move |wish: &Wish| {
            began.send(wish.row.name.clone()).unwrap();
            may.recv().unwrap();
        };
        let reader = Reader::start(load, |work| work(), move || _ = told.send(()));
        (reader, hear, move || go.send(()).unwrap(), notice)
    }

    #[test]
    fn so_o_ultimo_pedido_e_entregue() {
        const LONG: Duration = Duration::from_secs(10);
        let (reader, began, go, notice) = slow();
        let ask = |name: &str| reader.ask(Some(wish(name)));
        ask("um");
        assert_eq!(began.recv_timeout(LONG).unwrap(), b"um");
        ask("dois");
        ask("três");
        go();
        // O segundo nem é aberto.
        assert_eq!(began.recv_timeout(LONG).unwrap(), "três".as_bytes());
        assert!(reader.take().is_none(), "o primeiro já não interessava");
        go();
        notice.recv_timeout(LONG).unwrap();
        assert_eq!(reader.take().unwrap().0.row.name, "três".as_bytes());
        assert!(reader.take().is_none());
        // Desistir também vale para o que está pronto.
        ask("quatro");
        began.recv_timeout(LONG).unwrap();
        go();
        notice.recv_timeout(LONG).unwrap();
        reader.ask(None);
        assert!(reader.take().is_none());
    }

    #[test]
    fn quem_so_passa_por_um_pdf_nao_o_abre() {
        let (reader, began, go, _notice) = slow();
        for at in 0..5 {
            reader.ask(Some(wish(&format!("{at}.pdf"))));
        }
        reader.ask(Some(wish("fim.pdf")));
        let first = began.recv_timeout(Duration::from_secs(10)).unwrap();
        go();
        assert_eq!(first, b"fim.pdf");
        assert!(began.recv_timeout(PASSING * 2).is_err());
    }

    #[test]
    fn painel_nao_espreme_a_lista_nem_some() {
        assert_eq!(fit(320, 1100, 200, 320), 320);
        assert_eq!(fit(900, 1100, 200, 320), 780);
        assert_eq!(fit(50, 1100, 200, 320), 200);
        // Na menor janela os dois ainda cabem.
        let room = LEAST_SIZE.0;
        let pane = fit(900, room, PANE_LEAST, LIST_LEAST);
        assert!(pane >= PANE_LEAST && room - pane >= LIST_LEAST);
        const { assert!(PANE >= PANE_LEAST && FIRST_SIZE.0 - PANE >= LIST_LEAST) };
    }
}
