//! A conversa entre a janela e o serviço.
//!
//! A janela pergunta e o serviço responde, uma mensagem de cada vez. Quem guarda a busca em andamento é o serviço: a janela só pede o pedaço da lista que está na tela, então meio milhão de achados não atravessam de um processo para o outro.
//!
//! O disco muda sozinho, e com ele a posição dos itens. Por isso cada lista tem um número, e quem fala de posições diz também de que lista elas são.

use crate::calendar::Habits;
use crate::chosen::{Chosen, MAX_RANGES, Selection};
use crate::kind::Kind;
use crate::search::Order;
use std::io::{self, Read, Write};

/// Uma versão de teste pode ser compilada com outro canal, para conversar com o próprio serviço e não com o instalado.
pub const PIPE: &str = match option_env!("SNOUT_CANAL") {
    Some(other) if cfg!(debug_assertions) => other,
    _ => r"\\.\pipe\snout",
};
/// Texto de busca mais longo aceito, em bytes.
pub const MAX_TEXT: usize = 4096;
/// Linhas em uma resposta.
pub const MAX_ROWS: u32 = 256;
/// Pastas fora da busca, e quanto os caminhos delas podem somar em bytes.
pub const MAX_WITHOUT: usize = 30;
pub const MAX_WITHOUT_TEXT: usize = 32 << 10;
pub const MAX_REQUEST: usize = 20 + 12 + MAX_RANGES * 8;
const _: () = assert!(2 + MAX_WITHOUT * 4 + MAX_WITHOUT_TEXT + MAX_TEXT < MAX_RANGES * 8);
/// Pastas de rede de uma pessoa.
pub const MAX_SHARED: usize = 10;
/// Quanto da lista de uma delas vai em cada pedido.
pub const PIECE: usize = 256 << 10;
const _: () = assert!(4 + (32 << 10) * 3 + PIECE < MAX_RANGES * 8);
/// Posições ditadas em cada pedido.
pub const MAX_PLACES: usize = 100_000;
const _: () = assert!(MAX_PLACES * 4 < MAX_RANGES * 8);
/// O número da busca que só olha os discos deste computador.
const LOCAL: u8 = 22;
/// Um caminho do Windows tem até 32 mil letras, e a resposta precisa caber mesmo que todas as linhas sejam assim.
pub const MAX_REPLY: usize = 64 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Search {
    pub text: String,
    /// Só os itens deste tipo.
    pub kind: Option<Kind>,
    pub order: Order,
    pub descending: bool,
    /// O serviço roda em outra conta, que não sabe como esta pessoa escreve as datas.
    pub habits: Habits,
    /// Caminhos das pastas que esta pessoa não quer ver no resultado. O índice é um só para o computador inteiro, então quem as deixa de fora é cada busca.
    pub without: Vec<String>,
    /// Só o que está nos discos deste computador, sem as pastas de rede, nem as de quem pede. É para quem repassa a resposta a alguém que não se sabe quem é.
    pub is_local: bool,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            text: String::new(),
            kind: None,
            order: Order::Name,
            descending: false,
            habits: Habits::default(),
            without: Vec::new(),
            is_local: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Search(Search),
    /// Outro pedaço da mesma lista.
    Rows,
    /// O mesmo pedaço, só se alguma coisa mudou no disco ou na escolha.
    Refresh(Selection),
    /// Os itens escolhidos, em pedaços. Aqui `first` e `count` contam só entre eles.
    Take(Chosen),
    /// As pastas de rede que esta pessoa quer na busca. As que estavam antes e não vieram agora saem. Com `is_hurried`, alguma coisa acabou de mudar num disco sem diário.
    Shared {
        folders: Vec<String>,
        is_hurried: bool,
    },
    /// Um pedaço da lista de uma dessas pastas, que é lida pela janela: o serviço roda em outra conta, que não entra na rede em nome de ninguém.
    Share {
        folder: String,
        bytes: Vec<u8>,
        is_first: bool,
        is_last: bool,
        /// Quanto tempo a leitura levou, em milésimos.
        cost: u32,
    },
    /// Quais itens desta lista ficam, e em que ordem. É como a janela filtra e ordena pelo que só ela pode ler, porque o serviço nunca abre um arquivo em nome de alguém.
    Keep(Keep),
    /// Os itens que entraram na lista de onde saiu a ditada, ou que mudaram, e que a janela ainda não olhou.
    News,
}

