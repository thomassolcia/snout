//! Opening another program. The standard library does this too, but on its own it would make Snout more than a tenth bigger.

use crate::pipe::wide;
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{
    HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::{
    DuplicateTokenEx, SID, SID_AND_ATTRIBUTES, SID_IDENTIFIER_AUTHORITY, SecurityAnonymous,
    SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel, TokenPrimary,
};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_sys::Win32::System::Diagnostics::Debug::{
    GetErrorMode, SEM_FAILCRITICALERRORS, SetErrorMode,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::SystemServices::{SE_GROUP_INTEGRITY, SECURITY_MANDATORY_LOW_RID};
use windows_sys::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CreateProcessAsUserW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
    GetExitCodeProcess, InitializeProcThreadAttributeList, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, SetPriorityClass, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

/// How much a process that reads other files may take up. A document made to fill up memory brings down only that process.
const MEMORY: usize = 1 << 30;

/// A program that cannot open, or an empty card reader, makes Windows put a warning on the screen and wait for someone to close it. After this the error goes back quietly to the caller, in this process and in the ones it opens.
pub fn keep_quiet() {
    // SAFETY: the call only changes what Windows does with this process's errors.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | GetErrorMode()) };
}

/// Enough to kill a process from another thread, as long as its owner has not let go of it.
pub type Grip = isize;

/// Kills the process without waiting for it.
///
/// # Safety
///
/// The owner must not have let go of the process yet, otherwise the handle may already belong to another.
pub unsafe fn cut(grip: Grip) {
    // SAFETY: the caller guarantees that the handle is still theirs, and a process that has already ended only makes the call fail.
    unsafe { TerminateProcess(grip as HANDLE, 1) };
}

/// This same program, to open another instance of it.
pub fn own() -> io::Result<PathBuf> {
    std::env::current_exe()
}

/// The input or output of this process as a file, which can move from one thread to another.
pub fn standard(stream: impl AsHandle) -> io::Result<File> {
    Ok(stream.as_handle().try_clone_to_owned()?.into())
}

/// This process is the one that reads the files, and yields to the others. Its helpers are born with the same priority.
pub fn become_sieve() {
    // SAFETY: the call only changes this process's priority.
    unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };
}

/// This process is a helper, and the Windows readers need COM.
pub fn become_hand() {
    // SAFETY: the call only prepares this thread, which lives until the process ends.
    unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
}

pub struct Process {
    handle: OwnedHandle,
    /// While it exists, the process may stay open.
    _cage: Option<OwnedHandle>,
    pub id: u32,
}

/// A process we talk to: it reads on its input what is written to `to`, and what it writes on its output arrives in `from`.
pub struct Talk {
    pub process: Process,
    pub to: File,
    pub from: File,
}

impl Process {
    pub fn start(program: &Path, arguments: &str) -> io::Result<Self> {
        Self::launch(program, arguments, [None, None], false)
    }

    /// Opens the program and sends `data` through its standard input. Only returns once it has read everything.
    pub fn feed(program: &Path, arguments: &str, data: &[u8]) -> io::Result<Self> {
        let (read, write) = pipe()?;
        let child = Self::launch(program, arguments, [Some(read), None], false)?;
        // Only fails if it has already ended, and then the number it exited with says more than this error.
        _ = File::from(write).write_all(data);
        Ok(child)
    }

    /// The same with whatever `pour` writes, from another thread, for when there is a lot of data or it takes a while to arrive.
    pub fn pour(
        program: &Path,
        arguments: &str,
        pour: impl FnOnce(File) + Send + 'static,
    ) -> io::Result<Self> {
        let (read, write) = pipe()?;
        let child = Self::launch(program, arguments, [Some(read), None], false)?;
        std::thread::spawn(move || pour(File::from(write)));
        Ok(child)
    }

    /// Opens the program to talk to it. With `is_caged`, it is going to handle anyone's files through libraries that are not ours: it writes nowhere of the user's, opens no other program, has a memory limit and ends along with whoever opened it.
    pub fn talk(program: &Path, arguments: &str, is_caged: bool) -> io::Result<Talk> {
        let ((input, to), (from, output)) = (pipe()?, pipe()?);
        let pipes = [Some(input), Some(output)];
        Ok(Talk {
            process: Self::launch(program, arguments, pipes, is_caged)?,
            to: to.into(),
            from: from.into(),
        })
    }

    fn launch(
        program: &Path,
        arguments: &str,
        pipes: [Option<OwnedHandle>; 2],
        is_caged: bool,
    ) -> io::Result<Self> {
        let mut line = wide(&format!("\"{}\" {arguments}", program.display()));
        let mut setup = STARTUPINFOEXW::default();
        setup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        let raw = |pipe: &Option<OwnedHandle>| {
            let pipe = pipe.as_ref();
            pipe.map_or(std::ptr::null_mut(), AsRawHandle::as_raw_handle)
        };
        let [input, output] = [raw(&pipes[0]), raw(&pipes[1])];
        let handles: Vec<HANDLE> = [input, output]
            .into_iter()
            .filter(|h| !h.is_null())
            .collect();
        let mut flags = EXTENDED_STARTUPINFO_PRESENT;
        if !handles.is_empty() {
            setup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            (setup.StartupInfo.hStdInput, setup.StartupInfo.hStdOutput) = (input, output);
            // Whoever talks to us has nothing to show in a terminal, and a console program would open one.
            flags |= CREATE_NO_WINDOW;
        }
        let cage = is_caged.then(cage).transpose()?;
        let cages: Vec<HANDLE> = cage.iter().map(AsRawHandle::as_raw_handle).collect();
        let token = is_caged.then(low_token).transpose()?;
        let mut extra = Extra::new()?;
        extra.add(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
        extra.add(PROC_THREAD_ATTRIBUTE_JOB_LIST, &cages)?;
        setup.lpAttributeList = extra.0.as_mut_ptr().cast();
        let mut out = PROCESS_INFORMATION::default();
        // It opens no window at all, but the Windows libraries only start working on a desktop that accepts it. The ordinary one accepts low-integrity processes, and another may not.
        let mut desktop = wide("winsta0\\default");
        if is_caged {
            setup.StartupInfo.lpDesktop = desktop.as_mut_ptr();
        }
        // SAFETY: the command line ends in zero and may be modified by the call. The lists in `extra` and the desktop's name live until it ends. The two returned handles are ours, and each gets a single owner. Without a token, the call uses this process's.
        unsafe {
            for handle in &handles {
                SetHandleInformation(*handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
            }
            let ok = CreateProcessAsUserW(
                raw(&token),
                std::ptr::null(),
                line.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                !handles.is_empty() as i32,
                flags,
                std::ptr::null(),
                std::ptr::null(),
                (&raw const setup).cast(),
                &mut out,
            );
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            drop(OwnedHandle::from_raw_handle(out.hThread));
            Ok(Self {
                handle: OwnedHandle::from_raw_handle(out.hProcess),
                _cage: cage,
                id: out.dwProcessId,
            })
        }
    }

    /// To wait for it along with other things.
    pub fn raw(&self) -> HANDLE {
        self.handle.as_raw_handle()
    }

    pub fn grip(&self) -> Grip {
        self.raw() as Grip
    }

    /// Kills without waiting for it.
    pub fn end(&self) {
        // SAFETY: it is ours, and is only let go when this structure is dropped.
        unsafe { cut(self.grip()) };
    }

    /// The number it exited with, or `None` if it is still open.
    pub fn result(&self) -> Option<u32> {
        let mut code = 0;
        // SAFETY: the handle is ours, and with a zero wait the first call only queries.
        unsafe {
            if WaitForSingleObject(self.raw(), 0) != WAIT_OBJECT_0 {
                return None;
            }
            GetExitCodeProcess(self.raw(), &mut code);
        }
        Some(code)
    }
}

/// A pipe: the end one reads from and the one written to. Whatever is born here only receives the one put in its list, otherwise the read would never reach the end.
fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: both ends are ours, and each gets a single owner.
    unsafe {
        if CreatePipe(&mut read, &mut write, std::ptr::null(), 0) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        ))
    }
}

