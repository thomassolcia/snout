//! What Snout asks of Explorer: the full menu of a file, renaming, copying, moving, deleting and creating shortcuts.
//!
//! Doing this through Explorer, and not with the file functions, brings along the Recycle Bin, Ctrl+Z, the administrator prompt when the folder requires it and the messages everyone already knows.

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
/// The user gave up on one of Explorer's questions.
const GAVE_UP: HRESULT = 0x8027_0000_u32 as HRESULT;

/// Prepares the window's thread to talk to Explorer.
pub fn start() {
    // COM alone is not enough: without OLE, copying and cutting from Explorer's menu do nothing.
    // SAFETY: the call takes nothing, and `stop` is what undoes it, on the same thread.
    unsafe { OleInitialize(std::ptr::null()) };
}

/// Explorer only hands over what was copied from its menu at the time of pasting, and by then this window may have closed. Here the copy becomes Windows's.
pub fn stop() {
    // SAFETY: the calls take nothing, and the first one does nothing if the copy belongs to another program.
    unsafe {
        OleFlushClipboard();
        OleUninitialize();
    }
}

/// `path` ends in zero.
fn item(path: &[u16]) -> io::Result<Object> {
    debug_assert_eq!(path.last(), Some(&0));
    // SAFETY: the path ends in zero, and the returned object becomes ours.
    unsafe {
        Object::from(|out| {
            SHCreateItemFromParsingName(path.as_ptr(), std::ptr::null_mut(), &SHELL_ITEM, out)
        })
    }
}

/// What changes from one question to another. The texts end in zero, and whatever is missing stays as in Windows.
#[derive(Default)]
pub struct Question {
    pub title: Option<Vec<u16>>,
    pub button: Option<Vec<u16>>,
    /// The name under which Windows remembers the last folder chosen.
    pub memory: Option<GUID>,
    /// Asks for a file, instead of a folder.
    pub file: Option<AnyFile>,
}

pub struct AnyFile {
    /// Where to save a file that does not exist yet, or which of the existing ones to open.
    pub is_new: bool,
    pub name: Vec<u16>,
    /// The extension for someone who types none, without the dot.
    pub extension: Vec<u16>,
    /// What each type is and the names it accepts, like `*.txt`.
    pub types: Vec<[Vec<u16>; 2]>,
}

/// Asks for a folder or a file, in Windows's own dialog. `None` if the user gave up.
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
    // SAFETY: the positions are those of IFileDialog (Show 3, SetFileTypes 4, SetOptions 9, SetFileName 15, SetTitle 17, SetOkButtonLabel 18, GetResult 20, SetDefaultExtension 22, SetClientGuid 24) in shobjidl_core.h. The texts of the types live until the question ends, and the returned item is ours.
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

/// Where an item is, without the trailing zero.
///
/// # Safety
/// `item` must be an IShellItem.
unsafe fn path_of(item: This) -> io::Result<Vec<u16>> {
    type GetName = unsafe extern "system" fn(This, i32, *mut *mut u16) -> HRESULT;
    let mut raw = std::ptr::null_mut();
    // SAFETY: `GetDisplayName` is method 5 of IShellItem in shobjidl_core.h. The returned name ends in zero and is freed after being copied.
    unsafe {
        let table = item.cast::<*const GetName>().read();
        check(table.add(5).read()(item, SIGDN_FILESYSPATH, &mut raw))?;
        let len = (0..).take_while(|i| *raw.add(*i) != 0).count();
        let path = std::slice::from_raw_parts(raw, len).to_vec();
        CoTaskMemFree(raw.cast());
        Ok(path)
    }
}

/// The address of an item in Explorer's tree.
struct Place(*mut ITEMIDLIST);

impl Drop for Place {
    fn drop(&mut self) {
        // SAFETY: the address is ours and is not used after this.
        unsafe { ILFree(self.0) };
    }
}

