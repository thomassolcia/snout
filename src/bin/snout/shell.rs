//! O que o Snout pede ao Explorer: o menu completo de um arquivo, renomear e excluir.
//!
//! Fazer isso pelo Explorer, e não com as funções de arquivo, traz junto a Lixeira, o Ctrl+Z, o pedido de administrador quando a pasta exige e as mensagens que todo mundo já conhece.

use snout::com::{Object, This, check};
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::UI::Shell::{
    CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX,
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    FOFX_ADDUNDORECORD, FOFX_RECYCLEONDELETE, SEE_MASK_UNICODE, SHCreateItemFromParsingName,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HMENU, MF_BYPOSITION, RemoveMenu, SW_SHOWNORMAL,
};
use windows_sys::core::{GUID, HRESULT, PCWSTR};

const SHELL_ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
const CONTEXT_MENU: GUID = GUID::from_u128(0x000214e4_0000_0000_c000_000000000046);
const CONTEXT_MENU_2: GUID = GUID::from_u128(0x000214f4_0000_0000_c000_000000000046);
const CONTEXT_MENU_3: GUID = GUID::from_u128(0xbcfce0a0_ec17_11d0_8d10_00a0c90f2719);
/// Pede ao item os objetos que o Explorer usa na tela, e não os do arquivo em si.
const FOR_SCREEN: GUID = GUID::from_u128(0x3981e225_f559_11d3_8e3a_00c04f6837d5);
const FILE_OPERATION: GUID = GUID::from_u128(0x3ad05575_8857_4850_9277_11b85bdb8e09);
const IFILE_OPERATION: GUID = GUID::from_u128(0x947aab5f_0a5c_4c13_b4d6_4bf7836fc9f8);
/// A pessoa desistiu numa das perguntas do Explorer.
const GAVE_UP: HRESULT = 0x8027_0000_u32 as HRESULT;

/// `path` termina em zero.
fn item(path: &[u16]) -> io::Result<Object> {
    debug_assert_eq!(path.last(), Some(&0));
    // SAFETY: o caminho termina em zero, e o objeto devolvido passa a ser nosso.
    unsafe {
        Object::from(|out| {
            SHCreateItemFromParsingName(path.as_ptr(), std::ptr::null_mut(), &SHELL_ITEM, out)
        })
    }
}

/// O menu que o Explorer mostraria para um arquivo, com o que os outros programas acrescentam nele.
pub struct ShellMenu {
    menu: Object,
    /// A versão do menu que cuida dos próprios submenus e desenhos, e a posição do método dela.
    drawn: Option<(Object, bool)>,
}

/// Números que os comandos do Explorer podem usar. Os nossos ficam abaixo.
pub const FIRST: u32 = 1000;
const LAST: u32 = 0x7FFF;

impl ShellMenu {
    pub fn of(path: &[u16]) -> io::Result<Self> {
        type Bind =
            unsafe extern "system" fn(This, This, *const GUID, *const GUID, *mut This) -> HRESULT;
        let item = item(path)?;
        // SAFETY: `BindToHandler` é o método 3 de IShellItem no shobjidl_core.h, e o contexto pode ser nulo.
        let menu = unsafe {
            let bind: Bind = item.method(3);
            Object::from(|out| {
                bind(
                    item.raw(),
                    std::ptr::null_mut(),
                    &FOR_SCREEN,
                    &CONTEXT_MENU,
                    out,
                )
            })?
        };
        let newest = menu.query(&CONTEXT_MENU_3).map(|m| (m, true));
        let drawn = newest.or_else(|_| menu.query(&CONTEXT_MENU_2).map(|m| (m, false)));
        Ok(Self {
            drawn: drawn.ok(),
            menu,
        })
    }

    /// Troca o que houver em `to` pelos comandos do Explorer. Com `all`, também os que ele só mostra com Shift apertado.
    pub fn replace(&self, to: HMENU, all: bool) -> io::Result<()> {
        type Query = unsafe extern "system" fn(This, HMENU, u32, u32, u32, u32) -> HRESULT;
        let how = CMF_NORMAL | if all { CMF_EXTENDEDVERBS } else { 0 };
        // SAFETY: `QueryContextMenu` é o método 3 de IContextMenu no shobjidl_core.h.
        unsafe {
            let query: Query = self.menu.method(3);
            // Antes de pedir os comandos: o Explorer põe uns no começo e outros no fim, e depois não dá mais para saber o que era nosso.
            while RemoveMenu(to, 0, MF_BYPOSITION) != 0 {}
            check(query(self.menu.raw(), to, 0, FIRST, LAST, how))
        }
    }

