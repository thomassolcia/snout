//! A peneira: um processo da própria pessoa que passa pelo que a busca já achou e diz quais arquivos ficam, abrindo cada um.
//!
//! São dois papéis, os dois feitos pelo mesmo programa. O primeiro recebe as linhas pela entrada, lê os arquivos em várias threads e conta o que achou pela saída. O que depende de um leitor que não é nosso, como o texto de um PDF, ele passa a ajudantes presos, um por thread: um arquivo estragado derruba só o ajudante, e o que demora demais é encerrado. Quando a leitura acaba os dois terminam, e nada do que ela usou fica com a janela.

use crate::content::{Coding, Sight, find, find_inside};
use crate::local::{Expr, Known, Want, divide};
use crate::process::{Process, Talk};
use crate::protocol::{MAX_REPLY, Reader, Reply, Row, put_text, read_message, write_message};
use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::os::windows::io::AsHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_sys::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass, TerminateProcess,
};

/// O que o programa recebe para ser a peneira e para ser um ajudante dela.
pub const SIEVE: &str = "--sieve";
pub const HAND: &str = "--hand";

/// Quantas linhas cada thread pega por vez, e quantas threads no máximo.
const LOT: usize = 16;
const THREADS: usize = 8;
/// De quanto em quanto tempo o andamento é contado.
const TICK: Duration = Duration::from_millis(100);
/// Quanto um ajudante pode levar com um arquivo, e quanto para começar.
const PATIENCE: Duration = Duration::from_secs(30);
const START: Duration = Duration::from_secs(10);
/// Depois de tantos ajudantes seguidos que nem começaram, ninguém mais tenta. Sem isto, uma pasta com dez mil PDFs abriria dez mil processos à toa.
const TRIES: u32 = 3;

/// O que fazer com as linhas que vão chegar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    /// O texto do campo de busca. O que nele o índice já respondeu não conta.
    pub text: String,
}

impl Job {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put_text(&mut out, self.text.as_bytes());
        out
    }

    fn decode(raw: &[u8]) -> Option<Self> {
        let mut from = Reader(raw);
        Some(Self {
            text: String::from_utf8(from.text()?).ok()?,
        })
    }
}

/// O que a peneira conta enquanto trabalha.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    /// Quantas linhas foram olhadas desde a última vez, e quantas delas não deu para ler.
    pub seen: u32,
    pub unread: u32,
    /// Alguma ficou sem ler porque o ajudante nem começou, e não por culpa do arquivo.
    pub is_lame: bool,
    /// As que ficam, contando desde a primeira que chegou.
    pub places: Vec<u32>,
}

impl Told {
    fn encode(&self) -> Vec<u8> {
        let numbers = [self.seen, self.unread, self.is_lame as u32];
        let numbers = numbers.iter().chain(&self.places);
        numbers.flat_map(|n| n.to_le_bytes()).collect()
    }

    pub fn decode(raw: &[u8]) -> Option<Self> {
        let mut from = Reader(raw);
        Some(Self {
            seen: from.u32()?,
            unread: from.u32()?,
            is_lame: from.u32()? != 0,
            places: {
                let places = from.0.as_chunks().0.iter();
                places.map(|at| u32::from_le_bytes(*at)).collect()
            },
        })
    }

    fn is_empty(&self) -> bool {
        self.seen == 0
    }
}

/// Quem está com um ajudante, e até quando ele tem para responder.
#[derive(Default)]
struct Watch {
    waits: Mutex<Vec<(Instant, isize)>>,
    /// Quantos ajudantes seguidos não começaram.
    failed: AtomicU32,
    is_over: Mutex<bool>,
    ended: Condvar,
}

