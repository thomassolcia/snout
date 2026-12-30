//! What the window leaves to the `picker` process: everything that needs a folder chosen by the user, the shortcuts on the desktop and the list that goes to a file.

use super::App;
use crate::actions;
use crate::export::{self, List};
use crate::format::Local;
use crate::picker::{self, Purpose, Request};
use snout::panel::explain;
use snout::process::Process;
use snout::protocol::{PIPE, Row};
use snout::text::{Text, text};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, HWND, LPARAM, WPARAM};
use windows_sys::Win32::System::Threading::INFINITE;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

impl App {
    /// Who answers this window's searches.
    fn pipe(&self) -> String {
        let shelf = self.shelf.as_ref();
        shelf.map_or(PIPE, |shelf| &shelf.pipe).to_owned()
    }

    pub fn is_asking(&self) -> bool {
        self.asking.get() != 0
    }

    /// Asks for a folder, or a new file, on top of `owner` and returns as soon as the user chooses or gives up. Whoever asked carries on alone with whatever is in `data`.
    pub fn ask_folder(
        &self,
        owner: HWND,
        purpose: Purpose,
        count: usize,
        data: &[u8],
    ) -> io::Result<Option<PathBuf>> {
        let start = |program: &Path, arguments: &str| Process::feed(program, arguments, data);
        self.ask_with(owner, purpose, count, start)
    }

    /// The same, with the process opened by `start`.
    fn ask_with(
        &self,
        owner: HWND,
        purpose: Purpose,
        count: usize,
        start: impl FnOnce(&Path, &str) -> io::Result<Process>,
    ) -> io::Result<Option<PathBuf>> {
        // The picker dims the window when it appears, but until then an instant passes, and the same command may come again.
        if self.is_asking() {
            return Ok(None);
        }
        let request = Request {
            purpose,
            count,
            reply: self.window,
            owner,
            pipe: self.pipe(),
        };
        self.answer.take();
        let program = std::env::current_exe()?;
        let child = start(&program, &request.arguments())?;
        self.asking.set(child.id);
        let result = self.wait(&child);
        self.asking.set(0);
        result
    }

