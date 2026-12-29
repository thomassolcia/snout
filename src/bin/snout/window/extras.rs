//! As colunas com o que cada arquivo diz de si mesmo, do lado da janela.
//!
//! Os valores são lidos só para as linhas que aparecem, por um processo preso que termina pouco depois de a pessoa parar de rolar. A janela guarda os últimos, já em texto.

use super::columns::{self, Column};
use super::{App, repaint, send};
use crate::export;
use crate::extras::{self, Extra};
use crate::format::Local;
use snout::design::*;
use snout::fold::to_utf16;
use snout::memory::give_back;
use snout::paint::{self, Ink};
use snout::pipe::wide;
use snout::prefs;
use snout::property::{self, Fact, Value};
use snout::protocol::Row;
use snout::runs;
use snout::search::Order;
use snout::setup::SETTINGS;
use snout::sieve;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Chegaram valores de alguma linha.
pub const FACTS: u32 = WM_APP + 21;

/// As contas de aberturas mudaram, nesta janela ou em outra.
pub const COUNTED: u32 = WM_APP + 24;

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

    /// Os textos desta linha, se já chegaram, sem pedir por eles.
    pub fn known(&self, row: &Row) -> Option<Vec<String>> {
        self.0.0.lock().unwrap().known.get(&key(row))?.clone()
    }

    /// Os textos desta linha, se já chegaram. Senão ela entra na fila.
    fn of(&self, row: &Row, window: HWND) -> Option<Vec<String>> {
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
            let (desk, round, window) = (self.0.clone(), desk.round, window as isize);
            std::thread::spawn(move || work(&desk, round, window));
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

/// O Windows já escreveu as propriedades dele. As datas nossas saem como as outras da janela.
fn shown(fact: Fact) -> String {
    match fact.value {
        Value::Date(seconds) if fact.shown.is_empty() => Local::current().date(seconds as u32),
        _ => fact.shown,
    }
}

fn work(shared: &(Mutex<Desk>, Condvar), round: u64, window: isize) {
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
            // SAFETY: a chamada só deixa um recado, e uma janela que já fechou não o recebe.
            unsafe { PostMessageW(window as HWND, FACTS, 0, 0) };
        }
    };
    let is_over = || desk.lock().unwrap().round != round;
    if let Ok(program) = std::env::current_exe() {
        sieve::look_up(&program, next, tell, is_over);
    }
    give_back();
}

/// Tira das colunas a mais as que hoje são do índice, e devolve as que entram no lugar delas e a ordem, se era por uma.
fn settle(
    extras: &mut Vec<Extra>,
    order: &mut extras::Order,
) -> (Vec<Column>, Option<(Order, bool)>) {
    let mut columns = Vec::new();
    extras.retain(|extra| match Column::of_field(&extra.field) {
        Some(column) => {
            columns.push(column);
            false
        }
        None => true,
    });
    let by = order.as_ref().and_then(|(field, is_descending)| {
        Some((Column::of_field(field)?.order(), *is_descending))
    });
    if by.is_some() {
        *order = None;
    }
    (columns, by)
}

impl App {
    pub fn load_extras(&self) {
        // Se não der para ler, a lista abre só com as colunas de sempre, e nada é gravado por cima até a pessoa mexer nelas.
        let (mut extras, mut order) = extras::load(SETTINGS).unwrap_or_default();
        let (columns, by) = settle(&mut extras, &mut order);
        let shown = columns::bits(&self.columns.borrow());
        let shown = columns.iter().fold(shown, |all, c| all | 1 << *c as u32);
        self.columns.replace(columns::chosen_columns(shown));
        if let Some(by) = by {
            self.order.set(by);
        }
        self.gather.reset(fields(&extras));
        self.extra_order.replace(order);
        self.extras.replace(extras);
    }

    /// Guarda as colunas, as larguras e a ordem, se alguma coisa mudou.
    pub fn save_extras(&self) {
        let now = (
            self.extras.borrow().clone(),
            self.extra_order.borrow().clone(),
        );
        if extras::load(SETTINGS).is_ok_and(|old| old != now) {
            _ = extras::save(SETTINGS, &now.0, &now.1);
        }
    }

