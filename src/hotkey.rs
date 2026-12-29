//! A combinação de teclas que abre o Snout de qualquer lugar.
//!
//! O Windows aceita uma tecla de atalho em qualquer item do menu Iniciar, e isso não custaria memória nenhuma. Só que quem atende essa tecla é o Explorer, e ele levou três segundos para abrir o programa em todas as tentativas. Então quem escolhe uma combinação fica com um processo do Snout parado esperando por ela, e quem não escolhe não fica com nada.

use crate::pipe::wide;
use crate::prefs;
use crate::process::Process;
use crate::setup;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::REG_SZ;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

/// O que faz o programa esperar a tecla em vez de abrir a janela. A combinação vem logo depois.
pub const ARGUMENT: &str = "--key";
/// Classe da janela invisível de quem está esperando. Ela só existe depois que o Windows aceitou a combinação.
const WAITER: PCWSTR = w!("snout_key");
const NAME: &str = "HotKey";
/// Os programas que o Windows abre quando esta pessoa entra.
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "Snout";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HotKey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: VIRTUAL_KEY,
}

/// Por que uma combinação não serve.
#[derive(Clone, Debug, PartialEq)]
pub enum Flaw {
    /// Não é letra, número, F1 a F24 nem espaço.
    Key,
    /// Teclas de menos: tomaria o lugar de um atalho que todo programa usa, como Ctrl+C.
    Few,
    /// Neste teclado a combinação escreve este caractere, porque o AltGr é o mesmo que Ctrl+Alt.
    Types(String),
    /// Outro programa, ou o próprio Windows, já ficou com ela.
    Taken,
}

impl HotKey {
    pub fn code(self) -> u32 {
        let marks = [self.alt, self.ctrl, self.shift];
        let marks = (0..).zip(marks).map(|(i, is_on)| (is_on as u32) << i);
        marks.sum::<u32>() << 8 | self.key as u32
    }

    /// `None` se o número não for de uma combinação que a tela de opções aceitaria.
    pub fn from_code(code: u32) -> Option<Self> {
        let has = |bit: u32| code & 1 << bit != 0;
        let this = Self {
            alt: has(8),
            ctrl: has(9),
            shift: has(10),
            key: code as u8 as VIRTUAL_KEY,
        };
        (this.code() == code && this.shape().is_ok()).then_some(this)
    }

    fn shape(self) -> Result<(), Flaw> {
        match self.key {
            VK_SPACE | VK_0..=VK_9 | VK_A..=VK_Z | VK_F1..=VK_F24 => {}
            _ => return Err(Flaw::Key),
        }
        let has_main = self.ctrl || self.alt;
        let many = [self.ctrl, self.alt, self.shift].into_iter().filter(|m| *m);
        let enough = if self.key == VK_SPACE { 1 } else { 2 };
        if has_main && many.count() >= enough {
            Ok(())
        } else {
            Err(Flaw::Few)
        }
    }

    /// Se dá para usar esta combinação agora, neste computador e com este teclado.
    pub fn check(self) -> Result<(), Flaw> {
        self.shape()?;
        if let Some(typed) = self.typed() {
            return Err(Flaw::Types(typed));
        }
        // SAFETY: sem janela, o registro é desta thread, e é desfeito em seguida.
        unsafe {
            if !self.register() {
                return Err(Flaw::Taken);
            }
            UnregisterHotKey(std::ptr::null_mut(), 1);
        }
        Ok(())
    }

    fn typed(self) -> Option<String> {
        if !(self.ctrl && self.alt) {
            return None;
        }
        let mut state = [0u8; 256];
        for (key, is_down) in [
            (VK_CONTROL, true),
            (VK_MENU, true),
            (VK_SHIFT, self.shift),
            (self.key, true),
        ] {
            state[key as usize] = if is_down { 0x80 } else { 0 };
        }
        // Não mexe no acento que alguém possa ter começado a digitar.
        const LEAVE_STATE: u32 = 1 << 2;
        let mut out = [0u16; 8];
        // SAFETY: a tabela tem as 256 teclas e o texto cabe no tamanho informado.
        let len = unsafe {
            let layout = GetKeyboardLayout(0);
            let scan = MapVirtualKeyExW(self.key as u32, MAPVK_VK_TO_VSC, layout);
            ToUnicodeEx(
                self.key as u32,
                scan,
                state.as_ptr(),
                out.as_mut_ptr(),
                out.len() as i32,
                LEAVE_STATE,
                layout,
            )
        };
        // Um número negativo é um acento esperando a letra.
        let len = (len.unsigned_abs() as usize).min(out.len());
        let typed = String::from_utf16_lossy(&out[..len]);
        (!typed.is_empty() && !typed.contains(char::is_control)).then_some(typed)
    }

