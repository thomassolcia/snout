//! O lado da janela: uma thread conversa com o serviço, e a tela só olha o último resultado que chegou.
//!
//! Assim a janela nunca trava esperando, nem com o serviço parado ou lendo os discos. Se a pessoa digita mais rápido do que as respostas chegam, só a última busca é enviada.

use crate::pipe::connect;
use crate::protocol::{
    Ask, MAX_REPLY, MAX_ROWS, MAX_TEXT, Reply, Request, Row, Search, read_message, write_message,
};
use std::fs::File;
use std::io;
use std::ops::Range;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Intervalo entre as perguntas "mudou alguma coisa?", e entre tentativas com o serviço fora do ar ou ainda lendo os discos.
const REFRESH: Duration = Duration::from_secs(1);
const RETRY: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Status {
    /// Ainda sem nenhuma resposta.
    #[default]
    Starting,
    Offline,
    Busy,
    Ready,
}

/// O que há para mostrar: o tamanho da lista e o pedaço dela que já chegou.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub status: Status,
    /// Número da busca que deu este resultado.
    pub serial: u64,
    pub total: u32,
    /// Espaço ocupado por todos os achados.
    pub space: u64,
    pub first: u32,
    pub rows: Vec<Row>,
    asked: Range<u32>,
}

impl View {
    pub fn row(&self, at: u32) -> Option<&Row> {
        self.rows.get(at.checked_sub(self.first)? as usize)
    }

    fn covers(&self, range: &Range<u32>) -> bool {
        let end = range.end.min(self.total);
        self.asked == *range
            || range.start >= end
            || (self.first <= range.start && end <= self.first + self.rows.len() as u32)
    }

    /// Onde foi parar um item que estava na posição `at`, se ainda estiver no pedaço que chegou.
    pub fn find(&self, at: u32, row: &Row) -> Option<u32> {
        let is_same = |r: &Row| r.name == row.name && r.folder == row.folder;
        if self.row(at).is_some_and(is_same) {
            return Some(at);
        }
        let place = self.rows.iter().position(is_same)?;
        Some(self.first + place as u32)
    }
}

struct Wish {
    search: Search,
    serial: u64,
    range: Range<u32>,
    /// Com a janela minimizada não há por que perguntar nada.
    paused: bool,
    closed: bool,
    view: Arc<View>,
}

struct Shared {
    wish: Mutex<Wish>,
    changed: Condvar,
    arrived: Condvar,
}

pub struct Client(Arc<Shared>);

impl Client {
    /// `notify` é chamado de outra thread sempre que há algo novo para mostrar.
    pub fn start(pipe: String, notify: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::new(Shared {
            wish: Mutex::new(Wish {
                search: Search::default(),
                serial: 1,
                range: 0..MAX_ROWS / 2,
                paused: false,
                closed: false,
                view: Arc::default(),
            }),
            changed: Condvar::new(),
            arrived: Condvar::new(),
        });
        let worker = shared.clone();
        std::thread::spawn(move || worker.work(&pipe, notify));
        Self(shared)
    }

    pub fn view(&self) -> Arc<View> {
        self.0.wish.lock().unwrap().view.clone()
    }

    /// Troca a busca e volta para o começo da lista. Devolve o número dela.
    pub fn search(&self, mut search: Search) -> u64 {
        let mut end = search.text.len().min(MAX_TEXT);
        while !search.text.is_char_boundary(end) {
            end -= 1;
        }
        search.text.truncate(end);
        let mut wish = self.0.wish.lock().unwrap();
        wish.search = search;
        wish.serial += 1;
        wish.range = 0..MAX_ROWS / 2;
        self.0.changed.notify_all();
        wish.serial
    }

    /// Pede as linhas que vão aparecer e espera um pouco por elas, o bastante para a rolagem não piscar em branco.
    pub fn rows(&self, visible: Range<u32>, patience: Duration) -> Arc<View> {
        let mut wish = self.0.wish.lock().unwrap();
        if wish.view.covers(&visible) || wish.view.serial != wish.serial {
            return wish.view.clone();
        }
        // Sobra dos dois lados, para as próximas linhas já estarem aqui.
        let len = visible.end.saturating_sub(visible.start).min(MAX_ROWS);
        let start = visible.start.saturating_sub((MAX_ROWS - len) / 2);
        wish.range = start..start.saturating_add(MAX_ROWS);
        self.0.changed.notify_all();
        let (wish, _) = self
            .0
            .arrived
            .wait_timeout_while(wish, patience, |w| !w.view.covers(&visible))
            .unwrap();
        wish.view.clone()
    }