    /// Põe ou tira uma coluna. Devolve se ela passou a aparecer, ou `None` se já há colunas demais.
    pub fn toggle_extra(&self, field: &str, label: &str) -> Option<bool> {
        self.keep_widths();
        let at = self.extras.borrow().iter().position(|e| e.field == field);
        let mut extras = self.extras.borrow_mut();
        match at {
            Some(at) => _ = extras.remove(at),
            None if extras.len() == extras::MOST => return None,
            None => extras.push(Extra::new(field, label)),
        }
        self.gather.reset(fields(&extras));
        drop(extras);
        // A lista não pode continuar ordenada por uma coluna que sumiu.
        let is_sorted = matches!(&*self.extra_order.borrow(), Some((by, _)) if by == field);
        if at.is_some() && is_sorted {
            self.extra_order.replace(None);
            self.search();
        }
        if !self.look.get().is_grid() {
            self.insert_columns();
            self.fit_columns();
            // A lista só refaz a barra de rolagem de baixo quando conta os itens.
            let (total, how) = (self.view.borrow().total as usize, LVSICF_NOSCROLL as isize);
            send(self.list, LVM_SETITEMCOUNT, total, how);
        }
        self.save_extras();
        repaint(self.list);
        Some(at.is_none())
    }

    /// Conta as aberturas destes itens, e a lista de cada janela mostra o número novo.
    pub fn count_runs(&self, rows: &[Row]) {
        let paths: Vec<_> = rows.iter().map(Row::path).collect();
        _ = runs::add(SETTINGS, paths.iter().map(Vec::as_slice));
        prefs::tell_all(COUNTED);
    }

    pub fn refresh_runs(&self) {
        let extras = self.extras.borrow();
        if extras.iter().any(|extra| property::is_run(&extra.field)) {
            self.gather.reset(fields(&extras));
            repaint(self.list);
        }
    }

    /// Clicar de novo no mesmo título inverte a ordem. As aberturas começam pelo mais aberto e pelo mais recente, que é o que se procura.
    pub fn sort_by_extra(&self, at: usize) {
        let Some(field) = self.extras.borrow().get(at).map(|e| e.field.clone()) else {
            return;
        };
        let is_descending = match &*self.extra_order.borrow() {
            Some((by, is_descending)) if *by == field => !is_descending,
            _ => property::is_run(&field),
        };
        self.set_extra_order(field, is_descending);
    }

    pub fn set_extra_order(&self, field: String, is_descending: bool) {
        self.extra_order.replace(Some((field, is_descending)));
        self.mark_order();
        self.search();
    }

    pub fn facts_arrived(&self) {
        self.gather.0.0.lock().unwrap().is_told = false;
        repaint(self.list);
    }

