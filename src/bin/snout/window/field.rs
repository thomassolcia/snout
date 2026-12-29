//! A dica do campo de busca vazio.
//!
//! O campo do Windows tem a dele, mas de um cinza fixo que some no tema escuro. O resto continua com ele: o teclado, o cursor, a área de transferência e os leitores de tela.

use super::client_area;
use snout::design::{THICK, dpi_of};
use snout::fold::to_utf16;
use snout::paint::{self, Ink};
use snout::theme::Palette;
use std::cell::Cell;
use std::rc::Rc;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetDC, HDC, HFONT, ReleaseDC, SelectObject};
use windows_sys::Win32::UI::Controls::EM_SETMARGINS;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const OURS: usize = 2;

pub struct Field {
    hint: Vec<u16>,
    look: Cell<Option<(HFONT, Palette)>>,
    is_covered: Cell<bool>,
}

impl Field {
    pub fn new(hint: &str) -> Self {
        Self {
            hint: to_utf16(hint.as_bytes()),
            look: Cell::default(),
            is_covered: Cell::default(),
        }
    }

    /// Passa a cuidar deste campo, até ele deixar de existir. Uma vez só por campo.
    pub fn follow(self: &Rc<Self>, edit: HWND) {
        // SAFETY: o campo é nosso. A cópia guardada nele o mantém vivo, e é solta quando o Windows avisa que o campo acabou.
        unsafe {
            let held = Rc::into_raw(self.clone());
            if SetWindowSubclass(edit, Some(procedure), OURS, held as usize) == 0 {
                drop(Rc::from_raw(held));
            }
        }
    }

    pub fn dress(&self, font: HFONT, palette: Palette) {
        self.look.set(Some((font, palette)));
    }

    /// O campo pediu as cores, e é isso que ele faz sempre que vai se desenhar. Num clique ele se desenha na hora, sem o WM_PAINT, e cobre a dica.
    pub fn covered(&self) {
        self.is_covered.set(true);
    }

    fn draw(&self, edit: HWND) {
        let Some((font, palette)) = self.look.get() else {
            return;
        };
        // SAFETY: a folha é devolvida aqui, com a letra que tinha.
        unsafe {
            if GetWindowTextLengthW(edit) > 0 {
                return;
            }
            // Sem esconder o cursor, o desenho passaria por cima dele.
            HideCaret(edit);
            let dc = GetDC(edit);
            let old = SelectObject(dc, font);
            self.draw_hint(dc, edit, &palette);
            SelectObject(dc, old);
            ReleaseDC(edit, dc);
            ShowCaret(edit);
        }
    }

    fn draw_hint(&self, dc: HDC, edit: HWND, palette: &Palette) {
        let ink = Ink {
            text: palette.muted,
            ..Default::default()
        };
        let all = client_area(edit);
        let mut area = all;
        // SAFETY: a largura do cursor vai para uma variável do tamanho que o Windows espera.
        unsafe {
            // A pessoa pode ter pedido ao Windows um cursor mais largo.
            let mut caret = 1_u32;
            SystemParametersInfoW(SPI_GETCARETWIDTH, 0, (&raw mut caret).cast(), 0);
            area.left += caret as i32 + THICK * dpi_of(edit) as i32 / 96;
        }
        // Nem sempre o campo apaga o fundo antes, e a dica escrita sobre ela mesma engrossa.
        paint::fill(dc, &all, palette.field);
        paint::text(dc, &area, &self.hint, &[], ink);
    }
}

/// Tira a folga que o Windows põe dos lados do texto. Vem depois de o campo receber a letra, porque é com ela que a folga muda.
pub fn flatten(edit: HWND) {
    let sides = EC_LEFTMARGIN | EC_RIGHTMARGIN;
    // SAFETY: o campo é nosso, e a mensagem não leva endereço.
    unsafe { SendMessageW(edit, EM_SETMARGINS, sides as usize, 0) };
}