impl Watch {
    /// O que ele responder a `question` dentro do prazo. Sem pergunta, é o sinal de que começou.
    fn ask(&self, talk: &mut Talk, question: Option<&[u8]>, wait: Duration) -> Option<Vec<u8>> {
        let process = talk.process.raw() as isize;
        self.waits
            .lock()
            .unwrap()
            .push((Instant::now() + wait, process));
        let asked = question.map_or(Ok(()), |question| write_message(&mut talk.to, question));
        let answer = asked.and_then(|()| read_message(&mut talk.from, MAX_REPLY));
        self.waits.lock().unwrap().retain(|wait| wait.1 != process);
        answer.ok().flatten()
    }

    /// Encerra os que passaram do prazo, até o trabalho acabar.
    fn guard(&self, mut tick: impl FnMut()) {
        let mut is_over = self.is_over.lock().unwrap();
        while !*is_over {
            is_over = self.ended.wait_timeout(is_over, TICK).unwrap().0;
            tick();
            let now = Instant::now();
            for wait in self.waits.lock().unwrap().iter().filter(|w| w.0 < now) {
                // SAFETY: quem espera por este processo só o solta depois de tirá-lo daqui, e para isso precisa da mesma trava.
                unsafe { TerminateProcess(wait.1 as HANDLE, 1) };
            }
        }
    }

    fn end(&self) {
        *self.is_over.lock().unwrap() = true;
        self.ended.notify_all();
    }
}

/// O ajudante de uma thread, que só nasce quando aparece trabalho para ele.
struct Hand<'a> {
    program: &'a Path,
    watch: &'a Watch,
    talk: Option<Talk>,
    is_lame: bool,
}

impl Hand<'_> {
    /// `None` se ele caiu ou demorou demais. O próximo arquivo encontra outro no lugar.
    fn ask(&mut self, question: &[u8]) -> Option<Vec<u8>> {
        let mut talk = match self.talk.take() {
            Some(talk) => talk,
            None => {
                let talk = self.open();
                self.is_lame |= talk.is_none();
                talk?
            }
        };
        let answer = self.watch.ask(&mut talk, Some(question), PATIENCE)?;
        self.talk = Some(talk);
        Some(answer)
    }

    fn open(&self) -> Option<Talk> {
        let failed = &self.watch.failed;
        if failed.load(Ordering::Relaxed) >= TRIES {
            return None;
        }
        let talk = Process::talk(self.program, HAND, true).ok();
        let talk = talk.and_then(|mut talk| {
            self.watch.ask(&mut talk, None, START)?;
            Some(talk)
        });
        if talk.is_some() {
            failed.store(0, Ordering::Relaxed);
        } else {
            failed.fetch_add(1, Ordering::Relaxed);
        }
        talk
    }
}

/// O que se sabe de um arquivo, exigência por exigência.
struct Case<'a> {
    path: PathBuf,
    is_dir: bool,
    known: Vec<(&'a Want, Known)>,
}

