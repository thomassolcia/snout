//! O menu do botão direito dentro de um campo de texto.
//!
//! O campo do Windows traz o dele, com o desenho cinza de fábrica no meio das nossas cores e linhas que quase ninguém usa. As ações continuam sendo as do próprio campo, e só o menu é nosso.

use super::App;
use super::menu::{Command, Entry};
use snout::hotkey::HotKey;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable;
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::UI::Controls::{EM_CANUNDO, EM_GETSEL, EM_SETSEL, EM_UNDO};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, SetFocus, VK_A, VK_C, VK_DELETE, VK_V, VK_X, VK_Z,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Typing {
    Undo,
    Cut,
    Copy,
    Paste,
    Clear,
    All,
}

use Command::Type;
use Entry::{Item, Line};

pub const WRITING: &[Entry] = &[
    Item(Type(Typing::Undo)),
    Line,
    Item(Type(Typing::Cut)),
    Item(Type(Typing::Copy)),
    Item(Type(Typing::Paste)),
    Item(Type(Typing::Clear)),
    Line,
    Item(Type(Typing::All)),
];
/// Num campo que só mostra, como o do painel, o resto ficaria sempre apagado.
const READING: &[Entry] = &[Item(Type(Typing::Copy)), Item(Type(Typing::All))];

const OURS: usize = 3;

impl Typing {
    /// Se faz sentido neste campo agora.
    pub fn suits(self, edit: HWND) -> bool {
        let (mut start, mut end) = (0_u32, 0_u32);
        // SAFETY: os dois números vivem durante a chamada, e o resto só consulta.
        unsafe {
            let (from, to) = (&raw mut start, &raw mut end);
            SendMessageW(edit, EM_GETSEL, from as usize, to as isize);
            let len = GetWindowTextLengthW(edit) as u32;
            match self {
                // De uma senha o Windows não deixa sair cópia, e a linha acesa não faria nada.
                Self::Cut | Self::Copy if GetWindowLongW(edit, GWL_STYLE) & ES_PASSWORD != 0 => {
                    false
                }
                Self::Undo => SendMessageW(edit, EM_CANUNDO, 0, 0) != 0,
                Self::Cut | Self::Copy | Self::Clear => start < end,
                Self::Paste => IsClipboardFormatAvailable(CF_UNICODETEXT as u32) != 0,
                Self::All => len > 0 && end - start < len,
            }
        }
    }

    /// A tecla que faz o mesmo. Ela é do próprio campo, e por isso não está entre as que a pessoa troca.
    pub fn key(self) -> HotKey {
        let key = match self {
            Self::Undo => VK_Z,
            Self::Cut => VK_X,
            Self::Copy => VK_C,
            Self::Paste => VK_V,
            Self::Clear => VK_DELETE,
            Self::All => VK_A,
        };
        HotKey {
            ctrl: self != Self::Clear,
            alt: false,
            shift: false,
            key,
        }
    }

    pub fn act(self, edit: HWND) {
        let (message, l) = match self {
            Self::Undo => (EM_UNDO, 0),
            Self::Cut => (WM_CUT, 0),
            Self::Copy => (WM_COPY, 0),
            Self::Paste => (WM_PASTE, 0),
            Self::Clear => (WM_CLEAR, 0),
            Self::All => (EM_SETSEL, -1),
        };
        // SAFETY: nenhuma destas mensagens leva endereço, e o Windows recusa um campo que não exista mais.
        unsafe { SendMessageW(edit, message, 0, l) };
    }
}

fn entries(edit: HWND) -> &'static [Entry] {
    // SAFETY: a chamada só consulta.
    let style = unsafe { GetWindowLongW(edit, GWL_STYLE) };
    if style & ES_READONLY != 0 {
        READING
    } else {
        WRITING
    }
}

/// Onde o menu abre: no clique ou, quando quem o chamou foi o teclado, embaixo do cursor de texto.
fn place(edit: HWND, l: LPARAM) -> POINT {
    if l != -1 {
        return super::unpacked(l);
    }
    let mut at = POINT::default();
    // SAFETY: o ponto só é preenchido e convertido. Com o foco no campo, o cursor desta thread é o dele.
    unsafe {
        GetCaretPos(&mut at);
        let area = super::client_area(edit);
        at.x = at.x.clamp(0, area.right);
        at.y = (at.y + super::field::line(edit)).clamp(0, area.bottom);
        ClientToScreen(edit, &mut at);
    }
    at
}

impl App {
    /// Troca o menu deste campo pelo nosso, até ele deixar de existir.
    pub fn give_menu(&self, edit: HWND) {
        // SAFETY: o campo é nosso, e o `App` nunca é liberado.
        unsafe { SetWindowSubclass(edit, Some(procedure), OURS, self as *const _ as usize) };
    }

    fn typing_menu(&self, edit: HWND, l: LPARAM) {
        // SAFETY: o campo é nosso.
        unsafe {
            if GetFocus() != edit {
                SetFocus(edit);
            }
        }
        self.writing.set(edit);
        let picked = self.track(entries(edit), place(edit, l));
        self.picked(picked);
    }
}

