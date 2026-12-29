//! O lado da janela na busca que precisa abrir os arquivos: leva as linhas do serviço até a peneira, e a resposta dela de volta para o serviço.
//!
//! A janela não abre nada nem junta a lista. As linhas passam aos punhados por duas threads que só existem durante a leitura, e a lista que aparece continua sendo do serviço.

use snout::calendar::Calendar;
use snout::chosen::Chosen;
use snout::client::Helper;
use snout::local::divide;
use snout::memory::give_back;
use snout::process::{Process, Talk};
use snout::protocol::{Keep, MAX_REPLY, MAX_ROWS, Reply, Row, read_message, write_message};
use snout::sieve::{Job, SIEVE, Told};
use std::fs::File;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// De quanto em quanto tempo os achados novos entram na lista. Numa lista grande a troca custa mais, e aí o intervalo cresce junto.
const STEP: Duration = Duration::from_millis(250);
const COST: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Going,
    Over,
    /// A peneira não abriu ou caiu.
    Broken,
}

/// De onde as linhas saem e para onde a resposta volta: o serviço.
pub trait Lines: Send + Sync + 'static {
    fn is_current(&self) -> bool;
    fn rows(&self, list: u64, range: Range<u32>) -> Option<Vec<Row>>;
    fn keep(&self, list: u64, keep: Keep) -> bool;
    fn news(&self, list: u64) -> Option<(u64, u32, Chosen)>;
}

impl Lines for Helper {
    fn is_current(&self) -> bool {
        self.is_current()
    }

    fn rows(&self, list: u64, range: Range<u32>) -> Option<Vec<Row>> {
        self.rows(list, range)
    }

    fn keep(&self, list: u64, keep: Keep) -> bool {
        self.keep(list, keep)
    }

    fn news(&self, list: u64) -> Option<(u64, u32, Chosen)> {
        self.news(list)
    }
}

/// Quanto da leitura já foi.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub seen: u32,
    pub total: u32,
    /// Quantos não deu para ler.
    pub unread: u32,
    /// Os leitores dos documentos do Windows nem começaram.
    pub is_lame: bool,
}

#[derive(Default)]
struct State {
    seen: AtomicU32,
    unread: AtomicU32,
    is_lame: AtomicBool,
    total: AtomicU32,
    stage: AtomicU8,
    cost: AtomicU32,
    process: Mutex<Option<Process>>,
}

/// Uma leitura em andamento, ou que já terminou. Ao sair de cena ela é cancelada.
pub struct Sift {
    state: Arc<State>,
    /// A lista de onde as linhas saem.
    pub list: u64,
    pub is_again: bool,
}

/// O que a leitura vai olhar.
pub enum Over {
    /// A lista inteira, com este tamanho.
    All(u32),
    /// Só o que mudou desde que a lista foi ditada.
    News,
}

impl Sift {
    /// `list` é a lista que o serviço achou ou, para olhar as novidades, a que já foi ditada. `notify` é chamado de outra thread quando há andamento para mostrar.
    pub fn start(
        helper: impl Lines,
        list: u64,
        over: Over,
        job: Job,
        notify: impl Fn() + Send + 'static,
    ) -> Self {
        let state = Arc::new(State::default());
        let sift = Self {
            state: state.clone(),
            list,
            is_again: matches!(over, Over::News),
        };
        std::thread::spawn(move || {
            let helper = Arc::new(helper);
            let start = Instant::now();
            let is_good = state.work(&helper, list, over, &job, &notify).is_some();
            let cost = start.elapsed().as_millis().min(u32::MAX as u128);
            state.cost.store(cost as u32, Relaxed);
            let stage = if is_good { Stage::Over } else { Stage::Broken };
            state.stage.store(stage as u8, Relaxed);
            state.process.lock().unwrap().take();
            // As linhas passaram por aqui aos milhares, e o Windows guardaria o lugar delas para a próxima vez.
            give_back();
            if helper.is_current() {
                notify();
            }
        });
        sift
    }

