//! Confere os programas já compilados. O ícone e a ficha são montados byte a byte no build.rs, e um erro ali não quebra a compilação: o Windows só deixa de mostrar.

#![cfg(windows)]

use snout::hotkey::{self, Flaw, HotKey};
use snout::pipe::wide;
use std::process::Command;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_F23;
use windows_sys::Win32::UI::Shell::ExtractIconExW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE, PostMessageW, WM_CLOSE,
};

const PROGRAMS: [(&str, &str); 2] = [
    (env!("CARGO_BIN_EXE_snout"), "Snout"),
    (env!("CARGO_BIN_EXE_snout-service"), "Snout search service"),
];

#[test]
fn programas_tem_icone() {
    for (path, _) in PROGRAMS {
        // SAFETY: o caminho termina em zero, e com índice -1 a chamada só conta os ícones.
        let count = unsafe {
            ExtractIconExW(
                wide(path).as_ptr(),
                -1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(count, 1, "{path}");
    }
}

/// A janela invisível deste processo, por onde ele é fechado. Quem roda os testes pode ter o seu próprio Snout esperando a tecla.
fn waiter_of(process: u32) -> Option<HWND> {
    let mut window = std::ptr::null_mut();
    loop {
        // SAFETY: a classe termina em zero, e a janela anterior nula quer dizer começar do início.
        unsafe {
            window = FindWindowExW(
                HWND_MESSAGE,
                window,
                wide("snout_key").as_ptr(),
                std::ptr::null(),
            );
            let mut owner = 0;
            GetWindowThreadProcessId(window, &mut owner);
            if window.is_null() || owner == process {
                return (!window.is_null()).then_some(window);
            }
        }
    }
}

#[test]
fn quem_espera_a_tecla_fica_com_ela_ate_ser_fechado() {
    // Ctrl+Alt+Shift+F23, que quase nenhum teclado tem.
    let key = HotKey {
        ctrl: true,
        alt: true,
        shift: true,
        key: VK_F23,
    };
    assert_eq!(key.check(), Ok(()));
    let open = |code: u32| {
        Command::new(PROGRAMS[0].0)
            .args([hotkey::ARGUMENT, &code.to_string()])
            .spawn()
            .unwrap()
    };
    let mut first = open(key.code());
    let start = Instant::now();
    let window = loop {
        if let Some(window) = waiter_of(first.id()) {
            break window;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "não ficou esperando"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(key.check(), Err(Flaw::Taken));
    // Um segundo processo com a mesma tecla, ou com uma que não serve, não fica por aí.
    assert!(!open(key.code()).wait().unwrap().success());
    assert!(!open(0).wait().unwrap().success());
    // SAFETY: a janela é do processo que este teste abriu.
    unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
    assert!(first.wait().unwrap().success());
    assert_eq!(key.check(), Ok(()));
}

#[test]
fn programas_tem_ficha_com_nome_e_versao() {
    let read = |path: &str, name: &str| {
        let path = wide(path);
        let name = wide(&format!(r"\StringFileInfo\040904B0\{name}"));
        let (mut value, mut len) = (std::ptr::null_mut(), 0);
        // SAFETY: os textos terminam em zero, o buffer tem o tamanho pedido e `value` aponta para dentro dele.
        unsafe {
            let size = GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut());
            let mut data = vec![0_u8; size as usize];
            assert_ne!(
                GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()),
                0
            );
            assert_ne!(
                VerQueryValueW(data.as_ptr().cast(), name.as_ptr(), &mut value, &mut len),
                0
            );
            let units = std::slice::from_raw_parts(value.cast::<u16>(), len as usize - 1);
            String::from_utf16(units).unwrap()
        }
    };
    for (path, title) in PROGRAMS {
        assert_eq!(read(path, "FileDescription"), title);
        assert_eq!(read(path, "ProductVersion"), env!("CARGO_PKG_VERSION"));
    }
}
