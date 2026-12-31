//! The account of whoever is at the other end of the pipe, and what it can open.
//!
//! The service reads the disks as the system and sees everything. It is not the service that decides what an account sees, it is Windows: the service reads the permissions of the folder and asks whether they serve that account, with its groups and everything else the rules take into account.
//!
//! Who belongs to the administrators group sees the names of everything, even with the program opened without that right: a click is all it takes to open any folder of the computer. The other accounts find what they would find by opening the folders one by one.

use crate::build::hash;
use crate::fold::to_utf16;
use crate::mft::{RECORD_MASK, Record};
use crate::server::{Gate, Place, Sight};
use crate::volume::Volume;
use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ffi::OsString;
use std::fs::File;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::Foundation::{GENERIC_ALL, GENERIC_READ, HANDLE};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, AccessCheck, CheckTokenMembership, CreateWellKnownSid,
    DACL_SECURITY_INFORMATION, EqualSid, GENERIC_MAPPING, GROUP_SECURITY_INFORMATION, GetAce,
    GetKernelObjectSecurity, GetLengthSid, GetSecurityDescriptorDacl, GetTokenInformation,
    INHERIT_ONLY_ACE, OWNER_SECURITY_INFORMATION, PSID, RevertToSelf, SECURITY_MAX_SID_SIZE,
    TOKEN_GROUPS, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER, TokenGroups, TokenUser,
    WELL_KNOWN_SID_TYPE, WinAuthenticatedUserSid, WinBuiltinAdministratorsSid, WinBuiltinUsersSid,
    WinWorldSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ALL_ACCESS, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    FILE_LIST_DIRECTORY, FILE_NAME_OPENED, GetFileInformationByHandle, GetFinalPathNameByHandleW,
    QueryDosDeviceW, READ_CONTROL, SYNCHRONIZE, VOLUME_NAME_NT,
};
use windows_sys::Win32::System::Pipes::ImpersonateNamedPipeClient;
use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcess, OpenProcessToken, OpenThreadToken,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

/// With which account and which rights the other end was opened. Windows itself says it, not that end.
fn token(pipe: &File) -> Option<OwnedHandle> {
    let mut token = std::ptr::null_mut();
    // SAFETY: the handle is valid. Between the two calls this thread impersonates the other end, only so Windows can say who it is.
    let ok = unsafe {
        if ImpersonateNamedPipeClient(pipe.as_raw_handle()) == 0 {
            return None;
        }
        let ok = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token);
        // Carrying on as someone else would be worse than stopping.
        if RevertToSelf() == 0 {
            std::process::abort();
        }
        ok
    };
    // SAFETY: the handle has just been created and no one else owns it.
    (ok != 0).then(|| unsafe { OwnedHandle::from_raw_handle(token) })
}

/// Something Windows knows about the account, in a buffer with the alignment of its structures.
fn about(token: &OwnedHandle, what: TOKEN_INFORMATION_CLASS) -> Option<Vec<u64>> {
    let (mut len, none) = (0, std::ptr::null_mut());
    // SAFETY: the first call only says the size, and the second fills a buffer that has it.
    unsafe {
        GetTokenInformation(token.as_raw_handle(), what, none, 0, &mut len);
        let mut out = vec![0u64; (len as usize).div_ceil(8)];
        let to = out.as_mut_ptr().cast();
        let ok = GetTokenInformation(token.as_raw_handle(), what, to, len, &mut len);
        (ok != 0 && !out.is_empty()).then_some(out)
    }
}

/// The number of one of the groups every Windows has.
struct Group([u64; SECURITY_MAX_SID_SIZE.div_ceil(8) as usize]);

impl Group {
    fn new(which: WELL_KNOWN_SID_TYPE) -> Option<Self> {
        let out = Self(Default::default());
        let mut size = size_of_val(&out.0) as u32;
        // SAFETY: the buffer has the largest size a group's number can have.
        let ok = unsafe { CreateWellKnownSid(which, std::ptr::null_mut(), out.sid(), &mut size) };
        (ok != 0).then_some(out)
    }

    fn sid(&self) -> PSID {
        self.0.as_ptr().cast_mut().cast()
    }

    fn is(&self, sid: PSID) -> bool {
        // SAFETY: both are numbers Windows has just handed over.
        unsafe { EqualSid(self.sid(), sid) != 0 }
    }
}