/// Um pedaço do que a janela dita. O que veio nos anteriores continua valendo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keep {
    /// Posições na lista de número `list`, como ela aparece na tela.
    pub places: Vec<u32>,
    /// A lista muda agora. Sem isto, ainda vêm mais posições antes.
    pub is_last: bool,
    /// Os itens ficam na ordem em que vieram, na frente dos que já estavam. Sem isto, na ordem da lista de onde saíram.
    pub is_ranked: bool,
    /// Os que ninguém ditou também ficam, no fim.
    pub has_rest: bool,
    /// A janela já olhou tudo. Até lá a lista de onde saem as posições não muda, nem com o disco mudando.
    pub is_over: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub ask: Ask,
    /// A lista que está na tela, ou zero se não houver.
    pub list: u64,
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
    Results(Results),
    /// Os itens escolhidos que ainda existem.
    Taken(Vec<Row>),
    /// A lista pedida não existe mais.
    Gone,
    /// Quais das pastas de rede já está na hora de ler, na ordem em que vieram.
    Due(Vec<bool>),
    Done,
    /// O mesmo que [`Reply::Results`], para uma lista que a janela ditou. O segundo diz se há o que perguntar com [`Ask::News`].
    Kept(Results, bool),
    /// A lista de onde sai a ditada, o tamanho dela e as posições que faltam olhar.
    News(u64, u32, Chosen),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    pub list: u64,
    pub total: u32,
    /// Espaço ocupado por tudo o que foi achado, e não só por estas linhas.
    pub space: u64,
    /// O que a janela disse que estava escolhido, já nas posições desta lista.
    pub selection: Selection,
    /// Espaço ocupado pelos escolhidos. Só é calculado quando há mais de um.
    pub chosen_space: u64,
    pub first: u32,
    pub rows: Vec<Row>,
}

pub(crate) struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(head)
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }

    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }

    pub fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.bytes(8)?.try_into().ok()?))
    }

    pub fn text(&mut self) -> Option<Vec<u8>> {
        let len = self.u32()? as usize;
        self.bytes(len).map(<[u8]>::to_vec)
    }

    fn folder(&mut self) -> Option<String> {
        String::from_utf8(self.text()?).ok()
    }

    fn folders(&mut self, most: usize) -> Option<Vec<String>> {
        let count = self.u8()? as usize;
        if count > most {
            return None;
        }
        let folders: Vec<String> = (0..count).map(|_| self.folder()).collect::<Option<_>>()?;
        let size: usize = folders.iter().map(String::len).sum();
        (size <= MAX_WITHOUT_TEXT).then_some(folders)
    }

    fn chosen(&mut self) -> Option<Chosen> {
        let count = self.u32()? as usize;
        if count > MAX_RANGES {
            return None;
        }
        let range = |_| Some(self.u32()?..self.u32()?);
        Chosen::new((0..count).map(range).collect::<Option<_>>()?)
    }

    fn selection(&mut self) -> Option<Selection> {
        let place = |at: u32| (at != u32::MAX).then_some(at);
        Some(Selection {
            focus: place(self.u32()?),
            anchor: place(self.u32()?),
            items: self.chosen()?,
        })
    }

    fn places(&mut self) -> Option<Vec<u32>> {
        let (places, rest) = self.0.as_chunks();
        if places.len() > MAX_PLACES || !rest.is_empty() {
            return None;
        }
        Some(places.iter().map(|at| u32::from_le_bytes(*at)).collect())
    }

    fn results(&mut self) -> Option<Results> {
        Some(Results {
            list: self.u64()?,
            total: self.u32()?,
            space: self.u64()?,
            selection: self.selection()?,
            chosen_space: self.u64()?,
            first: self.u32()?,
            rows: self.rows()?,
        })
    }

    fn rows(&mut self) -> Option<Vec<Row>> {
        let count = self.u32()?;
        if count > MAX_ROWS {
            return None;
        }
        let row = |_| {
            Some(Row {
                is_dir: self.u8()? != 0,
                size: self.u64()?,
                modified: self.u32()?,
                name: self.text()?,
                folder: self.text()?,
            })
        };
        (0..count).map(row).collect()
    }
}

