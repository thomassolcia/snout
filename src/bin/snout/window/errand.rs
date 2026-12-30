//! What a screen asks of the service without standing still waiting.
//!
//! Each request runs on a thread that exists only for it, and the answer comes back through a notice to the screen's window. Only the last one's counts: someone who types fast does not want to see the answers for the letters in between.

use std::cell::Cell;
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// An answer arrived, which is taken with [`Errands::collect`].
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
            // SAFETY: the call only sends a notice, which a window that has already closed does not receive.
            unsafe { PostMessageW(window as HWND, ARRIVED, 0, 0) };
        });
    }

    /// The answer of the last request, if it has arrived.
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
                "the answer did not come"
            );
            std::thread::yield_now();
        }
    }

    #[test]
    fn only_the_answer_of_the_last_request_counts() {
        let errands = Errands::new(std::ptr::null_mut());
        assert_eq!(errands.collect(), None);
        let (let_go, held) = channel::<()>();
        // The first takes longer than the second, and its answer cannot go over it.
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

        // Neither can that of a request already replaced by another.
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