    /// Pede ao Windows para avisar esta thread quando a combinação for apertada.
    fn register(self) -> bool {
        let marks = [
            (self.alt, MOD_ALT),
            (self.ctrl, MOD_CONTROL),
            (self.shift, MOD_SHIFT),
        ];
        let marks = marks.iter().filter(|m| m.0).fold(0, |all, m| all | m.1);
        // SAFETY: sem janela, o aviso vai para a fila desta thread.
        unsafe {
            RegisterHotKey(
                std::ptr::null_mut(),
                1,
                marks | MOD_NOREPEAT,
                self.key as u32,
            ) != 0
        }
    }

    /// Como a combinação aparece na tela. `space` é o nome da barra de espaço.
    pub fn name(self, space: &str) -> String {
        self.parts(space).join(" + ")
    }

    /// Como ela aparece num menu, onde o espaço é pouco.
    pub fn short(self, space: &str) -> String {
        self.parts(space).join("+")
    }

    fn parts(self, space: &str) -> Vec<String> {
        let marks = [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
        ];
        let marks = marks.iter().filter(|m| m.0).map(|m| m.1.to_owned());
        marks.chain([key_name(self.key, space)]).collect()
    }
}

/// O que está escrito na tecla.
fn key_name(key: VIRTUAL_KEY, space: &str) -> String {
    let name = match key {
        VK_SPACE => space,
        VK_RETURN => "Enter",
        VK_DELETE => "Del",
        VK_INSERT => "Ins",
        VK_BACK => "Backspace",
        VK_TAB => "Tab",
        VK_ESCAPE => "Esc",
        VK_HOME => "Home",
        VK_END => "End",
        VK_PRIOR => "Page Up",
        VK_NEXT => "Page Down",
        VK_UP => "↑",
        VK_DOWN => "↓",
        VK_LEFT => "←",
        VK_RIGHT => "→",
        VK_ADD | VK_OEM_PLUS => "+",
        VK_SUBTRACT | VK_OEM_MINUS => "-",
        VK_MULTIPLY => "*",
        VK_F1..=VK_F24 => return format!("F{}", key - VK_F1 + 1),
        VK_NUMPAD0..=VK_NUMPAD9 => return format!("Num {}", key - VK_NUMPAD0),
        VK_0..=VK_9 | VK_A..=VK_Z => return char::from(key as u8).to_string(),
        // As outras mudam de lugar conforme o teclado, e só ele sabe o que está escrito nelas.
        _ => {
            // SAFETY: a chamada só consulta. Os bits de cima dizem se é um acento, que espera a letra.
            let typed = unsafe { MapVirtualKeyW(key as u32, MAPVK_VK_TO_CHAR) } & 0xFFFF;
            let typed = char::from_u32(typed).filter(|c| !c.is_control() && !c.is_whitespace());
            return typed.map_or_else(|| format!("#{key}"), String::from);
        }
    };
    name.to_owned()
}
/// A combinação escolhida por esta pessoa.
pub fn load(key: &str) -> Option<HotKey> {
    prefs::number(key, NAME).and_then(HotKey::from_code)
}

fn save(key: &str, chosen: Option<HotKey>) -> io::Result<()> {
    prefs::keep(key, NAME, chosen.map(HotKey::code))
}

/// Faz o Windows começar a esperar a combinação quando a pessoa entrar, ou deixar de fazer isso.
fn save_start(key: &str, program: &Path, chosen: Option<HotKey>) -> io::Result<()> {
    let line = chosen.map(|chosen| {
        let line = format!("\"{}\" {ARGUMENT} {}", program.display(), chosen.code());
        let units = wide(&line).into_iter();
        units.flat_map(u16::to_le_bytes).collect::<Vec<u8>>()
    });
    prefs::write(key, RUN_NAME, REG_SZ, line.as_deref())
}

/// Passa a valer esta combinação, ou nenhuma. Quem chama já conferiu se ela serve.
pub fn change(chosen: Option<HotKey>) -> io::Result<()> {
    let program = std::env::current_exe()?;
    save(setup::SETTINGS, chosen)?;
    save_start(RUN, &program, chosen)?;
    stop();
    start(&program);
    Ok(())
}