    pub fn stage(&self) -> Stage {
        match self.state.stage.load(Relaxed) {
            0 => Stage::Going,
            1 => Stage::Over,
            _ => Stage::Broken,
        }
    }

    pub fn progress(&self) -> Progress {
        Progress {
            seen: self.state.seen.load(Relaxed),
            total: self.state.total.load(Relaxed),
            unread: self.state.unread.load(Relaxed),
            is_lame: self.state.is_lame.load(Relaxed),
        }
    }

    /// Quanto a leitura inteira levou.
    pub fn cost(&self) -> Duration {
        Duration::from_millis(self.state.cost.load(Relaxed).into())
    }
}

impl Drop for Sift {
    fn drop(&mut self) {
        // As duas threads terminam sozinhas quando a conversa com ele se rompe.
        if let Some(process) = &*self.state.process.lock().unwrap() {
            process.end();
        }
    }
}

/// Em que lugar da lista está a linha de número `at` entre as que foram mandadas.
fn place(starts: &[u32], chosen: &Chosen, at: u32) -> Option<u32> {
    let which = starts
        .partition_point(|start| *start <= at)
        .checked_sub(1)?;
    let range = chosen.ranges().get(which)?;
    let place = range.start + (at - starts[which]);
    range.contains(&place).then_some(place)
}

/// Quantas linhas vêm antes de cada trecho.
fn starts(chosen: &Chosen) -> Vec<u32> {
    let add = |sum: &mut u32, range: &std::ops::Range<u32>| {
        let start = *sum;
        *sum += range.end - range.start;
        Some(start)
    };
    chosen.ranges().iter().scan(0, add).collect()
}

/// Manda as linhas para a peneira. Ela lê no ritmo dela, e quem espera é esta thread.
fn pump(helper: &impl Lines, list: u64, chosen: &Chosen, mut to: File) -> Option<()> {
    for range in chosen.ranges() {
        for start in range.clone().step_by(MAX_ROWS as usize) {
            let end = range.end.min(start + MAX_ROWS);
            let mut rows = helper.rows(list, start..end)?;
            // As que sumiram do disco contam, senão as seguintes trocariam de lugar.
            rows.resize_with((end - start) as usize, Default::default);
            write_message(&mut to, &Reply::Taken(rows).encode()).ok()?;
        }
    }
    Some(())
}

