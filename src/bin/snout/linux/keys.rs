//! O teclado: o gerenciador de janelas manda o número da tecla e o desenho do teclado, e o xkbcommon diz que letra é.

use super::screen::Board;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::ptr::null_mut;

#[link(name = "xkbcommon")]
unsafe extern "C" {
    fn xkb_context_new(flags: c_int) -> *mut c_void;
    fn xkb_keymap_new_from_string(
        context: *mut c_void,
        text: *const c_char,
        format: c_int,
        flags: c_int,
    ) -> *mut c_void;
    fn xkb_keymap_new_from_names(
        context: *mut c_void,
        names: *const [*const c_char; 5],
        flags: c_int,
    ) -> *mut c_void;
    fn xkb_state_key_get_layout(state: *mut c_void, key: u32) -> u32;
    fn xkb_keymap_key_get_syms_by_level(
        keymap: *mut c_void,
        key: u32,
        layout: u32,
        level: u32,
        out: *mut *const u32,
    ) -> c_int;
    fn xkb_keymap_unref(keymap: *mut c_void);
    fn xkb_keymap_key_repeats(keymap: *mut c_void, key: u32) -> c_int;
    fn xkb_state_new(keymap: *mut c_void) -> *mut c_void;
    fn xkb_state_unref(state: *mut c_void);
    fn xkb_state_update_mask(
        state: *mut c_void,
        depressed: u32,
        latched: u32,
        locked: u32,
        depressed_layout: u32,
        latched_layout: u32,
        locked_layout: u32,
    ) -> c_int;
    fn xkb_state_key_get_one_sym(state: *mut c_void, key: u32) -> u32;
    fn xkb_state_key_get_utf8(state: *mut c_void, key: u32, out: *mut u8, len: usize) -> c_int;
    fn xkb_state_mod_name_is_active(state: *mut c_void, name: *const c_char, kind: c_int) -> c_int;
    fn xkb_keysym_to_utf32(sym: u32) -> u32;
    fn xkb_compose_table_new_from_locale(
        context: *mut c_void,
        locale: *const c_char,
        flags: c_int,
    ) -> *mut c_void;
    fn xkb_compose_state_new(table: *mut c_void, flags: c_int) -> *mut c_void;
    fn xkb_compose_state_feed(state: *mut c_void, sym: u32) -> c_int;
    fn xkb_compose_state_get_status(state: *mut c_void) -> c_int;
    fn xkb_compose_state_get_utf8(state: *mut c_void, out: *mut u8, len: usize) -> c_int;
    fn xkb_compose_state_reset(state: *mut c_void);
}

const EFFECTIVE: c_int = 1 << 3;
/// Os acentos soltos e a tecla de compor.
const DEAD: std::ops::RangeInclusive<u32> = 0xFE50..=0xFE93;
const COMPOSE: u32 = 0xFF20;

pub struct Keys {
    context: *mut c_void,
    keymap: *mut c_void,
    state: *mut c_void,
    /// A tabela dos acentos ocupa memória, e só entra quando alguém aperta o primeiro.
    accents: *mut c_void,
}

/// O sinal que uma tecla escreve, seja de que alfabeto for.
pub fn letter(sym: u32) -> Option<char> {
    // SAFETY: a chamada só faz contas com o número.
    let code = unsafe { xkb_keysym_to_utf32(sym) };
    char::from_u32(code).filter(|c| code != 0 && !c.is_control())
}

pub struct Pressed {
    pub sym: u32,
    pub text: String,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// A tecla do Windows, que no Linux se chama Super.
    pub logo: bool,
}

/// O desenho do teclado que veio num arquivo dividido com outros programas. A posição de leitura dele pode estar em qualquer lugar.
fn read(file: OwnedFd, len: u32) -> Option<CString> {
    let mut raw = vec![0; len.min(16 << 20) as usize];
    File::from(file).read_exact_at(&mut raw, 0).ok()?;
    raw.truncate(raw.iter().position(|b| *b == 0).unwrap_or(raw.len()));
    CString::new(raw).ok()
}

impl Keys {
    pub fn new() -> Self {
        Self {
            // SAFETY: a chamada só recebe opções.
            context: unsafe { xkb_context_new(0) },
            keymap: null_mut(),
            state: null_mut(),
            accents: null_mut(),
        }
    }

    pub fn learn(&mut self, board: Board) {
        // SAFETY: cada texto termina em zero e vive durante a chamada.
        let keymap = unsafe {
            match board {
                Board::File(file, len) => {
                    let Some(text) = read(file, len) else { return };
                    xkb_keymap_new_from_string(self.context, text.as_ptr(), 1, 0)
                }
                Board::Names(names) => {
                    let names = names.map(|name| CString::new(name).unwrap_or_default());
                    // Um nome vazio quer dizer o de fábrica, e nas opções, nenhuma.
                    let names = names.each_ref().map(|name| name.as_ptr());
                    xkb_keymap_new_from_names(self.context, &names, 0)
                }
            }
        };
        if keymap.is_null() {
            return;
        }
        // SAFETY: o teclado de antes só é solto depois de o novo existir.
        unsafe {
            xkb_state_unref(self.state);
            xkb_keymap_unref(self.keymap);
            (self.keymap, self.state) = (keymap, xkb_state_new(keymap));
        }
    }