/// What else to tell Windows about the process about to be born.
struct Extra(Vec<usize>);

impl Extra {
    fn new() -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: the first call only says the size, and the second fills a block of that size.
        unsafe {
            InitializeProcThreadAttributeList(std::ptr::null_mut(), 2, 0, &mut size);
            let mut list = vec![0usize; size.div_ceil(size_of::<usize>())];
            if InitializeProcThreadAttributeList(list.as_mut_ptr().cast(), 2, 0, &mut size) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(list))
        }
    }

    /// `handles` has to last until the process is born.
    fn add(&mut self, what: u32, handles: &[HANDLE]) -> io::Result<()> {
        if handles.is_empty() {
            return Ok(());
        }
        let (list, none) = (self.0.as_mut_ptr().cast(), std::ptr::null_mut());
        let (from, size) = (handles.as_ptr().cast(), size_of_val(handles));
        // SAFETY: the list was prepared in `new`, and the handles have the size passed.
        let ok = unsafe {
            UpdateProcThreadAttribute(list, 0, what as usize, from, size, none, std::ptr::null())
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Extra {
    fn drop(&mut self) {
        // SAFETY: the list was prepared in `new`.
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) };
    }
}

fn cage() -> io::Result<OwnedHandle> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    limits.ProcessMemoryLimit = MEMORY;
    // SAFETY: the object is ours, and the structure has the size passed.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(job);
        let size = size_of_val(&limits) as u32;
        let (what, from) = (
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
        );
        if SetInformationJobObject(job.as_raw_handle(), what, from, size) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