pub(crate) fn put_text(out: &mut Vec<u8>, text: &[u8]) {
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(text);
}

fn put_folders(out: &mut Vec<u8>, folders: &[String]) {
    out.push(folders.len() as u8);
    for folder in folders {
        put_text(out, folder.as_bytes());
    }
}

fn put_chosen(out: &mut Vec<u8>, chosen: &Chosen) {
    out.extend((chosen.ranges().len() as u32).to_le_bytes());
    for range in chosen.ranges() {
        out.extend(range.start.to_le_bytes());
        out.extend(range.end.to_le_bytes());
    }
}

fn put_selection(out: &mut Vec<u8>, selection: &Selection) {
    for place in [selection.focus, selection.anchor] {
        out.extend(place.unwrap_or(u32::MAX).to_le_bytes());
    }
    put_chosen(out, &selection.items);
}

fn put_rows(out: &mut Vec<u8>, rows: &[Row]) {
    out.extend((rows.len() as u32).to_le_bytes());
    for row in rows {
        out.push(row.is_dir as u8);
        out.extend(row.size.to_le_bytes());
        out.extend(row.modified.to_le_bytes());
        for text in [&row.name, &row.folder] {
            put_text(out, text);
        }
    }
}

fn put_results(out: &mut Vec<u8>, results: &Results) {
    out.extend(results.list.to_le_bytes());
    out.extend(results.total.to_le_bytes());
    out.extend(results.space.to_le_bytes());
    put_selection(out, &results.selection);
    out.extend(results.chosen_space.to_le_bytes());
    out.extend(results.first.to_le_bytes());
    put_rows(out, &results.rows);
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = match &self.ask {
            Ask::Search(search) => {
                // Zero quer dizer todos os tipos.
                let only = search.kind.map_or(0, |kind| kind as u8 + 1);
                // Com um número próprio, um serviço que ainda não o conhece recusa a busca em vez de mostrar o que não devia.
                let kind = if search.is_local { LOCAL } else { 0 };
                vec![kind, search.order as u8, search.descending as u8, only]
            }
            Ask::Rows => vec![1, 0, 0, 0],
            Ask::Refresh(_) => vec![2, 0, 0, 0],
            Ask::Take(_) => vec![3, 0, 0, 0],
            Ask::Shared { is_hurried, .. } => vec![4, *is_hurried as u8, 0, 0],
            Ask::Share {
                is_first, is_last, ..
            } => vec![5, *is_first as u8, *is_last as u8, 0],
            Ask::Keep(keep) => {
                let order = keep.is_ranked as u8 | (keep.has_rest as u8) << 1;
                vec![20, keep.is_last as u8, order, keep.is_over as u8]
            }
            Ask::News => vec![21, 0, 0, 0],
        };
        out.extend(self.list.to_le_bytes());
        out.extend(self.first.to_le_bytes());
        out.extend(self.count.to_le_bytes());
        match &self.ask {
            Ask::Search(search) => {
                out.push(search.habits.encode());
                put_folders(&mut out, &search.without);
                out.extend(search.text.as_bytes());
            }
            Ask::Rows => {}
            Ask::Refresh(selection) => put_selection(&mut out, selection),
            Ask::Take(chosen) => put_chosen(&mut out, chosen),
            Ask::Shared { folders, .. } => put_folders(&mut out, folders),
            Ask::Share {
                folder,
                bytes,
                cost,
                ..
            } => {
                out.extend(cost.to_le_bytes());
                put_text(&mut out, folder.as_bytes());
                out.extend(bytes);
            }
            Ask::Keep(keep) => out.extend(keep.places.iter().flat_map(|at| at.to_le_bytes())),
            Ask::News => {}
        }
        out
    }

    /// `None` se a mensagem não fizer sentido. Quem está do outro lado pode ser qualquer programa.
    pub fn decode(raw: &[u8]) -> Option<Self> {
        let mut from = Reader(raw);
        let (kind, order, descending, only) = (from.u8()?, from.u8()?, from.u8()?, from.u8()?);
        let list = from.u64()?;
        let (first, count) = (from.u32()?, from.u32()?);
        let ask = match kind {
            0 | LOCAL => Ask::Search(Search {
                is_local: kind == LOCAL,
                habits: Habits::decode(from.u8()?)?,
                without: from.folders(MAX_WITHOUT)?,
                text: match from.0 {
                    text if text.len() > MAX_TEXT => return None,
                    text => std::str::from_utf8(text).ok()?.to_owned(),
                },
                kind: match only {
                    0 => None,
                    n => Some(*Kind::ALL.get(n as usize - 1)?),
                },
                order: *Order::ALL.get(order as usize)?,
                descending: descending != 0,
            }),
            1 => Ask::Rows,
            2 => Ask::Refresh(from.selection()?),
            3 => Ask::Take(from.chosen()?),
            4 => Ask::Shared {
                folders: from.folders(MAX_SHARED)?,
                is_hurried: order != 0,
            },
            5 => Ask::Share {
                cost: from.u32()?,
                folder: from.folder()?,
                bytes: from.0.to_vec(),
                is_first: order != 0,
                is_last: descending != 0,
            },
            20 => Ask::Keep(Keep {
                places: from.places()?,
                is_last: order != 0,
                is_ranked: descending & 1 != 0,
                has_rest: descending & 2 != 0,
                is_over: only != 0,
            }),
            21 => Ask::News,
            _ => return None,
        };
        Some(Self {
            ask,
            list,
            first,
            count,
        })
    }
}