    pub fn insert_extras(&self) {
        let start = self.columns.borrow().len();
        for (at, extra) in self.extras.borrow().iter().enumerate() {
            let mut title = wide(extra.title());
            let new = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH | LVCF_FMT,
                fmt: LVCFMT_LEFT,
                cx: self.scale(extra.width),
                pszText: title.as_mut_ptr(),
                ..Default::default()
            };
            let at = start + at;
            send(self.list, LVM_INSERTCOLUMNW, at, (&raw const new) as LPARAM);
        }
    }

    /// Devolve às colunas a largura delas, na escala do monitor em que a janela está.
    pub fn scale_extras(&self) {
        let start = self.columns.borrow().len();
        for (at, extra) in self.extras.borrow().iter().enumerate() {
            let width = self.scale(extra.width) as isize;
            send(self.list, LVM_SETCOLUMNWIDTH, start + at, width);
        }
    }

    pub fn keep_extra_widths(&self) {
        let (start, dpi) = (self.columns.borrow().len(), self.dpi.get() as i32);
        for (at, extra) in self.extras.borrow_mut().iter_mut().enumerate() {
            let width = (self.width_at(start + at) * 96 + dpi / 2) / dpi;
            if width > 0 {
                extra.width = width;
            }
        }
    }

    /// O título de uma destas colunas e, se for ela que ordena a lista, se é da maior para a menor.
    pub fn extra_title(&self, at: usize) -> Option<(String, Option<bool>)> {
        let extras = self.extras.borrow();
        let extra = extras.get(at)?;
        let order = self.extra_order.borrow();
        let order = order.as_ref().filter(|order| order.0 == extra.field);
        Some((extra.title().to_owned(), order.map(|order| order.1)))
    }

    pub fn draw_extras(&self, dc: HDC, area: &RECT, mut left: i32, row: &Row, ink: Ink) {
        let extras = self.extras.borrow();
        if extras.is_empty() {
            return;
        }
        let texts = self.gather.of(row, self.window).unwrap_or_default();
        let start = self.columns.borrow().len();
        for (at, text) in texts.iter().enumerate().take(extras.len()) {
            let wide = self.width_at(start + at);
            let cell = RECT {
                left: left + self.scale(SMALL),
                right: left + wide - self.scale(SMALL),
                ..*area
            };
            left += wide;
            paint::text(dc, &cell, &to_utf16(text.as_bytes()), &[], ink);
        }
    }

    /// As que estão na tela, para irem com a lista exportada. A grade não tem colunas.
    pub fn shown_extras(&self) -> Vec<export::Extra> {
        if self.look.get().is_grid() {
            return Vec::new();
        }
        let extras = self.extras.borrow();
        let one = |extra: &Extra| export::Extra {
            field: extra.field.clone(),
            title: extra.title().to_owned(),
        };
        extras.iter().map(one).collect()
    }

    /// O que a célula diz, para um leitor de tela.
    pub fn extra_text(&self, row: &Row, at: usize) -> Option<String> {
        if at >= self.extras.borrow().len() {
            return None;
        }
        self.gather.of(row, self.window)?.get(at).cloned()
    }
}

fn fields(extras: &[Extra]) -> Vec<String> {
    extras.iter().map(|extra| extra.field.clone()).collect()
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
    fn coluna_que_virou_do_indice_troca_de_lugar_sem_sumir() {
        let mut extras = vec![
            Extra::new("System.DateCreated", "Data da criação"),
            Extra::new("System.Author", "Autores"),
            Extra::new("System.FileAttributes", "Atributos"),
        ];
        let mut order = Some(("System.DateCreated".to_owned(), true));
        let (columns, by) = settle(&mut extras, &mut order);
        assert_eq!(columns, [Column::Created, Column::Attributes]);
        assert_eq!(by, Some((Order::Created, true)));
        assert_eq!((extras.len(), &*extras[0].field), (1, "System.Author"));
        assert_eq!(order, None);

        let mut order = Some(("System.Author".to_owned(), false));
        assert_eq!(settle(&mut extras, &mut order), (Vec::new(), None));
        assert_eq!(order, Some(("System.Author".to_owned(), false)));
    }

    #[test]
    fn linha_que_ninguem_leu_nao_e_pedida_para_sempre() {
        let gather = Gather::default();
        gather.reset(vec!["System.Title".into()]);
        let none = std::ptr::null_mut();
        assert_eq!(gather.of(&row("a.mp3"), none), None);
        let start = std::time::Instant::now();
        let texts = loop {
            if let Some(texts) = gather.of(&row("a.mp3"), none) {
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
        assert_eq!(gather.of(&newer, none), None);
        gather.reset(Vec::new());
        assert!(gather.0.0.lock().unwrap().known.is_empty());
    }

    #[test]
    fn fechar_a_janela_encerra_a_leitura() {
        let gather = Gather::default();
        gather.reset(vec!["System.Title".into()]);
        // Como se já houvesse alguém trabalhando, para a fila continuar cheia.
        gather.0.0.lock().unwrap().is_working = true;
        gather.of(&row("a.mp3"), std::ptr::null_mut());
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
            gather.of(&row(&n.to_string()), std::ptr::null_mut());
        }
        let desk = gather.0.0.lock().unwrap();
        assert_eq!(desk.waiting.len(), WAITING);
        assert_eq!(desk.known.len(), WAITING);
        assert_eq!(desk.waiting.back().unwrap().name, b"4999");
    }
}