/// The same account as this process, with low integrity: reads what the user reads and writes nothing of theirs.
fn low_token() -> io::Result<OwnedHandle> {
    let mut low = SID {
        Revision: 1,
        SubAuthorityCount: 1,
        IdentifierAuthority: SID_IDENTIFIER_AUTHORITY {
            Value: [0, 0, 0, 0, 0, 16],
        },
        SubAuthority: [SECURITY_MANDATORY_LOW_RID as u32],
    };
    let label = TOKEN_MANDATORY_LABEL {
        Label: SID_AND_ATTRIBUTES {
            Sid: (&raw mut low).cast(),
            Attributes: SE_GROUP_INTEGRITY as u32,
        },
    };
    let need = TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ADJUST_DEFAULT | TOKEN_ASSIGN_PRIMARY;
    // SAFETY: both tokens are ours and each gets a single owner. The label points to `low`, which lives until the end.
    unsafe {
        let mut own = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), need, &mut own) == 0 {
            return Err(io::Error::last_os_error());
        }
        let own = OwnedHandle::from_raw_handle(own);
        let (from, mut token) = (own.as_raw_handle(), std::ptr::null_mut());
        let (none, how) = (std::ptr::null(), SecurityAnonymous);
        if DuplicateTokenEx(from, need, none, how, TokenPrimary, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let size = size_of_val(&label) as u32;
        let label = (&raw const label).cast();
        if SetTokenInformation(token.as_raw_handle(), TokenIntegrityLevel, label, size) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end_of(child: &Process) -> u32 {
        loop {
            if let Some(code) = child.result() {
                return code;
            }
            std::thread::yield_now();
        }
    }

    /// findstr only ends when the input reaches its end, and then tells whether it found it.
    #[test]
    fn data_arrives_whole_and_with_an_end() {
        let shell = std::env::var_os("ComSpec").unwrap();
        let mut data = b"linha qualquer\r\n".repeat(20_000);
        data.extend(b"a ultima\r\n");
        for (what, code) in [("ultima", 0), ("nenhuma", 1)] {
            let line = format!("/d /c findstr {what} >nul");
            let child = Process::feed(Path::new(&shell), &line, &data).unwrap();
            assert_eq!(end_of(&child), code, "{what}");
        }
        // Something that reads nothing cannot hang whoever sent it.
        let child = Process::feed(Path::new(&shell), "/d /c exit 3", &data).unwrap();
        assert_eq!(end_of(&child), 3);
    }

    #[test]
    fn talk_goes_back_and_forth() {
        let shell = std::env::var_os("ComSpec").unwrap();
        for is_caged in [false, true] {
            let line = "/d /c sort";
            // Caged it opens no other program, so the one answering is cmd itself.
            let line = if is_caged { "/d /q /k prompt $_" } else { line };
            let mut talk = Process::talk(Path::new(&shell), line, is_caged).unwrap();
            talk.to.write_all(b"echo dois\r\necho ano\r\n").unwrap();
            if is_caged {
                talk.to.write_all(b"exit 0\r\n").unwrap();
            }
            drop(talk.to);
            let mut out = String::new();
            io::Read::read_to_string(&mut talk.from, &mut out).unwrap();
            let words: Vec<&str> = out.split_whitespace().filter(|w| *w != "echo").collect();
            let wanted = if is_caged {
                ["dois", "ano"]
            } else {
                ["ano", "dois"]
            };
            assert_eq!(words, wanted);
            assert_eq!(end_of(&talk.process), 0);
        }
    }

    /// Whoever opens other files does not write to the user's, does not open other programs and is not left over after whoever opened it.
    #[test]
    fn caged_process_does_not_write_or_stay_behind() {
        let shell = std::env::var_os("ComSpec").unwrap();
        let folder = std::env::temp_dir().join(format!("snout-preso-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let there = folder.join("lido.txt");
        std::fs::write(&there, "pode ler").unwrap();
        for (line, is_caged, wanted) in [
            (format!("type {}", there.display()), true, "pode ler"),
            (format!("echo x>{}", folder.join("a").display()), false, ""),
            (format!("echo x>{}", folder.join("b").display()), true, ""),
            (
                format!("{} /c echo x", Path::new(&shell).display()),
                true,
                "",
            ),
        ] {
            let mut talk =
                Process::talk(Path::new(&shell), &format!("/d /c {line}"), is_caged).unwrap();
            drop(talk.to);
            let mut out = String::new();
            io::Read::read_to_string(&mut talk.from, &mut out).unwrap();
            assert_eq!(out.trim(), wanted, "{line}");
        }
        assert!(folder.join("a").exists() && !folder.join("b").exists());
        std::fs::remove_dir_all(&folder).unwrap();

        let talk = Process::talk(Path::new(&shell), "/d /k", true).unwrap();
        let copy = talk.process.handle.try_clone().unwrap();
        assert_eq!(talk.process.result(), None);
        let id = talk.process.id;
        drop(talk.process);
        let left = Process {
            handle: copy,
            _cage: None,
            id,
        };
        end_of(&left);
    }

    #[test]
    fn exit_code_reaches_whoever_opened_it() {
        let shell = std::env::var_os("ComSpec").unwrap();
        let child = Process::start(Path::new(&shell), "/c exit 7").unwrap();
        assert_eq!(end_of(&child), 7);
        // This one would stay open waiting for someone to type.
        let child = Process::start(Path::new(&shell), "/d /c pause").unwrap();
        child.end();
        assert_eq!(end_of(&child), 1);
        assert!(Process::start(Path::new(r"C:\não existe.exe"), "").is_err());
    }
}
