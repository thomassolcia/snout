//! O que atender o navegador precisa do Windows: o registro, a senha e a janela que diz que alguém está atendendo.

use super::{ARGUMENT, Secret};
use crate::pipe::wide;
use crate::prefs;
use crate::process::Process;
use crate::protocol::PIPE;
use crate::setup;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HWND, NTSTATUS};
use windows_sys::Win32::Networking::WinSock::WSAEADDRINUSE;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_HMAC_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptDeriveKeyPBKDF2,
    BCryptGenRandom,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, REG_SZ, RRF_RT_REG_BINARY, RegGetValueW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

/// Classe da janela invisível de quem está atendendo. Ela só existe depois que a porta é nossa.
const WAITER: PCWSTR = w!("snout_web");
const NAME: &str = "Web";
/// Uma versão de teste não entra na lista do que começa com o Windows.
const RUN: &str = match option_env!("SNOUT_CHAVE") {
    Some(_) if cfg!(debug_assertions) => r"Software\Snout-teste-explorer\Run",
    _ => r"Software\Microsoft\Windows\CurrentVersion\Run",
};
const RUN_NAME: &str = "Snout Web";

/// Onde ficam as preferências desta pessoa.
pub fn key() -> String {
    setup::SETTINGS.to_owned()
}

/// Por onde se fala com o serviço.
pub fn pipe() -> String {
    PIPE.to_owned()
}

/// O programa que passa a atender.
pub fn program() -> io::Result<PathBuf> {
    std::env::current_exe()
}

/// O nome deste computador na rede.
pub fn name() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}

/// O que foi guardado, se houver.
pub fn read(key: &str) -> Option<Vec<u8>> {
    let mut raw = [0u8; 4 + Secret::SIZE];
    let mut size = raw.len() as u32;
    // SAFETY: os textos terminam em zero, e um valor maior que o espaço dá erro em vez de transbordar.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(NAME).as_ptr(),
            RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            raw.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (result == ERROR_SUCCESS).then(|| raw[..size as usize].to_vec())
}

/// Guarda ou, sem nada, apaga.
pub fn write(key: &str, raw: Option<&[u8]>) -> io::Result<()> {
    prefs::write(key, NAME, REG_BINARY, raw)
}

/// Faz o Windows começar a atender quando a pessoa entrar, ou deixar de fazer isso.
pub fn save_start(program: Option<&Path>) -> io::Result<()> {
    let line = program.map(|program| {
        let line = format!("\"{}\" {ARGUMENT}", program.display());
        let units = wide(&line).into_iter();
        units.flat_map(u16::to_le_bytes).collect::<Vec<u8>>()
    });
    prefs::write(RUN, RUN_NAME, REG_SZ, line.as_deref())
}

pub fn listen(place: Ipv4Addr, port: u16) -> io::Result<TcpListener> {
    // O Windows deixa dois programas na mesma porta se um atende só este computador e o outro a rede toda. Quem já estava lá perderia os pedidos sem saber.
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    if TcpStream::connect_timeout(&here, Duration::from_millis(300)).is_ok() {
        return Err(io::Error::from_raw_os_error(WSAEADDRINUSE));
    }
    TcpListener::bind((place, port))
}

fn waiter() -> HWND {
    // SAFETY: o nome da classe é constante. HWND_MESSAGE é onde ficam as janelas que ninguém vê.
    unsafe { FindWindowExW(HWND_MESSAGE, std::ptr::null_mut(), WAITER, std::ptr::null()) }
}

/// Se há alguém atendendo.
pub fn is_up() -> bool {
    !waiter().is_null()
}

pub fn stop() {
    setup::close(waiter);
}

/// Abre o processo que atende. O que volta diz por que ele terminou, se terminou.
pub fn launch(program: &Path) -> io::Result<impl FnMut() -> Option<io::Error>> {
    let child = Process::start(program, ARGUMENT)?;
    Ok(move || Some(io::Error::from_raw_os_error(child.result()? as i32)))
}

/// Avisa que a porta é nossa e atende até a pessoa sair do Windows ou desligar a opção.
pub fn stay(serve: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::spawn(serve);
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
        let (none, over) = (std::ptr::null_mut(), HWND_MESSAGE);
        let (title, more) = (std::ptr::null(), std::ptr::null());
        let window = CreateWindowExW(0, WAITER, title, 0, 0, 0, 0, 0, over, none, instance, more);
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        crate::memory::give_back();
        let mut message = MSG::default();
        // O WM_CLOSE desfaz a janela, e sem ela não há mais por que atender.
        while IsWindow(window) != 0 && GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

fn check(status: NTSTATUS) -> io::Result<()> {
    if status < 0 {
        return Err(io::Error::other(format!("0x{status:08X}")));
    }
    Ok(())
}

pub fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut out = [0; N];
    let how = BCRYPT_USE_SYSTEM_PREFERRED_RNG;
    // SAFETY: o destino tem o tamanho informado.
    check(unsafe { BCryptGenRandom(std::ptr::null_mut(), out.as_mut_ptr(), N as u32, how) })?;
    Ok(out)
}

/// A conta demorada da senha, o PBKDF2 com o SHA-256.
pub fn stretch(password: &str, salt: &[u8], rounds: u32) -> io::Result<[u8; 32]> {
    let mut out = [0; 32];
    // SAFETY: cada espaço vai com o próprio tamanho.
    check(unsafe {
        BCryptDeriveKeyPBKDF2(
            BCRYPT_HMAC_SHA256_ALG_HANDLE,
            password.as_ptr(),
            password.len() as u32,
            salt.as_ptr(),
            salt.len() as u32,
            rounds.into(),
            out.as_mut_ptr(),
            out.len() as u32,
            0,
        )
    })?;
    Ok(out)
}

/// Se quem pediu não pode ver o que esta pessoa vê. O serviço daqui mostra o mesmo a todas as contas, menos as pastas de rede, e sem senha elas já não saem.
pub fn is_stranger(_: &TcpStream) -> bool {
    false
}