    /// Repassa as mensagens de que os submenus e ícones do Explorer dependem.
    pub fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        type Old = unsafe extern "system" fn(This, u32, WPARAM, LPARAM) -> HRESULT;
        type New = unsafe extern "system" fn(This, u32, WPARAM, LPARAM, *mut LRESULT) -> HRESULT;
        let (menu, is_newest) = self.drawn.as_ref()?;
        let mut result = 0;
        // SAFETY: `HandleMenuMsg` é o método 6 de IContextMenu2 e `HandleMenuMsg2` o 7 de IContextMenu3. Os parâmetros são os que o Windows acabou de mandar.
        let ok = unsafe {
            if *is_newest {
                let handle: New = menu.method(7);
                handle(menu.raw(), message, w, l, &mut result)
            } else {
                let handle: Old = menu.method(6);
                handle(menu.raw(), message, w, l)
            }
        };
        (ok == 0).then_some(result)
    }

    pub fn invoke(&self, id: u32, window: HWND, at: POINT) -> io::Result<()> {
        type Invoke = unsafe extern "system" fn(This, *const CMINVOKECOMMANDINFO) -> HRESULT;
        // O comando vai pelo número: um endereço tão baixo não existe, e é assim que o Explorer sabe que não é um nome.
        let verb = (id - FIRST) as usize;
        let info = CMINVOKECOMMANDINFOEX {
            cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
            fMask: SEE_MASK_UNICODE | CMIC_MASK_PTINVOKE,
            hwnd: window,
            lpVerb: verb as *const u8,
            lpVerbW: verb as PCWSTR,
            nShow: SW_SHOWNORMAL,
            ptInvoke: at,
            ..Default::default()
        };
        // SAFETY: `InvokeCommand` é o método 4 de IContextMenu, e o tamanho informado diz que a estrutura é a estendida.
        let result = unsafe {
            let invoke: Invoke = self.menu.method(4);
            invoke(self.menu.raw(), (&raw const info).cast())
        };
        finish(result)
    }
}

/// Desistir no meio não é erro.
fn finish(result: HRESULT) -> io::Result<()> {
    const CANCELLED: HRESULT = 0x8007_04C7_u32 as HRESULT;
    if result == GAVE_UP || result == CANCELLED {
        Ok(())
    } else {
        check(result)
    }
}

