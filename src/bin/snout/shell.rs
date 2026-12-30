//! O que o Snout pede ao Explorer: o menu completo de um arquivo, renomear, copiar, mover, excluir e criar atalhos.
//!
//! Fazer isso pelo Explorer, e não com as funções de arquivo, traz junto a Lixeira, o Ctrl+Z, o pedido de administrador quando a pasta exige e as mensagens que todo mundo já conhece.

use crate::actions::paths;
use snout::com::{Object, This, check};
use snout::pipe::wide;
use snout::protocol::Row;
use snout::setup::known_folder;
use std::cell::Cell;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::LazyLock;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, POINTL, WPARAM};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Ole::{
    DROPEFFECT_LINK, OleFlushClipboard, OleInitialize, OleUninitialize,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, KEY_READ, RegCloseKey, RegOpenKeyExW,
};
use windows_sys::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON, MK_SHIFT};
use windows_sys::Win32::UI::Shell::Common::{COMDLG_FILTERSPEC, ITEMIDLIST};
use windows_sys::Win32::UI::Shell::{
    BHID_DataObject, BHID_SFUIObject, CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE,
    CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX, DEFCONTEXTMENU, FOF_ALLOWUNDO, FOF_NOCONFIRMATION,
    FOF_NOERRORUI, FOF_RENAMEONCOLLISION, FOF_SILENT, FOF_WANTNUKEWARNING, FOFX_ADDUNDORECORD,
    FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FOFX_SHOWELEVATIONPROMPT, FOLDERID_Desktop,
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_NOREADONLYRETURN,
    FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, ILClone, ILFindLastID, ILFree,
    ILRemoveLastID, SEE_MASK_UNICODE, SHCreateDefaultContextMenu, SHCreateItemFromIDList,
    SHCreateItemFromParsingName, SHCreateShellItemArrayFromIDLists, SHGetDesktopFolder,
    SHMultiFileProperties, SHOpenFolderAndSelectItems, SHParseDisplayName, SHSimpleIDListFromPath,
    SIGDN_FILESYSPATH,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HMENU, MF_BYPOSITION, RemoveMenu, SW_SHOWNORMAL,
};
use windows_sys::core::{GUID, HRESULT, PCWSTR};

const SHELL_ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
const CONTEXT_MENU: GUID = GUID::from_u128(0x000214e4_0000_0000_c000_000000000046);
const CONTEXT_MENU_2: GUID = GUID::from_u128(0x000214f4_0000_0000_c000_000000000046);
const CONTEXT_MENU_3: GUID = GUID::from_u128(0xbcfce0a0_ec17_11d0_8d10_00a0c90f2719);
const DATA_OBJECT: GUID = GUID::from_u128(0x0000010e_0000_0000_c000_000000000046);
const DROP_TARGET: GUID = GUID::from_u128(0x00000122_0000_0000_c000_000000000046);
const FILE_OPERATION: GUID = GUID::from_u128(0x3ad05575_8857_4850_9277_11b85bdb8e09);
const IFILE_OPERATION: GUID = GUID::from_u128(0x947aab5f_0a5c_4c13_b4d6_4bf7836fc9f8);
/// A pessoa desistiu numa das perguntas do Explorer.
const GAVE_UP: HRESULT = 0x8027_0000_u32 as HRESULT;

/// Prepara a thread da janela para conversar com o Explorer.
pub fn start() {
    // Só o COM não basta: sem o OLE, copiar e recortar pelo menu do Explorer não fazem nada.
    // SAFETY: a chamada não recebe nada, e quem a desfaz é `stop`, na mesma thread.
    unsafe { OleInitialize(std::ptr::null()) };
}

/// O Explorer só entrega o que foi copiado pelo menu dele na hora de colar, e aí esta janela pode já ter fechado. Aqui a cópia passa a ser do Windows.
pub fn stop() {
    // SAFETY: as chamadas não recebem nada, e a primeira não faz nada se a cópia for de outro programa.
    unsafe {
        OleFlushClipboard();
        OleUninitialize();
    }
}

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

/// O que muda de uma pergunta para outra. Os textos terminam em zero, e o que faltar fica como no Windows.
#[derive(Default)]
pub struct Question {
    pub title: Option<Vec<u16>>,
    pub button: Option<Vec<u16>>,
    /// Com que nome o Windows lembra a última pasta escolhida.
    pub memory: Option<GUID>,
    /// Pergunta por um arquivo, em vez de por uma pasta.
    pub file: Option<AnyFile>,
}

pub struct AnyFile {
    /// Onde guardar um arquivo que ainda não existe, ou qual dos que existem abrir.
    pub is_new: bool,
    pub name: Vec<u16>,
    /// A extensão de quem não escrever nenhuma, sem o ponto.
    pub extension: Vec<u16>,
    /// O que cada tipo é e os nomes que ele aceita, como `*.txt`.
    pub types: Vec<[Vec<u16>; 2]>,
}