impl Reply {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Busy => vec![0],
            Self::Same => vec![1],
            Self::Results(results) => {
                let mut out = vec![2];
                put_results(&mut out, results);
                out
            }
            Self::Taken(rows) => {
                let mut out = vec![3];
                put_rows(&mut out, rows);
                out
            }
            Self::Gone => vec![4],
            Self::Due(due) => {
                let mut out = vec![5, due.len() as u8];
                out.extend(due.iter().map(|is_due| *is_due as u8));
                out
            }
            Self::Done => vec![6],
            Self::Kept(results, has_news) => {
                let mut out = vec![20, *has_news as u8];
                put_results(&mut out, results);
                out
            }
            Self::News(list, total, places) => {
                let mut out = vec![21];
                out.extend(list.to_le_bytes());
                out.extend(total.to_le_bytes());
                put_chosen(&mut out, places);
                out
            }
        }
    }

    pub fn decode(raw: &[u8]) -> Option<Self> {
        let mut from = Reader(raw);
        Some(match from.u8()? {
            0 => Self::Busy,
            1 => Self::Same,
            2 => Self::Results(from.results()?),
            3 => Self::Taken(from.rows()?),
            4 => Self::Gone,
            5 => {
                let count = from.u8()? as usize;
                Self::Due(from.bytes(count)?.iter().map(|b| *b != 0).collect())
            }
            6 => Self::Done,
            20 => {
                let has_news = from.u8()? != 0;
                Self::Kept(from.results()?, has_news)
            }
            21 => Self::News(from.u64()?, from.u32()?, from.chosen()?),
            _ => return None,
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
                habits: Habits {
                    month_first: descending,
                    week_start: 6,
                },
                without: Vec::new(),
                is_local: descending,
            })
        };
        let kinds = Kind::ALL.map(|kind| search("tipo", Some(kind), Order::Name, false));
        let items = Chosen::new(vec![0..1, 5..700_000]).unwrap();
        let without = Ask::Search(Search {
            text: "resto".into(),
            without: vec![
                r"C:\Windows".into(),
                String::new(),
                r"D:\São João 🎉".into(),
            ],
            ..Default::default()
        });
        [
            without,
            search("", None, Order::Name, false),
            search("relatório 日 \"x y\"", None, Order::Path, true),
            search("a", None, Order::Size, true),
            search("b", None, Order::Modified, false),
            search("c", None, Order::Extension, false),
            search("d", None, Order::Kind, true),
            Ask::Rows,
            Ask::Refresh(Selection::default()),
            Ask::Refresh(Selection {
                items: items.clone(),
                focus: Some(9),
                anchor: None,
            }),
            Ask::Take(items),
            Ask::Shared {
                folders: vec![r"\\nas\São João".into(), r"Z:\Fotos".into()],
                is_hurried: true,
            },
            Ask::Shared {
                folders: Vec::new(),
                is_hurried: false,
            },
            Ask::Share {
                folder: r"\\nas\fotos".into(),
                bytes: vec![0, 255, 7],
                is_first: true,
                is_last: false,
                cost: 70_000,
            },
            Ask::Keep(Keep::default()),
            Ask::Keep(Keep {
                places: vec![7, 0, u32::MAX, 3],
                is_last: true,
                is_ranked: true,
                has_rest: false,
                is_over: false,
            }),
            Ask::Keep(Keep {
                places: vec![1],
                is_last: false,
                is_ranked: false,
                has_rest: true,
                is_over: true,
            }),
            Ask::News,
        ]
        .into_iter()
        .chain(kinds)
        .enumerate()
        .map(|(i, ask)| Request {
            ask,
            list: i as u64 * 5_000_000_000,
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
        let rows = vec![
            row("C:", "", true),
            row("ação.txt", r"C:\Meus dados", false),
        ];
        vec![
            Reply::Busy,
            Reply::Same,
            Reply::Results(Results::default()),
            Reply::Results(Results {
                list: 90_000_000_000,
                total: 700_000,
                space: 12_000_000_000_000,
                selection: Selection {
                    items: Chosen::new(vec![3..4, 9..12]).unwrap(),
                    focus: None,
                    anchor: Some(3),
                },
                chosen_space: 77,
                first: 12,
                rows: rows.clone(),
            }),
            Reply::Taken(rows),
            Reply::Gone,
            Reply::Due(vec![true, false]),
            Reply::Done,
            Reply::Kept(
                Results {
                    list: 9,
                    total: 1,
                    ..Results::default()
                },
                true,
            ),
            Reply::News(90_000_000_000, 40, Chosen::new(vec![3..4, 9..12]).unwrap()),
        ]
    }

    #[test]
    fn pedido_grande_demais_e_recusado() {
        let mut long = requests().remove(0);
        long.ask = Ask::Search(Search {
            text: "a".repeat(MAX_TEXT + 1),
            ..Default::default()
        });
        assert_eq!(Request::decode(&long.encode()), None);
        for (folders, is_fine) in [
            (
                vec!["a".repeat(MAX_WITHOUT_TEXT / MAX_WITHOUT); MAX_WITHOUT],
                true,
            ),
            (vec!["a".repeat(MAX_WITHOUT_TEXT + 1)], false),
            (vec!["a".into(); MAX_WITHOUT + 1], false),
        ] {
            long.ask = Ask::Search(Search {
                text: "a".repeat(MAX_TEXT),
                without: folders,
                ..Default::default()
            });
            assert!(long.encode().len() <= MAX_REQUEST);
            assert_eq!(Request::decode(&long.encode()).is_some(), is_fine);
        }
        let apart = |count: u32| Chosen::new((0..count).map(|i| i * 2..i * 2 + 1).collect());
        long.ask = Ask::Refresh(Selection {
            items: apart(MAX_RANGES as u32).unwrap(),
            ..Default::default()
        });
        assert_eq!(long.encode().len(), MAX_REQUEST);
        assert_eq!(Request::decode(&long.encode()), Some(long.clone()));
        long.ask = Ask::Take(apart(MAX_RANGES as u32 + 1).unwrap());
        assert_eq!(Request::decode(&long.encode()), None);
        for (count, is_fine) in [(MAX_PLACES, true), (MAX_PLACES + 1, false)] {
            long.ask = Ask::Keep(Keep {
                places: vec![5; count],
                ..Default::default()
            });
            assert!(long.encode().len() <= MAX_REQUEST);
            assert_eq!(Request::decode(&long.encode()).is_some(), is_fine);
        }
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
        let Reply::Taken(rows) = replies().remove(4) else {
            unreachable!()
        };
        assert_eq!(rows[0].path(), b"C:\\");
        assert_eq!(rows[1].path(), r"C:\Meus dados\ação.txt".as_bytes());
    }
}
