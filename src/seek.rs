//! Uma busca feita do começo ao fim por quem não tem janela, como a linha de comando.
//!
//! O que depende de abrir os arquivos é lido por este mesmo processo, com os ajudantes presos da peneira, e a resposta volta para o serviço, que passa a tratar os que ficaram como uma lista. Assim a de um disco inteiro não precisa caber na memória de quem pediu.

use crate::calendar::Calendar;
use crate::chosen::Chosen;
use crate::client::{begin, pieces, talk};
use crate::local::divide;
use crate::pipe::{Stream, connect};
use crate::property;
use crate::protocol::{Ask, Keep, MAX_ROWS, Reply, Request, Results, Row, Search};
use crate::search::Query;
use crate::sieve::{self, Job};
use std::io;
use std::path::Path;

/// O serviço troca a numeração dos itens de tempos em tempos, e quem estiver no meio da lista pede outra.
const TRIES: usize = 5;

/// Por que não há resposta.
#[derive(Debug)]
pub enum Trouble {
    /// O serviço não está rodando.
    Offline,
    /// O trecho da busca que não deu para entender, e se foi por misturar num `|` o que cada lado responde.
    Unclear(String, bool),
    /// A busca depende de quantas vezes cada item foi aberto, num sistema em que isso ainda não é contado.
    NoRuns,
    Broken(io::Error),
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        Self::Broken(error)
    }
}

/// O que a busca achou. As linhas ficam com o serviço, e vêm aos pedaços.
pub struct Found {
    stream: Stream,
    search: Search,
    list: u64,
    pub total: u32,
    /// Espaço ocupado por todos eles.
    pub space: u64,
    /// Quantos não deu para ler, numa busca que precisou abrir os arquivos.
    pub unread: u32,
    /// Alguns deles por faltar quem os leia, e não por culpa do arquivo.
    pub is_lame: bool,
    is_sifted: bool,
}

/// Faz a busca inteira e só volta com a lista pronta. `order` é a propriedade que a ordena, no lugar da ordem que está em `search`, e se é da maior para a menor. `program` é quem serve de ajudante.
pub fn seek(
    pipe: &str,
    program: &Path,
    mut search: Search,
    order: Option<(String, bool)>,
) -> Result<Found, Trouble> {
    let calendar = Calendar::now(search.habits);
    let parts = divide(&search.text, search.manners, &calendar);
    if let Some(term) = parts.unclear {
        return Err(Trouble::Unclear(term, parts.is_mixed));
    }
    if let Some(term) = Query::read_as(&parts.rest, search.manners, &calendar).unclear() {
        return Err(Trouble::Unclear(term.to_owned(), false));
    }
    let is_run = |order: &(String, bool)| property::is_run(&order.0);
    if cfg!(unix) && (parts.has_runs() || order.as_ref().is_some_and(is_run)) {
        return Err(Trouble::NoRuns);
    }
    let has_wants = parts.wants.is_some();
    let text = std::mem::replace(&mut search.text, parts.rest);
    let mut stream = connect(pipe).map_err(|_| Trouble::Offline)?;
    let Results {
        list, total, space, ..
    } = begin(&mut stream, search.clone())?;
    let mut found = Found {
        stream,
        search,
        list,
        total,
        space,
        unread: 0,
        is_lame: false,
        is_sifted: false,
    };
    if total > 0 && (has_wants || order.is_some()) {
        let job = Job {
            text,
            manners: found.search.manners,
            habits: found.search.habits,
            order,
        };
        found.sift(&job, has_wants, program)?;
    }
    Ok(found)
}

impl Found {
    fn ask(&mut self, ask: Ask, first: u32, count: u32) -> io::Result<Reply> {
        let request = Request {
            ask,
            list: self.list,
            first,
            count,
        };
        talk(&mut self.stream, &request)
    }

    /// Dita ao serviço quais ficam, e a lista passa a ser a deles.
    fn keep(&mut self, keep: &Keep) -> io::Result<()> {
        let mut kept = None;
        for piece in pieces(keep) {
            match self.ask(Ask::Keep(piece), 0, 0)? {
                Reply::Done => {}
                Reply::Kept(results, _) => kept = Some(results),
                _ => return Err(io::ErrorKind::Interrupted.into()),
            }
        }
        let kept = kept.filter(|_| keep.is_over);
        if let Some(kept) = kept {
            (self.list, self.total, self.space) = (kept.list, kept.total, kept.space);
        }
        Ok(())
    }

    fn sift(&mut self, job: &Job, has_wants: bool, program: &Path) -> io::Result<()> {
        let nothing = Keep {
            is_last: true,
            is_ranked: job.order.is_some(),
            // Quem só ordena não tira ninguém.
            has_rest: !has_wants,
            ..Default::default()
        };
        // A partir daqui a lista de onde saem as posições fica parada.
        self.keep(&nothing)?;
        let total = self.total;
        let (mut at, mut trouble) = (0, None);
        let (mut seen, mut unread, mut places) = (0, 0, Vec::new());
        let mut is_lame = false;
        let next = || {
            let count = MAX_ROWS.min(total - at);
            if count == 0 || trouble.is_some() {
                return None;
            }
            let mut rows = match self.ask(Ask::Rows, at, count) {
                Ok(Reply::Results(found) | Reply::Kept(found, _)) if found.list == self.list => {
                    found.rows
                }
                Ok(_) => {
                    trouble = Some(io::ErrorKind::Interrupted.into());
                    return None;
                }
                Err(e) => {
                    trouble = Some(e);
                    return None;
                }
            };
            // As que sumiram do disco contam, senão as seguintes trocariam de lugar.
            rows.resize_with(count as usize, Default::default);
            at += count;
            Some(rows)
        };
        sieve::run(job, program, next, |told| {
            seen += told.seen;
            unread += told.unread;
            is_lame |= told.is_lame;
            if told.is_ranked {
                places.clear();
            }
            places.extend(&told.places);
            true
        });
        if let Some(trouble) = trouble {
            return Err(trouble);
        }
        if seen != total {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        (self.unread, self.is_lame) = (unread, is_lame);
        self.is_sifted = true;
        self.keep(&Keep {
            places,
            is_over: true,
            ..nothing
        })
    }

    /// Um pedaço da lista, a partir da posição `first`. Quem sumiu do disco nesse meio tempo não vem.
    pub fn page(&mut self, first: u32, count: u32) -> io::Result<Vec<Row>> {
        for _ in 0..TRIES {
            let all = Ask::Take(Chosen::from(0..self.total));
            match self.ask(all, first, count.min(MAX_ROWS))? {
                Reply::Taken(rows) => return Ok(rows),
                // Refazer a que leu os arquivos custaria outra leitura inteira.
                Reply::Gone if !self.is_sifted => {
                    let results = begin(&mut self.stream, self.search.clone())?;
                    (self.list, self.total) = (results.list, results.total);
                    if first >= self.total {
                        return Ok(Vec::new());
                    }
                }
                _ => break,
            }
        }
        Err(io::ErrorKind::Interrupted.into())
    }
}