/// Pergunta por uma pasta ou por um arquivo, na janela do próprio Windows. `None` se a pessoa desistiu.
pub fn pick(owner: HWND, question: &Question) -> io::Result<Option<PathBuf>> {
    type Show = unsafe extern "system" fn(This, HWND) -> HRESULT;
    type SetOptions = unsafe extern "system" fn(This, u32) -> HRESULT;
    type SetText = unsafe extern "system" fn(This, PCWSTR) -> HRESULT;
    type SetTypes = unsafe extern "system" fn(This, u32, *const COMDLG_FILTERSPEC) -> HRESULT;
    type SetMemory = unsafe extern "system" fn(This, *const GUID) -> HRESULT;
    type GetResult = unsafe extern "system" fn(This, *mut This) -> HRESULT;
    const OPEN_DIALOG: GUID = GUID::from_u128(0xdc1c5a9c_e88a_4dde_a5a1_60f82a20aef7);
    const IFILE_OPEN_DIALOG: GUID = GUID::from_u128(0xd57c7288_d4ad_4768_be02_9d969532d960);
    const SAVE_DIALOG: GUID = GUID::from_u128(0xc0b4e2f3_ba21_4773_8dba_335ec946eb8b);
    const IFILE_SAVE_DIALOG: GUID = GUID::from_u128(0x84bccd23_5fde_4cdb_aea4_af64b83d78ab);
    const CANCELLED: HRESULT = 0x8007_04C7_u32 as HRESULT;
    // SAFETY: as posições são as de IFileDialog (Show 3, SetFileTypes 4, SetOptions 9, SetFileName 15, SetTitle 17, SetOkButtonLabel 18, GetResult 20, SetDefaultExtension 22, SetClientGuid 24) no shobjidl_core.h. Os textos dos tipos vivem até o fim da pergunta, e o item devolvido é nosso.
    unsafe {
        let is_new = question.file.as_ref().map(|file| file.is_new);
        let (dialog, how) = if is_new == Some(true) {
            let how = FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST | FOS_NOREADONLYRETURN;
            (Object::create(&SAVE_DIALOG, &IFILE_SAVE_DIALOG)?, how)
        } else {
            let how = match is_new {
                Some(_) => FOS_FILEMUSTEXIST,
                None => FOS_PICKFOLDERS,
            };
            (Object::create(&OPEN_DIALOG, &IFILE_OPEN_DIALOG)?, how)
        };
        let set_options: SetOptions = dialog.method(9);
        let how = how | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR;
        check(set_options(dialog.raw(), how))?;
        let mut texts = vec![(17, &question.title), (18, &question.button)];
        let named = question.file.as_ref().map(|file| {
            let types = file.types.iter().map(|[name, spec]| COMDLG_FILTERSPEC {
                pszName: name.as_ptr(),
                pszSpec: spec.as_ptr(),
            });
            let types: Vec<COMDLG_FILTERSPEC> = types.collect();
            let set_types: SetTypes = dialog.method(4);
            check(set_types(dialog.raw(), types.len() as u32, types.as_ptr()))?;
            io::Result::Ok([
                (15, Some(file.name.clone())),
                (22, Some(file.extension.clone())),
            ])
        });
        let named = named.transpose()?;
        texts.extend(named.iter().flatten().map(|(at, words)| (*at, words)));
        for (at, words) in texts {
            if let Some(words) = words {
                debug_assert_eq!(words.last(), Some(&0));
                let set: SetText = dialog.method(at);
                check(set(dialog.raw(), words.as_ptr()))?;
            }
        }
        if let Some(memory) = &question.memory {
            let set: SetMemory = dialog.method(24);
            check(set(dialog.raw(), memory))?;
        }
        let show: Show = dialog.method(3);
        match show(dialog.raw(), owner) {
            CANCELLED => return Ok(None),
            result => check(result)?,
        }
        let get_result: GetResult = dialog.method(20);
        let item = Object::from(|out| get_result(dialog.raw(), out))?;
        let path = path_of(item.raw())?;
        Ok(Some(OsString::from_wide(&path).into()))
    }
}

/// Onde um item está, sem o zero do fim.
///
/// # Safety
/// `item` precisa ser um IShellItem.
unsafe fn path_of(item: This) -> io::Result<Vec<u16>> {
    type GetName = unsafe extern "system" fn(This, i32, *mut *mut u16) -> HRESULT;
    let mut raw = std::ptr::null_mut();
    // SAFETY: `GetDisplayName` é o método 5 de IShellItem no shobjidl_core.h. O nome devolvido termina em zero e é liberado depois de copiado.
    unsafe {
        let table = item.cast::<*const GetName>().read();
        check(table.add(5).read()(item, SIGDN_FILESYSPATH, &mut raw))?;
        let len = (0..).take_while(|i| *raw.add(*i) != 0).count();
        let path = std::slice::from_raw_parts(raw, len).to_vec();
        CoTaskMemFree(raw.cast());
        Ok(path)
    }
}

/// O endereço de um item na árvore do Explorer.
struct Place(*mut ITEMIDLIST);

impl Drop for Place {
    fn drop(&mut self) {
        // SAFETY: o endereço é nosso e não é usado depois daqui.
        unsafe { ILFree(self.0) };
    }
}

/// Os endereços dos que ainda existem. Só dá erro se não sobrar nenhum.
fn places(paths: &[Vec<u16>]) -> io::Result<Vec<Place>> {
    let place = |path: &Vec<u16>| {
        debug_assert_eq!(path.last(), Some(&0));
        let mut out = std::ptr::null_mut();
        let none = std::ptr::null_mut();
        // SAFETY: o caminho termina em zero, e o endereço só é usado se foi preenchido.
        let found = unsafe { SHParseDisplayName(path.as_ptr(), none, &mut out, 0, none.cast()) };
        (found >= 0 && !out.is_null()).then(|| Place(out))
    };
    let out: Vec<Place> = paths.iter().filter_map(place).collect();
    if out.is_empty() {
        return Err(io::ErrorKind::NotFound.into());
    }
    Ok(out)
}