    pub fn pause(&self, paused: bool) {
        self.0.wish.lock().unwrap().paused = paused;
        self.0.changed.notify_all();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.0.wish.lock().unwrap().closed = true;
        self.0.changed.notify_all();
    }
}

impl Shared {
    fn work(&self, pipe: &str, notify: impl Fn()) {
        let mut stream: Option<File> = None;
        // A busca que o serviço já conhece nesta conexão.
        let mut sent = 0;
        while let Some((serial, request)) = self.next(&mut sent, stream.is_some()) {
            let reply = match &mut stream {
                Some(stream) => talk(stream, &request),
                None => connect(pipe).and_then(|mut new| {
                    let reply = talk(&mut new, &request)?;
                    stream = Some(new);
                    Ok(reply)
                }),
            };
            if reply.is_err() {
                stream = None;
            }
            if self.show(serial, &request, reply) {
                notify();
            }
        }
    }

    /// Espera até haver o que perguntar. `None` quando a janela fecha.
    fn next(&self, sent: &mut u64, connected: bool) -> Option<(u64, Request)> {
        let mut wish = self.wish.lock().unwrap();
        let mut waited = false;
        let ask = loop {
            if wish.closed {
                return None;
            }
            let is_down = !connected && wish.view.status == Status::Offline;
            if *sent != wish.serial || (!connected && !is_down) || (is_down && waited) {
                *sent = wish.serial;
                break Ask::Search(wish.search.clone());
            }
            let is_ready = wish.view.status == Status::Ready;
            if is_ready && !wish.view.covers(&wish.range) {
                break Ask::Rows;
            }
            if waited && !wish.paused {
                break Ask::Refresh;
            }
            if wish.paused {
                wish = self.changed.wait(wish).unwrap();
                continue;
            }
            let pause = if is_ready { REFRESH } else { RETRY };
            let (next, result) = self.changed.wait_timeout(wish, pause).unwrap();
            wish = next;
            waited = result.timed_out();
        };
        let request = Request {
            ask,
            first: wish.range.start,
            count: wish.range.end - wish.range.start,
        };
        Some((wish.serial, request))
    }

    /// Guarda a resposta. Devolve se há algo diferente para mostrar.
    fn show(&self, serial: u64, request: &Request, reply: io::Result<Reply>) -> bool {
        let empty = |status| View {
            status,
            serial,
            ..Default::default()
        };
        let view = match reply {
            Ok(Reply::Same) => return false,
            Ok(Reply::Busy) => empty(Status::Busy),
            Ok(Reply::Results {
                total,
                space,
                first,
                rows,
            }) => View {
                status: Status::Ready,
                serial,
                total,
                space,
                first,
                rows,
                asked: request.first..request.first + request.count,
            },
            Err(_) => empty(Status::Offline),
        };
        let mut wish = self.wish.lock().unwrap();
        let is_new = *wish.view != view;
        wish.view = Arc::new(view);
        self.arrived.notify_all();
        is_new
    }
}

fn talk(stream: &mut File, request: &Request) -> io::Result<Reply> {
    write_message(stream, &request.encode())?;
    read_message(stream, MAX_REPLY)?
        .and_then(|raw| Reply::decode(&raw))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid reply"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(first: u32, names: &[&str], total: u32) -> View {
        let row = |name: &&str| Row {
            name: name.as_bytes().to_vec(),
            folder: b"C:".to_vec(),
            ..Default::default()
        };
        View {
            status: Status::Ready,
            total,
            first,
            rows: names.iter().map(row).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn sabe_o_que_ja_chegou() {
        let v = view(10, &["a", "b", "c"], 100);
        assert_eq!(v.row(11).unwrap().name, b"b");
        assert!(v.row(9).is_none() && v.row(13).is_none());
        assert!(v.covers(&(10..13)) && v.covers(&(11..12)));
        assert!(!v.covers(&(9..12)) && !v.covers(&(12..14)));
        // Depois do fim da lista não há o que pedir.
        assert!(view(98, &["y", "z"], 100).covers(&(98..300)));
        assert!(view(0, &[], 0).covers(&(0..50)));
    }

    #[test]
    fn selecao_segue_o_item_e_nao_a_posicao() {
        let before = view(0, &["a", "b", "c"], 3);
        let chosen = before.row(1).unwrap();
        assert_eq!(before.find(1, chosen), Some(1));
        assert_eq!(view(0, &["0", "a", "b"], 3).find(1, chosen), Some(2));
        assert_eq!(view(0, &["a", "c"], 2).find(1, chosen), None);
    }
}