/// Whether the rights of this group count for this account. Without a token, it is this program's.
fn is_member(token: Option<&OwnedHandle>, which: WELL_KNOWN_SID_TYPE) -> bool {
    let token = token.map_or(std::ptr::null_mut(), AsRawHandle::as_raw_handle);
    let mut is_member = 0;
    // SAFETY: the group lives during the call. A null token means this program's.
    let mut ask =
        |group: Group| unsafe { CheckTokenMembership(token, group.sid(), &mut is_member) };
    Group::new(which).is_some_and(|group| ask(group) != 0) && is_member != 0
}

/// Whether this user opened the program as administrator. Belonging to the group is not enough: without the Windows confirmation, the program runs without that right.
fn is_elevated(token: Option<&OwnedHandle>) -> bool {
    is_member(token, WinBuiltinAdministratorsSid)
}

/// Whether the account belongs to the administrators, also while the program is without that right. Then Windows leaves the group on the list, only without it opening anything.
fn is_manager(token: &OwnedHandle) -> bool {
    let (Some(group), Some(all)) = (
        Group::new(WinBuiltinAdministratorsSid),
        about(token, TokenGroups),
    ) else {
        return false;
    };
    // SAFETY: Windows filled the buffer with this structure, and the count says how many come after it.
    let all = unsafe {
        let all = all.as_ptr().cast::<TOKEN_GROUPS>();
        let first = (&raw const (*all).Groups).cast();
        std::slice::from_raw_parts::<windows_sys::Win32::Security::SID_AND_ATTRIBUTES>(
            first,
            (*all).GroupCount as usize,
        )
    };
    all.iter().any(|one| group.is(one.Sid))
}

/// The number of the account, as Windows writes it.
fn user(token: &OwnedHandle) -> Option<Vec<u8>> {
    let user = about(token, TokenUser)?;
    // SAFETY: Windows filled the buffer with this structure, and the pointer it carries points inside it.
    let sid = unsafe {
        let sid = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize)
    };
    Some(sid.to_vec())
}

pub fn owner(pipe: &File) -> Option<u64> {
    Some(hash(&user(&token(pipe)?)?))
}

/// Whether this process belongs to the same account as this program. What Windows doesn't let us ask about is of another one.
pub fn is_ours(process: u32) -> bool {
    let of = |process: HANDLE| {
        let mut token = std::ptr::null_mut();
        // SAFETY: the process is open during the call, and the handle that comes out gets a single owner.
        let token = unsafe {
            let ok = OpenProcessToken(process, TOKEN_QUERY, &mut token);
            (ok != 0).then(|| OwnedHandle::from_raw_handle(token))
        };
        user(&token?)
    };
    // SAFETY: the calls only open the process, and what they open gets a single owner.
    let (own, other) = unsafe {
        let other = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if other.is_null() {
            return false;
        }
        (GetCurrentProcess(), OwnedHandle::from_raw_handle(other))
    };
    of(own).is_some_and(|own| of(other.as_raw_handle()) == Some(own))
}

pub fn is_admin(pipe: &File) -> bool {
    token(pipe).is_some_and(|token| is_elevated(Some(&token)))
}

/// What it takes to see what is in a folder. The first right would be enough, but every program asks for the two together, and with only one the folder doesn't open in any of them.
const LIST: u32 = FILE_LIST_DIRECTORY | SYNCHRONIZE;
/// With this prefix Windows takes the path as it is written.
const LITERAL: &str = r"\\?\";
const SLASH: u16 = b'\\' as u16;

/// Where the opened folder really is, with the disk by the name the system gives it. The one with a letter does not exist for disks that some programs mount.
fn real_path(folder: &File) -> Option<Vec<u16>> {
    let mut out = vec![0u16; 512];
    loop {
        // SAFETY: the handle is valid and the size given is that of the buffer.
        let len = unsafe {
            GetFinalPathNameByHandleW(
                folder.as_raw_handle(),
                out.as_mut_ptr(),
                out.len() as u32,
                FILE_NAME_OPENED | VOLUME_NAME_NT,
            )
        } as usize;
        match len {
            0 => return None,
            len if len < out.len() => {
                out.truncate(len);
                return Some(out);
            }
            // It did not fit, and the size it needs came back.
            len => out.resize(len + 1, 0),
        }
    }
}

