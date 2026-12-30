//! O que uma tela pede ao serviço sem ficar parada esperando.
//!
//! Cada pedido corre numa thread que existe só para ele, e a resposta volta por um aviso à janela da tela. Só vale a do último: quem escreve depressa não quer ver as respostas das letras do meio.

use std::cell::Cell;
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Chegou uma resposta, que se pega com [`Errands::collect`].
pub const ARRIVED: u32 = WM_APP + 1;

pub struct Errands<T> {
    window: HWND,
    last: Cell<u32>,
    mail: Arc<Mutex<Option<(u32, T)>>>,
}

impl<T: Send + 'static> Errands<T> {
    pub fn new(window: HWND) -> Self {
        Self {
            window,
            last: Cell::new(0),
            mail: Arc::default(),
        }
    }

    pub fn start(&self, job: impl FnOnce() -> T + Send + 'static) {
        let serial = self.last.get() + 1;
        self.last.set(serial);
        let (window, mail) = (self.window as isize, self.mail.clone());
        std::thread::spawn(move || {
            let answer = job();
            let mut mail = mail.lock().unwrap();
            if mail.as_ref().is_some_and(|old| old.0 > serial) {
                return;
            }
            *mail = Some((serial, answer));
            drop(mail);
            // SAFETY: a chamada só manda um aviso, que uma janela que já fechou não recebe.
            unsafe { PostMessageW(window as HWND, ARRIVED, 0, 0) };
        });
    }

    /// A resposta do último pedido, se já chegou.
    pub fn collect(&self) -> Option<T> {
        let mail = self.mail.lock().unwrap().take();
        mail.filter(|mail| mail.0 == self.last.get())
            .map(|mail| mail.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    fn wait<T: Send + 'static>(errands: &Errands<T>, is_done: impl Fn(&Option<(u32, T)>) -> bool) {
        let start = Instant::now();
        while !is_done(&errands.mail.lock().unwrap()) {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "a resposta não veio"
            );
            std::thread::yield_now();
        }
    }

    #[test]
    fn so_vale_a_resposta_do_ultimo_pedido() {
        let errands = Errands::new(std::ptr::null_mut());
        assert_eq!(errands.collect(), None);
        let (let_go, held) = channel::<()>();
        // O primeiro demora mais do que o segundo, e a resposta dele não pode passar por cima.
        errands.start(move || {
            _ = held.recv();
            "primeira"
        });
        errands.start(|| "segunda");
        wait(&errands, Option::is_some);
        let_go.send(()).unwrap();
        wait(&errands, |_| Arc::strong_count(&errands.mail) == 1);
        assert_eq!(errands.collect(), Some("segunda"));
        assert_eq!(errands.collect(), None);

        // A de um pedido que já foi trocado por outro também não.
        let (let_go, held) = channel::<()>();
        errands.start(|| "terceira");
        wait(&errands, Option::is_some);
        errands.start(move || {
            _ = held.recv();
            "quarta"
        });
        assert_eq!(errands.collect(), None);
        let_go.send(()).unwrap();
        wait(&errands, Option::is_some);
        assert_eq!(errands.collect(), Some("quarta"));
    }
}
