//! A janela do Snout. Ela pergunta tudo ao serviço, e por isso roda sem administrador. Arquivo mesmo ela só abre para as miniaturas da grade e para o painel de visualização, com as permissões de quem está usando.

#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod actions;
#[cfg(windows)]
mod branches;
#[cfg(windows)]
mod excluded;
#[cfg(windows)]
mod export;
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
mod network;
#[cfg(windows)]
mod pdf;
#[cfg(windows)]
mod picker;
#[cfg(windows)]
mod preview;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod shell;
#[cfg(windows)]
mod start;
#[cfg(windows)]
mod tastes;
#[cfg(windows)]
mod thumbs;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod uninstall;
#[cfg(windows)]
mod window;
#[cfg(windows)]
mod within;

#[cfg(windows)]
use snout::{hotkey, setup};

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let mut args = std::env::args().skip(1);
    let result = match args.next().as_deref() {
        Some("--uninstall") => uninstall::run(),
        Some(picker::ARGUMENT) => {
            // Um ExitCode só vai até 255, e os erros do Windows passam disso.
            std::process::exit(picker::ask(args).map_or_else(|e| setup::code(&e), |()| 0))
        }
        Some(pdf::ARGUMENT) => pdf::answer(args),
        Some(hotkey::ARGUMENT) => tray::wait(args),
        Some("--new") => window::run(start::Start::window()),
        Some("--options") => window::run(start::Start::options()),
        _ => window::run(start::Start::default()),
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
