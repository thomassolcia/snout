//! Quem busca, para as linhas que aparecem, o que cada arquivo diz de si mesmo.
//!
//! Os valores são lidos por um processo preso, que termina pouco depois de a pessoa parar de rolar. A janela guarda os últimos, já em texto.

#[cfg(unix)]
use snout::format::date;
use snout::memory::give_back;
use snout::process;
use snout::property::{Fact, Value};
use snout::protocol::Row;
use snout::sieve;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// De quantas linhas os valores ficam na memória, e quantas podem estar esperando. A que sai da fila é pedida de novo se ainda estiver na tela.
const KEPT: usize = 600;
const WAITING: usize = 120;
/// Quanto o processo espera por mais uma linha antes de terminar.
const IDLE: Duration = Duration::from_secs(3);

/// O arquivo e o estado dele: quando ele muda, o que se leu antes já não vale.
type Key = (Vec<u8>, u32, u64);

fn key(row: &Row) -> Key {
    (row.path(), row.modified, row.size)
}

#[derive(Default)]
struct Desk {
    /// Cada mudança de colunas começa outra leitura, e as de antes param.
    round: u64,
    fields: Vec<String>,
    waiting: VecDeque<Row>,
    /// `None` enquanto o valor está para chegar.
    known: HashMap<Key, Option<Vec<String>>>,
    is_working: bool,
    /// Já há um aviso a caminho da janela.
    is_told: bool,
}

/// O que se sabe das linhas, e quem está buscando o resto.
#[derive(Default)]
pub struct Gather(Arc<(Mutex<Desk>, Condvar)>);

impl Gather {
    /// Troca as colunas pedidas e esquece o que se sabia.
    pub fn reset(&self, fields: Vec<String>) {
        let mut desk = self.0.0.lock().unwrap();
        *desk = Desk {
            round: desk.round + 1,
            fields,
            ..Default::default()
        };
        self.0.1.notify_all();
    }

    /// O aviso chegou, e o próximo valor pode mandar outro.
    pub fn heard(&self) {
        self.0.0.lock().unwrap().is_told = false;
    }

    /// Os textos desta linha, se já chegaram, sem pedir por eles.
    pub fn known(&self, row: &Row) -> Option<Vec<String>> {
        self.0.0.lock().unwrap().known.get(&key(row))?.clone()
    }

    /// Os textos desta linha, se já chegaram. Senão ela entra na fila.
    pub fn of(&self, row: &Row, notify: impl Fn() + Send + 'static) -> Option<Vec<String>> {
        let mut desk = self.0.0.lock().unwrap();
        let key = key(row);
        if let Some(known) = desk.known.get(&key) {
            return known.clone();
        }
        if desk.known.len() >= KEPT {
            desk.known.retain(|_, known| known.is_none());
        }
        desk.known.insert(key, None);
        desk.waiting.push_back(row.clone());
        if desk.waiting.len() > WAITING
            && let Some(old) = desk.waiting.pop_front()
        {
            desk.known.remove(&self::key(&old));
        }
        if !std::mem::replace(&mut desk.is_working, true) {
            let (desk, round) = (self.0.clone(), desk.round);
            std::thread::spawn(move || work(&desk, round, notify));
        }
        self.0.1.notify_all();
        None
    }
}

impl Drop for Gather {
    /// A janela fechou, mas com outra aberta o processo continua, e a leitura do que era desta não pode continuar com ele.
    fn drop(&mut self) {
        self.reset(Vec::new());
    }
}

/// As propriedades já vêm escritas. As datas nossas saem como as outras da janela.
fn shown(fact: Fact) -> String {
    match fact.value {
        Value::Date(seconds) if fact.shown.is_empty() => date(seconds as u32),
        _ => fact.shown,
    }
}

#[cfg(windows)]
fn date(seconds: u32) -> String {
    snout::format::Local::current().date(seconds)
}

fn work(shared: &(Mutex<Desk>, Condvar), round: u64, notify: impl Fn()) {
    let (desk, changed) = shared;
    let next = || {
        let mut desk = desk.lock().unwrap();
        loop {
            if desk.round != round {
                return None;
            }
            if let Some(row) = desk.waiting.pop_front() {
                return Some((row, desk.fields.clone()));
            }
            let (now, late) = changed.wait_timeout(desk, IDLE).unwrap();
            desk = now;
            if late.timed_out() && desk.round == round && desk.waiting.is_empty() {
                desk.is_working = false;
                return None;
            }
        }
    };
    let tell = |row: &Row, facts: Option<Vec<Fact>>| {
        let texts = facts.map(|facts| facts.into_iter().map(shown).collect());
        let mut desk = desk.lock().unwrap();
        if desk.round != round {
            return;
        }
        desk.known.insert(key(row), Some(texts.unwrap_or_default()));
        if !std::mem::replace(&mut desk.is_told, true) {
            drop(desk);
            notify();
        }
    };
    let is_over = || desk.lock().unwrap().round != round;
    if let Ok(program) = process::own() {
        sieve::look_up(&program, next, tell, is_over);
    }
    give_back();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str) -> Row {
        Row {
            name: name.into(),
            folder: b"C:".to_vec(),
            ..Default::default()
        }
    }

    /// O ajudante destes testes é o próprio programa deles, que não conhece o argumento e termina. A linha tem de ficar com o valor vazio, e não esperando para sempre.
    #[test]
    fn linha_que_ninguem_leu_nao_e_pedida_para_sempre() {
        let gather = Gather::default();
        gather.reset(vec!["System.Title".into()]);
        assert_eq!(gather.of(&row("a.mp3"), || {}), None);
        let start = std::time::Instant::now();
        let texts = loop {
            if let Some(texts) = gather.of(&row("a.mp3"), || {}) {
                break texts;
            }
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(texts, [""; 0]);
        // Outra data é outro arquivo.
        let newer = Row {
            modified: 5,
            ..row("a.mp3")
        };
        assert_eq!(gather.of(&newer, || {}), None);
        gather.reset(Vec::new());
        assert!(gather.0.0.lock().unwrap().known.is_empty());
    }

    #[test]
    fn fechar_a_janela_encerra_a_leitura() {
        let gather = Gather::default();
        gather.reset(vec!["System.Title".into()]);
        // Como se já houvesse alguém trabalhando, para a fila continuar cheia.
        gather.0.0.lock().unwrap().is_working = true;
        gather.of(&row("a.mp3"), || {});
        let desk = gather.0.clone();
        let round = desk.0.lock().unwrap().round;
        drop(gather);
        let desk = desk.0.lock().unwrap();
        assert_ne!(desk.round, round);
        assert!(desk.waiting.is_empty());
    }

    #[test]
    fn fila_nao_cresce_quando_se_rola_depressa() {
        let gather = Gather::default();
        // Como se já houvesse alguém trabalhando, para ninguém tirar da fila.
        gather.0.0.lock().unwrap().is_working = true;
        for n in 0..5000 {
            gather.of(&row(&n.to_string()), || {});
        }
        let desk = gather.0.0.lock().unwrap();
        assert_eq!(desk.waiting.len(), WAITING);
        assert_eq!(desk.known.len(), WAITING);
        assert_eq!(desk.waiting.back().unwrap().name, b"4999");
    }
}
