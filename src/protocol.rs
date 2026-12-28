//! A conversa entre a janela e o serviço.
//!
//! A janela pergunta e o serviço responde, uma mensagem de cada vez. Quem guarda a busca em andamento é o serviço: a janela só pede o pedaço da lista que está na tela, então meio milhão de achados não atravessam de um processo para o outro.

use crate::kind::Kind;
use crate::search::Order;
use std::io::{self, Read, Write};

pub const PIPE: &str = r"\\.\pipe\snout";
/// Texto de busca mais longo aceito, em bytes.
pub const MAX_TEXT: usize = 4096;
/// Linhas em uma resposta.
pub const MAX_ROWS: u32 = 256;
pub const MAX_REQUEST: usize = MAX_TEXT + 12;
/// Um caminho do Windows tem até 32 mil letras, e a resposta precisa caber mesmo que todas as linhas sejam assim.
pub const MAX_REPLY: usize = 64 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Search {
    pub text: String,
    /// Só os itens deste tipo.
    pub kind: Option<Kind>,
    pub order: Order,
    pub descending: bool,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            text: String::new(),
            kind: None,
            order: Order::Name,
            descending: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Search(Search),
    /// Outro pedaço da mesma busca.
    Rows,
    /// O mesmo pedaço, só se alguma coisa mudou no disco.
    Refresh,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub ask: Ask,
    pub first: u32,
    pub count: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub is_dir: bool,
    pub size: u64,
    /// Segundos desde 1970.
    pub modified: u32,
    pub name: Vec<u8>,
    /// Pasta em que o item está, como `C:\Pasta`. Vazia para a raiz de um disco.
    pub folder: Vec<u8>,
}

impl Row {
    /// Caminho completo. A raiz de um disco leva a barra, porque `C:` sozinho quer dizer outra coisa no Windows.
    pub fn path(&self) -> Vec<u8> {
        let mut out = self.folder.clone();
        if self.folder.is_empty() {
            out.extend(&self.name);
            out.push(b'\\');
        } else {
            out.push(b'\\');
            out.extend(&self.name);
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// O índice ainda está sendo montado.
    Busy,
    /// Nada mudou desde a última resposta.
    Same,
    Results {
        total: u32,
        /// Espaço ocupado por tudo o que foi achado, e não só por estas linhas.
        space: u64,
        first: u32,
        rows: Vec<Row>,
    },
}

/// A posição de cada ordem é o número dela na mensagem.
const ORDERS: [Order; 6] = [
    Order::Name,
    Order::Path,
    Order::Size,
    Order::Modified,
    Order::Extension,
    Order::Kind,
];

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.bytes(8)?.try_into().ok()?))
    }

    fn text(&mut self) -> Option<Vec<u8>> {
        let len = self.u32()? as usize;
        self.bytes(len).map(<[u8]>::to_vec)
    }
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        let (kind, search) = match &self.ask {
            Ask::Search(search) => (0, search.clone()),
            Ask::Rows => (1, Search::default()),
            Ask::Refresh => (2, Search::default()),
        };
        let order = ORDERS.iter().position(|o| *o == search.order).unwrap_or(0);
        // Zero quer dizer todos os tipos.
        let only = search.kind.map_or(0, |kind| kind as u8 + 1);
        let mut out = vec![kind, order as u8, search.descending as u8, only];
        out.extend(self.first.to_le_bytes());
        out.extend(self.count.to_le_bytes());
        out.extend(search.text.as_bytes());
        out
    }

    /// `None` se a mensagem não fizer sentido. Quem está do outro lado pode ser qualquer programa.
    pub fn decode(raw: &[u8]) -> Option<Self> {
        let mut from = Reader(raw);
        let (kind, order, descending, only) = (from.u8()?, from.u8()?, from.u8()?, from.u8()?);
        let (first, count) = (from.u32()?, from.u32()?);
        let ask = match kind {
            0 => Ask::Search(Search {
                text: std::str::from_utf8(from.0).ok()?.to_owned(),
                kind: match only {
                    0 => None,
                    n => Some(*Kind::ALL.get(n as usize - 1)?),
                },
                order: *ORDERS.get(order as usize)?,
                descending: descending != 0,
            }),
            1 => Ask::Rows,
            2 => Ask::Refresh,
            _ => return None,
        };
        Some(Self { ask, first, count })
    }
}

impl Reply {
    pub fn encode(&self) -> Vec<u8> {
        let (total, space, first, rows) = match self {
            Self::Busy => return vec![0],
            Self::Same => return vec![1],
            Self::Results {
                total,
                space,
                first,
                rows,
            } => (total, space, first, rows),
        };
        let mut out = vec![2];
        out.extend(total.to_le_bytes());
        out.extend(space.to_le_bytes());
        out.extend(first.to_le_bytes());
        out.extend((rows.len() as u32).to_le_bytes());
        for row in rows {
            out.push(row.is_dir as u8);
            out.extend(row.size.to_le_bytes());
            out.extend(row.modified.to_le_bytes());
            for text in [&row.name, &row.folder] {
                out.extend((text.len() as u32).to_le_bytes());
                out.extend(text);
            }
        }
        out
    }

