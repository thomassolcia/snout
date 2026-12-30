//! O teclado: o gerenciador de janelas manda o número da tecla e o desenho do teclado, e o xkbcommon diz que letra é.

use std::ffi::{CString, c_char, c_int, c_void};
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

pub struct Pressed {
    pub sym: u32,
    pub text: String,
    pub ctrl: bool,
    pub shift: bool,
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

    pub fn learn(&mut self, file: OwnedFd, len: u32) {
        let mut raw = vec![0; len.min(16 << 20) as usize];
        // O arquivo é dividido com outros programas, e a posição de leitura dele pode estar em qualquer lugar.
        if File::from(file).read_exact_at(&mut raw, 0).is_err() {
            return;
        }
        raw.truncate(raw.iter().position(|b| *b == 0).unwrap_or(raw.len()));
        let Ok(text) = CString::new(raw) else { return };
        // SAFETY: o texto termina em zero, e o teclado de antes só é solto depois de o novo existir.
        unsafe {
            let keymap = xkb_keymap_new_from_string(self.context, text.as_ptr(), 1, 0);
            if keymap.is_null() {
                return;
            }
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
            let is_on = |name: &std::ffi::CStr| {
                xkb_state_mod_name_is_active(self.state, name.as_ptr(), EFFECTIVE) > 0
            };
            let (ctrl, shift) = (is_on(c"Control"), is_on(c"Shift"));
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
            let is_text = !ctrl && !text.chars().any(char::is_control);
            Some(Pressed {
                sym,
                text: if is_text { text } else { String::new() },
                ctrl,
                shift,
            })
        }
    }
}