impl<'a> Case<'a> {
    fn new(row: &Row, wants: &[&'a Want]) -> Self {
        Self {
            path: String::from_utf8_lossy(&row.path()).into_owned().into(),
            is_dir: row.is_dir,
            known: wants.iter().map(|want| (*want, Known::Pending)).collect(),
        }
    }

    fn judge(&self, expr: &Expr) -> Known {
        expr.judge(&mut |want| {
            let known = self.known.iter().find(|known| std::ptr::eq(known.0, want));
            known.map_or(Known::Never, |known| known.1)
        })
    }

    /// Procura de uma vez todos os textos pedidos com este alfabeto.
    fn read(&mut self, coding: Coding, hand: &mut Hand) {
        let mut slots = Vec::new();
        let mut texts: Vec<&[u8]> = Vec::new();
        for (want, known) in &mut self.known {
            match want {
                Want::Content(other, text) if *other == coding => {
                    texts.push(text);
                    slots.push(known);
                }
                _ => {}
            }
        }
        if slots.is_empty() {
            return;
        }
        // De uma pasta não se diz nem que ela tem o texto, nem que não tem.
        let found = if self.is_dir {
            None
        } else {
            match find(&self.path, &texts, coding) {
                Sight::Found(found) => Some(found),
                Sight::Unread => None,
                Sight::Foreign => ask_inside(&self.path, &texts, hand),
            }
        };
        for (at, slot) in slots.into_iter().enumerate() {
            *slot = match found.as_ref().and_then(|found| found.get(at)) {
                Some(true) => Known::Yes,
                Some(false) => Known::No,
                None => Known::Never,
            };
        }
    }
}

fn ask_inside(path: &Path, texts: &[&[u8]], hand: &mut Hand) -> Option<Vec<bool>> {
    let mut question = Vec::new();
    put_text(&mut question, path.to_str()?.as_bytes());
    for text in texts {
        put_text(&mut question, text);
    }
    let answer = hand.ask(&question)?;
    let found: Vec<bool> = answer.iter().map(|b| *b != 0).collect();
    (found.len() == texts.len()).then_some(found)
}

/// Se este arquivo fica.
fn judge(expr: &Expr, wants: &[&Want], row: &Row, hand: &mut Hand) -> Known {
    let mut case = Case::new(row, wants);
    for coding in [
        Coding::Any,
        Coding::Utf8,
        Coding::Ansi,
        Coding::Utf16,
        Coding::Utf16Big,
    ] {
        case.read(coding, hand);
        let now = case.judge(expr);
        if now != Known::Pending {
            return now;
        }
    }
    Known::Never
}

/// As linhas que ainda ninguém pegou.
struct Queue<F> {
    next: F,
    rows: VecDeque<Row>,
    first: u32,
}

impl<F: FnMut() -> Option<Vec<Row>>> Queue<F> {
    /// Um punhado delas, com o número da primeira.
    fn take(&mut self) -> Option<(u32, Vec<Row>)> {
        while self.rows.is_empty() {
            self.rows.extend((self.next)()?);
        }
        let lot: Vec<Row> = self.rows.drain(..self.rows.len().min(LOT)).collect();
        let first = self.first;
        self.first += lot.len() as u32;
        Some((first, lot))
    }
}

/// Passa por todas as linhas que `next` entregar. `program` é quem serve de ajudante. `tell` recebe o andamento e devolve se é para continuar, e às vezes é chamado sem novidade nenhuma, para quem ouve ter quando mostrar o que já recebeu.
pub fn run(
    job: &Job,
    program: &Path,
    next: impl FnMut() -> Option<Vec<Row>> + Send,
    tell: impl FnMut(&Told) -> bool + Send,
) {
    let parts = divide(&job.text);
    let Some(expr) = parts.wants.filter(|_| parts.unclear.is_none()) else {
        return;
    };
    let mut wants = Vec::new();
    expr.wants(&mut |want| wants.push(want));
    let queue = Mutex::new(Queue {
        next,
        rows: VecDeque::new(),
        first: 0,
    });
    let tell = Mutex::new(tell);
    let is_stopped = AtomicBool::new(false);
    let say = |told: &Told| {
        if !tell.lock().unwrap()(told) {
            is_stopped.store(true, Ordering::Relaxed);
        }
    };
    let watch = Watch::default();
    let work = || {
        let mut hand = Hand {
            program,
            watch: &watch,
            talk: None,
            is_lame: false,
        };
        let mut told = Told::default();
        let mut last = Instant::now();
        while !is_stopped.load(Ordering::Relaxed) {
            let Some((first, lot)) = queue.lock().unwrap().take() else {
                break;
            };
            for (at, row) in (first..).zip(&lot) {
                // Quem sumiu do disco vem sem nome.
                let known = if row.name.is_empty() {
                    Known::No
                } else {
                    judge(&expr, &wants, row, &mut hand)
                };
                told.seen += 1;
                match known {
                    Known::Yes => told.places.push(at),
                    Known::Never if !row.is_dir => told.unread += 1,
                    _ => {}
                }
                told.is_lame |= std::mem::take(&mut hand.is_lame);
                if last.elapsed() >= TICK {
                    say(&std::mem::take(&mut told));
                    last = Instant::now();
                }
            }
        }
        if !told.is_empty() {
            say(&told);
        }
    };
    let threads = std::thread::available_parallelism().map_or(2, usize::from);
    std::thread::scope(|scope| {
        scope.spawn(|| watch.guard(|| say(&Told::default())));
        let hands: Vec<_> = (0..threads.min(THREADS))
            .map(|_| scope.spawn(work))
            .collect();
        for hand in hands {
            _ = hand.join();
        }
        watch.end();
    });
}

/// A entrada ou a saída deste processo como um arquivo, que pode ir de uma thread para outra.
fn standard(stream: impl AsHandle) -> io::Result<File> {
    Ok(stream.as_handle().try_clone_to_owned()?.into())
}

/// O processo da peneira.
pub fn sieve() -> io::Result<()> {
    // SAFETY: a chamada só muda a prioridade deste processo. Os ajudantes nascem com a mesma.
    unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };
    let mut from = standard(io::stdin())?;
    let mut to = standard(io::stdout())?;
    let job = read_message(&mut from, MAX_REPLY)?;
    let job = job.and_then(|raw| Job::decode(&raw));
    let job = job.ok_or(io::ErrorKind::InvalidData)?;
    let next = || match Reply::decode(&read_message(&mut from, MAX_REPLY).ok()??)? {
        Reply::Taken(rows) => Some(rows),
        _ => None,
    };
    let tell = |told: &Told| write_message(&mut to, &told.encode()).is_ok();
    run(&job, &std::env::current_exe()?, next, tell);
    Ok(())
}