/// A altura de uma linha, com a letra que o campo está usando.
pub fn line(edit: HWND) -> i32 {
    // SAFETY: a folha é devolvida aqui, com a letra que tinha. A do campo é de quem a deu a ele.
    unsafe {
        let dc = GetDC(edit);
        let old = SelectObject(dc, SendMessageW(edit, WM_GETFONT, 0, 0) as HFONT);
        let tall = paint::height(dc);
        SelectObject(dc, old);
        ReleaseDC(edit, dc);
        tall
    }
}

unsafe extern "system" fn procedure(
    edit: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    field: usize,
) -> LRESULT {
    // SAFETY: `field` é a cópia que `follow` guardou, e ela só é solta aqui, no último aviso que o campo recebe.
    unsafe {
        let field = field as *const Field;
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(edit, Some(procedure), OURS);
            drop(Rc::from_raw(field));
            return DefSubclassProc(edit, message, w, l);
        }
        let result = DefSubclassProc(edit, message, w, l);
        if message == WM_ERASEBKGND {
            // É só o começo de um WM_PAINT, e o nosso desenho espera por ele.
            return result;
        }
        let field = &*field;
        if field.is_covered.take() || message == WM_PAINT {
            field.draw(edit);
        }
        result
    }
}
#[cfg(test)]
pub mod tests {
    use super::*;
    use snout::pipe::wide;
    use snout::theme::DARK;
    use std::cell::RefCell;
    use std::ops::Range;
    use windows_sys::Win32::Foundation::{COLORREF, POINT};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
        ACTCTXW, ActivateActCtx, CreateActCtxW,
    };
    use windows_sys::Win32::System::SystemServices::MK_LBUTTON;
    use windows_sys::Win32::UI::Controls::{EM_POSFROMCHAR, EM_SETSEL, WM_MOUSELEAVE};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_END, VK_LEFT};
    use windows_sys::core::{PCWSTR, w};

    pub const WIDE: i32 = 300;
    const LINE: i32 = ES_AUTOHSCROLL;
    const LINES: i32 = ES_MULTILINE | ES_CENTER | ES_AUTOVSCROLL;
    /// O campo em que o painel mostra um arquivo de texto.
    const PAGE: i32 = ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL;

    thread_local! {
        /// Os avisos depois dos quais o campo do Windows deixou o azul dele na tela.
        static BLUE: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    fn blue() -> u32 {
        // SAFETY: a chamada só consulta uma cor.
        seen(unsafe { GetSysColor(COLOR_HIGHLIGHT) })
    }

    /// Fica entre o campo do Windows e o que é nosso, e olha a tela antes de qualquer conserto.
    unsafe extern "system" fn spy(
        edit: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        // SAFETY: o campo é o do teste.
        let result = unsafe { DefSubclassProc(edit, message, w, l) };
        let is_drawing = matches!(
            message,
            WM_PAINT | WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_KEYDOWN | WM_SETFOCUS | EM_SETSEL
        );
        if is_drawing && picture(edit).contains(&blue()) {
            BLUE.with_borrow_mut(|all| all.push(message));
        }
        result
    }

    /// A cor como ela sai na foto, com o vermelho na frente.
    pub fn seen(color: COLORREF) -> u32 {
        color.swap_bytes() >> 8
    }

    unsafe extern "system" fn parent(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: o endereço guardado é o do campo do teste, que vive até o campo da janela acabar.
        unsafe {
            let field = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Field).as_ref();
            match (message, field) {
                (WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC, Some(field)) => {
                    field.covered();
                    SetTextColor(w as HDC, DARK.text);
                    SetBkColor(w as HDC, DARK.field);
                    SetDCBrushColor(w as HDC, DARK.field);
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

    /// Uma janela transparente que deixa o mouse passar, com um controle do tamanho dela.
    pub fn stage(control: PCWSTR, style: u32, tall: i32) -> HWND {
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
            // Os testes rodam no mesmo processo, e só o primeiro consegue.
            RegisterClassW(&class);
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
            let window = make(more, w!("snout_dica"), WS_POPUP, WIDE, tall, none);
            SetLayeredWindowAttributes(window, 0, 0, LWA_ALPHA);
            let inside = make(
                0,
                control,
                WS_CHILD | WS_VISIBLE | style,
                WIDE,
                tall,
                window,
            );
            ShowWindow(window, SW_SHOWNOACTIVATE);
            super::super::highlight::dress(&DARK);
            inside
        }
    }

    /// O mesmo campo do programa.
    fn field(style: i32, tall: i32, hint: &str) -> HWND {
        let edit = stage(w!("EDIT"), style as u32, tall);
        // SAFETY: os textos terminam em zero, e as janelas somem com a thread do teste.
        unsafe {
            SetWindowSubclass(edit, Some(spy), 9, 0);
            let font = CreateFontW(-20, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 0, 0, w!("Segoe UI"));
            SendMessageW(edit, WM_SETFONT, font as usize, 0);
            let field = Rc::new(Field::new(hint));
            field.dress(font, DARK);
            flatten(edit);
            field.follow(edit);
            // O campo guarda a cópia dele, e só acaba junto com a janela.
            let window = GetParent(edit);
            SetWindowLongPtrW(window, GWLP_USERDATA, Rc::as_ptr(&field) as isize);
            edit
        }
    }

    /// Atende o que estiver na fila, como a janela de verdade faz entre um aviso e outro.
    pub fn pump() {
        let mut message = MSG::default();
        // SAFETY: a estrutura só é preenchida, e as janelas são desta thread.
        unsafe {
            while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
        }
    }

    /// O que está na tela, sem o cursor, que pisca.
    pub fn picture(edit: HWND) -> Vec<u32> {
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
            column.any(|pixel| *pixel != seen(DARK.field))
        };
        let first = (0..WIDE as usize).find(used)?;
        let last = (0..WIDE as usize).rev().find(used)?;
        Some((first as i32, last as i32))
    }

    #[test]
    fn campo_que_acaba_solta_o_que_era_dele() {
        let field = Rc::new(Field::new(""));
        for _ in 0..3 {
            let (none, name) = (std::ptr::null_mut(), std::ptr::null());
            // SAFETY: o campo é deste teste, e fica fora da tela.
            unsafe {
                let on = HWND_MESSAGE;
                let edit = CreateWindowExW(
                    0,
                    w!("EDIT"),
                    name,
                    0,
                    0,
                    0,
                    9,
                    9,
                    on,
                    none,
                    none,
                    name.cast(),
                );
                field.follow(edit);
                assert_eq!(Rc::strong_count(&field), 2);
                DestroyWindow(edit);
            }
            assert_eq!(Rc::strong_count(&field), 1);
        }
    }
    #[test]
    fn dica_fica_ate_a_primeira_letra_e_nao_encosta_no_cursor() {
        let edit = field(LINE, 30, "Buscar arquivos");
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

    /// Escreve no campo, põe o cursor nele e marca de `start` a `end`.
    fn choose(edit: HWND, text: &str, start: usize, end: isize) {
        // SAFETY: o texto termina em zero, e o campo é deste teste.
        unsafe {
            SetWindowTextW(edit, wide(text).as_ptr());
            SendMessageW(edit, WM_SETFOCUS, 0, 0);
            SendMessageW(edit, EM_SETSEL, start, end);
        }
        pump();
    }

    /// Onde uma letra começa. Vale também para as que a rolagem deixou de fora.
    fn place(edit: HWND, at: usize) -> POINT {
        // SAFETY: num campo comum a mensagem só leva o número da letra.
        super::super::unpacked(unsafe { SendMessageW(edit, EM_POSFROMCHAR, at, 0) })
    }

    /// As colunas com a cor do trecho marcado. Falha se sobrou alguma coisa do azul do Windows.
    fn chosen_columns(picture: &[u32]) -> Vec<i32> {
        assert!(!picture.contains(&blue()), "ainda há azul");
        let is_ours = |at: &i32| {
            let mut column = picture.iter().skip(*at as usize).step_by(WIDE as usize);
            column.any(|pixel| *pixel == seen(DARK.select))
        };
        (0..WIDE).filter(is_ours).collect()
    }

    #[test]
    fn trecho_marcado_tem_a_nossa_cor_e_as_letras_nao_andam() {
        let edit = field(LINE, 30, "");
        choose(edit, "relatório de vendas", 0, 0);
        let plain = picture(edit);
        assert!(chosen_columns(&plain).is_empty());
        choose(edit, "relatório de vendas", 3, 9);
        let marked = picture(edit);
        let columns = chosen_columns(&marked);
        let (left, right) = (place(edit, 3).x, place(edit, 9).x);
        assert_eq!(columns.first(), Some(&left));
        assert_eq!(columns.last(), Some(&right));
        // Onde havia fundo continua fundo, e onde havia letra continua letra.
        let tall = chosen_rows(&marked);
        for (at, (old, new)) in plain.iter().zip(&marked).enumerate() {
            let (x, y) = (at as i32 % WIDE, at as i32 / WIDE);
            let is_inside = (left..=right).contains(&x) && tall.contains(&y);
            let back = if is_inside { DARK.select } else { DARK.field };
            assert_eq!(*old == seen(DARK.field), *new == seen(back), "{x}, {y}");
        }
        // SAFETY: o campo é deste teste.
        unsafe { SendMessageW(edit, WM_KILLFOCUS, 0, 0) };
        pump();
        assert!(chosen_columns(&picture(edit)).is_empty());
    }

    /// As linhas da foto em que há trecho marcado.
    fn chosen_rows(picture: &[u32]) -> Range<i32> {
        let mut rows = picture.chunks(WIDE as usize);
        let is_ours = |row: &[u32]| row.contains(&seen(DARK.select));
        let first = rows.position(is_ours).unwrap() as i32;
        first..first + 1 + rows.filter(|row| is_ours(row)).count() as i32
    }

    #[test]
    fn texto_rolado_marcado_inteiro_ocupa_o_campo_todo() {
        let edit = field(LINE, 30, "");
        choose(edit, &"nome comprido ".repeat(9), 0, -1);
        assert_eq!(chosen_columns(&picture(edit)).len(), WIDE as usize);
    }

    #[test]
    fn marcado_em_duas_linhas_nao_deixa_azul() {
        let edit = field(LINES, 60, "");
        let name = "um nome bem comprido que não cabe numa linha só";
        choose(edit, name, 4, -1);
        let picture = picture(edit);
        assert!(!chosen_columns(&picture).is_empty());
        let rows = chosen_rows(&picture);
        assert!(rows.end - rows.start > 30, "{rows:?}");
    }

    /// Cobrir o azul depois não basta: durante o arraste ele chega à tela a cada passo do mouse.
    #[test]
    fn azul_nao_aparece_nem_por_um_instante() {
        let line = "uma frase comprida que ocupa o campo de ponta a ponta";
        let page = "Lista\r\n\tpão\tdois\r\nUma frase que não cabe numa linha só";
        for (name, style, tall, text) in [
            ("uma linha", LINE, 30, line),
            ("várias linhas", LINES, 90, line),
            ("painel", PAGE, 120, page),
        ] {
            let edit = field(style, tall, "");
            choose(edit, text, 0, 0);
            BLUE.take();
            let at = |x: i32| ((tall / 2) << 16 | x) as isize;
            let send = |message, w: u32, x| {
                // SAFETY: o campo é deste teste, e nenhuma destas mensagens leva endereço.
                unsafe { SendMessageW(edit, message, w as usize, at(x)) };
                pump();
            };
            send(WM_LBUTTONDOWN, MK_LBUTTON, 20);
            for x in (20..280).step_by(20).chain((10..280).rev().step_by(30)) {
                send(WM_MOUSEMOVE, MK_LBUTTON, x);
            }
            send(WM_MOUSEMOVE, MK_LBUTTON, 200);
            assert_eq!(BLUE.take(), [0; 0], "{name}");
            assert!(!chosen_columns(&picture(edit)).is_empty(), "{name}");
            send(WM_LBUTTONUP, 0, 200);
        }
    }
}