impl State {
    /// `None` se não deu para chegar ao fim, quase sempre porque a pessoa já buscou outra coisa.
    fn work(
        &self,
        helper: &Arc<impl Lines>,
        list: u64,
        over: Over,
        job: &Job,
        notify: &dyn Fn(),
    ) -> Option<()> {
        let is_again = matches!(over, Over::News);
        let has_wants = divide(&job.text, job.manners, &Calendar::now(job.habits))
            .wants
            .is_some();
        let (base, chosen) = match over {
            Over::All(total) => (list, Chosen::from(0..total)),
            Over::News => {
                let (base, total, news) = helper.news(list)?;
                // Os valores dos outros foram embora com a peneira anterior, e sem eles não dá para saber onde um item novo entra na ordem.
                let is_all = job.order.is_some();
                (base, if is_all { Chosen::from(0..total) } else { news })
            }
        };
        self.total.store(chosen.len(), Relaxed);
        // A partir daqui a lista de onde saem as posições fica parada.
        let nothing = Keep {
            is_last: true,
            is_ranked: job.order.is_some(),
            // Quem só ordena não tira ninguém: os que ainda não foram lidos ficam no fim.
            has_rest: job.order.is_some() && !has_wants,
            ..Default::default()
        };
        if !is_again && !helper.keep(base, nothing.clone()) {
            return None;
        }
        notify();
        let talk = Process::talk(&program()?, SIEVE, false).ok()?;
        let Talk {
            process,
            mut to,
            mut from,
        } = talk;
        self.process.lock().unwrap().replace(process);
        // Se a janela desistiu enquanto ele nascia, ninguém o encerrou.
        if !helper.is_current() {
            return None;
        }
        write_message(&mut to, &job.encode()).ok()?;
        let starts = starts(&chosen);
        let pumping = std::thread::spawn({
            let (helper, chosen) = (helper.clone(), chosen.clone());
            move || pump(&*helper, base, &chosen, to)
        });
        let mut found = Vec::new();
        let (mut last, mut step) = (Instant::now() - STEP, STEP);
        let mut shown = Instant::now();
        while let Some(raw) = read_message(&mut from, MAX_REPLY).ok()? {
            let told = Told::decode(&raw)?;
            self.seen.fetch_add(told.seen, Relaxed);
            self.unread.fetch_add(told.unread, Relaxed);
            self.is_lame.fetch_or(told.is_lame, Relaxed);
            let places = told.places.iter();
            let places = places.filter_map(|at| place(&starts, &chosen, *at));
            if told.is_ranked {
                found = places.collect();
            } else {
                found.extend(places);
            }
            // As novidades entram de uma vez, porque as que não vierem saem da lista.
            if !is_again && !found.is_empty() && last.elapsed() >= step {
                let start = Instant::now();
                let keep = Keep {
                    places: std::mem::take(&mut found),
                    ..nothing.clone()
                };
                if !helper.keep(base, keep) {
                    return None;
                }
                last = Instant::now();
                step = STEP.max((last - start) * COST);
            }
            if shown.elapsed() >= STEP {
                shown = Instant::now();
                notify();
            }
        }
        pumping.join().ok()??;
        if self.seen.load(Relaxed) != chosen.len() {
            return None;
        }
        let keep = Keep {
            places: found,
            is_over: true,
            ..nothing
        };
        helper.keep(base, keep).then_some(())
    }
}

fn program() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O serviço, com uma lista de linhas sem nome.
    #[derive(Default)]
    struct Fake;

    impl Lines for Fake {
        fn is_current(&self) -> bool {
            true
        }

        fn rows(&self, _: u64, range: Range<u32>) -> Option<Vec<Row>> {
            Some(vec![Row::default(); range.len()])
        }

        fn keep(&self, _: u64, _: Keep) -> bool {
            true
        }

        fn news(&self, _: u64) -> Option<(u64, u32, Chosen)> {
            Some((1, 9, Chosen::from(0..3)))
        }
    }

    /// Quem faz o papel da peneira é o programa destes testes, que não conhece o argumento e termina com erro.
    #[test]
    fn peneira_que_cai_ao_abrir_encerra_a_leitura() {
        let order = Some(("System.Title".to_owned(), false));
        for (over, order, total) in [
            (Over::All(2000), None, 2000),
            (Over::News, None, 3),
            (Over::News, order, 9),
        ] {
            let job = Job {
                text: "content:a".into(),
                order,
                ..Default::default()
            };
            let (tell, told) = std::sync::mpsc::channel();
            let sift = Sift::start(Fake, 1, over, job, move || _ = tell.send(()));
            while sift.stage() == Stage::Going {
                let wait = told.recv_timeout(Duration::from_secs(10));
                assert!(wait.is_ok(), "a leitura ficou esperando");
            }
            assert_eq!(sift.stage(), Stage::Broken);
            let progress = sift.progress();
            assert_eq!((progress.seen, progress.total), (0, total));
        }
    }

    #[test]
    fn linha_mandada_volta_para_o_lugar_dela() {
        let chosen = Chosen::new(vec![3..5, 9..10, 20..23]).unwrap();
        let starts = starts(&chosen);
        assert_eq!(starts, [0, 2, 3]);
        let places: Vec<_> = (0..7).map(|at| place(&starts, &chosen, at)).collect();
        let wanted = [3, 4, 9, 20, 21, 22].map(Some);
        assert_eq!(places[..6], wanted);
        assert_eq!(places[6], None, "a peneira não pode inventar uma linha");
        let all = Chosen::from(0..100);
        assert_eq!(place(&super::starts(&all), &all, 42), Some(42));
    }
}
