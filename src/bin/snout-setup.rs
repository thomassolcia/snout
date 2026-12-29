//! O instalador: um arquivo só, com os programas dentro.
//!
//! A janela roda como a pessoa que a abriu. Só a cópia dos arquivos pede administrador, numa segunda execução deste mesmo programa com `--apply`. Assim o Snout que abre no fim também não é administrador.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    if std::env::args().nth(1).as_deref() == Some("--apply") {
        let result = snout::setup::install([
            include_bytes!(concat!(env!("OUT_DIR"), "/snout.exe")),
            include_bytes!(concat!(env!("OUT_DIR"), "/snout-service.exe")),
            include_bytes!(concat!(env!("OUT_DIR"), "/snout-cli.exe")),
        ]);
        std::process::exit(result.map_or_else(|e| snout::setup::code(&e), |_| 0));
    }
    if window::run().is_err() {
        std::process::exit(1);
    }
}

#[cfg(windows)]
mod window {
    use snout::hotkey;
    use snout::panel::{Choice, Page, Panel};
    use snout::setup;
    use snout::text::text;
    use std::io;
    use std::process::Command;

    pub fn run() -> io::Result<()> {
        let text = text();
        let program = setup::installed_program()?;
        let [title, plan, install, doing, done] = if program.exists() {
            [
                text.update_setup,
                text.update_plan,
                text.update,
                text.updating,
                text.updated_body,
            ]
        } else {
            [
                text.setup,
                text.plan,
                text.install,
                text.installing,
                text.ready_body,
            ]
        };
        let last = Panel::open()?.guide(
            &Page {
                title,
                body: &format!("{}\n\n{plan}", text.tagline),
                primary: install,
                secondary: text.cancel,
            },
            doing,
            || {
                setup::close_all();
                let applied = setup::elevate(&std::env::current_exe()?, "--apply");
                // Também quando não deu certo: a versão que estava aqui continua servindo.
                hotkey::start(&setup::installed_program()?);
                applied
            },
            &Page {
                title: text.ready,
                body: done,
                primary: text.launch,
                secondary: text.close,
            },
        );
        if last == Some(Choice::Primary) {
            Command::new(program).spawn()?;
        }
        Ok(())
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("o Snout só funciona no Windows");
}
