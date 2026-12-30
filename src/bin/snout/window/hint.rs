//! A dica do campo de busca vazio. O campo do Windows tem uma própria, mas num cinza fixo que some no tema escuro.
//!
//! Ela fica até a primeira letra, com ou sem o cursor ali, e começa um pouco depois dele.

use super::client_area;
use snout::fold::to_utf16;
use snout::paint::{self, Ink};
use snout::text::text;
use std::cell::Cell;
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetDC, HFONT, ReleaseDC, SelectObject};
use windows_sys::Win32::UI::Controls::EM_SETMARGINS;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EC_LEFTMARGIN, EC_RIGHTMARGIN, GetWindowTextLengthW, HideCaret, SPI_GETCARETWIDTH,
    SendMessageW, ShowCaret, SystemParametersInfoW, WM_ERASEBKGND, WM_PAINT,
};

pub struct Hint {
    units: Vec<u16>,
    look: Cell<(HFONT, COLORREF, COLORREF)>,
    is_covered: Cell<bool>,
}

impl Hint {
    pub fn new() -> Self {
        Self {
            units: to_utf16(text().hint.as_bytes()),
            look: Cell::new((std::ptr::null_mut(), 0, 0)),
            is_covered: Cell::new(false),
        }
    }

    /// Passa a escrever a dica neste campo.
    pub fn follow(&'static self, edit: HWND) {
        // SAFETY: o campo é nosso, e a dica nunca é liberada.
        unsafe { SetWindowSubclass(edit, Some(procedure), 1, self as *const _ as usize) };
    }

    /// Vem depois de o campo receber a letra, porque é com ela que o Windows muda a folga de dentro dele.
    pub fn dress(&self, edit: HWND, font: HFONT, color: COLORREF, back: COLORREF) {
        self.look.set((font, color, back));
        let sides = EC_LEFTMARGIN | EC_RIGHTMARGIN;
        // SAFETY: o campo é nosso, e a mensagem não leva endereço.
        unsafe { SendMessageW(edit, EM_SETMARGINS, sides as usize, 0) };
    }

    /// O campo pediu as cores, e é isso que ele faz sempre que vai se desenhar. Num clique ele se desenha na hora, sem o WM_PAINT, e apaga a dica.
    pub fn covered(&self) {
        self.is_covered.set(true);
    }

    fn draw(&self, edit: HWND) {
        let (font, color, back) = self.look.get();
        let ink = Ink {
            text: color,
            ..Default::default()
        };
        let mut area = client_area(edit);
        // SAFETY: a folha é devolvida aqui, com a letra que tinha, e a largura do cursor vai para uma variável do tamanho que o Windows espera.
        unsafe {
            // A pessoa pode ter pedido ao Windows um cursor mais largo.
            let mut caret = 1_u32;
            SystemParametersInfoW(SPI_GETCARETWIDTH, 0, (&raw mut caret).cast(), 0);
            area.left += caret as i32 + 2 * GetDpiForWindow(edit) as i32 / 96;
            // Sem esconder o cursor, a dica seria escrita por cima dele.
            HideCaret(edit);
            let dc = GetDC(edit);
            // Nem sempre o campo apaga o fundo antes, e a dica escrita sobre ela mesma engrossa.
            paint::fill(dc, &client_area(edit), back);
            let old = SelectObject(dc, font);
            paint::text(dc, &area, &self.units, &[], ink);
            SelectObject(dc, old);
            ReleaseDC(edit, dc);
            ShowCaret(edit);
        }
    }
}