/// The addresses of the ones that still exist. It is an error only if none is left.
fn places(paths: &[Vec<u16>]) -> io::Result<Vec<Place>> {
    let place = |path: &Vec<u16>| {
        debug_assert_eq!(path.last(), Some(&0));
        let mut out = std::ptr::null_mut();
        let none = std::ptr::null_mut();
        // SAFETY: the path ends in zero, and the address is only used if it was filled in.
        let found = unsafe { SHParseDisplayName(path.as_ptr(), none, &mut out, 0, none.cast()) };
        (found >= 0 && !out.is_null()).then(|| Place(out))
    };
    let out: Vec<Place> = paths.iter().filter_map(place).collect();
    if out.is_empty() {
        return Err(io::ErrorKind::NotFound.into());
    }
    Ok(out)
}

/// Several items in a single object, even if each one is in a different folder.
fn together(paths: &[Vec<u16>]) -> io::Result<Object> {
    gather(&places(paths)?)
}

fn gather(places: &[Place]) -> io::Result<Object> {
    let raw: Vec<_> = places.iter().map(|p| p.0.cast_const()).collect();
    // SAFETY: the addresses live during the call, which keeps a copy of them.
    unsafe {
        Object::from(|out| SHCreateShellItemArrayFromIDLists(raw.len() as u32, raw.as_ptr(), out))
    }
}

/// Asks an item, or several together, for one of the objects Explorer would use with them.
fn bind(source: &Object, what: &GUID, interface: &GUID) -> io::Result<Object> {
    type Bind =
        unsafe extern "system" fn(This, This, *const GUID, *const GUID, *mut This) -> HRESULT;
    let none = std::ptr::null_mut();
    // SAFETY: `BindToHandler` is method 3 of both IShellItem and IShellItemArray in shobjidl_core.h, and the context can be null.
    unsafe {
        let bind: Bind = source.method(3);
        Object::from(|out| bind(source.raw(), none, what, interface, out))
    }
}