/// The name the system gives to the disk of this letter, such as `\Device\HarddiskVolume3`.
fn device(letter: &[u16]) -> Option<Vec<u16>> {
    let letter: Vec<u16> = letter.iter().copied().chain([0]).collect();
    let mut out = [0u16; 512];
    // SAFETY: the name ends in zero and the size given is that of the buffer.
    let len =
        unsafe { QueryDosDeviceW(letter.as_ptr(), out.as_mut_ptr(), out.len() as u32) } as usize;
    let end = out[..len].iter().position(|unit| *unit == 0)?;
    (end > 0).then(|| out[..end].to_vec())
}

/// Who says the number of the permissions an opened folder has now.
type Numbers<'a> = &'a dyn Fn(&File) -> Option<u32>;

/// The NTFS disks that have already been asked, by letter. They only stay open while there are folders to ask about.
#[derive(Default)]
struct Guards(RefCell<HashMap<u16, Volume>>);

impl Guards {
    /// Only the disk knows it, by the record of the folder.
    fn number(&self, letter: u16, folder: &File) -> Option<u32> {
        let mut about = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is valid and the structure is only filled in.
        let ok = unsafe { GetFileInformationByHandle(folder.as_raw_handle(), &mut about) };
        let record = (about.nFileIndexHigh as u64) << 32 | about.nFileIndexLow as u64;
        let mut open = self.0.borrow_mut();
        let volume = match open.entry(letter) {
            Entry::Occupied(volume) => volume.into_mut(),
            Entry::Vacant(place) => {
                place.insert(Volume::open(char::from_u32(letter.into())?).ok()?)
            }
        };
        let raw = volume.record(record & RECORD_MASK).ok()??;
        (ok != 0).then_some(Record::parse(&raw)?.guard)
    }
}