/// Vários itens num objeto só, mesmo que cada um esteja numa pasta.
fn together(paths: &[Vec<u16>]) -> io::Result<Object> {
    gather(&places(paths)?)
}

fn gather(places: &[Place]) -> io::Result<Object> {
    let raw: Vec<_> = places.iter().map(|p| p.0.cast_const()).collect();
    // SAFETY: os endereços vivem durante a chamada, que guarda uma cópia deles.
    unsafe {
        Object::from(|out| SHCreateShellItemArrayFromIDLists(raw.len() as u32, raw.as_ptr(), out))
    }
}

/// Pede a um item, ou a vários juntos, um dos objetos que o Explorer usaria com eles.
fn bind(source: &Object, what: &GUID, interface: &GUID) -> io::Result<Object> {
    type Bind =
        unsafe extern "system" fn(This, This, *const GUID, *const GUID, *mut This) -> HRESULT;
    let none = std::ptr::null_mut();
    // SAFETY: `BindToHandler` é o método 3 tanto de IShellItem quanto de IShellItemArray no shobjidl_core.h, e o contexto pode ser nulo.
    unsafe {
        let bind: Bind = source.method(3);
        Object::from(|out| bind(source.raw(), none, what, interface, out))
    }
}

/// Abre a pasta dos itens com eles selecionados. Todos precisam ser da mesma pasta.
pub fn reveal(paths: &[Vec<u16>]) -> io::Result<()> {
    let places = places(paths)?;
    // SAFETY: os endereços vivem durante as chamadas, e o último pedaço de cada um é o item visto da pasta dele.
    unsafe {
        if let [one] = &places[..] {
            return check(SHOpenFolderAndSelectItems(one.0, 0, std::ptr::null(), 0));
        }
        let folder = Place(ILClone(places[0].0));
        ILRemoveLastID(folder.0);
        let items: Vec<_> = places
            .iter()
            .map(|p| ILFindLastID(p.0).cast_const())
            .collect();
        let count = items.len() as u32;
        check(SHOpenFolderAndSelectItems(
            folder.0,
            count,
            items.as_ptr(),
            0,
        ))
    }
}

/// A janela de propriedades de vários itens juntos.
pub fn properties(paths: &[Vec<u16>]) -> io::Result<()> {
    let data = bind(&together(paths)?, &BHID_DataObject, &DATA_OBJECT)?;
    // SAFETY: o objeto vive durante a chamada, que guarda a própria referência.
    check(unsafe { SHMultiFileProperties(data.raw(), 0) })
}

/// Os lugares do Registro em que os programas penduram comandos para itens deste tipo.
fn classes(rows: &[Row]) -> &'static [&'static str] {
    const EVERY: &str = "AllFilesystemObjects";
    let folders = rows.iter().filter(|r| r.is_dir).count();
    if folders == 0 {
        &["*", EVERY]
    } else if folders == rows.len() {
        &["Directory", "Folder", EVERY]
    } else {
        &[EVERY]
    }
}

/// O Explorer só monta o menu de itens da mesma pasta. Para os outros há um menu padrão, que parte da área de trabalho, de onde se chega a qualquer lugar, e não sabe sozinho onde procurar os comandos dos outros programas.
fn menu_across_folders(paths: &[Vec<u16>], classes: &[&str]) -> io::Result<Object> {
    let places = places(paths)?;
    let raw: Vec<_> = places.iter().map(|p| p.0.cast_const()).collect();
    // SAFETY: os endereços e as chaves vivem até o menu estar criado, e ele guarda cópias.
    unsafe {
        let desktop = Object::from(|out| SHGetDesktopFolder(out))?;
        let open = |class: &&str| {
            let mut key: HKEY = std::ptr::null_mut();
            let name = wide(class);
            let result = RegOpenKeyExW(HKEY_CLASSES_ROOT, name.as_ptr(), 0, KEY_READ, &mut key);
            (result == 0).then_some(key)
        };
        let keys: Vec<HKEY> = classes.iter().filter_map(open).collect();
        let info = DEFCONTEXTMENU {
            psf: desktop.raw(),
            cidl: raw.len() as u32,
            apidl: raw.as_ptr().cast_mut().cast(),
            cKeys: keys.len() as u32,
            aKeys: keys.as_ptr(),
            ..Default::default()
        };
        let menu = Object::from(|out| SHCreateDefaultContextMenu(&info, &CONTEXT_MENU, out));
        for key in keys {
            RegCloseKey(key);
        }
        menu
    }
}

/// O menu que o Explorer mostraria para os arquivos, com o que os outros programas acrescentam nele.
pub struct ShellMenu {
    menu: Object,
    /// A versão do menu que cuida dos próprios submenus e desenhos, e a posição do método dela.
    drawn: Option<(Object, bool)>,
}

/// Números que os comandos do Explorer podem usar. Os nossos ficam abaixo.
pub const FIRST: u32 = 1000;
const LAST: u32 = 0x7FFF;

