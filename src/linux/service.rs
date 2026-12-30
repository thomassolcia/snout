//! O serviço no Linux. Quem o liga, o religa se ele cair e guarda o que ele escreve é o systemd, então aqui é só um processo comum que atende até receber o sinal de parar.
//!
//! Ele precisa ser do administrador para ler qualquer pasta e receber os avisos do disco inteiro. O índice tem os nomes dos arquivos de todo mundo, e por isso nada do que ele grava pode ser lido por outra conta.

use super::system::Linux;
use super::tree::Tree;
use crate::pipe::Listener;
use crate::server::Engine;
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

const INDEX: &str = "index.snout";
const DIARY: &str = "latest.snout";
const LEFT_OUT: &str = "left-out";
const STOPS: [i32; 3] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];
const ONLY_OWNER: libc::mode_t = 0o077;

/// O systemd já põe a hora em cada linha. Sem onde escrever, a linha se perde: não há a quem reclamar.
fn log(text: &str) {
    _ = writeln!(io::stderr(), "{text}");
}

/// Guarda os sinais de parar para quem os espera, em vez de deixar que derrubem o processo no meio de uma gravação. As threads criadas depois herdam isto.
fn hold_signals() -> io::Result<libc::sigset_t> {
    // SAFETY: o conjunto é preenchido antes de ser usado, e os sinais existem.
    unsafe {
        let mut stops: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut stops);
        for signal in STOPS {
            libc::sigaddset(&mut stops, signal);
        }
        match libc::pthread_sigmask(libc::SIG_BLOCK, &stops, std::ptr::null_mut()) {
            0 => Ok(stops),
            code => Err(io::Error::from_raw_os_error(code)),
        }
    }
}

/// Mantém o índice em `folder` e atende quem chega em `pipe` até o sistema mandar parar.
pub fn attend(folder: &Path, pipe: &str) -> io::Result<()> {
    // SAFETY: a chamada só leva um número.
    unsafe { libc::umask(ONLY_OWNER) };
    crate::memory::share_one_heap();
    let stops = hold_signals()?;
    std::fs::create_dir_all(folder)?;
    let source = Tree::new(Linux::new(log)?, log)
        .with_diary(folder.join(DIARY))
        .with_left_out(folder.join(LEFT_OUT));
    if let Err(e) = super::account::can_be_others() {
        log(&format!(
            "folders that are not open to everyone will only show up for root: {e}"
        ));
    }
    // O canal vem antes do índice, para quem busca saber que o serviço existe e está trabalhando.
    let mut listener = Listener::new(pipe)?;
    let engine: &'static Engine<Tree<Linux>> =
        Box::leak(Box::new(Engine::new(folder.join(INDEX), source, log)));
    std::thread::spawn(move || {
        let mut signal = 0;
        // SAFETY: o conjunto foi preenchido, e o número do sinal só é escrito.
        while unsafe { libc::sigwait(&stops, &mut signal) } != 0 {}
        engine.stop();
    });
    std::thread::spawn(move || {
        loop {
            match listener.accept() {
                Ok(mut stream) => {
                    // Quem fecha no meio de uma resposta não é problema do serviço.
                    let client = std::thread::Builder::new()
                        .stack_size(256 << 10)
                        .spawn(move || _ = engine.serve(&mut stream));
                    if let Err(e) = client {
                        log(&format!("could not serve a window: {e}"));
                    }
                }
                Err(e) => {
                    log(&format!("the socket failed: {e}"));
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        }
    });
    engine.run();
    // A thread que atende ainda está com ele, e o processo acaba sem passar por ela.
    _ = std::fs::remove_file(pipe);
    Ok(())
}