/// The permissions of a folder, if it is still where the index says and they have this number, when it matters. In the meantime someone may have put in its place a way to another folder, and the answer about that one would count for this one.
fn permissions(folder: &[u16], number: Option<(u32, Numbers)>) -> Option<Vec<u64>> {
    // Nothing makes the service go to another computer.
    if folder.starts_with(&[SLASH, SLASH]) {
        return None;
    }
    let path: Vec<u16> = LITERAL
        .encode_utf16()
        .chain(folder.iter().copied())
        .collect();
    let opened = File::options()
        .access_mode(READ_CONTROL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(OsString::from_wide(&[&path[..], &[SLASH]].concat()))
        .ok()?;
    let end = folder.iter().position(|unit| *unit == SLASH);
    let (letter, rest) = folder.split_at(end.unwrap_or(folder.len()));
    let mut place = device(letter)?;
    place.extend(if rest.is_empty() { &[SLASH] } else { rest });
    if real_path(&opened)? != place {
        return None;
    }
    let is_it = || number.is_none_or(|(number, now)| now(&opened) == Some(number));
    if !is_it() {
        return None;
    }
    let what = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let (mut len, none) = (0, std::ptr::null_mut());
    // SAFETY: the first call only says the size, and the second fills a buffer that has it.
    let security = unsafe {
        GetKernelObjectSecurity(opened.as_raw_handle(), what, none, 0, &mut len);
        let mut security = vec![0u64; (len as usize).div_ceil(8)];
        let to = security.as_mut_ptr().cast();
        let ok = GetKernelObjectSecurity(opened.as_raw_handle(), what, to, len, &mut len);
        (ok != 0).then_some(security)
    }?;
    is_it().then_some(security)
}

/// Whether these permissions let the account see what is in the folder.
fn lets_in(security: &[u64], token: &OwnedHandle) -> bool {
    let rights = GENERIC_MAPPING {
        GenericRead: FILE_GENERIC_READ,
        GenericWrite: FILE_GENERIC_WRITE,
        GenericExecute: FILE_GENERIC_EXECUTE,
        GenericAll: FILE_ALL_ACCESS,
    };
    let mut used = [0u64; 16];
    let (mut used_len, mut granted, mut is_fine) = (size_of_val(&used) as u32, 0, 0);
    // SAFETY: the permissions came from Windows, the token is an impersonation one, and the sizes are those of the buffers.
    let ok = unsafe {
        AccessCheck(
            security.as_ptr().cast_mut().cast(),
            token.as_raw_handle(),
            LIST,
            &rights,
            used.as_mut_ptr().cast(),
            &mut used_len,
            &mut granted,
            &mut is_fine,
        )
    };
    ok != 0 && is_fine != 0
}

/// Whether the account can see what is in this folder. The folder is opened only to read its permissions, and one that does not open even for that is shown to no one.
fn can_list(token: &OwnedHandle, folder: &[u16]) -> bool {
    permissions(folder, None).is_some_and(|security| lets_in(&security, token))
}

/// Whether the account gets to this folder by opening one by one those before it, as someone looking for it does.
fn is_reached(token: &OwnedHandle, folder: &str, known: &mut HashMap<String, bool>) -> bool {
    let ends = folder.match_indices('\\').map(|(at, _)| &folder[..at]);
    ends.chain([folder]).all(|folder| {
        let look = || can_list(token, &to_utf16(folder.as_bytes()));
        *known.entry(folder.to_owned()).or_insert_with(look)
    })
}

/// What says, one folder at a time, what this account can see.
pub fn sight(pipe: &File) -> Option<Sight> {
    let token = token(pipe)?;
    if is_manager(&token) {
        return Some(Box::new(move |folder| {
            can_list(&token, &to_utf16(folder.as_bytes()))
        }));
    }
    let known = RefCell::default();
    Some(Box::new(move |folder| {
        is_reached(&token, folder, &mut known.borrow_mut())
    }))
}

/// What the searches of whoever is at this end must not show. An administrator sees everything.
pub fn gate(pipe: &File) -> Option<Gate> {
    let Some(token) = token(pipe) else {
        // Without knowing who it is, it can't see anything.
        return Some(Box::new(|places| vec![Some(false); places.len()]));
    };
    if is_manager(&token) {
        return None;
    }
    // The folders without a number that everyone can open are not asked about, except the root, and "everyone" there are the users.
    let is_user = is_member(Some(&token), WinBuiltinUsersSid);
    Some(Box::new(move |places| {
        let guards = Guards::default();
        let answer = |place: &Place| {
            let path = to_utf16(&place.path);
            let security = match place.guard {
                0 if !is_user => return Some(false),
                0 => permissions(&path, None),
                number => {
                    let letter = *path.first()?;
                    permissions(
                        &path,
                        Some((number, &|folder| guards.number(letter, folder))),
                    )
                }
            }?;
            Some(lets_in(&security, &token))
        };
        places.iter().map(answer).collect()
    }))
}

/// Whether some user of the computer may not be able to see what is in this folder, given by its literal path. In doubt it is a yes, which only means the question has to be asked for each one.
pub fn is_shut(folder: &[u16]) -> bool {
    let start = LITERAL.encode_utf16().count();
    let security = folder.get(start..).and_then(|path| permissions(path, None));
    security.is_none_or(|security| !is_for_all(&security))
}

fn is_for_all(security: &[u64]) -> bool {
    let everyone = [WinWorldSid, WinAuthenticatedUserSid, WinBuiltinUsersSid].map(Group::new);
    let (mut is_there, mut list, mut is_default) = (0, std::ptr::null_mut::<ACL>(), 0);
    let security = security.as_ptr().cast_mut().cast();
    // SAFETY: the permissions came from Windows, and the list it hands over is inside them.
    let ok =
        unsafe { GetSecurityDescriptorDacl(security, &mut is_there, &mut list, &mut is_default) };
    if ok == 0 {
        return false;
    }
    if is_there == 0 || list.is_null() {
        // Without a list, there is nothing to keep anyone out.
        return true;
    }
    let mut is_open = false;
    // SAFETY: the list is whole, as Windows handed it over.
    for at in 0..unsafe { (*list).AceCount } as u32 {
        let mut entry = std::ptr::null_mut();
        // SAFETY: the position exists, and the entry points inside the list. All of them start with the same header.
        let (kind, flags) = unsafe {
            if GetAce(list, at, &mut entry) == 0 {
                return false;
            }
            let head = &*entry.cast::<ACE_HEADER>();
            (head.AceType as u32, head.AceFlags as u32)
        };
        if flags & INHERIT_ONLY_ACE != 0 {
            continue;
        }
        // One that refuses, or that depends on something else, may be about anyone.
        if kind != ACCESS_ALLOWED_ACE_TYPE {
            return false;
        }
        // SAFETY: an entry of this kind has this structure, with the account's number at the end.
        let (mask, sid) = unsafe {
            let allowed = entry.cast::<ACCESS_ALLOWED_ACE>();
            (
                (*allowed).Mask,
                (&raw const (*allowed).SidStart).cast_mut().cast(),
            )
        };
        let is_enough = mask & LIST == LIST || mask & (GENERIC_READ | GENERIC_ALL) != 0;
        is_open |= is_enough && everyone.iter().flatten().any(|group| group.is(sid));
    }
    is_open
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipe::{Access, Listener, connect, wide};
    use std::io::{Read, Write};
    use std::path::{Path, PathBuf};
    use windows_sys::Win32::Security::{
        DuplicateTokenEx, SecurityImpersonation, TOKEN_DUPLICATE, TokenImpersonation,
    };
    use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;

    /// Only the system gets in, and whoever is here can still delete it.
    const CLOSED: &str = "D:P(A;;GA;;;SY)(A;;0x130000;;;AU)";
    const OPEN: &str = "D:P(A;;GA;;;SY)(A;;GA;;;AU)";

    /// A folder only for this test, deleted at the end. One at a time, because not even the test can look inside the closed ones.
    struct Base {
        base: PathBuf,
        made: Vec<PathBuf>,
    }

    impl Base {
        fn new(name: &str) -> Self {
            let base = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&base).unwrap();
            // Windows may give the temporary folder with short names, and the index never has those.
            let base = std::fs::canonicalize(base).unwrap();
            let base = base.to_str().unwrap().trim_start_matches(LITERAL).into();
            Self {
                base,
                made: Vec::new(),
            }
        }

        fn make(&mut self, name: &str, access: &str) -> String {
            let folder = self.base.join(name);
            let access = Access::new(access).unwrap();
            let path = wide(folder.to_str().unwrap());
            // SAFETY: the path ends in zero and the permissions live during the call.
            let ok = unsafe { CreateDirectoryW(path.as_ptr(), &access.attributes()) };
            assert_ne!(ok, 0, "{name}");
            self.made.push(folder);
            self.path(name)
        }

        fn path(&self, name: &str) -> String {
            self.base.join(name).to_str().unwrap().to_owned()
        }
    }

    impl Drop for Base {
        fn drop(&mut self) {
            for folder in self.made.iter().rev() {
                if std::fs::remove_dir(folder).is_err() {
                    // Its owner can always give the permissions back.
                    let mut icacls = std::process::Command::new("icacls");
                    _ = icacls.arg(folder).arg("/reset").output();
                    _ = std::fs::remove_dir(folder);
                }
            }
            _ = std::fs::remove_dir(&self.base);
        }
    }

    fn units(path: &str) -> Vec<u16> {
        to_utf16(path.as_bytes())
    }

    /// The account the tests run with, in the form the service gets it from the pipe.
    fn own() -> OwnedHandle {
        let (mut own, mut copy) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: the handles are only filled in, and each one gets a single owner.
        unsafe {
            let what = TOKEN_QUERY | TOKEN_DUPLICATE;
            assert_ne!(OpenProcessToken(GetCurrentProcess(), what, &mut own), 0);
            let own = OwnedHandle::from_raw_handle(own);
            let ok = DuplicateTokenEx(
                own.as_raw_handle(),
                TOKEN_QUERY,
                std::ptr::null(),
                SecurityImpersonation,
                TokenImpersonation,
                &mut copy,
            );
            assert_ne!(ok, 0);
            OwnedHandle::from_raw_handle(copy)
        }
    }

    /// Whoever cannot open a folder cannot learn through us what happened in it, even if they own another one.
    #[test]
    fn closed_folder_is_not_seen_by_who_may_not() {
        let mut base = Base::new("vista");
        let (open, closed) = (base.make("aberta", OPEN), base.make("fechada", CLOSED));
        let name = format!(r"\\.\pipe\snout-teste-vista-{}", std::process::id());
        let mut listener = Listener::new(&name).unwrap();
        let mut window = connect(&name).unwrap();
        let mut stream = listener.accept().unwrap();
        window.write_all(&[1]).unwrap();
        stream.read_exact(&mut [0]).unwrap();
        assert_eq!(is_admin(&stream), is_elevated(None));
        let sees = sight(&stream).unwrap();
        assert!(sees(&open));
        assert!(!sees(&closed));
        assert!(!sees(&base.path("que não existe")));
        assert!(sees(&std::env::var("SystemDrive").unwrap()));
        // Whoever belongs to the administrators sees everything, also without having opened the program as one.
        assert_eq!(gate(&stream).is_none(), is_manager(&own()));
        assert!(!is_elevated(None) || is_manager(&own()));
    }

    /// An open folder inside a closed one is only found by who already knew where it was.
    #[test]
    fn folder_inside_a_closed_one_is_not_reached() {
        let mut base = Base::new("caminho");
        // Letting whoever is here create inside does not let them see what is there.
        let closed = base.make("fechada", "D:P(A;;GA;;;SY)(A;;0x130004;;;AU)");
        let inner = base.make(r"fechada\aberta", OPEN);
        let token = own();
        assert!(can_list(&token, &units(&inner)));
        assert!(!can_list(&token, &units(&closed)));
        let mut known = HashMap::new();
        assert!(!is_reached(&token, &inner, &mut known));
        assert!(is_reached(&token, base.base.to_str().unwrap(), &mut known));
    }

    /// One answer serves for all the folders with the same number, so it can't come from one that has another. Not even if it changes while the permissions are read.
    #[test]
    fn permissions_only_count_with_the_right_number() {
        let mut base = Base::new("numero");
        let open = units(&base.make("aberta", OPEN));
        assert!(permissions(&open, Some((7, &|_| Some(7)))).is_some());
        assert!(permissions(&open, Some((7, &|_| Some(8)))).is_none());
        assert!(permissions(&open, Some((7, &|_| None))).is_none());
        let times = std::cell::Cell::new(0);
        let changes = |_: &File| {
            times.set(times.get() + 1);
            Some(6 + times.get())
        };
        assert!(permissions(&open, Some((7, &changes))).is_none());
        assert_eq!(times.get(), 2);
    }

    #[test]
    #[ignore = "needs an administrator"]
    fn number_of_the_disk_is_that_of_the_permissions() {
        let mut base = Base::new("disco");
        let guards = Guards::default();
        let number = |path: &str| {
            let path = units(path);
            let seen = std::cell::Cell::new(None);
            let see = |folder: &File| {
                seen.set(guards.number(path[0], folder));
                seen.get()
            };
            permissions(&path, Some((0, &see)));
            seen.get()
        };
        let [a, b] = ["a", "b"].map(|name| number(&base.make(name, OPEN)).unwrap());
        let c = number(&base.make("c", CLOSED)).unwrap();
        assert!(a != 0 && c != 0);
        assert_eq!(a, b);
        assert_ne!(a, c);
        // The number changes with the permissions.
        std::fs::remove_dir(base.path("a")).unwrap();
        assert_eq!(number(&base.make("a", CLOSED)), Some(c));
    }

    /// With a closed folder replaced by a way to an open one, the answer would be about the wrong one.
    #[test]
    fn way_to_another_folder_does_not_answer_for_it() {
        let mut base = Base::new("desvio");
        base.make("outra", OPEN);
        let inner = base.make(r"outra\dentro", OPEN);
        let way = base.base.join("caminho");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&way, Path::new(&base.path("outra"))])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        base.made.push(way);
        assert!(std::fs::read_dir(base.path(r"caminho\dentro")).is_ok());
        assert!(permissions(&units(&inner), None).is_some());
        assert!(permissions(&units(&base.path(r"caminho\dentro")), None).is_none());
        // Nor does the service go to another computer to ask.
        assert!(permissions(&units(r"\\localhost\c$\Windows"), None).is_none());
    }

    /// On disks without those numbers only the folders with this note are asked about.
    #[test]
    fn only_what_every_user_opens_goes_without_the_note() {
        let mut base = Base::new("nota");
        for (at, (access, is_noted)) in [
            (OPEN, false),
            (CLOSED, true),
            ("D:P(A;;GA;;;SY)(A;;0x1200a9;;;BU)", false),
            ("D:P(A;;GA;;;SY)(A;;GR;;;WD)", false),
            // Refused to someone.
            ("D:P(D;;0x1;;;BG)(A;;GA;;;AU)", true),
            // Only for what is going to be inside.
            ("D:P(A;;GA;;;SY)(A;OICIIO;GA;;;AU)(A;;0x130000;;;AU)", true),
            // The list alone, which no program asks for on its own.
            ("D:P(A;;GA;;;SY)(A;;0x30001;;;AU)", true),
            // A list with nobody in it closes the folder, and no list at all opens it.
            ("D:P", true),
            ("D:NO_ACCESS_CONTROL", false),
        ]
        .into_iter()
        .enumerate()
        {
            let path = base.make(&at.to_string(), access);
            let literal = units(&format!("{LITERAL}{path}"));
            assert_eq!(is_shut(&literal), is_noted, "{access}");
        }
        assert!(is_shut(&units(&format!("{LITERAL}{}", base.path("sumiu")))));
        assert!(is_shut(&units("C:")));
    }
}
