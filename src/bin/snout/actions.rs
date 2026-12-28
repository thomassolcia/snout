//! O que dá para fazer com um item achado: abrir, mostrar na pasta e copiar.

use snout::fold::to_utf16;
use snout::protocol::Row;
use std::io;
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};
use windows_sys::Win32::UI::Shell::{
    DROPFILES, ILFree, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHOpenFolderAndSelectItems,
    SHParseDisplayName, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open,
    Reveal,
    Copy,
    CopyPath,
}

fn with_zero(raw: &[u8]) -> Vec<u16> {
    let mut out = to_utf16(raw);
    out.push(0);
    out
}

pub fn run(action: Action, row: &Row, window: HWND) -> io::Result<()> {
    let path = with_zero(&row.path());
    match action {
        Action::Open => {
            let folder = with_zero(if row.folder.is_empty() {
                &[]
            } else {
                &row.folder
            });
            in_background(move || open(&path, &folder));
            Ok(())
        }
        Action::Reveal => {
            in_background(move || reveal(&path));
            Ok(())
        }
        Action::Copy => copy(window, &path, true),
        Action::CopyPath => copy(window, &path, false),
    }
}

/// Abrir um programa pode levar segundos, e a janela não precisa esperar por isso.
fn in_background(work: impl FnOnce() + Send + 'static) {
    std::thread::spawn(|| {
        let mode = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32;
        // SAFETY: o COM é ligado e desligado na mesma thread.
        unsafe {
            let ready = CoInitializeEx(std::ptr::null(), mode) >= 0;
            work();
            if ready {
                CoUninitialize();
            }
        }
    });
}

/// Se algo der errado, quem avisa é o próprio Windows, com a mesma mensagem do Explorer.
fn open(path: &[u16], folder: &[u16]) {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpFile: path.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    if folder.len() > 1 {
        info.lpDirectory = folder.as_ptr();
    }
    // SAFETY: os textos terminam em zero e vivem durante a chamada, que espera o fim da abertura.
    unsafe { ShellExecuteExW(&mut info) };
}

fn reveal(path: &[u16]) {
    let mut item = std::ptr::null_mut();
    // SAFETY: o caminho termina em zero, e `item` só é usado se foi preenchido.
    unsafe {
        let found = SHParseDisplayName(
            path.as_ptr(),
            std::ptr::null_mut(),
            &mut item,
            0,
            std::ptr::null_mut(),
        );
        if found >= 0 {
            SHOpenFolderAndSelectItems(item, 0, std::ptr::null(), 0);
            ILFree(item);
        } else {
            // O arquivo sumiu entre a busca e o clique. Abrir o caminho faz o Windows explicar isso.
            open(path, &[]);
        }
    }
}

fn bytes_of(units: &[u16]) -> Vec<u8> {
    units.iter().flat_map(|u| u.to_le_bytes()).collect()
}

/// A lista de arquivos no formato que o Explorer cola. `path` já vem com o zero do fim.
fn drop_list(path: &[u16]) -> Vec<u8> {
    let start = size_of::<DROPFILES>();
    let mut out = vec![0; start];
    out[..4].copy_from_slice(&(start as u32).to_le_bytes());
    // O último campo diz que os nomes estão em UTF-16.
    out[start - 4..].copy_from_slice(&1u32.to_le_bytes());
    out.extend(bytes_of(path));
    out.extend([0, 0]);
    out
}

/// Põe o caminho na área de transferência e, com `file`, também o arquivo. Os dois convivem: o Explorer cola o arquivo e um editor de texto cola o caminho.
fn copy(window: HWND, path: &[u16], file: bool) -> io::Result<()> {
    // SAFETY: a área de transferência fica aberta só dentro deste bloco.
    unsafe {
        if OpenClipboard(window) == 0 {
            return Err(io::Error::last_os_error());
        }
        EmptyClipboard();
        let mut result = put(CF_UNICODETEXT as u32, &bytes_of(path));
        if file && result.is_ok() {
            result = put(CF_HDROP as u32, &drop_list(path));
        }
        CloseClipboard();
        result
    }
}

/// # Safety
/// A área de transferência precisa estar aberta por esta thread.
unsafe fn put(format: u32, bytes: &[u8]) -> io::Result<()> {
    // SAFETY: o bloco tem o tamanho do que é copiado nele. Depois de entregue, o dono é o Windows.
    unsafe {
        let block = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if block.is_null() {
            return Err(io::Error::last_os_error());
        }
        let place = GlobalLock(block).cast::<u8>();
        if !place.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), place, bytes.len());
            GlobalUnlock(block);
            if !SetClipboardData(format, block).is_null() {
                return Ok(());
            }
        }
        let error = io::Error::last_os_error();
        GlobalFree(block);
        Err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lista_de_arquivos_no_formato_do_explorer() {
        let list = drop_list(&with_zero(r"C:\ação.txt".as_bytes()));
        assert_eq!(list[..4], 20u32.to_le_bytes());
        assert_eq!(list[16..20], 1u32.to_le_bytes());
        let units: Vec<u16> = list[20..]
            .as_chunks()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        assert_eq!(String::from_utf16(&units).unwrap(), "C:\\ação.txt\0\0");
    }
}
