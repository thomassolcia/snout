//! Snout's window. It asks the service for everything, and so runs without administrator rights. Actual files it only opens for the grid thumbnails and the preview pane, with the permissions of whoever is using it. A separate process, with the same permissions, is what reads the content of many.

#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod actions;
mod arrange;
mod asked;
mod batch;
mod branches;
mod captures;
mod cells;
#[cfg(windows)]
mod dates;
mod drives;
mod excluded;
#[cfg(windows)]
mod explorer;
mod export;
mod extras;
mod favorites;
mod gather;
mod history;
#[cfg(windows)]
mod icons;
#[cfg(windows)]
mod image;
mod keymap;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod network;
#[cfg(windows)]
mod pdf;
#[cfg(windows)]
mod picker;
#[cfg(windows)]
mod preview;
mod reader;
#[cfg(windows)]
mod settings;
mod shelf;
#[cfg(windows)]
mod shell;
mod sift;
mod site;
#[cfg(windows)]
mod start;
mod tastes;
mod thumbs;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod uninstall;
#[cfg(windows)]
mod window;
mod within;

use snout::lists;
#[cfg(windows)]
use snout::{command, format, hotkey, process, setup, sieve, update, web};

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    process::keep_quiet();
    let mut args = std::env::args().skip(1);
    let result = match args.next().as_deref() {
        Some("--uninstall") => uninstall::run(),
        Some(picker::ARGUMENT) => {
            // An ExitCode only goes up to 255, and Windows errors go past that.
            std::process::exit(picker::ask(args).map_or_else(|e| setup::code(&e), |()| 0))
        }
        Some(pdf::ARGUMENT) => pdf::answer(args),
        Some(sieve::SIEVE) => sieve::sieve(),
        Some(sieve::HAND) => sieve::hand(),
        // Whoever opened it is waiting to know why it didn't work, and it is almost always the port.
        Some(web::ARGUMENT) => {
            std::process::exit(web::run().map_or_else(|e| setup::code(&e), |()| 0))
        }
        Some(update::ARGUMENT) => {
            std::process::exit(update::answer(args).map_or_else(|e| setup::code(&e), |()| 0))
        }
        Some(hotkey::ARGUMENT) => tray::wait(args),
        Some("--new") => window::run(start::Start::window()),
        Some("--options") => window::run(start::Start::options()),
        _ => {
            // An option it doesn't know can't keep the window from opening.
            let mut wish = command::read(&command::line()).unwrap_or_default();
            match asked::list(&mut wish) {
                Some(path) => window::show_list(&path, asked::start(wish)),
                None => window::run(asked::start(wish)),
            }
        }
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(_) => std::process::ExitCode::FAILURE,
    }
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    match linux::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("snout: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn main() {
    eprintln!("Snout only works on Windows and Linux");
}