    /// Waits for the process without ceasing to serve Windows: its window belongs to one of ours, and both would freeze together.
    fn wait(&self, child: &Process) -> io::Result<Option<PathBuf>> {
        let handle = child.raw();
        let mut message = MSG::default();
        loop {
            // Before looking at the answer, because it may answer and finish between one thing and the other.
            let ended = child.result();
            if let Some(folder) = self.answer.take() {
                return Ok(Some(folder));
            }
            match ended {
                None => {}
                Some(ERROR_CANCELLED) => return Ok(None),
                Some(code) => return Err(io::Error::from_raw_os_error(code as i32)),
            }
            // SAFETY: the handle is valid while `child` exists, and the structure is only filled in and passed on.
            unsafe {
                MsgWaitForMultipleObjects(1, &handle, 0, INFINITE, QS_ALLINPUT);
                while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if message.message == WM_QUIT {
                        child.end();
                        // The notice to quit arrives only once, and whoever is waiting underneath also needs it.
                        PostQuitMessage(0);
                        return Ok(None);
                    }
                    DispatchMessageW(&message);
                }
            }
        }
    }

    /// Keeps the answer, if it came from the process that is asking now. Returns whether it kept it.
    pub fn folder_sent(&self, from: WPARAM, l: LPARAM) -> bool {
        if !self.is_asking() || from != self.asking.get() as usize {
            return false;
        }
        // SAFETY: the caller is handling a WM_COPYDATA.
        let folder = unsafe { picker::answered(l) };
        let is_good = folder.is_some();
        // What Explorer asks during the copy belongs to the other process, and without this it would be behind this window.
        // SAFETY: the call only takes the process number.
        unsafe { AllowSetForegroundWindow(self.asking.get()) };
        self.answer.replace(folder);
        is_good
    }

    /// Creates a shortcut for each item on the desktop. The notice that they are ready arrives later, in `LINKED`.
    pub fn link(&self, rows: &[Row]) {
        let request = Request {
            purpose: Purpose::Link,
            count: rows.len(),
            reply: self.window,
            owner: self.window,
            pipe: self.pipe(),
        };
        let paths = picker::pack(&actions::paths(rows));
        let child = std::env::current_exe()
            .and_then(|program| Process::feed(&program, &request.arguments(), &paths));
        match child {
            // If the desktop does not accept it, Explorer is what explains, and without this the explanation would be behind this window.
            // SAFETY: the call only takes the process number.
            Ok(child) => _ = unsafe { AllowSetForegroundWindow(child.id) },
            Err(error) => self.tell(text().failed, &explain(&error)),
        }
    }

    /// Copies or moves the items to a folder the user chooses.
    pub fn transfer(&self, purpose: Purpose, rows: &[Row]) {
        let paths = if purpose == Purpose::Move {
            actions::paths(actions::outermost(rows))
        } else {
            actions::paths(rows)
        };
        let paths = picker::pack(&paths);
        if let Err(error) = self.ask_folder(self.window, purpose, rows.len(), &paths) {
            self.tell(text().failed, &explain(&error));
        }
    }

    /// Asks which saved list to open. It shows up in another window, of a process of its own.
    pub fn open_list(&self) {
        let opened = self
            .ask_folder(self.window, Purpose::List, 0, &[])
            .and_then(|path| {
                let Some(path) = path else { return Ok(()) };
                super::open_program(&format!("-filelist \"{}\"", path.display()))
            });
        if let Err(error) = opened {
            self.tell(text().list_failed, &explain(&error));
        }
    }

    /// Saves to a file the selected items, if more than one, or the whole list. A single one is usually the leftover of a click, and the title of the question says how many go.
    pub fn export(&self) {
        // With a search on its way, what is on screen still belongs to the previous one.
        if self.view.borrow().serial != self.serial.get() {
            return;
        }
        self.settle();
        let (total, many) = (
            self.view.borrow().total,
            self.selection.borrow().items.len(),
        );
        if total == 0 {
            return super::warn_if(true);
        }
        let head = export::head(&self.shown_extras());
        let is_kept = self.view.borrow().is_kept;
        let asked = if many > 1 && many < total {
            match self.chosen_rows() {
                Ok(rows) => {
                    let data = [head, List::These(rows).pack()].concat();
                    self.ask_folder(self.window, Purpose::Export, many as usize, &data)
                }
                Err(trouble) => return self.explain(trouble),
            }
        } else if is_kept {
            // Doing the search again on the other side would read all the files once more. The rows come from the list on screen.
            let (helper, list) = (self.client.helper(), self.view.borrow().list);
            let start = |program: &Path, arguments: &str| {
                Process::pour(program, arguments, move |mut to| {
                    // If the user gives up or the list changes in the middle, the other side notices that a piece is missing.
                    _ = to.write_all(&head);
                    _ = export::send(to, total, |range| helper.rows(list, range));
                })
            };
            self.ask_with(self.window, Purpose::Export, total as usize, start)
        } else {
            let data = [head, List::Whole(self.client.asked()).pack()].concat();
            self.ask_folder(self.window, Purpose::Export, total as usize, &data)
        };
        match asked {
            Ok(None) => {}
            Ok(Some(_)) => self.hold(text().exporting.to_owned()),
            Err(error) => self.tell(text().export_failed, &explain(&error)),
        }
    }

    /// The export read a few more items. The status bar counts how many, unless the user is already seeing something else in it. Returns whether to stop.
    pub fn exporting(&self, done: usize, total: usize) -> bool {
        let is_over = self.export_state.get() == Some(true);
        if !is_over {
            self.export_state.set(Some(false));
            if self.is_saying.get() {
                self.hold(export_line(text(), Local::current(), done, total));
            }
        }
        is_over
    }

    pub fn stop_exporting(&self) {
        // With none in progress, this would stop the next one.
        if self.export_state.get().is_some() {
            self.export_state.set(Some(true));
        }
    }
}

fn export_line(t: &Text, local: &Local, done: usize, total: usize) -> String {
    let line = t
        .exporting_columns
        .replacen('*', &local.count(done as u64), 1);
    line.replacen('*', &local.count(total as u64), 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::text::BOTH;

    #[test]
    fn progress_says_how_many_are_done_and_how_many_there_are() {
        for t in BOTH {
            let line = export_line(t, Local::current(), 7, 93);
            let (at, all) = (line.find('7').unwrap(), line.find("93").unwrap());
            assert!(at < all && !line.contains('*'), "{line}");
        }
    }
}
