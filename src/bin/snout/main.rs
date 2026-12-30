//! A janela do Snout. Ela pergunta tudo ao serviço, e por isso roda sem administrador. Arquivo mesmo ela só abre para as miniaturas da grade e para o painel de visualização, com as permissões de quem está usando. Quem lê o conteúdo de muitos é um processo à parte, com as mesmas permissões.

#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod actions;
#[cfg(windows)]
mod asked;
#[cfg(windows)]
mod batch;
#[cfg(windows)]
mod branches;
#[cfg(windows)]
mod captures;
mod cells;
#[cfg(windows)]
mod dates;
#[cfg(windows)]
mod excluded;
#[cfg(windows)]
mod explorer;
#[cfg(windows)]
mod export;
#[cfg(windows)]
mod extras;
#[cfg_attr(
    not(windows),
    allow(
        dead_code,
        reason = "a tela que arruma os favoritos só existe no Windows"
    )
)]
mod favorites;
#[cfg_attr(
    not(windows),
    allow(
        dead_code,
        reason = "as sugestões enquanto se digita só existem no Windows"
    )
)]
mod history;
#[cfg(windows)]
mod icons;
#[cfg(windows)]
mod image;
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
#[cfg(windows)]
mod shell;
#[cfg(windows)]
mod sift;
#[cfg(windows)]
mod start;
#[cfg(windows)]
mod tastes;
mod thumbs;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod uninstall;
#[cfg(windows)]
mod window;
#[cfg(windows)]
mod within;

use snout::lists;
#[cfg(windows)]
use snout::{command, format, hotkey, process, setup, sieve, web};

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    process::keep_quiet();
    let mut args = std::env::args().skip(1);
    let result = match args.next().as_deref() {
        Some("--uninstall") => uninstall::run(),
        Some(picker::ARGUMENT) => {
            // Um ExitCode só vai até 255, e os erros do Windows passam disso.
            std::process::exit(picker::ask(args).map_or_else(|e| setup::code(&e), |()| 0))
        }
        Some(pdf::ARGUMENT) => pdf::answer(args),
        Some(sieve::SIEVE) => sieve::sieve(),
        Some(sieve::HAND) => sieve::hand(),
        // Quem o abriu espera para saber por que não deu, e quase sempre é a porta.
        Some(web::ARGUMENT) => {
            std::process::exit(web::run().map_or_else(|e| setup::code(&e), |()| 0))
        }
        Some(hotkey::ARGUMENT) => tray::wait(args),
        Some("--new") => window::run(start::Start::window()),
        Some("--options") => window::run(start::Start::options()),
        _ => {
            // Uma opção que ele não conhece não pode impedir a janela de abrir.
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
    eprintln!("o Snout só funciona no Windows e no Linux");
}