unsafe extern "system" fn procedure(
    edit: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    app: usize,
) -> LRESULT {
    // SAFETY: `app` é o endereço de um `App` que nunca é liberado.
    unsafe {
        if message == WM_CONTEXTMENU {
            (*(app as *const App)).typing_menu(edit, l);
            return 0;
        }
        DefSubclassProc(edit, message, w, l)
    }
}

#[cfg(test)]
mod tests {
    use super::super::field::tests::stage;
    use super::*;
    use snout::pipe::wide;
    use windows_sys::core::w;

    fn text(edit: HWND) -> String {
        let mut units = [0; 64];
        // SAFETY: o buffer tem o tamanho informado.
        let len = unsafe { GetWindowTextW(edit, units.as_mut_ptr(), 64) };
        String::from_utf16_lossy(&units[..len as usize])
    }

    /// Copiar, recortar e colar ficam só na consulta, porque a área de transferência é a de quem está usando o computador.
    #[test]
    fn menu_do_campo_faz_o_que_diz_e_apaga_o_que_nao_serve() {
        let edit = stage(w!("EDIT"), ES_AUTOHSCROLL as u32, 30);
        let on = || {
            use Typing::*;
            [Undo, Cut, Copy, Clear, All].map(|this| this.suits(edit))
        };
        assert_eq!(on(), [false; 5], "campo vazio");
        // SAFETY: o texto termina em zero, e o campo é deste teste.
        unsafe { SetWindowTextW(edit, wide("praia 2026").as_ptr()) };
        assert_eq!(on(), [false, false, false, false, true], "nada marcado");
        Typing::All.act(edit);
        assert_eq!(on(), [false, true, true, true, false], "tudo marcado");
        // SAFETY: a mensagem não leva endereço.
        unsafe { SendMessageW(edit, EM_SETSEL, 0, 6) };
        assert_eq!(on(), [false, true, true, true, true], "um pedaço");
        Typing::Clear.act(edit);
        assert_eq!(text(edit), "2026");
        assert!(Typing::Undo.suits(edit));
        Typing::Undo.act(edit);
        assert_eq!(text(edit), "praia 2026");
    }

    #[test]
    fn senha_marcada_nao_se_copia() {
        let word = stage(w!("EDIT"), ES_AUTOHSCROLL as u32 | ES_PASSWORD as u32, 30);
        // SAFETY: o texto termina em zero, e o campo é deste teste.
        unsafe { SetWindowTextW(word, wide("praia").as_ptr()) };
        Typing::All.act(word);
        assert!(!Typing::Cut.suits(word) && !Typing::Copy.suits(word));
        assert!(Typing::Clear.suits(word));
    }

    #[test]
    fn campo_que_so_mostra_nao_oferece_escrever() {
        let page = stage(w!("EDIT"), (ES_MULTILINE | ES_READONLY) as u32, 90);
        assert_eq!(entries(page), READING);
        let edit = stage(w!("EDIT"), ES_AUTOHSCROLL as u32, 30);
        assert_eq!(entries(edit), WRITING);
        // O que o menu menor tem está no maior, que é de onde saem os números dos comandos.
        assert!(READING.iter().all(|entry| WRITING.contains(entry)));
    }

    /// Um campo novo que esqueça de pedir o menu volta a mostrar o cinza do Windows, e só se percebe clicando nele.
    #[test]
    fn todo_campo_de_texto_tem_o_nosso_menu() {
        let base = concat!(env!("CARGO_MANIFEST_DIR"), "/src/bin/snout");
        let inside = std::fs::read_dir(format!("{base}/window")).unwrap();
        let files = inside.map(|file| file.unwrap().path());
        let mut fields = 0;
        for file in files.chain([format!("{base}/window.rs").into()]) {
            let code = std::fs::read_to_string(&file).unwrap();
            let code = code.split("#[cfg(test)]\nmod ").next().unwrap();
            let here = code.matches("child(w!(\"EDIT\")").count();
            let given = code.matches(".give_menu(").count();
            assert!(given >= here, "{}: campo sem o nosso menu", file.display());
            fields += here;
        }
        assert!(fields >= 4, "{fields}");
    }

    /// Pelo teclado o menu abre embaixo da linha em que se escreve, e nunca fora do campo.
    #[test]
    fn menu_pelo_teclado_abre_junto_do_cursor() {
        let edit = stage(w!("EDIT"), ES_AUTOHSCROLL as u32, 30);
        let clicked = place(edit, 40 << 16 | 25);
        assert_eq!((clicked.x, clicked.y), (25, 40));
        let mut corner = POINT::default();
        // SAFETY: o texto termina em zero, o ponto só é convertido e o campo é deste teste.
        unsafe {
            SetWindowTextW(edit, wide("praia").as_ptr());
            SendMessageW(edit, WM_SETFOCUS, 0, 0);
            SendMessageW(edit, EM_SETSEL, 5, 5);
            ClientToScreen(edit, &mut corner);
        }
        let at = place(edit, -1);
        assert!(at.x > corner.x + 10, "{} {}", at.x, corner.x);
        assert!((corner.y + 10..=corner.y + 30).contains(&at.y));
    }
}
