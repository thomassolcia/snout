//! What takes long and runs apart from the window: delete, copy and move. Closing the window in the middle can't leave anything half done, and so the program waits for them before quitting.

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