/// Esquece a combinação na desinstalação.
pub(crate) fn forget() {
    _ = save_start(RUN, Path::new(""), None);
}

fn waiter() -> HWND {
    // SAFETY: o nome da classe é constante. HWND_MESSAGE é onde ficam as janelas que ninguém vê.
    unsafe { FindWindowExW(HWND_MESSAGE, std::ptr::null_mut(), WAITER, std::ptr::null()) }
}

/// Se há alguém esperando a combinação agora.
pub fn is_waiting() -> bool {
    !waiter().is_null()
}

pub fn stop() {
    setup::close(waiter);
}

/// Começa a esperar a combinação escolhida, se houver uma e ninguém estiver esperando. Devolve se há alguém esperando no fim.
pub fn start(program: &Path) -> bool {
    let Some(chosen) = load(setup::SETTINGS) else {
        return false;
    };
    if is_waiting() {
        return true;
    }
    let Ok(child) = Process::start(program, &format!("{ARGUMENT} {}", chosen.code())) else {
        return false;
    };
    let start = Instant::now();
    // Quem não consegue a combinação sai na hora.
    while !is_waiting() && start.elapsed() < Duration::from_secs(2) {
        if child.result().is_some() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    is_waiting()
}

/// O processo que espera. Fica parado aqui até a pessoa sair do Windows ou mudar a opção.
pub fn wait(code: &str) -> io::Result<()> {
    let chosen = code.parse().ok().and_then(HotKey::from_code);
    let chosen = chosen.ok_or(io::ErrorKind::InvalidInput)?;
    if !chosen.register() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: chamadas comuns da interface do Windows, todas nesta thread. A classe usa o procedimento padrão do sistema.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: instance,
            lpszClassName: WAITER,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let window = CreateWindowExW(
            0,
            WAITER,
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        // Daqui em diante quase nada disto é usado, então o Windows pode ficar com as páginas até a tecla ser apertada.
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        let mut message = MSG::default();
        // O WM_CLOSE desfaz a janela, e sem ela não há mais por que esperar.
        while IsWindow(window) != 0 && GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            if message.message == WM_HOTKEY {
                call();
            }
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

/// Traz a janela de busca, ou abre uma. O Windows deixa quem recebeu a tecla passar a vez de aparecer na frente.
fn call() {
    if setup::show_window() {
        return;
    }
    let child = std::env::current_exe().and_then(|program| Process::start(&program, ""));
    if let Ok(child) = child {
        // SAFETY: a chamada só recebe o número do processo.
        unsafe { AllowSetForegroundWindow(child.id) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW, RegGetValueW};

    fn of(marks: &str, key: VIRTUAL_KEY) -> HotKey {
        HotKey {
            ctrl: marks.contains('c'),
            alt: marks.contains('a'),
            shift: marks.contains('s'),
            key,
        }
    }

    #[test]
    fn combinacao_que_atrapalharia_outros_programas_e_recusada() {
        for (marks, key, expected) in [
            ("ca", VK_S, Ok(())),
            ("cs", VK_F2, Ok(())),
            ("as", VK_7, Ok(())),
            ("a", VK_SPACE, Ok(())),
            ("c", VK_SPACE, Ok(())),
            // Copiar, fechar a janela, uma letra maiúscula e um espaço.
            ("c", VK_C, Err(Flaw::Few)),
            ("a", VK_F4, Err(Flaw::Few)),
            ("s", VK_A, Err(Flaw::Few)),
            ("s", VK_SPACE, Err(Flaw::Few)),
            ("", VK_F9, Err(Flaw::Few)),
            ("ca", VK_DELETE, Err(Flaw::Key)),
            ("cas", VK_TAB, Err(Flaw::Key)),
            ("ca", VK_CONTROL, Err(Flaw::Key)),
        ] {
            assert_eq!(of(marks, key).shape(), expected, "{marks} {key:#x}");
        }
    }

    #[test]
    fn combinacao_vai_e_volta_do_numero() {
        for marks in ["ca", "cs", "as", "cas"] {
            for key in [VK_A, VK_Z, VK_0, VK_9, VK_F1, VK_F24, VK_SPACE] {
                let this = of(marks, key);
                assert_eq!(HotKey::from_code(this.code()), Some(this));
            }
        }
        // O que outro programa possa ter escrito no registro.
        for code in [0, u32::MAX, 0x0253, 0x0753 | 1 << 11, 0x032E] {
            assert_eq!(HotKey::from_code(code), None, "{code:#x}");
        }
    }

    #[test]
    fn nome_aparece_como_no_teclado() {
        assert_eq!(of("ca", VK_S).name("Espaço"), "Ctrl + Alt + S");
        assert_eq!(of("as", VK_F12).name("Espaço"), "Alt + Shift + F12");
        assert_eq!(of("c", VK_SPACE).name("Espaço"), "Ctrl + Espaço");
        assert_eq!(of("cas", VK_7).name("Space"), "Ctrl + Alt + Shift + 7");
        assert_eq!(of("cs", VK_C).short("Space"), "Ctrl+Shift+C");
        assert_eq!(of("s", VK_DELETE).short("Space"), "Shift+Del");
        assert_eq!(of("c", VK_OEM_PLUS).short("Space"), "Ctrl++");
        assert_eq!(of("", VK_F1).short("Space"), "F1");
        // Todas têm um nome, mesmo as que este teclado não tem.
        for key in 1..=254 {
            assert!(!of("", key).short("Space").is_empty(), "{key:#x}");
        }
    }

    #[test]
    fn escolha_e_inicio_com_o_windows_ficam_no_registro() {
        let key = format!(r"Software\snout-teste-tecla-{}", std::process::id());
        assert_eq!(load(&key), None);
        for chosen in [Some(of("ca", VK_S)), Some(of("a", VK_SPACE)), None, None] {
            save(&key, chosen).unwrap();
            assert_eq!(load(&key), chosen);
        }
        let read = || {
            let (mut units, mut size) = ([0u16; 200], 400);
            // SAFETY: os textos terminam em zero e o destino tem o tamanho informado.
            let result = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    wide(&key).as_ptr(),
                    wide(RUN_NAME).as_ptr(),
                    windows_sys::Win32::System::Registry::RRF_RT_REG_SZ,
                    std::ptr::null_mut(),
                    units.as_mut_ptr().cast(),
                    &mut size,
                )
            };
            (result == 0).then(|| String::from_utf16_lossy(&units[..size as usize / 2 - 1]))
        };
        let program = Path::new(r"C:\Program Files\Snout\snout.exe");
        save_start(&key, program, Some(of("ca", VK_S))).unwrap();
        // As aspas importam: sem elas o Windows tentaria abrir C:\Program.
        let line = r#""C:\Program Files\Snout\snout.exe" --key 851"#;
        assert_eq!(read().as_deref(), Some(line));
        save_start(&key, program, None).unwrap();
        assert_eq!(read(), None);
        // SAFETY: o nome termina em zero e a chave é só deste teste.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
    }

    #[test]
    fn combinacao_de_outro_programa_e_recusada() {
        let this = of("cas", VK_F24);
        assert_eq!(this.check(), Ok(()));
        assert!(this.register());
        // Para o Windows, outra thread já é outro dono.
        let other = std::thread::spawn(move || this.check()).join().unwrap();
        assert_eq!(other, Err(Flaw::Taken));
        // SAFETY: desfaz o registro desta thread.
        unsafe { UnregisterHotKey(std::ptr::null_mut(), 1) };
        assert_eq!(this.check(), Ok(()));
    }

    #[test]
    fn combinacao_que_escreve_um_caractere_e_reconhecida() {
        // Sem Ctrl e Alt juntos não há AltGr, em teclado nenhum.
        for key in (VK_0..=VK_9).chain(VK_A..=VK_Z) {
            assert_eq!(of("cs", key).typed(), None);
        }
        // SAFETY: a chamada só consulta o teclado desta thread.
        let layout = unsafe { GetKeyboardLayout(0) } as usize;
        if layout & 0xFFFF == 0x0416 {
            // Os dois teclados brasileiros escrevem ² e ₢ com o AltGr, e nada com o S.
            assert_eq!(of("ca", VK_2).typed().as_deref(), Some("²"));
            assert_eq!(of("ca", VK_C).typed().as_deref(), Some("₢"));
            assert_eq!(of("ca", VK_S).typed(), None);
            assert_eq!(of("ca", VK_SPACE).typed(), None);
        } else {
            eprintln!(
                "teclado {layout:#x}: os caracteres do AltGr só são conferidos no brasileiro"
            );
        }
    }
}
