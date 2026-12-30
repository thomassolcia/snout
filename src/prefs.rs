//! As preferências que são um número só, cada uma com um valor próprio no registro da pessoa.
//!
//! O valor `Window`, que guarda o tamanho e as colunas da janela, tem os campos em posições fixas, e uma versão antiga recusa um que cresceu. Separadas, uma versão que não conhece uma preferência passa por ela sem ver, e a que conhece encontra tudo no lugar.

use crate::pipe::wide;
use crate::setup::{LIST_WINDOW, WINDOW};
use std::io;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HWND};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, PostMessageW, SendMessageW, WM_APP,
};

/// Uma preferência mudou, nesta janela ou em outra.
pub const RELOAD: u32 = WM_APP + 30;

/// `None` se ninguém mexeu nela, ou se o que está lá não é um número.
pub fn number(key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4);
    // SAFETY: os textos terminam em zero e o destino tem os quatro bytes informados.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (result == 0).then_some(value)
}

/// Guarda o número ou, sem nenhum, volta ao que o Snout traz de fábrica.
pub fn keep(key: &str, name: &str, value: Option<u32>) -> io::Result<()> {
    let data = value.map(u32::to_le_bytes);
    write(key, name, REG_DWORD, data.as_ref().map(|d| &d[..]))
}

/// Grava um valor no registro da pessoa ou, sem dados, apaga.
pub fn write(key: &str, name: &str, kind: u32, data: Option<&[u8]>) -> io::Result<()> {
    let (key, name) = (wide(key), wide(name));
    // SAFETY: os textos terminam em zero e os dados têm o tamanho informado.
    let result = unsafe {
        match data {
            Some(data) => RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                kind,
                data.as_ptr().cast(),
                data.len() as u32,
            ),
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()),
        }
    };
    match result {
        0 => Ok(()),
        ERROR_FILE_NOT_FOUND if data.is_none() => Ok(()),
        result => Err(io::Error::from_raw_os_error(result as i32)),
    }
}

/// Conta a todas as janelas abertas que uma preferência mudou. A desta thread já fica sabendo antes de a chamada voltar.
pub fn announce() {
    tell_all(RELOAD);
}

/// Manda um aviso sem dados a todas as janelas abertas, também às das listas guardadas, que são de outros processos.
pub fn tell_all(message: u32) {
    for class in [WINDOW, LIST_WINDOW] {
        let mut window: HWND = std::ptr::null_mut();
        loop {
            // SAFETY: a classe é constante, a janela anterior nula quer dizer começar do início, e o aviso não leva endereço.
            unsafe {
                window = FindWindowExW(std::ptr::null_mut(), window, class, std::ptr::null());
                if window.is_null() {
                    break;
                }
                if GetWindowThreadProcessId(window, std::ptr::null_mut()) == GetCurrentThreadId() {
                    SendMessageW(window, message, 0, 0);
                } else {
                    PostMessageW(window, message, 0, 0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Registry::{REG_SZ, RegDeleteTreeW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, UnregisterClassW,
        WNDCLASSEXW, WS_POPUP,
    };

    /// Um número que nenhuma versão do Snout usa, porque uma janela da pessoa também o recebe.
    const NOTHING: u32 = WM_APP + 999;
    static HEARD: AtomicU32 = AtomicU32::new(0);

    unsafe extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if message == NOTHING {
            HEARD.fetch_add(1, Relaxed);
        }
        // SAFETY: a mensagem é a que o Windows entregou.
        unsafe { DefWindowProcW(window, message, w, l) }
    }

    #[test]
    fn aviso_chega_nas_janelas_de_busca_e_nas_de_lista() {
        for class in [WINDOW, LIST_WINDOW] {
            let new = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(hear),
                lpszClassName: class,
                ..Default::default()
            };
            let none = std::ptr::null_mut();
            HEARD.store(0, Relaxed);
            // SAFETY: a classe e a janela são deste teste, que as desfaz no fim, e a janela nem chega a aparecer.
            unsafe {
                RegisterClassExW(&new);
                let window = CreateWindowExW(
                    0,
                    class,
                    std::ptr::null(),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    none,
                    none,
                    none,
                    std::ptr::null(),
                );
                tell_all(NOTHING);
                DestroyWindow(window);
                UnregisterClassW(class, none);
            }
            assert_eq!(HEARD.load(Relaxed), 1);
        }
    }

    #[test]
    fn numero_vai_e_volta_e_some_quando_volta_ao_de_fabrica() {
        let key = format!(r"Software\snout-teste-numero-{}", std::process::id());
        assert_eq!(number(&key, "Um"), None);
        // Tirar o que nunca esteve lá não é erro.
        keep(&key, "Um", None).unwrap();
        keep(&key, "Um", Some(7)).unwrap();
        keep(&key, "Dois", Some(u32::MAX)).unwrap();
        assert_eq!(number(&key, "Um"), Some(7));
        assert_eq!(number(&key, "Dois"), Some(u32::MAX));
        keep(&key, "Um", None).unwrap();
        assert_eq!(number(&key, "Um"), None);
        // Um texto no lugar do número é de outro programa, e não vale.
        write(&key, "Um", REG_SZ, Some(&[b'7', 0, 0, 0])).unwrap();
        assert_eq!(number(&key, "Um"), None);
        // SAFETY: o nome termina em zero e a chave é só deste teste.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
    }
}
