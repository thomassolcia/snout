//! As teclas de cada comando, numa tabela só. É dela que saem o que a tecla faz e o que os menus mostram ao lado da linha.
//!
//! O que não é um comando de menu fica em `App::key`: as setas, o Tab, o Esc e as letras, que dependem de onde o teclado está.

use super::grid::Look;
use super::menu::Command::{self, *};
use super::tabs::Tabbing;
use super::zoom::Zoom;
use crate::actions::Action;
use snout::hotkey::HotKey;
use snout::kind::Kind;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

const NONE: u8 = 0;
const CTRL: u8 = 1;
const SHIFT: u8 = 2;
const ALT: u8 = 4;

const fn on(marks: u8, key: VIRTUAL_KEY) -> HotKey {
    HotKey {
        ctrl: marks & CTRL != 0,
        alt: marks & ALT != 0,
        shift: marks & SHIFT != 0,
        key,
    }
}

/// Um comando pode ter mais de uma, e a primeira é a que os menus mostram.
pub const FACTORY: &[(Command, HotKey)] = &[
    (Act(Action::Open), on(NONE, VK_RETURN)),
    (Act(Action::Reveal), on(CTRL, VK_RETURN)),
    (Act(Action::Cut), on(CTRL, VK_X)),
    (Act(Action::Copy), on(CTRL, VK_C)),
    (Act(Action::CopyPath), on(CTRL | SHIFT, VK_C)),
    (Act(Action::Rename), on(NONE, VK_F2)),
    (Act(Action::Delete), on(NONE, VK_DELETE)),
    (Act(Action::Erase), on(SHIFT, VK_DELETE)),
    (Act(Action::Properties), on(ALT, VK_RETURN)),
    (SelectAll, on(CTRL, VK_A)),
    (Only(None), on(CTRL, VK_1)),
    (Only(Some(Kind::Folder)), on(CTRL, VK_2)),
    (Only(Some(Kind::Document)), on(CTRL, VK_3)),
    (Only(Some(Kind::Picture)), on(CTRL, VK_4)),
    (Only(Some(Kind::Video)), on(CTRL, VK_5)),
    (Only(Some(Kind::Audio)), on(CTRL, VK_6)),
    (Only(Some(Kind::Archive)), on(CTRL, VK_7)),
    (Only(Some(Kind::Program)), on(CTRL, VK_8)),
    (Only(Some(Kind::Code)), on(CTRL, VK_9)),
    // Os números do Explorer.
    (As(Look::Details), on(CTRL | SHIFT, VK_6)),
    (As(Look::Medium), on(CTRL | SHIFT, VK_3)),
    (As(Look::Large), on(CTRL | SHIFT, VK_2)),
    (As(Look::Huge), on(CTRL | SHIFT, VK_1)),
    (Preview, on(CTRL | SHIFT, VK_P)),
    // Com o Shift, para quem tem o + em cima do =, e os do teclado numérico.
    (Text(Zoom::Larger), on(CTRL, VK_OEM_PLUS)),
    (Text(Zoom::Larger), on(CTRL | SHIFT, VK_OEM_PLUS)),
    (Text(Zoom::Larger), on(CTRL, VK_ADD)),
    (Text(Zoom::Smaller), on(CTRL, VK_OEM_MINUS)),
    (Text(Zoom::Smaller), on(CTRL, VK_SUBTRACT)),
    (Text(Zoom::Normal), on(CTRL, VK_0)),
    (Text(Zoom::Normal), on(CTRL, VK_NUMPAD0)),
    (Search, on(CTRL, VK_F)),
    (AddFavorite, on(CTRL, VK_D)),
    (Organize, on(CTRL | SHIFT, VK_D)),
    (Help, on(NONE, VK_F1)),
    (Options, on(CTRL, VK_P)),
    (Export, on(CTRL, VK_S)),
    (Exit, on(ALT, VK_F4)),
    (NewWindow, on(CTRL, VK_N)),
    (Tab(Tabbing::New), on(CTRL, VK_T)),
    (Tab(Tabbing::Close), on(CTRL, VK_W)),
    (Tab(Tabbing::Close), on(CTRL, VK_F4)),
    (Tab(Tabbing::Reopen), on(CTRL | SHIFT, VK_T)),
    (Tab(Tabbing::Next), on(CTRL, VK_TAB)),
    (Tab(Tabbing::Previous), on(CTRL | SHIFT, VK_TAB)),
];

/// Pôr e tirar dos favoritos é o mesmo gesto, e por isso a mesma tecla.
fn main_of(command: Command) -> Command {
    match command {
        RemoveFavorite => AddFavorite,
        other => other,
    }
}

/// A tecla que os menus mostram ao lado do comando.
pub fn key_of(command: Command) -> Option<HotKey> {
    let command = main_of(command);
    let mut all = FACTORY.iter();
    all.find(|row| row.0 == command).map(|row| row.1)
}

pub fn command_of(key: HotKey) -> Option<Command> {
    let mut all = FACTORY.iter();
    all.find(|row| row.1 == key).map(|row| row.0)
}

/// Se num campo de texto a tecla é do próprio texto: ali Delete apaga letras, e nunca arquivos, e Ctrl+C copia o que estiver marcado.
pub fn is_text(key: HotKey, has_marked: bool, is_empty: bool) -> bool {
    if key.alt {
        return false;
    }
    let is_ctrl = key.ctrl && !key.shift;
    match key.key {
        VK_DELETE | VK_BACK | VK_INSERT | VK_HOME | VK_END | VK_LEFT | VK_RIGHT => true,
        VK_X | VK_C if is_ctrl => has_marked,
        // Com o campo vazio não há letra para marcar.
        VK_A if is_ctrl => !is_empty,
        VK_V | VK_Z => is_ctrl,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::menu::is_listed;
    use super::*;

    #[test]
    fn cada_tecla_tem_um_comando_so_e_todos_estao_nos_menus() {
        for (at, (command, key)) in FACTORY.iter().enumerate() {
            assert!(is_listed(*command), "{command:?}");
            let same = FACTORY.iter().position(|row| row.1 == *key);
            assert_eq!(same, Some(at), "{command:?}");
            assert_eq!(command_of(*key), Some(*command));
        }
        assert_eq!(command_of(on(CTRL | ALT, VK_C)), None);
        assert_eq!(key_of(RemoveFavorite), key_of(AddFavorite));
        assert_eq!(key_of(Invert), None);
    }

    #[test]
    fn campo_de_texto_fica_com_as_teclas_dele() {
        for (key, has_marked, is_empty, expected) in [
            (on(NONE, VK_DELETE), false, false, true),
            (on(SHIFT, VK_DELETE), false, true, true),
            (on(CTRL, VK_C), true, false, true),
            (on(CTRL, VK_C), false, false, false),
            (on(CTRL | SHIFT, VK_C), true, false, false),
            (on(CTRL, VK_A), false, false, true),
            (on(CTRL, VK_A), false, true, false),
            (on(CTRL, VK_V), false, true, true),
            (on(NONE, VK_RETURN), true, false, false),
            (on(CTRL, VK_D), true, false, false),
            (on(ALT, VK_LEFT), false, false, false),
        ] {
            assert_eq!(is_text(key, has_marked, is_empty), expected, "{key:?}");
        }
    }
}