    pub fn decode(raw: &[u8]) -> Option<Self> {
        let mut from = Reader(raw);
        match from.u8()? {
            0 => return Some(Self::Busy),
            1 => return Some(Self::Same),
            2 => {}
            _ => return None,
        }
        let (total, space) = (from.u32()?, from.u64()?);
        let (first, count) = (from.u32()?, from.u32()?);
        if count > MAX_ROWS {
            return None;
        }
        let rows = (0..count)
            .map(|_| {
                Some(Row {
                    is_dir: from.u8()? != 0,
                    size: from.u64()?,
                    modified: from.u32()?,
                    name: from.text()?,
                    folder: from.text()?,
                })
            })
            .collect::<Option<_>>()?;
        Some(Self::Results {
            total,
            space,
            first,
            rows,
        })
    }
}

pub fn write_message(to: &mut impl Write, message: &[u8]) -> io::Result<()> {
    let mut out = Vec::with_capacity(message.len() + 4);
    out.extend((message.len() as u32).to_le_bytes());
    out.extend(message);
    to.write_all(&out)
}

/// `None` quando o outro lado foi embora entre uma mensagem e outra.
pub fn read_message(from: &mut impl Read, max: usize) -> io::Result<Option<Vec<u8>>> {
    let mut len = [0; 4];
    let mut got = 0;
    while got < len.len() {
        match from.read(&mut len[got..])? {
            0 if got == 0 => return Ok(None),
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => got += n,
        }
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "message too large",
        ));
    }
    let mut out = vec![0; len];
    from.read_exact(&mut out)?;
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn requests() -> Vec<Request> {
        let search = |text: &str, kind, order, descending| {
            Ask::Search(Search {
                text: text.into(),
                kind,
                order,
                descending,
            })
        };
        let kinds = Kind::ALL.map(|kind| search("tipo", Some(kind), Order::Name, false));
        [
            search("", None, Order::Name, false),
            search("relatório 日 \"x y\"", None, Order::Path, true),
            search("a", None, Order::Size, true),
            search("b", None, Order::Modified, false),
            search("c", None, Order::Extension, false),
            search("d", None, Order::Kind, true),
            Ask::Rows,
            Ask::Refresh,
        ]
        .into_iter()
        .chain(kinds)
        .enumerate()
        .map(|(i, ask)| Request {
            ask,
            first: i as u32 * 1000,
            count: 50,
        })
        .collect()
    }

    fn replies() -> Vec<Reply> {
        let row = |name: &str, folder: &str, is_dir| Row {
            is_dir,
            size: 9_000_000_000,
            modified: 1_700_000_000,
            name: name.into(),
            folder: folder.into(),
        };
        vec![
            Reply::Busy,
            Reply::Same,
            Reply::Results {
                total: 0,
                space: 0,
                first: 0,
                rows: Vec::new(),
            },
            Reply::Results {
                total: 700_000,
                space: 12_000_000_000_000,
                first: 12,
                rows: vec![
                    row("C:", "", true),
                    row("ação.txt", r"C:\Meus dados", false),
                ],
            },
        ]
    }

    #[test]
    fn mensagem_volta_igual_do_outro_lado() {
        for request in requests() {
            assert_eq!(Request::decode(&request.encode()), Some(request));
        }
        for reply in replies() {
            assert_eq!(Reply::decode(&reply.encode()), Some(reply));
        }
    }

    #[test]
    fn mensagem_estragada_e_recusada_sem_travar() {
        for good in requests().iter().map(Request::encode) {
            for at in 0..good.len() {
                Request::decode(&good[..at]);
                let mut bad = good.clone();
                bad[at] = 0xFF;
                Request::decode(&bad);
            }
        }
        for good in replies().iter().map(Reply::encode) {
            for at in 0..good.len() {
                assert_eq!(Reply::decode(&good[..at]), None);
                let mut bad = good.clone();
                bad[at] = 0xFF;
                Reply::decode(&bad);
            }
        }
    }

    #[test]
    fn leitura_respeita_o_limite_e_o_fim() {
        let mut wire = Vec::new();
        write_message(&mut wire, b"oi").unwrap();
        write_message(&mut wire, b"").unwrap();
        let mut from = &wire[..];
        assert_eq!(read_message(&mut from, 2).unwrap().unwrap(), b"oi");
        assert_eq!(read_message(&mut from, 2).unwrap().unwrap(), b"");
        assert!(read_message(&mut from, 2).unwrap().is_none());
        assert!(read_message(&mut &wire[..], 1).is_err());
        assert!(read_message(&mut &wire[..3], 9).is_err());
        assert!(read_message(&mut &wire[..5], 9).is_err());
    }

    #[test]
    fn caminho_da_raiz_leva_barra() {
        let Reply::Results { rows, .. } = replies().remove(3) else {
            unreachable!()
        };
        assert_eq!(rows[0].path(), b"C:\\");
        assert_eq!(rows[1].path(), r"C:\Meus dados\ação.txt".as_bytes());
    }
}
