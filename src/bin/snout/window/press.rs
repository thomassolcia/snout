//! O campo que recebe uma combinação de teclas em vez de texto, usado em Opções e nos atalhos.
//!
//! Por dentro ele é um botão, que recebe o teclado sem deixar escrever. As teclas que servem para andar pela tela continuam servindo.

use super::form::{Form, Letter};
use super::is_down;
use snout::design::MARGIN;
use snout::hotkey::HotKey;
use snout::paint;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT};
use windows_sys::Win32::UI::Controls::{CDRF_DODEFAULT, CDRF_SKIPDEFAULT, NMCUSTOMDRAW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// O que a pessoa fez com o campo em foco.
#[derive(Debug, PartialEq)]
pub enum Press {
    /// Não é com o campo.
    Pass,
    /// Só a repetição de uma tecla que continua apertada.
    Again,
    /// Soltou alguma, e o que vale é o que está guardado. Soltar o Alt sozinho abriria o menu da janela, e aí a mensagem para aqui.
    Released {
        is_ours: bool,
    },
    /// Backspace ou Del, sem mais nada.
    Clear,
    /// As de apoio que estão apertadas, enquanto falta a principal.
    Held(String),
    Key(HotKey),
}

pub fn read(message: u32, key: VIRTUAL_KEY, l: LPARAM) -> Press {
    let marks = [is_down(VK_CONTROL), is_down(VK_MENU), is_down(VK_SHIFT)];
    understand(message, key, l >> 30 & 1 == 1, marks)
}

fn understand(message: u32, key: VIRTUAL_KEY, is_again: bool, marks: [bool; 3]) -> Press {
    let [ctrl, alt, shift] = marks;
    match message {
        WM_KEYDOWN | WM_SYSKEYDOWN => {}
        WM_KEYUP | WM_SYSKEYUP => {
            let is_ours = message == WM_SYSKEYUP || key == VK_MENU;
            return Press::Released { is_ours };
        }
        _ => return Press::Pass,
    }
    let is_plain = !ctrl && !alt;
    match key {
        VK_TAB | VK_ESCAPE | VK_RETURN if is_plain => Press::Pass,
        VK_F4 if alt && !ctrl && !shift => Press::Pass,
        // A tecla do Windows e as que travam o teclado são dele.
        VK_LWIN | VK_RWIN | VK_CAPITAL | VK_NUMLOCK | VK_SCROLL => Press::Pass,
        VK_BACK | VK_DELETE if is_plain && !shift => Press::Clear,
        VK_CONTROL | VK_MENU | VK_SHIFT => Press::Held(held(marks)),
        _ if is_again => Press::Again,
        _ => Press::Key(HotKey {
            ctrl,
            alt,
            shift,
            key,
        }),
    }
}

fn held(marks: [bool; 3]) -> String {
    let names = ["Ctrl + ", "Alt + ", "Shift + "];
    let marks = marks.into_iter().zip(names).filter(|m| m.0).map(|m| m.1);
    marks.chain(["…"]).collect()
}

impl Form {
    /// Desenha o campo com a cara de um de texto. `is_set` diz se há uma combinação nele.
    pub fn draw_keys(&self, draw: &NMCUSTOMDRAW, is_set: bool) -> LRESULT {
        if !paint::is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let p = self.palette.get();
        let (dc, mut area, field) = (draw.hdc, draw.rc, draw.hdr.hwndFrom);
        // SAFETY: a chamada só consulta.
        let has_focus = unsafe { GetFocus() } == field;
        self.brush()
            .field(dc, &area, has_focus, paint::is_hot(draw));
        area.left += self.scale(MARGIN);
        area.right -= self.scale(MARGIN);
        let color = if is_set { p.text } else { p.muted };
        self.write(dc, &area, &paint::label(field), Letter::Normal, color);
        CDRF_SKIPDEFAULT as LRESULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [bool; 3] = [false; 3];
    const CTRL: [bool; 3] = [true, false, false];
    const ALT: [bool; 3] = [false, true, false];
    const SHIFT: [bool; 3] = [false, false, true];

    #[test]
    fn campo_fica_com_a_combinacao_e_deixa_passar_o_que_anda_pela_tela() {
        let down = |key, marks| understand(WM_KEYDOWN, key, false, marks);
        for (key, marks) in [
            (VK_TAB, NONE),
            (VK_TAB, SHIFT),
            (VK_ESCAPE, NONE),
            (VK_RETURN, NONE),
            (VK_F4, ALT),
            (VK_LWIN, NONE),
        ] {
            assert_eq!(down(key, marks), Press::Pass, "{key}");
        }
        assert_eq!(down(VK_DELETE, NONE), Press::Clear);
        assert_eq!(down(VK_BACK, NONE), Press::Clear);
        for (key, marks) in [
            (VK_TAB, CTRL),
            (VK_RETURN, CTRL),
            (VK_DELETE, SHIFT),
            (VK_F4, CTRL),
        ] {
            let [ctrl, alt, shift] = marks;
            let expected = HotKey {
                ctrl,
                alt,
                shift,
                key,
            };
            assert_eq!(down(key, marks), Press::Key(expected));
            // Enquanto ela continua apertada o Windows a repete.
            assert_eq!(understand(WM_KEYDOWN, key, true, marks), Press::Again);
        }
    }

    #[test]
    fn soltar_o_alt_nao_chega_ao_menu_da_janela() {
        let up = |message, key| understand(message, key, true, NONE);
        let is = |is_ours| Press::Released { is_ours };
        assert_eq!(up(WM_KEYUP, VK_MENU), is(true));
        assert_eq!(up(WM_SYSKEYUP, VK_S), is(true));
        assert_eq!(up(WM_KEYUP, VK_CONTROL), is(false));
        assert_eq!(understand(WM_CHAR, VK_S, false, NONE), Press::Pass);
    }

    #[test]
    fn teclas_de_apoio_aparecem_enquanto_falta_a_principal() {
        let down = |marks| understand(WM_KEYDOWN, VK_CONTROL, false, marks);
        assert_eq!(
            down([true, true, false]),
            Press::Held("Ctrl + Alt + …".into())
        );
        assert_eq!(down(NONE), Press::Held("…".into()));
    }
}