impl ShellMenu {
    pub fn of(rows: &[Row]) -> io::Result<Self> {
        let paths = paths(rows);
        // `BHID_SFUIObject` pede os objetos que o Explorer usa na tela, e não os dos arquivos em si.
        let menu = match &paths[..] {
            [path] => bind(&item(path)?, &BHID_SFUIObject, &CONTEXT_MENU)?,
            _ if rows.iter().all(|r| r.folder == rows[0].folder) => {
                bind(&together(&paths)?, &BHID_SFUIObject, &CONTEXT_MENU)?
            }
            _ => menu_across_folders(&paths, classes(rows))?,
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

/// Tudo numa operação só, para haver uma pergunta, um andamento e um Ctrl+Z. O que já não existe é pulado.
pub fn delete(window: HWND, paths: &[Vec<u16>], bin: Bin) -> io::Result<()> {
    type Delete = unsafe extern "system" fn(This, This, This) -> HRESULT;
    let flags = match bin {
        // O aviso aparece quando o arquivo não cabe na Lixeira, ou o disco não tem uma, e ele sumiria de vez.
        Bin::Recycle => {
            FOF_ALLOWUNDO | FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE | FOFX_ADDUNDORECORD
        }
        Bin::Forever => 0,
        Bin::Quiet => FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI,
    };
    let items: Vec<Object> = paths.iter().filter_map(|p| item(p).ok()).collect();
    if items.is_empty() {
        return Err(io::ErrorKind::NotFound.into());
    }
    // SAFETY: `DeleteItem` é o método 18 de IFileOperation, e o acompanhamento pode ser nulo.
    operate(window, flags, |operation| unsafe {
        let delete: Delete = operation.method(18);
        let add = |item: &Object| delete(operation.raw(), item.raw(), std::ptr::null_mut());
        items
            .iter()
            .map(add)
            .find(|result| *result < 0)
            .unwrap_or(0)
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transfer {
    Copy,
    /// Copia para a pasta em que os itens já estão. Os novos ganham outro nome, sem perguntar.
    Duplicate,
    Move,
}

/// Também numa operação só. Quem pergunta o que fazer com nomes repetidos é o Explorer.
pub fn transfer(window: HWND, paths: &[Vec<u16>], folder: &[u16], how: Transfer) -> io::Result<()> {
    type Add = unsafe extern "system" fn(This, This, This, PCWSTR, This) -> HRESULT;
    let folder = item(folder)?;
    let items: Vec<Object> = paths.iter().filter_map(|p| item(p).ok()).collect();
    if items.is_empty() {
        return Err(io::ErrorKind::NotFound.into());
    }
    let mut flags = FOF_ALLOWUNDO | FOFX_ADDUNDORECORD;
    if how == Transfer::Duplicate {
        flags |= FOF_RENAMEONCOLLISION;
    }
    let method = if how == Transfer::Move { 14 } else { 16 };
    // SAFETY: `MoveItem` é o método 14 de IFileOperation e `CopyItem` o 16, com os mesmos parâmetros. O nome nulo mantém o que o item tem, e o acompanhamento pode ser nulo.
    operate(window, flags, |operation| unsafe {
        let add: Add = operation.method(method);
        let none = std::ptr::null_mut();
        let add = |item: &Object| {
            add(
                operation.raw(),
                item.raw(),
                folder.raw(),
                std::ptr::null(),
                none,
            )
        };
        items
            .iter()
            .map(add)
            .find(|result| *result < 0)
            .unwrap_or(0)
    })
}

/// A área de trabalho de quem está usando o Snout, que pode estar no OneDrive ou em outro disco.
pub fn desktop() -> io::Result<PathBuf> {
    // Para experimentar sem encher a área de trabalho de verdade.
    #[cfg(debug_assertions)]
    if let Some(folder) = std::env::var_os("SNOUT_MESA") {
        return Ok(folder.into());
    }
    known_folder(&FOLDERID_Desktop)
}

/// Cria na pasta um atalho para cada item, como quem os arrasta para lá com Ctrl e Shift. O nome, e copiar quem já é um atalho em vez de apontar para ele, ficam por conta do Explorer. Devolve quantos foram, sem os que já não existem, ou zero se a pessoa desistiu.
pub fn link(paths: &[Vec<u16>], folder: &[u16]) -> io::Result<usize> {
    type Enter = unsafe extern "system" fn(This, This, u32, POINTL, *mut u32) -> HRESULT;
    type Leave = unsafe extern "system" fn(This) -> HRESULT;
    let places = places(paths)?;
    let data = bind(&gather(&places)?, &BHID_DataObject, &DATA_OBJECT)?;
    let target = bind(&item(folder)?, &BHID_SFUIObject, &DROP_TARGET)?;
    let (keys, at) = (MK_LBUTTON | MK_CONTROL | MK_SHIFT, POINTL::default());
    let mut effect = DROPEFFECT_LINK;
    // SAFETY: as posições são as de IDropTarget no oleidl.h: DragEnter 3, DragLeave 5 e Drop 6. O primeiro e o último têm os mesmos parâmetros.
    unsafe {
        let enter: Enter = target.method(3);
        check(enter(target.raw(), data.raw(), keys, at, &mut effect))?;
        if effect & DROPEFFECT_LINK == 0 {
            let leave: Leave = target.method(5);
            leave(target.raw());
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        effect = DROPEFFECT_LINK;
        let drop: Enter = target.method(6);
        let result = drop(target.raw(), data.raw(), keys, at, &mut effect);
        finish(result)?;
        Ok(if result < 0 { 0 } else { places.len() })
    }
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

/// Uma troca: o caminho e o nome novo, os dois terminados em zero.
type Swap = [Vec<u16>; 2];

/// Quem ouve o andamento de uma operação. O Windows só pede os nossos métodos pela posição na tabela.
#[repr(C)]
struct Listener<'a> {
    table: *const [usize; 19],
    steps: &'a [Swap],
    done: Cell<usize>,
    /// Onde foi parar um item que não ficou com o nome pedido, ou nada, se nem isso o Windows disse.
    stray: Cell<Option<Vec<u16>>>,
}

impl Listener<'_> {
    /// Se o item ficou com o nome que se pediu para ele.
    fn hear(&self, path: Vec<u16>) -> bool {
        let lower = |name: &[u16]| String::from_utf16_lossy(name).to_lowercase();
        let name = path.rsplit(|unit| *unit == u16::from(b'\\')).next();
        let wanted = self.steps.get(self.done.get()).map(|[_, name]| name);
        let wanted = wanted.and_then(|name| name.strip_suffix(&[0]));
        let is_right = name.map(lower) == wanted.map(lower);
        if is_right {
            self.done.set(self.done.get() + 1);
        } else {
            self.stray.set(Some(path));
        }
        is_right
    }
}

/// IFileOperationProgressSink, na ordem do shobjidl_core.h. Só interessa o fim de cada troca de nome, e aos outros basta responder que está tudo bem. O número de parâmetros não faz diferença, porque em 64 bits quem limpa é quem chamou.
static LISTENER: LazyLock<[usize; 19]> = LazyLock::new(|| {
    unsafe extern "system" fn query(this: This, _: *const GUID, out: *mut This) -> HRESULT {
        // SAFETY: o endereço de saída é de quem pergunta. Só há esta interface e a de que ela deriva.
        unsafe { *out = this };
        0
    }
    unsafe extern "system" fn count(_: This) -> u32 {
        1
    }
    unsafe extern "system" fn well(_: This) -> HRESULT {
        0
    }
    unsafe extern "system" fn renamed(
        this: This,
        _: u32,
        _: This,
        _: PCWSTR,
        result: HRESULT,
        new: This,
    ) -> HRESULT {
        if result < 0 {
            return 0;
        }
        // SAFETY: o objeto é um `Listener`, que vive até o fim da operação, e o item é de quem chama.
        let is_right = unsafe {
            let listener = &*this.cast::<Listener>();
            // Sem saber onde o item foi parar não dá para dizer que ele está certo.
            let path = if new.is_null() {
                Vec::new()
            } else {
                path_of(new).unwrap_or_default()
            };
            listener.hear(path)
        };
        // Responder com um erro cancela as trocas seguintes.
        if is_right { 0 } else { GAVE_UP }
    }
    let mut table = [well as *const () as usize; 19];
    table[0] = query as *const () as usize;
    table[1] = count as *const () as usize;
    table[2] = count as *const () as usize;
    table[6] = renamed as *const () as usize;
    table
});

/// Um item que ainda não existe, para uma troca que só vai acontecer depois de outra.
fn future(path: &[u16]) -> io::Result<Object> {
    debug_assert_eq!(path.last(), Some(&0));
    // SAFETY: o caminho termina em zero, e o endereço devolvido é nosso.
    unsafe {
        let place = Place(SHSimpleIDListFromPath(path.as_ptr()));
        if place.0.is_null() {
            return Err(io::ErrorKind::NotFound.into());
        }
        Object::from(|out| SHCreateItemFromIDList(place.0, &SHELL_ITEM, out))
    }
}

/// Até onde foi uma troca de vários nomes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reach {
    pub done: usize,
    /// Parou porque o nome seguinte já era de outro.
    pub is_taken: bool,
    /// O item em que parou não voltou para o nome que tinha.
    pub is_lost: bool,
}

/// Troca o nome de vários numa operação só, na ordem dada, e para na primeira que não der. Um nome que já é de outro item também não dá, e esse outro fica como estava.
pub fn rename_all(window: HWND, steps: &[Swap], can_undo: bool) -> io::Result<Reach> {
    let (done, stray) = rename_each(window, steps, can_undo)?;
    let mut reach = Reach {
        done,
        ..Default::default()
    };
    if let Some(mut path) = stray {
        reach.is_taken = !path.is_empty();
        let old = &steps[done][0];
        let start = old.iter().rposition(|unit| *unit == u16::from(b'\\'));
        let name = old[start.map_or(0, |at| at + 1)..].to_vec();
        path.push(0);
        let back = [[path, name]];
        reach.is_lost =
            !reach.is_taken || !matches!(rename_each(window, &back, false), Ok((1, None)));
    }
    Ok(reach)
}

/// Devolve quantas trocas deram e, se um nome já era de outro, onde ficou o item que o teria.
///
/// Sem aviso na tela, o Windows responderia sozinho que sim a tudo, e poria um arquivo por cima do outro. `FOF_RENAMEONCOLLISION` faz com que ele dê um nome livre, no mesmo instante da troca, e aí não há como alguém ocupar o nome entre a pergunta e a resposta.
fn rename_each(
    window: HWND,
    steps: &[Swap],
    can_undo: bool,
) -> io::Result<(usize, Option<Vec<u16>>)> {
    type Rename = unsafe extern "system" fn(This, This, PCWSTR, This) -> HRESULT;
    let mut flags = FOF_NOERRORUI | FOF_NOCONFIRMATION | FOF_RENAMEONCOLLISION;
    flags |= FOFX_EARLYFAILURE | FOFX_SHOWELEVATIONPROMPT;
    if can_undo {
        flags |= FOF_ALLOWUNDO | FOFX_ADDUNDORECORD;
    }
    let listener = Listener {
        table: &raw const *LISTENER,
        steps,
        done: Cell::new(0),
        stray: Cell::new(None),
    };
    let mut items = Vec::new();
    for [path, _] in steps {
        items.push(item(path).or_else(|_| future(path))?);
    }
    // SAFETY: `RenameItem` é o método 12 de IFileOperation. Os nomes terminam em zero e vivem, com quem ouve, até o fim da operação.
    let result = operate(window, flags, |operation| unsafe {
        let rename: Rename = operation.method(12);
        let sink = (&raw const listener).cast_mut().cast();
        let add = |(item, [_, name]): (&Object, &Swap)| {
            debug_assert_eq!(name.last(), Some(&0));
            rename(operation.raw(), item.raw(), name.as_ptr(), sink)
        };
        let mut results = items.iter().zip(steps).map(add);
        results.find(|result| *result < 0).unwrap_or(0)
    });
    match (listener.done.get(), listener.stray.take()) {
        (0, None) => result.map(|()| (0, None)),
        reach => Ok(reach),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};
    use windows_sys::Win32::System::Ole::{RegisterDragDrop, RevokeDragDrop};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DestroyMenu, DestroyWindow,
        GetMenuItemCount, GetMenuStringW, MF_SEPARATOR,
    };
    use windows_sys::core::w;

    fn scratch(name: &str) -> PathBuf {
        // Cada teste roda numa thread própria, que termina com ele.
        start();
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
    fn varios_nomes_trocam_numa_operacao_so() {
        let folder = scratch("em-lote");
        let none = std::ptr::null_mut();
        for name in ["a", "b", "c"] {
            std::fs::write(folder.join(name), name).unwrap();
        }
        let step = |from: &str, to: &str| [units(&folder.join(from)), wide(to)];
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap_or_default();
        // O `a` e o `b` trocam de lugar, e o `c` vai junto.
        let steps = [
            step("a", "~1"),
            step("c", "d"),
            step("b", "a"),
            step("~1", "b"),
        ];
        assert_eq!(rename_all(none, &steps, true).unwrap().done, 4);
        assert_eq!([read("a"), read("b"), read("d")], ["b", "a", "c"]);
        // Um arquivo aberto por alguém para tudo ali, sem aviso na tela.
        let open = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(folder.join("b"))
            .unwrap();
        let steps = [step("a", "x"), step("b", "y"), step("d", "z")];
        assert_eq!(rename_all(none, &steps, false).unwrap().done, 1);
        drop(open);
        assert_eq!([read("x"), read("b"), read("d")], ["b", "a", "c"]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// O Explorer, mandado não perguntar nada, põe um arquivo por cima do outro, e o que estava lá não vai nem para a Lixeira.
    #[test]
    fn nome_ocupado_para_a_troca_e_ninguem_e_substituido() {
        let folder = scratch("ocupado");
        let none = std::ptr::null_mut();
        // Num caminho maior que 260 letras o Windows nem sempre sabe dizer se há alguém ali.
        let deep = folder.join("fundo ".repeat(20) + "a").join("b".repeat(150));
        let deep = PathBuf::from(format!(r"\\?\{}", deep.display()));
        std::fs::create_dir_all(&deep).unwrap();
        for base in [folder.clone(), deep] {
            let long = base
                .to_str()
                .unwrap()
                .trim_start_matches(r"\\?\")
                .to_owned();
            let step = |from: &str, to: &str| [wide(&format!(r"{long}\{from}")), wide(to)];
            let read = |name: &str| std::fs::read_to_string(base.join(name)).unwrap_or_default();
            for name in ["a", "b", "c", "dono"] {
                std::fs::write(base.join(name), name).unwrap();
            }
            std::fs::create_dir_all(base.join("pasta")).unwrap();
            std::fs::create_dir_all(base.join("cheia")).unwrap();
            std::fs::write(base.join(r"cheia\dentro"), "dentro").unwrap();
            let before = list(&base);
            for (from, to) in [
                ("b", "dono"),
                ("b", "cheia"),
                ("pasta", "cheia"),
                ("cheia", "dono"),
            ] {
                let steps = [step("a", "x"), step(from, to), step("c", "z")];
                let taken = |done| Reach {
                    done,
                    is_taken: true,
                    is_lost: false,
                };
                assert_eq!(
                    rename_all(none, &steps, true).unwrap(),
                    taken(1),
                    "{from} {to}"
                );
                // Na volta vale o mesmo, com o nome antigo já de outro.
                std::fs::write(base.join("a"), "outro").unwrap();
                let back = [step("x", "a")];
                assert_eq!(rename_all(none, &back, false).unwrap(), taken(0));
                assert_eq!([read("a"), read("x")], ["outro", "a"], "{from} {to}");
                std::fs::remove_file(base.join("a")).unwrap();
                assert_eq!(rename_all(none, &back, false).unwrap().done, 1);
                assert_eq!(list(&base), before, "{from} {to}");
                assert_eq!(["a", "b", "c", "dono"].map(read), ["a", "b", "c", "dono"]);
                assert_eq!(read(r"cheia\dentro"), "dentro");
            }
            // Só as maiúsculas do próprio nome não são o nome de outro.
            assert_eq!(rename_all(none, &[step("a", "A")], true).unwrap().done, 1);
            assert!(list(&base).contains(&"A".to_owned()));
            for name in ["A", "b", "c", "dono"] {
                std::fs::remove_file(base.join(name)).unwrap();
            }
        }
        std::fs::remove_dir_all(format!(r"\\?\{}", folder.display())).unwrap();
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
        delete(none, &[units(&new)], Bin::Quiet).unwrap();
        assert!(!new.exists());
        std::fs::remove_dir(&folder).unwrap();
    }

    /// Dois arquivos e uma pasta com coisas dentro, cada um num lugar.
    fn spread(folder: &Path) -> Vec<PathBuf> {
        for name in ["a", "b", r"b\cheia"] {
            std::fs::create_dir(folder.join(name)).unwrap();
        }
        let files = [r"a\um.txt", r"b\dois.txt", r"b\cheia\tres.txt"];
        for name in files {
            std::fs::write(folder.join(name), name).unwrap();
        }
        [r"a\um.txt", r"b\dois.txt", r"b\cheia"]
            .map(|n| folder.join(n))
            .into()
    }

    #[test]
    fn apaga_varios_de_pastas_diferentes_e_so_eles() {
        let folder = scratch("varios");
        let mut chosen = spread(&folder);
        let stays = folder.join(r"a\fica.txt");
        std::fs::write(&stays, b"").unwrap();
        // Um que alguém apagou nesse meio tempo não pode impedir os outros.
        chosen.insert(1, folder.join(r"a\sumiu.txt"));
        let paths: Vec<_> = chosen.iter().map(|p| units(p)).collect();
        delete(std::ptr::null_mut(), &paths, Bin::Quiet).unwrap();
        assert!(chosen.iter().all(|p| !p.exists()));
        assert!(stays.exists() && folder.join("b").exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    fn list(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn copia_e_move_varios_de_pastas_diferentes() {
        let folder = scratch("leva");
        let mut chosen = spread(&folder);
        // Um que alguém apagou nesse meio tempo não pode impedir os outros.
        chosen.insert(1, folder.join(r"a\sumiu.txt"));
        let paths: Vec<_> = chosen.iter().map(|p| units(p)).collect();
        let none = std::ptr::null_mut();
        for (name, how) in [("cópia", Transfer::Copy), ("destino", Transfer::Move)] {
            let to = folder.join(name);
            std::fs::create_dir(&to).unwrap();
            transfer(none, &paths, &units(&to), how).unwrap();
            assert_eq!(list(&to), ["cheia", "dois.txt", "um.txt"], "{how:?}");
            // A pasta vai com o que há dentro dela.
            let inside = std::fs::read(to.join(r"cheia\tres.txt")).unwrap();
            assert_eq!(inside, br"b\cheia\tres.txt");
            // Só mover tira do lugar.
            let left = chosen.iter().filter(|p| p.exists()).count();
            assert_eq!(left, if how == Transfer::Move { 0 } else { 3 });
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn copia_na_mesma_pasta_ganha_outro_nome() {
        let folder = scratch("mesma");
        let file = folder.join("um.txt");
        std::fs::write(&file, b"conteudo").unwrap();
        let (none, paths) = (std::ptr::null_mut(), [units(&file)]);
        for count in 2..=3 {
            transfer(none, &paths, &units(&folder), Transfer::Duplicate).unwrap();
            assert_eq!(list(&folder).len(), count);
        }
        for name in list(&folder) {
            assert_eq!(std::fs::read(folder.join(name)).unwrap(), b"conteudo");
        }
        assert!(file.exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Para onde o atalho aponta.
    fn target_of(link: &Path) -> PathBuf {
        type Load = unsafe extern "system" fn(This, PCWSTR, u32) -> HRESULT;
        type GetPath = unsafe extern "system" fn(This, *mut u16, i32, This, u32) -> HRESULT;
        const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
        const ISHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
        const PERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
        let mut out = [0; 1024];
        // SAFETY: Load é o 5 de IPersistFile e GetPath o 3 de IShellLinkW. O caminho termina em zero, e a saída tem o tamanho informado.
        unsafe {
            let shell = Object::create(&SHELL_LINK, &ISHELL_LINK).unwrap();
            let file = shell.query(&PERSIST_FILE).unwrap();
            let load: Load = file.method(5);
            check(load(file.raw(), units(link).as_ptr(), 0)).unwrap();
            let get: GetPath = shell.method(3);
            let none = std::ptr::null_mut();
            check(get(shell.raw(), out.as_mut_ptr(), 1024, none, 0)).unwrap();
        }
        let len = out.iter().position(|u| *u == 0).unwrap();
        OsString::from_wide(&out[..len]).into()
    }

    fn targets(folder: &Path) -> Vec<PathBuf> {
        let links = list(folder);
        assert!(links.iter().all(|name| name.ends_with(".lnk")), "{links:?}");
        let mut out: Vec<_> = links.iter().map(|n| target_of(&folder.join(n))).collect();
        out.sort();
        out
    }

    #[test]
    fn atalhos_apontam_para_cada_item_e_nao_mexem_neles() {
        let folder = scratch("cria-atalhos");
        let to = folder.join("mesa");
        std::fs::create_dir(&to).unwrap();
        // O Windows devolve os caminhos inteiros, e a pasta temporária pode vir com um nome abreviado.
        let folder =
            PathBuf::from(folder.canonicalize().unwrap().to_str().unwrap()[4..].to_owned());
        let real = spread(&folder);
        let mut chosen = real.clone();
        // Um que alguém apagou nesse meio tempo não pode impedir os outros.
        chosen.insert(1, folder.join(r"a\sumiu.txt"));
        let paths: Vec<_> = chosen.iter().map(|p| units(p)).collect();
        assert_eq!(link(&paths, &units(&to)).unwrap(), 3);
        let mut wanted = real.clone();
        wanted.sort();
        assert_eq!(targets(&to), wanted);
        // De novo, os que já estavam lá continuam e os novos ganham outro nome.
        assert_eq!(link(&paths, &units(&to)).unwrap(), 3);
        assert_eq!(targets(&to).len(), 6);
        assert_eq!(std::fs::read(&real[0]).unwrap(), br"a\um.txt");
        assert!(real.iter().all(|p| p.exists()));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Um atalho para outro atalho mostraria o ícone e o nome dele, e deixaria de abrir quando o primeiro fosse apagado.
    #[test]
    fn atalho_de_um_atalho_leva_ao_mesmo_lugar() {
        let folder = scratch("atalho-de-atalho");
        let folder =
            PathBuf::from(folder.canonicalize().unwrap().to_str().unwrap()[4..].to_owned());
        let file = folder.join("um.txt");
        std::fs::write(&file, b"").unwrap();
        let (first, second) = (folder.join("1"), folder.join("2"));
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        link(&[units(&file)], &units(&first)).unwrap();
        let made = first.join(&list(&first)[0]);
        assert_eq!(link(&[units(&made)], &units(&second)).unwrap(), 1);
        assert_eq!(targets(&second), [file]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn area_de_trabalho_existe() {
        assert!(desktop().unwrap().is_dir());
    }
    /// O "Copiar" e o "Recortar" do menu do Explorer não faziam nada, sem erro nenhum, porque a área de transferência dele depende do OLE. Arrastar e soltar depende da mesma coisa, e testar por aí não apaga o que a pessoa tinha copiado.
    #[test]
    fn a_thread_da_janela_serve_para_a_area_de_transferencia_do_explorer() {
        let folder = scratch("ole");
        let target = bind(
            &item(&units(&folder)).unwrap(),
            &BHID_SFUIObject,
            &DROP_TARGET,
        );
        let target = target.unwrap();
        let none = std::ptr::null_mut();
        // SAFETY: a janela é criada, usada e destruída aqui.
        let result = unsafe {
            let class = w!("STATIC");
            let name = std::ptr::null();
            let window = CreateWindowExW(
                0,
                class,
                name,
                0,
                0,
                0,
                9,
                9,
                none,
                none,
                none,
                std::ptr::null(),
            );
            let result = RegisterDragDrop(window, target.raw());
            RevokeDragDrop(window);
            DestroyWindow(window);
            result
        };
        check(result).unwrap();
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn arquivo_que_sumiu_da_erro_e_nao_trava() {
        let folder = scratch("sumiu");
        let path = units(&folder.join("não existe.txt"));
        let none = std::ptr::null_mut();
        assert!(rename(none, &path, &wide("x.txt")).is_err());
        let paths = [path];
        assert!(delete(none, &paths, Bin::Quiet).is_err());
        let here = units(&folder);
        assert!(transfer(none, &paths, &here, Transfer::Move).is_err());
        assert!(transfer(none, &[here], &paths[0], Transfer::Copy).is_err());
        let gone = row(&folder.join("não existe.txt"));
        assert!(ShellMenu::of(std::slice::from_ref(&gone)).is_err());
        assert!(ShellMenu::of(&[gone.clone(), gone]).is_err());
        assert!(reveal(&paths).is_err() && properties(&paths).is_err());
        assert!(link(&paths, &units(&folder)).is_err());
        std::fs::remove_dir(&folder).unwrap();
    }

    fn row(path: &Path) -> Row {
        let text = |part: &std::ffi::OsStr| part.to_str().unwrap().as_bytes().to_vec();
        Row {
            is_dir: path.is_dir(),
            name: text(path.file_name().unwrap()),
            folder: text(path.parent().unwrap().as_os_str()),
            ..Default::default()
        }
    }

    fn menu_titles(rows: &[Row]) -> Vec<String> {
        // SAFETY: o menu é criado, usado e destruído aqui, e o buffer tem o tamanho informado.
        unsafe {
            let menu = CreatePopupMenu();
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            let shell = ShellMenu::of(rows).unwrap();
            shell.replace(menu, false).unwrap();
            let title = |at| {
                let mut out = [0; 200];
                let len = GetMenuStringW(menu, at, out.as_mut_ptr(), 200, MF_BYPOSITION);
                String::from_utf16_lossy(&out[..len as usize])
            };
            let titles = (0..GetMenuItemCount(menu) as u32).map(title).collect();
            DestroyMenu(menu);
            titles
        }
    }

    fn check_menu(titles: &[String]) {
        assert!(titles.len() >= 3, "{titles:?}");
        for edge in [titles.first(), titles.last()] {
            assert!(edge.is_some_and(|t| !t.is_empty()), "{titles:?}");
        }
        let last = titles.last().unwrap().replace('&', "");
        assert!(last.starts_with("Prop"), "{titles:?}");
    }

    #[test]
    fn menu_do_explorer_ocupa_o_lugar_guardado_e_vai_ate_propriedades() {
        let folder = scratch("menu");
        check_menu(&menu_titles(&[row(&folder)]));
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn menu_do_explorer_vale_para_varios_de_pastas_diferentes() {
        let folder = scratch("menu-varios");
        let rows: Vec<Row> = spread(&folder).iter().map(|p| row(p)).collect();
        // Dois arquivos, um arquivo e uma pasta, e duas pastas.
        let folders = [row(&folder.join("a")), row(&folder.join(r"b\cheia"))];
        for some in [&rows[..2], &rows[1..], &folders] {
            let titles = menu_titles(some);
            check_menu(&titles);
            // O básico tem só abrir, recortar, copiar, atalho, excluir e propriedades. O resto é de quem se pendurou nele.
            let count = titles.iter().filter(|t| !t.is_empty()).count();
            assert!(count > 6, "{titles:?}");
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
