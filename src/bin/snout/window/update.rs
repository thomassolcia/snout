//! Telling the user that a new version is out, and installing it.
//!
//! The question to GitHub is in `snout::update` and runs in another process. Here is what shows: a line at the end of the menu bar, and the screens the command opens.

use super::App;
use crate::actions;
use crate::tastes::Taste;
use snout::panel::{Choice, Page, Panel};
use snout::process::{self, Process};
use snout::setup::SETTINGS;
use snout::text::text;
use snout::update::{self, Version};
use std::io;
use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, SetTimer};

/// The timer that checks whether it is time to ask, first a little after the window opens and then from hour to hour, in milliseconds.
pub const UPDATE: usize = 21;
const SOON: u32 = 10_000;
const LATER: u32 = 3_600_000;

/// Opens this program to ask or, with a version, to download it, and waits.
fn call(version: Option<Version>) -> io::Result<()> {
    let version = version.map(|version| format!(" {version}"));
    let arguments = format!("{}{}", update::ARGUMENT, version.unwrap_or_default());
    let process = Process::start(&process::own()?, &arguments)?;
    // SAFETY: the handle lives until the end of this function.
    unsafe { WaitForSingleObject(process.raw(), INFINITE) };
    match process.result() {
        Some(0) => Ok(()),
        code => Err(io::Error::from_raw_os_error(code.unwrap_or(1) as i32)),
    }
}

/// Opens the installer, which asks before changing anything.
fn install() -> io::Result<()> {
    let installer = Process::start(&update::installer(), "")?;
    // SAFETY: the call only takes the number of a process. Without it, the installer would open behind this window.
    unsafe { AllowSetForegroundWindow(installer.id) };
    Ok(())
}

impl App {
    pub fn watch_updates(&self, is_first: bool) {
        // SAFETY: the window is ours.
        unsafe {
            SetTimer(
                self.window,
                UPDATE,
                if is_first { SOON } else { LATER },
                None,
            )
        };
    }

    /// Asks which is the latest version, if it is time and the user has not turned this off. If there is a new one, whoever asks tells all the windows.
    pub fn seek_update(&self) {
        self.watch_updates(false);
        // The window of a saved list lives for a short while, and is one more to say the same.
        let is_wanted = self.tastes.get().has(Taste::Updates) && self.shelf.is_none();
        if is_wanted && update::is_due(SETTINGS) {
            std::thread::spawn(|| call(None));
        }
    }

    /// The version waiting for the user. Someone who turned the notice off does not see one found before.
    fn waiting_update(&self) -> Option<Version> {
        let is_wanted = self.tastes.get().has(Taste::Updates);
        update::waiting(SETTINGS).filter(|_| is_wanted)
    }

    /// Shows or takes away the notice, after someone asked or answered it in any window.
    pub fn follow_update(&self) {
        let new = self.waiting_update();
        if self.update.replace(new) == new {
            return;
        }
        self.set_bar();
        if let Some(line) = self.update_line()
            && (self.is_full() || !self.tastes.get().has(Taste::MenuBar))
        {
            self.say(line);
        }
    }

    /// What the menu bar says about the new version.
    pub fn update_line(&self) -> Option<String> {
        let version = self.update.get()?;
        Some(text().update_out.replace('*', &version.to_string()))
    }

    /// Offers the new version. If none is known, asks first.
    pub fn update(&self) {
        let Ok(panel) = Panel::open_over(self.window) else {
            return;
        };
        let t = text();
        let known = update::waiting(SETTINGS);
        if known.is_none() && panel.work(t.update_seeking, || call(None)).is_err() {
            return self.no_answer(&panel);
        }
        let this = Version::this().to_string();
        let Some(version) = known.or_else(|| update::newer(SETTINGS)) else {
            panel.ask(&Page {
                title: t.update_none,
                body: &t.update_none_body.replace('*', &this),
                secondary: t.close,
                ..Page::default()
            });
            return;
        };
        let new = version.to_string();
        let page = Page {
            title: &format!("Snout {new}"),
            body: &t.update_body.replace('#', &this),
            primary: t.update,
            secondary: t.not_now,
        };
        if panel.ask(&page) == Choice::Secondary {
            super::warn_if(update::pass(SETTINGS, version).is_err());
            snout::prefs::announce();
            return;
        }
        let done = panel.work(t.update_bringing, move || call(Some(version)));
        if done.and_then(|()| install()).is_err() {
            self.no_answer(&panel);
        }
    }

    /// The page still works when only Snout cannot get there, as behind some company networks.
    fn no_answer(&self, panel: &Panel) {
        let t = text();
        let page = Page {
            title: t.update_lost,
            body: t.update_lost_body,
            primary: t.update_page,
            secondary: t.close,
        };
        if panel.ask(&page) == Choice::Primary {
            actions::browse(&update::page());
        }
    }
}
