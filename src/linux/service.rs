//! The service on Linux. systemd is what starts it, restarts it if it goes down and keeps what it writes, so here it is just an ordinary process that listens until it gets the stop signal.
//!
//! It has to run as administrator to read any folder and get the notifications of the whole disk. The index has the names of everyone's files, so nothing it writes can be read by another account.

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

/// systemd already puts the time on each line. With nowhere to write, the line is lost: there is no one to complain to.
fn log(text: &str) {
    _ = writeln!(io::stderr(), "{text}");
}

/// Holds the stop signals for whoever waits for them, instead of letting them bring down the process in the middle of a write. Threads created afterwards inherit this.
fn hold_signals() -> io::Result<libc::sigset_t> {
    // SAFETY: the set is filled before being used, and the signals exist.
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

/// Keeps the index in `folder` and serves whoever arrives on `pipe` until the system says to stop.
pub fn attend(folder: &Path, pipe: &str) -> io::Result<()> {
    // SAFETY: the call only passes a number.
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
    // The channel comes before the index, so whoever is searching knows the service exists and is working.
    let mut listener = Listener::new(pipe)?;
    let engine: &'static Engine<Tree<Linux>> =
        Box::leak(Box::new(Engine::new(folder.join(INDEX), source, log)));
    std::thread::spawn(move || {
        let mut signal = 0;
        // SAFETY: the set has been filled, and the signal number is only written to.
        while unsafe { libc::sigwait(&stops, &mut signal) } != 0 {}
        engine.stop();
    });
    std::thread::spawn(move || {
        loop {
            match listener.accept() {
                Ok(mut stream) => {
                    // Someone closing in the middle of a reply is not the service's problem.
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
    // The serving thread still holds it, and the process ends without going through that thread.
    _ = std::fs::remove_file(pipe);
    Ok(())
}
