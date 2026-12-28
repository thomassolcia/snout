//! O que abre quando alguém remove o Snout na lista de aplicativos do Windows.

use snout::hotkey;
use snout::panel::{Page, Panel};
use snout::setup;
use snout::text::text;
use std::io;

pub fn run() -> io::Result<()> {
    let text = text();
    Panel::open()?.guide(
        &Page {
            title: text.uninstall,
            body: text.uninstall_body,
            primary: text.remove,
            secondary: text.cancel,
        },
        text.removing,
        || {
            setup::close_all();
            let removed = setup::elevate(&setup::service_beside()?, "uninstall");
            if removed.is_err() {
                // Continua instalado, e a tecla continua valendo.
                hotkey::start(&setup::installed_program()?);
                return removed;
            }
            _ = setup::forget_settings();
            Ok(())
        },
        &Page {
            title: text.removed,
            body: text.removed_body,
            secondary: text.close,
            ..Page::default()
        },
    );
    Ok(())
}