unsafe extern "system" fn procedure(
    edit: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    hint: usize,
) -> LRESULT {
    // SAFETY: `hint` é o endereço de uma dica que nunca é liberada.
    unsafe {
        let hint = &*(hint as *const Hint);
        let result = DefSubclassProc(edit, message, w, l);
        if message == WM_ERASEBKGND {
            // É só o começo de um WM_PAINT, e a dica espera por ele.
            return result;
        }
        let is_covered = hint.is_covered.take() || message == WM_PAINT;
        if is_covered && GetWindowTextLengthW(edit) == 0 {
            hint.draw(edit);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::pipe::wide;
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
        ACTCTXW, ActivateActCtx, CreateActCtxW,
    };
    use windows_sys::Win32::UI::Controls::{EM_SETSEL, WM_MOUSELEAVE};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_END, VK_LEFT};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    use windows_sys::core::w;

    const BACK: COLORREF = 0x0020_2020;
    const WIDE: i32 = 300;

    unsafe extern "system" fn parent(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: o endereço guardado é o da dica do teste, que nunca é liberada.
        unsafe {
            let hint = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Hint).as_ref();
            match (message, hint) {
                (WM_CTLCOLOREDIT, Some(hint)) => {
                    hint.covered();
                    SetTextColor(w as HDC, 0x00FF_FFFF);
                    SetBkColor(w as HDC, BACK);
                    SetDCBrushColor(w as HDC, BACK);
                    GetStockObject(DC_BRUSH) as LRESULT
                }
                (WM_COMMAND, _) if (w >> 16) as u32 == EN_CHANGE => {
                    InvalidateRect(l as HWND, std::ptr::null(), 1);
                    0
                }
                _ => DefWindowProcW(window, message, w, l),
            }
        }
    }

    /// O mesmo campo do programa, numa janela transparente que deixa o mouse passar.
    fn field() -> HWND {
        // SAFETY: os textos terminam em zero, e as janelas somem com a thread do teste.
        unsafe {
            // O programa de testes não leva o manifesto, e sem ele viria o campo antigo do Windows, que não se redesenha com o mouse.
            let manifest = wide(concat!(env!("CARGO_MANIFEST_DIR"), r"\snout.manifest"));
            let context = ACTCTXW {
                cbSize: size_of::<ACTCTXW>() as u32,
                lpSource: manifest.as_ptr(),
                ..Default::default()
            };
            let mut cookie = 0;
            assert_ne!(ActivateActCtx(CreateActCtxW(&context), &mut cookie), 0);
            let class = WNDCLASSW {
                lpfnWndProc: Some(parent),
                lpszClassName: w!("snout_dica"),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&class), 0);
            let make = |more, class, style, wide, tall, owner| {
                let (none, name) = (std::ptr::null_mut(), std::ptr::null());
                CreateWindowExW(
                    more,
                    class,
                    name,
                    style,
                    0,
                    0,
                    wide,
                    tall,
                    owner,
                    none,
                    none,
                    name.cast(),
                )
            };
            let more = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let none = std::ptr::null_mut();
            let window = make(more, w!("snout_dica"), WS_POPUP, WIDE, 40, none);
            SetLayeredWindowAttributes(window, 0, 0, LWA_ALPHA);
            let style = WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32;
            let edit = make(0, w!("EDIT"), style, WIDE, 30, window);
            let font = CreateFontW(-20, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 0, 0, w!("Segoe UI"));
            SendMessageW(edit, WM_SETFONT, font as usize, 0);
            let hint: &'static Hint = Box::leak(Box::new(Hint::new()));
            hint.dress(edit, font, 0x0090_9090, BACK);
            hint.follow(edit);
            SetWindowLongPtrW(window, GWLP_USERDATA, hint as *const _ as isize);
            ShowWindow(window, SW_SHOWNOACTIVATE);
            edit
        }
    }

    /// Atende o que estiver na fila, como a janela de verdade faz entre um aviso e outro.
    fn pump() {
        let mut message = MSG::default();
        // SAFETY: a estrutura só é preenchida, e as janelas são desta thread.
        unsafe {
            while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
        }
    }

    /// O que está na tela, sem o cursor, que pisca.
    fn picture(edit: HWND) -> Vec<u32> {
        let area = client_area(edit);
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = area.right;
        info.bmiHeader.biHeight = -area.bottom;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut out = vec![0_u32; (area.right * area.bottom) as usize];
        // SAFETY: tudo o que é criado aqui é apagado aqui, e o vetor tem o tamanho que a estrutura descreve.
        unsafe {
            HideCaret(edit);
            let dc = GetDC(edit);
            let copy = CreateCompatibleDC(dc);
            let image = CreateCompatibleBitmap(dc, area.right, area.bottom);
            let old = SelectObject(copy, image);
            BitBlt(copy, 0, 0, area.right, area.bottom, dc, 0, 0, SRCCOPY);
            SelectObject(copy, old);
            let (rows, to) = (area.bottom as u32, out.as_mut_ptr().cast());
            GetDIBits(copy, image, 0, rows, to, &mut info, DIB_RGB_COLORS);
            DeleteObject(image);
            DeleteDC(copy);
            ReleaseDC(edit, dc);
            ShowCaret(edit);
        }
        out.iter().map(|pixel| pixel & 0x00FF_FFFF).collect()
    }

    /// A primeira e a última coluna com alguma coisa escrita.
    fn ends(picture: &[u32]) -> Option<(i32, i32)> {
        let used = |at: &usize| {
            let mut column = picture.iter().skip(*at).step_by(WIDE as usize);
            column.any(|pixel| *pixel != BACK)
        };
        let first = (0..WIDE as usize).find(used)?;
        let last = (0..WIDE as usize).rev().find(used)?;
        Some((first as i32, last as i32))
    }

    #[test]
    fn dica_fica_ate_a_primeira_letra_e_nao_encosta_no_cursor() {
        let edit = field();
        let send = |message, w: usize, l: isize| {
            // SAFETY: o campo é deste teste, e nenhuma destas mensagens leva endereço.
            unsafe { SendMessageW(edit, message, w, l) };
        };
        pump();
        let empty = picture(edit);
        let (first, _) = ends(&empty).expect("sem dica");
        send(WM_SETFOCUS, 0, 0);
        let mut caret = POINT::default();
        // SAFETY: a estrutura só é preenchida.
        unsafe { GetCaretPos(&mut caret) };
        let middle = 15 << 16 | 60;
        let mut gone = Vec::new();
        for (name, message, w, l) in [
            ("ganhar o foco", WM_SETFOCUS, 0, 0),
            ("mouse em cima", WM_MOUSEMOVE, 0, middle),
            ("mouse andando", WM_MOUSEMOVE, 0, middle + 9),
            ("mouse fora", WM_MOUSELEAVE, 0, 0),
            ("clique", WM_LBUTTONDOWN, 1, middle),
            ("soltar", WM_LBUTTONUP, 0, middle),
            ("segundo clique", WM_LBUTTONDBLCLK, 1, middle),
            ("soltar de novo", WM_LBUTTONUP, 0, middle),
            ("selecionar tudo", EM_SETSEL, 0, -1),
            ("seta", WM_KEYDOWN, VK_LEFT as usize, 0),
            ("fim", WM_KEYDOWN, VK_END as usize, 0),
            ("apagar o que não há", WM_CHAR, VK_BACK as usize, 0),
            ("perder o foco", WM_KILLFOCUS, 0, 0),
        ] {
            send(message, w, l);
            pump();
            if picture(edit) != empty {
                gone.push(name);
            }
        }
        send(WM_SETFOCUS, 0, 0);
        send(WM_CHAR, 'i' as usize, 0);
        pump();
        let (_, end) = ends(&picture(edit)).expect("a letra não apareceu");
        assert!(end < 20, "a dica continuou atrás da letra, até {end}");
        send(WM_CHAR, VK_BACK as usize, 0);
        pump();
        assert!(picture(edit) == empty, "a dica não voltou");
        assert_eq!(gone, [""; 0], "a dica sumiu ou mudou");
        // O cursor tem um ponto de largura, e precisa sobrar pelo menos outro antes da letra.
        assert!(
            first >= caret.x + 2,
            "dica em {first}, cursor em {}",
            caret.x
        );
    }
}
