//! What serving the browser needs from Windows: the registry, the password and the window that says someone is serving.

use super::{ARGUMENT, Secret};
use crate::account;
use crate::pipe::wide;
use crate::prefs;
use crate::process::Process;
use crate::protocol::PIPE;
use crate::setup;
use std::ffi::c_void;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HWND, NO_ERROR, NTSTATUS};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, WSAEADDRINUSE};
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

/// The connections of this computer, each with the process that opened its end.
fn connections() -> Option<Vec<MIB_TCPROW_OWNER_PID>> {
    // Others may open between asking for the size and asking for the table.
    const SPARE: u32 = 64;
    let row = size_of::<MIB_TCPROW_OWNER_PID>();
    let mut size = 0;
    let ask = |table: *mut c_void, size: &mut u32| {
        let what = TCP_TABLE_OWNER_PID_CONNECTIONS;
        // SAFETY: the space has the size that goes with it, and with none Windows only says how much it needs.
        unsafe { GetExtendedTcpTable(table, size, 0, AF_INET.into(), what, 0) }
    };
    ask(std::ptr::null_mut(), &mut size);
    size += SPARE * row as u32;
    // The table starts with the count, and everything in it is made of numbers of this size.
    let mut table = vec![0u32; size as usize / 4];
    if ask(table.as_mut_ptr().cast(), &mut size) != NO_ERROR {
        return None;
    }
    let (count, rows) = table.split_first()?;
    let rows = rows.chunks_exact(row / 4).take(*count as usize);
    // SAFETY: each piece has the size of a row, which accepts any numbers.
    let read = |raw: &[u32]| unsafe { raw.as_ptr().cast::<MIB_TCPROW_OWNER_PID>().read() };
    Some(rows.map(read).collect())
}

/// The process that has the `from` end of a connection to `to`.
fn holder(rows: &[MIB_TCPROW_OWNER_PID], from: SocketAddrV4, to: SocketAddrV4) -> Option<u32> {
    // Address and port come in the order they go over the network.
    let end = |address: u32, port: u32| {
        SocketAddrV4::new(address.to_ne_bytes().into(), u16::from_be(port as u16))
    };
    let is_it = |row: &&MIB_TCPROW_OWNER_PID| {
        let ends = [
            (row.dwLocalAddr, row.dwLocalPort),
            (row.dwRemoteAddr, row.dwRemotePort),
        ];
        ends.map(|(address, port)| end(address, port)) == [from, to]
    };
    rows.iter().find(is_it).map(|row| row.dwOwningPid)
}

/// Whether whoever asked is another account on this computer, or if it could not be found out.
///
/// The service shows each account only what it can open, and the one asking it here is this user. Answering someone else would show them this user's closed folders. Not even the administrator gets through: a program of theirs may just be passing on someone else's request.
pub fn is_stranger(stream: &TcpStream) -> bool {
    const TRIES: usize = 3;
    let (Ok(SocketAddr::V4(from)), Ok(SocketAddr::V4(to))) =
        (stream.peer_addr(), stream.local_addr())
    else {
        return true;
    };
    let look = |_| holder(&connections()?, from, to);
    !(0..TRIES).find_map(look).is_some_and(account::is_ours)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::{FromRawSocket, OwnedSocket};
    use windows_sys::Win32::Networking::WinSock::{
        AF_INET6, IN6_ADDR, IPPROTO_IPV6, IPV6_V6ONLY, SOCK_STREAM, SOCKADDR_IN6, connect,
        setsockopt, socket,
    };

    #[test]
    fn connection_is_found_by_its_two_ends() {
        let here = Ipv4Addr::LOCALHOST;
        let row = |from: u16, to: u16, process| MIB_TCPROW_OWNER_PID {
            dwLocalAddr: u32::from_ne_bytes(here.octets()),
            dwLocalPort: from.to_be().into(),
            dwRemoteAddr: u32::from_ne_bytes(here.octets()),
            dwRemotePort: to.to_be().into(),
            dwOwningPid: process,
            ..Default::default()
        };
        let rows = [row(8321, 45764, 10), row(45764, 8321, 20)];
        let find = |from, to| {
            let end = |port| SocketAddrV4::new(here, port);
            holder(&rows, end(from), end(to))
        };
        // Our end is there too, with our number, and cannot answer for the other one.
        assert_eq!(find(45764, 8321), Some(20));
        assert_eq!(find(8321, 45764), Some(10));
        assert_eq!(find(45765, 8321), None);
    }

    /// A program that speaks both protocols asks through the new one, with the old address written inside it.
    fn connect_both(port: u16) -> OwnedSocket {
        // SAFETY: each structure goes with its size, and the socket gets a single owner.
        unsafe {
            let raw = socket(AF_INET6.into(), SOCK_STREAM, 0);
            let socket = OwnedSocket::from_raw_socket(raw as u64);
            let off = 0u32.to_ne_bytes();
            assert_eq!(
                setsockopt(raw, IPPROTO_IPV6, IPV6_V6ONLY, off.as_ptr(), 4),
                0
            );
            let mut place = SOCKADDR_IN6 {
                sin6_family: AF_INET6,
                sin6_port: port.to_be(),
                ..Default::default()
            };
            let mut address = IN6_ADDR::default();
            address.u.Byte = Ipv4Addr::LOCALHOST.to_ipv6_mapped().octets();
            place.sin6_addr = address;
            let size = size_of_val(&place) as i32;
            assert_eq!(connect(raw, (&raw const place).cast(), size), 0);
            socket
        }
    }

    #[test]
    fn own_account_is_not_a_stranger() {
        let listener = listen(Ipv4Addr::LOCALHOST, 0).unwrap();
        let port = listener.local_addr().unwrap().port();
        let _old = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        assert!(!is_stranger(&listener.accept().unwrap().0));
        let _new = connect_both(port);
        assert!(!is_stranger(&listener.accept().unwrap().0));
    }

    /// The system's own processes are always there, and are nobody's.
    #[test]
    fn process_of_another_account_is_not_ours() {
        assert!(account::is_ours(std::process::id()));
        for other in [0, 4] {
            assert!(!account::is_ours(other));
        }
    }
}
