//! What serving the browser needs from Windows: the registry, the password and the window that says someone is serving.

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

/// Class of the invisible window of whoever is serving. It only exists after the port is ours.
const WAITER: PCWSTR = w!("snout_web");
const NAME: &str = "Web";
/// A test version doesn't get into the list of what starts with Windows.
const RUN: &str = match option_env!("SNOUT_KEY") {
    Some(_) if cfg!(debug_assertions) => r"Software\Snout-teste-explorer\Run",
    _ => r"Software\Microsoft\Windows\CurrentVersion\Run",
};
const RUN_NAME: &str = "Snout Web";

/// Where this user's preferences are.
pub fn key() -> String {
    setup::SETTINGS.to_owned()
}

/// How the service is talked to.
pub fn pipe() -> String {
    PIPE.to_owned()
}

/// The program that starts serving.
pub fn program() -> io::Result<PathBuf> {
    std::env::current_exe()
}

/// The name of this computer on the network.
pub fn name() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}

/// What was stored, if anything.
pub fn read(key: &str) -> Option<Vec<u8>> {
    let mut raw = [0u8; 4 + Secret::SIZE];
    let mut size = raw.len() as u32;
    // SAFETY: the texts end in zero, and a value larger than the space gives an error instead of overflowing.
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

/// Stores or, with nothing, deletes.
pub fn write(key: &str, raw: Option<&[u8]>) -> io::Result<()> {
    prefs::write(key, NAME, REG_BINARY, raw)
}

/// Makes Windows start serving when the user logs in, or stop doing that.
pub fn save_start(program: Option<&Path>) -> io::Result<()> {
    let line = program.map(|program| {
        let line = format!("\"{}\" {ARGUMENT}", program.display());
        let units = wide(&line).into_iter();
        units.flat_map(u16::to_le_bytes).collect::<Vec<u8>>()
    });
    prefs::write(RUN, RUN_NAME, REG_SZ, line.as_deref())
}

pub fn listen(place: Ipv4Addr, port: u16) -> io::Result<TcpListener> {
    // Windows allows two programs on the same port if one serves only this computer and the other the whole network. Whoever was already there would lose the requests without knowing.
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    if TcpStream::connect_timeout(&here, Duration::from_millis(300)).is_ok() {
        return Err(io::Error::from_raw_os_error(WSAEADDRINUSE));
    }
    TcpListener::bind((place, port))
}

fn waiter() -> HWND {
    // SAFETY: the class name is constant. HWND_MESSAGE is where the windows nobody sees are.
    unsafe { FindWindowExW(HWND_MESSAGE, std::ptr::null_mut(), WAITER, std::ptr::null()) }
}

/// Whether there is someone serving.
pub fn is_up() -> bool {
    !waiter().is_null()
}

pub fn stop() {
    setup::close(waiter);
}

/// Opens the process that serves. What is returned says why it ended, if it ended.
pub fn launch(program: &Path) -> io::Result<impl FnMut() -> Option<io::Error>> {
    let child = Process::start(program, ARGUMENT)?;
    Ok(move || Some(io::Error::from_raw_os_error(child.result()? as i32)))
}

/// Announces that the port is ours and serves until the user leaves Windows or turns the option off.
pub fn stay(serve: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::spawn(serve);
    // SAFETY: ordinary Windows interface calls, all on this thread. The class uses the system's default procedure.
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
        // WM_CLOSE tears down the window, and without it there is no more reason to serve.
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
    // SAFETY: the destination has the stated size.
    check(unsafe { BCryptGenRandom(std::ptr::null_mut(), out.as_mut_ptr(), N as u32, how) })?;
    Ok(out)
}

/// The slow computation of the password, PBKDF2 with SHA-256.
pub fn stretch(password: &str, salt: &[u8], rounds: u32) -> io::Result<[u8; 32]> {
    let mut out = [0; 32];
    // SAFETY: each space goes with its own size.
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

/// Whether whoever asked can't see what this user sees. The service here shows the same to all accounts, except the network folders, and without a password those already don't go out.
pub fn is_stranger(_: &TcpStream) -> bool {
    false
}