/// Opens the folder of the items with them selected. All of them must be in the same folder.
pub fn reveal(paths: &[Vec<u16>]) -> io::Result<()> {
    let places = places(paths)?;
    // SAFETY: the addresses live during the calls, and the last piece of each one is the item as seen from its folder.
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

/// The properties dialog of several items together.
pub fn properties(paths: &[Vec<u16>]) -> io::Result<()> {
    let data = bind(&together(paths)?, &BHID_DataObject, &DATA_OBJECT)?;
    // SAFETY: the object lives during the call, which keeps its own reference.
    check(unsafe { SHMultiFileProperties(data.raw(), 0) })
}

/// The places in the Registry where programs hang commands for items of this type.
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

/// Explorer only builds the menu for items in the same folder. For the others there is a default menu, which starts from the desktop, from where anywhere can be reached, and does not know by itself where to look for the commands of other programs.
fn menu_across_folders(paths: &[Vec<u16>], classes: &[&str]) -> io::Result<Object> {
    let places = places(paths)?;
    let raw: Vec<_> = places.iter().map(|p| p.0.cast_const()).collect();
    // SAFETY: the addresses and the keys live until the menu is created, and it keeps copies.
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

/// The menu Explorer would show for the files, with what other programs add to it.
pub struct ShellMenu {
    menu: Object,
    /// The version of the menu that handles its own submenus and drawings, and the position of its method.
    drawn: Option<(Object, bool)>,
}

/// Numbers Explorer's commands can use. Ours are below them.
pub const FIRST: u32 = 1000;
const LAST: u32 = 0x7FFF;

impl ShellMenu {
    pub fn of(rows: &[Row]) -> io::Result<Self> {
        let paths = paths(rows);
        // `BHID_SFUIObject` asks for the objects Explorer uses on screen, and not those of the files themselves.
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

    /// Replaces whatever is in `to` with Explorer's commands. With `all`, also the ones it only shows with Shift held down.
    pub fn replace(&self, to: HMENU, all: bool) -> io::Result<()> {
        type Query = unsafe extern "system" fn(This, HMENU, u32, u32, u32, u32) -> HRESULT;
        let how = CMF_NORMAL | if all { CMF_EXTENDEDVERBS } else { 0 };
        // SAFETY: `QueryContextMenu` is method 3 of IContextMenu in shobjidl_core.h.
        unsafe {
            let query: Query = self.menu.method(3);
            // Before asking for the commands: Explorer puts some at the start and others at the end, and afterwards there is no telling what was ours.
            while RemoveMenu(to, 0, MF_BYPOSITION) != 0 {}
            check(query(self.menu.raw(), to, 0, FIRST, LAST, how))
        }
    }

    /// Passes on the messages that Explorer's submenus and icons depend on.
    pub fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        type Old = unsafe extern "system" fn(This, u32, WPARAM, LPARAM) -> HRESULT;
        type New = unsafe extern "system" fn(This, u32, WPARAM, LPARAM, *mut LRESULT) -> HRESULT;
        let (menu, is_newest) = self.drawn.as_ref()?;
        let mut result = 0;
        // SAFETY: `HandleMenuMsg` is method 6 of IContextMenu2 and `HandleMenuMsg2` is method 7 of IContextMenu3. The parameters are the ones Windows has just sent.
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
        // The command goes by its number: such a low address does not exist, and that is how Explorer knows it is not a name.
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
        // SAFETY: `InvokeCommand` is method 4 of IContextMenu, and the size given says the structure is the extended one.
        let result = unsafe {
            let invoke: Invoke = self.menu.method(4);
            invoke(self.menu.raw(), (&raw const info).cast())
        };
        finish(result)
    }
}

/// Giving up halfway is not an error.
fn finish(result: HRESULT) -> io::Result<()> {
    const CANCELLED: HRESULT = 0x8007_04C7_u32 as HRESULT;
    if result == GAVE_UP || result == CANCELLED {
        Ok(())
    } else {
        check(result)
    }
}

/// A file operation of Explorer. `plan` receives the object and says what to do with it.
fn operate(window: HWND, flags: u32, plan: impl FnOnce(&Object) -> HRESULT) -> io::Result<()> {
    type SetFlags = unsafe extern "system" fn(This, u32) -> HRESULT;
    type SetOwner = unsafe extern "system" fn(This, HWND) -> HRESULT;
    type Perform = unsafe extern "system" fn(This) -> HRESULT;
    let operation = Object::create(&FILE_OPERATION, &IFILE_OPERATION)?;
    // SAFETY: the positions are those of IFileOperation in shobjidl_core.h: SetOperationFlags 5, SetOwnerWindow 9 and PerformOperations 21.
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
    /// Deletes for good, asking first.
    Forever,
    /// Deletes for good and silently. Only the tests use it, on their own files.
    #[cfg_attr(not(test), expect(dead_code))]
    Quiet,
}

/// All in a single operation, so that there is one question, one progress and one Ctrl+Z. What no longer exists is skipped.
pub fn delete(window: HWND, paths: &[Vec<u16>], bin: Bin) -> io::Result<()> {
    type Delete = unsafe extern "system" fn(This, This, This) -> HRESULT;
    let flags = match bin {
        // The warning shows up when the file does not fit in the Recycle Bin, or the disk has none, and it would be gone for good.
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
    // SAFETY: `DeleteItem` is method 18 of IFileOperation, and the progress sink can be null.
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
    /// Copies into the folder the items are already in. The new ones get another name, without asking.
    Duplicate,
    Move,
}

/// Also in a single operation. Explorer is the one that asks what to do about repeated names.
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
    // SAFETY: `MoveItem` is method 14 of IFileOperation and `CopyItem` is 16, with the same parameters. The null name keeps the one the item has, and the progress sink can be null.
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

/// The desktop of whoever is using Snout, which may be in OneDrive or on another disk.
pub fn desktop() -> io::Result<PathBuf> {
    // To try things out without filling the real desktop.
    #[cfg(debug_assertions)]
    if let Some(folder) = std::env::var_os("SNOUT_DESKTOP") {
        return Ok(folder.into());
    }
    known_folder(&FOLDERID_Desktop)
}

/// Creates in the folder a shortcut for each item, like someone dragging them there with Ctrl and Shift. The name, and copying one that is already a shortcut instead of pointing to it, are up to Explorer. Returns how many there were, without the ones that no longer exist, or zero if the user gave up.
pub fn link(paths: &[Vec<u16>], folder: &[u16]) -> io::Result<usize> {
    type Enter = unsafe extern "system" fn(This, This, u32, POINTL, *mut u32) -> HRESULT;
    type Leave = unsafe extern "system" fn(This) -> HRESULT;
    let places = places(paths)?;
    let data = bind(&gather(&places)?, &BHID_DataObject, &DATA_OBJECT)?;
    let target = bind(&item(folder)?, &BHID_SFUIObject, &DROP_TARGET)?;
    let (keys, at) = (MK_LBUTTON | MK_CONTROL | MK_SHIFT, POINTL::default());
    let mut effect = DROPEFFECT_LINK;
    // SAFETY: the positions are those of IDropTarget in oleidl.h: DragEnter 3, DragLeave 5 and Drop 6. The first and the last have the same parameters.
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
/// `name` is only the new name, without the folder, and ends in zero like `path`.
pub fn rename(window: HWND, path: &[u16], name: &[u16]) -> io::Result<()> {
    type Rename = unsafe extern "system" fn(This, This, PCWSTR, This) -> HRESULT;
    debug_assert_eq!(name.last(), Some(&0));
    let item = item(path)?;
    let flags = FOF_ALLOWUNDO | FOFX_ADDUNDORECORD;
    // SAFETY: `RenameItem` is method 12 of IFileOperation, and the name ends in zero.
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

/// A swap: the path and the new name, both ending in zero.
type Swap = [Vec<u16>; 2];

/// Who listens to the progress of an operation. Windows only asks for our methods by their position in the table.
#[repr(C)]
struct Listener<'a> {
    table: *const [usize; 19],
    steps: &'a [Swap],
    done: Cell<usize>,
    /// Where an item that did not get the requested name ended up, or nothing, if Windows did not even say that.
    stray: Cell<Option<Vec<u16>>>,
}

impl Listener<'_> {
    /// Whether the item got the name that was asked for it.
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

/// IFileOperationProgressSink, in the order of shobjidl_core.h. Only the end of each rename matters, and for the others it is enough to answer that all is well. The number of parameters makes no difference, because on 64 bits the caller is the one that cleans up.
static LISTENER: LazyLock<[usize; 19]> = LazyLock::new(|| {
    unsafe extern "system" fn query(this: This, _: *const GUID, out: *mut This) -> HRESULT {
        // SAFETY: the output address belongs to whoever is asking. There is only this interface and the one it derives from.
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
        // SAFETY: the object is a `Listener`, which lives until the end of the operation, and the item belongs to the caller.
        let is_right = unsafe {
            let listener = &*this.cast::<Listener>();
            // Without knowing where the item ended up there is no saying that it is right.
            let path = if new.is_null() {
                Vec::new()
            } else {
                path_of(new).unwrap_or_default()
            };
            listener.hear(path)
        };
        // Answering with an error cancels the following swaps.
        if is_right { 0 } else { GAVE_UP }
    }
    let mut table = [well as *const () as usize; 19];
    table[0] = query as *const () as usize;
    table[1] = count as *const () as usize;
    table[2] = count as *const () as usize;
    table[6] = renamed as *const () as usize;
    table
});

/// An item that does not exist yet, for a swap that will only happen after another one.
fn future(path: &[u16]) -> io::Result<Object> {
    debug_assert_eq!(path.last(), Some(&0));
    // SAFETY: the path ends in zero, and the returned address is ours.
    unsafe {
        let place = Place(SHSimpleIDListFromPath(path.as_ptr()));
        if place.0.is_null() {
            return Err(io::ErrorKind::NotFound.into());
        }
        Object::from(|out| SHCreateItemFromIDList(place.0, &SHELL_ITEM, out))
    }
}

/// How far a rename of several names got.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reach {
    pub done: usize,
    /// It stopped because the next name already belonged to another item.
    pub is_taken: bool,
    /// The item it stopped at did not go back to the name it had.
    pub is_lost: bool,
}

/// Renames several in a single operation, in the order given, and stops at the first one that fails. A name that already belongs to another item also fails, and that other one stays as it was.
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

/// Returns how many swaps worked and, if a name already belonged to another item, where the item that would have had it ended up.
///
/// Without a warning on screen, Windows would answer yes to everything by itself, and would put one file on top of the other. `FOF_RENAMEONCOLLISION` makes it give a free name, at the very instant of the swap, and then there is no way for someone to take the name between the question and the answer.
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
    // SAFETY: `RenameItem` is method 12 of IFileOperation. The names end in zero and live, with the listener, until the end of the operation.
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
        // Each test runs on its own thread, which ends with it.
        start();
        let folder = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
        // There may be leftovers from a failed run with the same process number.
        _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn units(path: &Path) -> Vec<u16> {
        wide(path.to_str().unwrap())
    }

    #[test]
    fn several_names_change_in_a_single_operation() {
        let folder = scratch("em-lote");
        let none = std::ptr::null_mut();
        for name in ["a", "b", "c"] {
            std::fs::write(folder.join(name), name).unwrap();
        }
        let step = |from: &str, to: &str| [units(&folder.join(from)), wide(to)];
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap_or_default();
        // `a` and `b` trade places, and `c` goes along.
        let steps = [
            step("a", "~1"),
            step("c", "d"),
            step("b", "a"),
            step("~1", "b"),
        ];
        assert_eq!(rename_all(none, &steps, true).unwrap().done, 4);
        assert_eq!([read("a"), read("b"), read("d")], ["b", "a", "c"]);
        // A file that someone has open stops everything there, without a warning on screen.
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

    /// Explorer, told to ask nothing, puts one file on top of the other, and the one that was there does not even go to the Recycle Bin.
    #[test]
    fn taken_name_stops_the_rename_and_nothing_is_replaced() {
        let folder = scratch("ocupado");
        let none = std::ptr::null_mut();
        // On a path longer than 260 characters Windows cannot always tell whether something is there.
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
                // On the way back the same applies, with the old name already taken by another.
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
            // Changing only the capitals of its own name is not another item's name.
            assert_eq!(rename_all(none, &[step("a", "A")], true).unwrap().done, 1);
            assert!(list(&base).contains(&"A".to_owned()));
            for name in ["A", "b", "c", "dono"] {
                std::fs::remove_file(base.join(name)).unwrap();
            }
        }
        std::fs::remove_dir_all(format!(r"\\?\{}", folder.display())).unwrap();
    }

    #[test]
    fn renames_and_deletes_through_explorer() {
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

    /// Two files and a folder with things inside, each one in a different place.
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
    fn deletes_several_from_different_folders_and_only_them() {
        let folder = scratch("varios");
        let mut chosen = spread(&folder);
        let stays = folder.join(r"a\fica.txt");
        std::fs::write(&stays, b"").unwrap();
        // One that someone deleted in the meantime cannot stop the others.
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
    fn copies_and_moves_several_from_different_folders() {
        let folder = scratch("leva");
        let mut chosen = spread(&folder);
        // One that someone deleted in the meantime cannot stop the others.
        chosen.insert(1, folder.join(r"a\sumiu.txt"));
        let paths: Vec<_> = chosen.iter().map(|p| units(p)).collect();
        let none = std::ptr::null_mut();
        for (name, how) in [("cópia", Transfer::Copy), ("destino", Transfer::Move)] {
            let to = folder.join(name);
            std::fs::create_dir(&to).unwrap();
            transfer(none, &paths, &units(&to), how).unwrap();
            assert_eq!(list(&to), ["cheia", "dois.txt", "um.txt"], "{how:?}");
            // The folder goes with what is inside it.
            let inside = std::fs::read(to.join(r"cheia\tres.txt")).unwrap();
            assert_eq!(inside, br"b\cheia\tres.txt");
            // Only moving takes them from their place.
            let left = chosen.iter().filter(|p| p.exists()).count();
            assert_eq!(left, if how == Transfer::Move { 0 } else { 3 });
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn copy_in_the_same_folder_gets_another_name() {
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

    /// Where the shortcut points to.
    fn target_of(link: &Path) -> PathBuf {
        type Load = unsafe extern "system" fn(This, PCWSTR, u32) -> HRESULT;
        type GetPath = unsafe extern "system" fn(This, *mut u16, i32, This, u32) -> HRESULT;
        const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
        const ISHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
        const PERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
        let mut out = [0; 1024];
        // SAFETY: Load is 5 of IPersistFile and GetPath is 3 of IShellLinkW. The path ends in zero, and the output has the size given.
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
    fn shortcuts_point_to_each_item_and_leave_them_alone() {
        let folder = scratch("cria-atalhos");
        let to = folder.join("mesa");
        std::fs::create_dir(&to).unwrap();
        // Windows returns full paths, and the temporary folder may come with a shortened name.
        let folder =
            PathBuf::from(folder.canonicalize().unwrap().to_str().unwrap()[4..].to_owned());
        let real = spread(&folder);
        let mut chosen = real.clone();
        // One that someone deleted in the meantime cannot stop the others.
        chosen.insert(1, folder.join(r"a\sumiu.txt"));
        let paths: Vec<_> = chosen.iter().map(|p| units(p)).collect();
        assert_eq!(link(&paths, &units(&to)).unwrap(), 3);
        let mut wanted = real.clone();
        wanted.sort();
        assert_eq!(targets(&to), wanted);
        // Again, the ones already there stay and the new ones get another name.
        assert_eq!(link(&paths, &units(&to)).unwrap(), 3);
        assert_eq!(targets(&to).len(), 6);
        assert_eq!(std::fs::read(&real[0]).unwrap(), br"a\um.txt");
        assert!(real.iter().all(|p| p.exists()));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// A shortcut to another shortcut would show its icon and name, and would stop opening when the first one was deleted.
    #[test]
    fn shortcut_of_a_shortcut_leads_to_the_same_place() {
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
    fn desktop_exists() {
        assert!(desktop().unwrap().is_dir());
    }
    /// "Copy" and "Cut" in Explorer's menu did nothing, with no error at all, because its clipboard depends on OLE. Drag and drop depends on the same thing, and testing through it does not erase what the user had copied.
    #[test]
    fn window_thread_works_with_explorer_clipboard() {
        let folder = scratch("ole");
        let target = bind(
            &item(&units(&folder)).unwrap(),
            &BHID_SFUIObject,
            &DROP_TARGET,
        );
        let target = target.unwrap();
        let none = std::ptr::null_mut();
        // SAFETY: the window is created, used and destroyed here.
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
    fn vanished_file_gives_an_error_and_does_not_hang() {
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
        // SAFETY: the menu is created, used and destroyed here, and the buffer has the size given.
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
    fn explorer_menu_fills_its_slot_and_goes_up_to_properties() {
        let folder = scratch("menu");
        check_menu(&menu_titles(&[row(&folder)]));
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn explorer_menu_works_for_several_from_different_folders() {
        let folder = scratch("menu-varios");
        let rows: Vec<Row> = spread(&folder).iter().map(|p| row(p)).collect();
        // Two files, a file and a folder, and two folders.
        let folders = [row(&folder.join("a")), row(&folder.join(r"b\cheia"))];
        for some in [&rows[..2], &rows[1..], &folders] {
            let titles = menu_titles(some);
            check_menu(&titles);
            // The basic one has only open, cut, copy, shortcut, delete and properties. The rest comes from whoever hung onto it.
            let count = titles.iter().filter(|t| !t.is_empty()).count();
            assert!(count > 6, "{titles:?}");
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