/// O processo de um ajudante, que responde sobre um arquivo de cada vez.
pub fn hand() -> io::Result<()> {
    // SAFETY: a chamada só prepara esta thread, que vive até o processo terminar.
    unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    let mut from = standard(io::stdin())?;
    let mut to = standard(io::stdout())?;
    write_message(&mut to, &[])?;
    while let Some(question) = read_message(&mut from, MAX_REPLY)? {
        let answer = inside(&question).unwrap_or_default();
        write_message(&mut to, &answer)?;
    }
    Ok(())
}

fn inside(question: &[u8]) -> Option<Vec<u8>> {
    let mut from = Reader(question);
    let path = String::from_utf8(from.text()?).ok()?;
    let mut texts = Vec::new();
    while let Some(text) = from.text() {
        texts.push(text);
    }
    let texts: Vec<&[u8]> = texts.iter().map(Vec::as_slice).collect();
    let found = find_inside(Path::new(&path), &texts).ok()?;
    Some(found.into_iter().map(u8::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recados_passam_inteiros() {
        let job = Job {
            text: "foto conteúdo:\"ação 🎉\"".into(),
        };
        assert_eq!(Job::decode(&job.encode()), Some(job));
        for places in [vec![], vec![0, 7, u32::MAX]] {
            let told = Told {
                seen: 9,
                unread: 2,
                is_lame: places.is_empty(),
                places,
            };
            assert_eq!(Told::decode(&told.encode()), Some(told));
        }
        assert_eq!(Told::decode(&[1, 2, 3]), None);
    }

    fn sifted(text: &str, rows: Vec<Row>) -> (u32, u32, Vec<u32>) {
        let all = sifted_by(Path::new("nenhum.exe"), text, rows);
        (all.seen, all.unread, all.places)
    }

    fn sifted_by(hand: &Path, text: &str, rows: Vec<Row>) -> Told {
        let job = Job { text: text.into() };
        let mut pieces: Vec<Vec<Row>> = rows.chunks(5).map(<[Row]>::to_vec).collect();
        pieces.reverse();
        let mut all = Told::default();
        run(
            &job,
            hand,
            || pieces.pop(),
            |told| {
                all.seen += told.seen;
                all.unread += told.unread;
                all.is_lame |= told.is_lame;
                all.places.extend(&told.places);
                true
            },
        );
        all.places.sort_unstable();
        all
    }

    /// Um ajudante que termina com erro logo de cara não pode segurar a leitura, nem passar por um arquivo sem o texto. Quem faz o papel dele é o programa destes testes, que não conhece o argumento e sai.
    #[test]
    fn ajudante_que_nao_comeca_nao_trava_nem_passa_por_vazio() {
        let folder = std::env::temp_dir().join(format!("snout-manco-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.pdf"), b"%PDF").unwrap();
        std::fs::write(folder.join("a.txt"), "nota fiscal").unwrap();
        let row = |name: &str| Row {
            name: name.into(),
            folder: folder.to_str().unwrap().into(),
            ..Default::default()
        };
        let mut rows = vec![row("a.pdf"); 500];
        rows.push(row("a.txt"));
        let start = Instant::now();
        let hand = std::env::current_exe().unwrap();
        let told = sifted_by(&hand, "content:nota", rows);
        assert_eq!((told.seen, told.unread), (501, 500));
        assert!(told.is_lame);
        assert_eq!(told.places, [500], "o resto continua sendo lido");
        assert!(start.elapsed() < START, "{:?}", start.elapsed());
        // Sem nenhum documento desses, ninguém sente falta do ajudante.
        assert!(!sifted_by(&hand, "content:nota", vec![row("a.txt")]).is_lame);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn fica_quem_tem_o_texto() {
        let folder = std::env::temp_dir().join(format!("snout-peneira-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let place = folder.to_str().unwrap().as_bytes();
        let mut rows = Vec::new();
        let mut wanted = Vec::new();
        for n in 0..100u32 {
            let name = format!("{n}.txt");
            std::fs::write(folder.join(&name), format!("nota {n} par {}", n % 2 == 0)).unwrap();
            if n % 2 == 0 {
                wanted.push(n);
            }
            rows.push(Row {
                name: name.into(),
                folder: place.into(),
                ..Default::default()
            });
        }
        let odd = |name: &str, is_dir| Row {
            name: name.into(),
            folder: place.into(),
            is_dir,
            ..Default::default()
        };
        // Um que sumiu depois da busca, um que não abre, um que precisava de ajudante e uma pasta.
        rows.push(Row::default());
        rows.push(odd("nao existe.txt", false));
        std::fs::write(folder.join("a.pdf"), b"%PDF").unwrap();
        rows.push(odd("a.pdf", false));
        rows.push(odd(".", true));
        assert_eq!(
            sifted("conteúdo:\"PAR true\"", rows.clone()),
            (104, 2, wanted.clone())
        );
        let rest: Vec<u32> = (0..100).filter(|n| n % 2 == 1).collect();
        assert_eq!(
            sifted("!conteúdo:\"par true\"", rows.clone()),
            (104, 2, rest)
        );
        // Um lado do | só o serviço sabe responder.
        let mixed = "nota|content:\"nota 7 \"";
        assert_eq!(sifted(mixed, rows.clone()), (0, 0, vec![]));
        let (_, _, found) = sifted("nota content:\"nota 7 \"|content:\"nota 9 \"", rows);
        assert_eq!(found, [7, 9]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn para_quando_ninguem_mais_quer_ouvir() {
        let mut given = 0;
        let next = || {
            given += 1;
            std::thread::sleep(Duration::from_millis(1));
            Some(vec![Row {
                name: b"nao existe".to_vec(),
                folder: b"C:".to_vec(),
                ..Default::default()
            }])
        };
        let job = Job {
            text: "content:a".into(),
        };
        run(&job, Path::new("nenhum.exe"), next, |_| false);
        assert!(given > 0);
    }
}
