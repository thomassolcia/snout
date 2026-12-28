//! O que dá para fazer com um item achado: abrir, mostrar na pasta, copiar, renomear, excluir.

use crate::shell::{self, Bin};
use snout::fold::to_utf16;
use snout::pipe::wide;
use snout::protocol::Row;
use std::io;
use std::sync::Mutex;
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT, DROPEFFECT_COPY, DROPEFFECT_MOVE};
use windows_sys::Win32::UI::Shell::{
    CFSTR_PREFERREDDROPEFFECT, DROPFILES, ILFree, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC,
    SHELLEXECUTEINFOW, SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, SW_SHOWNORMAL};
use windows_sys::core::{PCWSTR, w};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open,
    OpenWith,
    Reveal,
    Cut,
    Copy,
    CopyName,
    CopyPath,
    Rename,
    Delete,
    /// Excluir sem passar pela Lixeira.
    Erase,
    Properties,
}

impl Action {
    /// Se vale para o primeiro da lista quando ninguém escolheu nada. O que mexe no arquivo só vale para um item escolhido de propósito.
    pub fn may_guess(self) -> bool {
        !matches!(self, Self::Cut | Self::Rename | Self::Delete | Self::Erase)
    }
}

pub fn with_zero(raw: &[u8]) -> Vec<u16> {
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
        Action::OpenWith => {
            in_background(move || launch(&path, &[], w!("openas"), SEE_MASK_INVOKEIDLIST));
            Ok(())
        }
        // A janela de propriedades vive na thread que a pediu, então precisa ser a principal.
        Action::Properties => {
            launch(&path, &[], w!("properties"), SEE_MASK_INVOKEIDLIST);
            Ok(())
        }
        Action::Cut => copy(window, &path, Some(DROPEFFECT_MOVE)),
        Action::Copy => copy(window, &path, Some(DROPEFFECT_COPY)),
        Action::CopyPath => copy(window, &path, None),
        Action::CopyName => copy(window, &with_zero(&row.name), None),
        Action::Delete | Action::Erase => {
            let bin = if action == Action::Delete {
                Bin::Recycle
            } else {
                Bin::Forever
            };
            change(window, move |window| shell::delete(window, &path, bin));
            Ok(())
        }
        // Precisa do nome novo, que vem da edição na lista.
        Action::Rename => Err(io::ErrorKind::InvalidInput.into()),
    }
}

pub fn rename(row: &Row, name: &str, window: HWND) {
    let (path, name) = (with_zero(&row.path()), wide(name));
    change(window, move |window| shell::rename(window, &path, &name));
}

/// Mexe em um arquivo sem travar a janela. O Explorer explica os próprios erros. O som é para quando ele nem chegou a começar, como num arquivo que acabou de sumir.
fn change(window: HWND, work: impl FnOnce(HWND) -> io::Result<()> + Send + 'static) {
    let window = window as isize;
    in_background(move || {
        if work(window as HWND).is_err() {
            // SAFETY: a chamada só toca um som.
            unsafe { MessageBeep(MB_ICONWARNING) };
        }
    });
}

static WORKING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// Espera o que ainda estiver em andamento. Sem isso, fechar o Snout no meio de uma exclusão grande a deixaria pela metade.
pub fn finish() {
    let working = std::mem::take(&mut *WORKING.lock().unwrap());
    for work in working {
        _ = work.join();
    }
}

/// Abrir um programa pode levar segundos, e a janela não precisa esperar por isso.
fn in_background(work: impl FnOnce() + Send + 'static) {
    let work = std::thread::spawn(|| {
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
    let mut working = WORKING.lock().unwrap();
    working.retain(|w| !w.is_finished());
    working.push(work);
}

fn open(path: &[u16], folder: &[u16]) {
    launch(path, folder, std::ptr::null(), 0);
}

/// Se algo der errado, quem avisa é o próprio Windows, com a mesma mensagem do Explorer. `verb` nulo quer dizer abrir com o programa de sempre.
fn launch(path: &[u16], folder: &[u16], verb: PCWSTR, mask: u32) {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | mask,
        lpVerb: verb,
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

/// Põe um texto na área de transferência e, com `file`, também o arquivo de que ele é o caminho, dizendo se colar é copiar ou mover. Os dois convivem: o Explorer cola o arquivo e um editor de texto cola o caminho.
fn copy(window: HWND, text: &[u16], file: Option<u32>) -> io::Result<()> {
    // SAFETY: a área de transferência fica aberta só dentro deste bloco.
    unsafe {
        if OpenClipboard(window) == 0 {
            return Err(io::Error::last_os_error());
        }
        EmptyClipboard();
        let mut result = put(CF_UNICODETEXT as u32, &bytes_of(text));
        if let Some(effect) = file {
            let format = RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT);
            result = result
                .and_then(|()| put(CF_HDROP as u32, &drop_list(text)))
                .and_then(|()| put(format, &effect.to_le_bytes()));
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
    fn so_o_que_nao_mexe_no_arquivo_vale_sem_escolher() {
        for action in [Action::Open, Action::Reveal, Action::Copy, Action::CopyPath] {
            assert!(action.may_guess(), "{action:?}");
        }
        for action in [Action::Cut, Action::Rename, Action::Delete, Action::Erase] {
            assert!(!action.may_guess(), "{action:?}");
        }
    }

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
