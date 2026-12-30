//! O que demora e corre à parte da janela: excluir, copiar e mover. Fechar a janela no meio não pode deixar nada pela metade, e por isso o programa espera por eles antes de sair.

use std::sync::Mutex;
use std::thread::JoinHandle;

static WORKING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

pub fn begin(job: impl FnOnce() + Send + 'static) {
    let job = std::thread::spawn(job);
    let mut all = WORKING.lock().unwrap();
    all.retain(|one| !one.is_finished());
    all.push(job);
}

pub fn is_busy() -> bool {
    WORKING.lock().unwrap().iter().any(|one| !one.is_finished())
}