    pub fn hold(&mut self, [depressed, latched, locked, group]: [u32; 4]) {
        if !self.state.is_null() {
            // SAFETY: o estado existe.
            unsafe {
                xkb_state_update_mask(self.state, depressed, latched, locked, 0, 0, group);
            }
        }
    }

    /// Se o Ctrl e o Shift estão apertados.
    pub fn held(&self) -> (bool, bool) {
        (self.is_on(c"Control"), self.is_on(c"Shift"))
    }

    fn is_on(&self, name: &CStr) -> bool {
        // SAFETY: o estado existe, e o nome acaba em zero.
        !self.state.is_null()
            && unsafe { xkb_state_mod_name_is_active(self.state, name.as_ptr(), EFFECTIVE) } > 0
    }

    pub fn repeats(&self, key: u32) -> bool {
        // SAFETY: o teclado existe.
        !self.keymap.is_null() && unsafe { xkb_keymap_key_repeats(self.keymap, key + 8) } != 0
    }

    pub fn press(&mut self, key: u32) -> Option<Pressed> {
        if self.state.is_null() {
            return None;
        }
        let mut out = [0u8; 64];
        // SAFETY: o estado existe e cada texto recebe o tamanho do espaço. O número da tecla no X é o do Linux mais 8.
        unsafe {
            let sym = xkb_state_key_get_one_sym(self.state, key + 8);
            let ((ctrl, shift), alt) = (self.held(), self.is_on(c"Mod1"));
            let logo = self.is_on(c"Mod4");
            if self.accents.is_null() && (DEAD.contains(&sym) || sym == COMPOSE) {
                let names = ["LC_ALL", "LC_CTYPE", "LANG"];
                let locale = names.iter().find_map(|n| std::env::var(n).ok());
                let locale = CString::new(locale.unwrap_or_default()).unwrap_or_default();
                let table = xkb_compose_table_new_from_locale(self.context, locale.as_ptr(), 0);
                if !table.is_null() {
                    self.accents = xkb_compose_state_new(table, 0);
                }
            }
            let mut len = -1;
            if !self.accents.is_null() {
                xkb_compose_state_feed(self.accents, sym);
                match xkb_compose_state_get_status(self.accents) {
                    // Falta a letra que vai levar o acento.
                    1 => return None,
                    2 => {
                        len = xkb_compose_state_get_utf8(self.accents, out.as_mut_ptr(), 64);
                        xkb_compose_state_reset(self.accents);
                    }
                    3 => {
                        xkb_compose_state_reset(self.accents);
                        return None;
                    }
                    _ => {}
                }
            }
            if len < 0 {
                len = xkb_state_key_get_utf8(self.state, key + 8, out.as_mut_ptr(), 64);
            }
            let raw = &out[..(len.max(0) as usize).min(63)];
            let text = String::from_utf8_lossy(raw).into_owned();
            let is_text = !ctrl && !alt && !logo && !text.chars().any(char::is_control);
            Some(Pressed {
                sym: if ctrl || alt || logo {
                    self.latin(key + 8, sym)
                } else {
                    sym
                },
                text: if is_text { text } else { String::new() },
                ctrl,
                shift,
                alt,
                logo,
            })
        }
    }

    /// A letra que vale para um atalho. Num teclado grego ou russo ela vem do outro idioma que a pessoa tem.
    fn latin(&self, key: u32, sym: u32) -> u32 {
        const LATIN: std::ops::RangeInclusive<u32> = 0x20..=0x7E;
        // Num atalho vale o número escrito na tecla, com Shift ou sem. Num teclado francês é o Shift que o escreve, e nos outros é ele que o troca por um sinal.
        if let Some(digit) = self.digit(key) {
            return digit;
        }
        // As teclas que não são letras têm números altos, iguais em todo teclado.
        if LATIN.contains(&sym) || (0xFE00..=0xFFFF).contains(&sym) {
            return sym;
        }
        for layout in 0..4 {
            let mut all = std::ptr::null();
            // SAFETY: o teclado existe, e a lista tem o tamanho que a chamada devolve.
            unsafe {
                let count = xkb_keymap_key_get_syms_by_level(self.keymap, key, layout, 0, &mut all);
                if count > 0 && LATIN.contains(&*all) {
                    return *all;
                }
            }
        }
        sym
    }

    fn digit(&self, key: u32) -> Option<u32> {
        const DIGITS: std::ops::RangeInclusive<u32> = 0x30..=0x39;
        // SAFETY: o teclado e o estado existem, e a lista tem o tamanho que a chamada devolve.
        unsafe {
            let layout = xkb_state_key_get_layout(self.state, key);
            (0..2).find_map(|level| {
                let mut all = std::ptr::null();
                let keymap = self.keymap;
                let count = xkb_keymap_key_get_syms_by_level(keymap, key, layout, level, &mut all);
                (count > 0 && DIGITS.contains(&*all)).then(|| *all)
            })
        }
    }
}
