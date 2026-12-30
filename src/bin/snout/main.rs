//! A janela do Snout. Ela pergunta tudo ao serviço, e por isso roda sem administrador. Arquivo mesmo ela só abre para fazer as miniaturas da grade, com as permissões de quem está usando.

#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod actions;
#[cfg(windows)]
mod excluded;
#[cfg(windows)]
mod favorites;
#[cfg(windows)]
mod format;
#[cfg(windows)]
mod history;
#[cfg(windows)]
mod icons;
#[cfg(windows)]
mod image;
#[cfg(windows)]
mod lists;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod shell;
#[cfg(windows)]
mod thumbs;
#[cfg(windows)]
mod uninstall;
#[cfg(windows)]
mod window;

#[cfg(windows)]
use snout::hotkey;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let mut args = std::env::args().skip(1);
    let result = match args.next().as_deref() {
        Some("--uninstall") => uninstall::run(),
        Some(excluded::ARGUMENT) => {
            // Um ExitCode só vai até 255.
            std::process::exit(excluded::ask(&args.next().unwrap_or_default()) as i32)
        }
        Some(hotkey::ARGUMENT) => hotkey::wait(&args.next().unwrap_or_default()),
        _ => window::run(),
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(_) => std::process::ExitCode::FAILURE,
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("o Snout só funciona no Windows");
}