/// Uma operação de arquivo do Explorer. `plan` recebe o objeto e diz o que fazer nele.
fn operate(window: HWND, flags: u32, plan: impl FnOnce(&Object) -> HRESULT) -> io::Result<()> {
    type SetFlags = unsafe extern "system" fn(This, u32) -> HRESULT;
    type SetOwner = unsafe extern "system" fn(This, HWND) -> HRESULT;
    type Perform = unsafe extern "system" fn(This) -> HRESULT;
    let operation = Object::create(&FILE_OPERATION, &IFILE_OPERATION)?;
    // SAFETY: as posições são as de IFileOperation no shobjidl_core.h: SetOperationFlags 5, SetOwnerWindow 9 e PerformOperations 21.
    unsafe {
        let set_flags: SetFlags = operation.method(5);
        check(set_flags(operation.raw(), flags))?;
        let set_owner: SetOwner = operation.method(9);
        check(set_owner(operation.raw(), window))?;
        check(plan(&operation))?;
        let perform: Perform = operation.method(21);
        finish(perform(operation.raw()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bin {
    Recycle,
    /// Apaga de vez, perguntando antes.
    Forever,
    /// Apaga de vez e em silêncio. Só os testes usam, em arquivos deles.
    #[cfg_attr(not(test), expect(dead_code))]
    Quiet,
}

pub fn delete(window: HWND, path: &[u16], bin: Bin) -> io::Result<()> {
    type Delete = unsafe extern "system" fn(This, This, This) -> HRESULT;
    let flags = match bin {
        // O aviso aparece quando o arquivo não cabe na Lixeira, ou o disco não tem uma, e ele sumiria de vez.
        Bin::Recycle => {
            FOF_ALLOWUNDO | FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE | FOFX_ADDUNDORECORD
        }
        Bin::Forever => 0,
        Bin::Quiet => FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI,
    };
    let item = item(path)?;
    // SAFETY: `DeleteItem` é o método 18 de IFileOperation, e o acompanhamento pode ser nulo.
    operate(window, flags, |operation| unsafe {
        let delete: Delete = operation.method(18);
        delete(operation.raw(), item.raw(), std::ptr::null_mut())
    })
}

/// `name` é só o nome novo, sem a pasta, e termina em zero como `path`.
pub fn rename(window: HWND, path: &[u16], name: &[u16]) -> io::Result<()> {
    type Rename = unsafe extern "system" fn(This, This, PCWSTR, This) -> HRESULT;
    debug_assert_eq!(name.last(), Some(&0));
    let item = item(path)?;
    let flags = FOF_ALLOWUNDO | FOFX_ADDUNDORECORD;
    // SAFETY: `RenameItem` é o método 12 de IFileOperation, e o nome termina em zero.
    operate(window, flags, |operation| unsafe {
        let rename: Rename = operation.method(12);
        rename(
            operation.raw(),
            item.raw(),
            name.as_ptr(),
            std::ptr::null_mut(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::pipe::wide;
    use std::path::{Path, PathBuf};
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuStringW, MF_SEPARATOR,
    };

    fn scratch(name: &str) -> PathBuf {
        // SAFETY: cada teste roda numa thread própria, que termina com ele.
        unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        let folder = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
        // Pode haver resto de uma rodada que falhou com o mesmo número de processo.
        _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn units(path: &Path) -> Vec<u16> {
        wide(path.to_str().unwrap())
    }

    #[test]
    fn renomeia_e_apaga_pelo_explorer() {
        let folder = scratch("renomeia");
        let (old, new) = (folder.join("antes.txt"), folder.join("depois ção.txt"));
        std::fs::write(&old, b"conteudo").unwrap();
        let none = std::ptr::null_mut();
        rename(none, &units(&old), &wide("depois ção.txt")).unwrap();
        assert!(!old.exists());
        assert_eq!(std::fs::read(&new).unwrap(), b"conteudo");
        delete(none, &units(&new), Bin::Quiet).unwrap();
        assert!(!new.exists());
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn arquivo_que_sumiu_da_erro_e_nao_trava() {
        let folder = scratch("sumiu");
        let path = units(&folder.join("não existe.txt"));
        let none = std::ptr::null_mut();
        assert!(rename(none, &path, &wide("x.txt")).is_err());
        assert!(delete(none, &path, Bin::Quiet).is_err());
        assert!(ShellMenu::of(&path).is_err());
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn menu_do_explorer_ocupa_o_lugar_guardado_e_vai_ate_propriedades() {
        let folder = scratch("menu");
        // SAFETY: o menu é criado, usado e destruído aqui, e o buffer tem o tamanho informado.
        let titles: Vec<String> = unsafe {
            let menu = CreatePopupMenu();
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            let shell = ShellMenu::of(&units(&folder)).unwrap();
            shell.replace(menu, false).unwrap();
            let title = |at| {
                let mut out = [0; 200];
                let len = GetMenuStringW(menu, at, out.as_mut_ptr(), 200, MF_BYPOSITION);
                String::from_utf16_lossy(&out[..len as usize])
            };
            let titles = (0..GetMenuItemCount(menu) as u32).map(title).collect();
            DestroyMenu(menu);
            titles
        };
        assert!(titles.len() >= 3, "{titles:?}");
        for edge in [titles.first(), titles.last()] {
            assert!(edge.is_some_and(|t| !t.is_empty()), "{titles:?}");
        }
        let last = titles.last().unwrap().replace('&', "");
        assert!(last.starts_with("Prop"), "{last}");
        std::fs::remove_dir(&folder).unwrap();
    }
}
