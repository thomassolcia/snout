//! The Windows service: register, remove and run.
//!
//! It runs as SYSTEM, because only then can it read a volume directly. That is why the executable lives in Program Files and the index in a folder beside it, closed to ordinary users: whoever could replace either of the two would own the computer, and whoever read the index would see the names of everyone's files.

use crate::disks::Disks;
use crate::pipe::{Listener, wide};
use crate::protocol::PIPE;
use crate::server::Engine;
use crate::text::text;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_CALL_NOT_IMPLEMENTED, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST,
    ERROR_SERVICE_NOT_ACTIVE, ERROR_SERVICE_REQUEST_TIMEOUT, NO_ERROR, SYSTEMTIME,
};
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

const NAME: &str = "snout";
/// Argument with which Windows calls the executable.
pub const ARGUMENT: &str = "service";
pub const DATA: &str = "data";
pub const INDEX: &str = "index.snout";
pub const LOG: &str = "service.log";
const LOG_LIMIT: u64 = 256 << 10;
const PATIENCE: Duration = Duration::from_secs(30);

static ENGINE: OnceLock<Engine<Disks>> = OnceLock::new();
static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
static STATUS: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
/// A stop was requested. It is noted here because the request can arrive before the engine exists.
static STOPPING: AtomicBool = AtomicBool::new(false);

/// Adds a line to the log. With nowhere to write, the line is lost: there is no one to complain to.
fn log(text: &str) {
    let Some(path) = LOG_PATH.get() else { return };
    let mut now = SYSTEMTIME::default();
    // SAFETY: the function only fills the structure.
    unsafe { GetLocalTime(&mut now) };
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {text}\r\n",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    );
    let file = std::fs::File::options()
        .create(true)
        .append(true)
        .open(path);
    _ = file.and_then(|mut f| f.write_all(line.as_bytes()));
}

/// Keeps the index in `folder` and serves the windows until someone asks to stop.
fn attend(folder: &Path) -> io::Result<()> {
    let path = folder.join(LOG);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT) {
        _ = std::fs::remove_file(&path);
    }
    _ = LOG_PATH.set(path);
    // The pipe comes before the index, so the window knows the service exists and is working.
    let mut listener = Listener::new(PIPE)?;
    let engine = ENGINE.get_or_init(|| Engine::new(folder.join(INDEX), Disks::new(folder), log));
    std::thread::spawn(move || {
        loop {
            match listener.accept() {
                Ok(mut stream) => {
                    // A window that closes in the middle of an answer is not the service's problem.
                    let client = std::thread::Builder::new()
                        .stack_size(256 << 10)
                        .spawn(move || _ = engine.serve(&mut stream));
                    if let Err(e) = client {
                        log(&format!("could not serve a window: {e}"));
                    }
                }
                Err(e) => {
                    log(&format!("the pipe failed: {e}"));
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        }
    });
    if STOPPING.load(Ordering::SeqCst) {
        engine.stop();
    }
    engine.run();
    Ok(())
}

/// Plays the part of the service in the terminal, to test without installing.
pub fn attend_here(folder: &Path) -> io::Result<()> {
    attend(folder)
}

fn report(state: SERVICE_STATUS_CURRENT_STATE, error: u32) {
    let accepts = if state == SERVICE_RUNNING {
        SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
    } else {
        0
    };
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: accepts,
        dwWin32ExitCode: error,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 10_000,
    };
    // SAFETY: the handle came from registering the service and is valid while the process exists.
    unsafe { SetServiceStatus(STATUS.load(Ordering::Acquire), &status) };
}

unsafe extern "system" fn control(
    code: u32,
    _: u32,
    _: *mut core::ffi::c_void,
    _: *mut core::ffi::c_void,
) -> u32 {
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            report(SERVICE_STOP_PENDING, NO_ERROR);
            STOPPING.store(true, Ordering::SeqCst);
            if let Some(engine) = ENGINE.get() {
                engine.stop();
            }
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}

unsafe extern "system" fn service_main(_: u32, _: *mut windows_sys::core::PWSTR) {
    // SAFETY: the name ends in zero and `control` lives as long as the process.
    let handle = unsafe {
        RegisterServiceCtrlHandlerExW(wide(NAME).as_ptr(), Some(control), std::ptr::null())
    };
    if handle.is_null() {
        return;
    }
    STATUS.store(handle, Ordering::Release);
    let folder = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join(DATA)));
    let result = match folder {
        Some(folder) => {
            report(SERVICE_RUNNING, NO_ERROR);
            attend(&folder)
        }
        None => Err(io::Error::other("could not find the executable path")),
    };
    let code = match result {
        Ok(()) => NO_ERROR,
        Err(e) => {
            log(&format!("the service stopped: {e}"));
            e.raw_os_error().map_or(1, |e| e as u32)
        }
    };
    report(SERVICE_STOPPED, code);
}

/// Hands the process over to the service manager. Only works when the manager is the one calling.
pub fn run() -> io::Result<()> {
    let mut name = wide(NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_mut_ptr(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: the table ends in an empty entry and lives during the call, which only returns when the service stops.
    check(unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) })
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn is_code(error: &io::Error, code: u32) -> bool {
    error.raw_os_error() == Some(code as i32)
}

struct Handle(SC_HANDLE);

impl Handle {
    fn new(raw: SC_HANDLE) -> io::Result<Self> {
        if raw.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(raw))
        }
    }

    fn manager() -> io::Result<Self> {
        // SAFETY: null names mean this machine and the services database in use.
        Self::new(unsafe {
            OpenSCManagerW(
                std::ptr::null(),
                std::ptr::null(),
                SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE,
            )
        })
    }

    /// `None` if the service is not installed.
    fn service(&self) -> io::Result<Option<Self>> {
        // SAFETY: the handle is valid and the name ends in zero.
        let raw = unsafe { OpenServiceW(self.0, wide(NAME).as_ptr(), SERVICE_ALL_ACCESS) };
        match Self::new(raw) {
            Ok(service) => Ok(Some(service)),
            Err(e) if is_code(&e, ERROR_SERVICE_DOES_NOT_EXIST) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn state(&self) -> io::Result<SERVICE_STATUS_CURRENT_STATE> {
        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0;
        // SAFETY: the buffer is the structure itself, with its size.
        check(unsafe {
            QueryServiceStatusEx(
                self.0,
                SC_STATUS_PROCESS_INFO,
                (&raw mut status).cast(),
                size_of_val(&status) as u32,
                &mut needed,
            )
        })?;
        Ok(status.dwCurrentState)
    }

    fn wait(&self, state: SERVICE_STATUS_CURRENT_STATE) -> io::Result<()> {
        let start = Instant::now();
        while self.state()? != state {
            if start.elapsed() > PATIENCE {
                return Err(io::Error::from_raw_os_error(
                    ERROR_SERVICE_REQUEST_TIMEOUT as i32,
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn stop(&self) -> io::Result<()> {
        let mut status = SERVICE_STATUS::default();
        // SAFETY: the handle is valid and the structure is only filled.
        match check(unsafe { ControlService(self.0, SERVICE_CONTROL_STOP, &mut status) }) {
            Err(e) if is_code(&e, ERROR_SERVICE_NOT_ACTIVE) => Ok(()),
            Err(e) => Err(e),
            Ok(()) => self.wait(SERVICE_STOPPED),
        }
    }

    fn start(&self) -> io::Result<()> {
        // SAFETY: the handle is valid and there are no arguments.
        match check(unsafe { StartServiceW(self.0, 0, std::ptr::null()) }) {
            Err(e) if !is_code(&e, ERROR_SERVICE_ALREADY_RUNNING) => Err(e),
            _ => self.wait(SERVICE_RUNNING),
        }
    }

    fn configure<T>(&self, what: SERVICE_CONFIG, value: &T) -> io::Result<()> {
        // SAFETY: each call below passes the structure that corresponds to `what`.
        check(unsafe { ChangeServiceConfig2W(self.0, what, (&raw const *value).cast()) })
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and is not used after this.
        unsafe { CloseServiceHandle(self.0) };
    }
}

/// Stops the service, if it exists.
pub fn halt() -> io::Result<()> {
    match Handle::manager()?.service()? {
        Some(service) => service.stop(),
        None => Ok(()),
    }
}

/// Starts an already registered service again.
pub fn resume() -> io::Result<()> {
    match Handle::manager()?.service()? {
        Some(service) => service.start(),
        None => Ok(()),
    }
}

/// Stops the service and removes it from the Windows list.
pub fn unregister() -> io::Result<()> {
    if let Some(service) = Handle::manager()?.service()? {
        service.stop()?;
        // SAFETY: the handle is valid.
        check(unsafe { DeleteService(service.0) })?;
    }
    Ok(())
}

/// Registers the service, or fixes up the one that exists, and starts it.
pub fn register(program: &Path) -> io::Result<()> {
    let manager = Handle::manager()?;
    let old = manager.service()?;
    // The quotes matter: without them, Windows would first try a C:\Program.exe.
    let command = format!("\"{}\" {ARGUMENT}", program.display());
    let (command, title) = (wide(&command), wide(text().service));
    let none = std::ptr::null();
    let service = match old {
        Some(service) => {
            // SAFETY: the texts end in zero and the handle is valid. Null keeps what was already there.
            check(unsafe {
                ChangeServiceConfigW(
                    service.0,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    command.as_ptr(),
                    none,
                    std::ptr::null_mut(),
                    none,
                    none,
                    none,
                    title.as_ptr(),
                )
            })?;
            service
        }
        // SAFETY: the texts end in zero. A null account means SYSTEM.
        None => Handle::new(unsafe {
            CreateServiceW(
                manager.0,
                wide(NAME).as_ptr(),
                title.as_ptr(),
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_AUTO_START,
                SERVICE_ERROR_NORMAL,
                command.as_ptr(),
                none,
                std::ptr::null_mut(),
                none,
                none,
                none,
            )
        })?,
    };
    let mut body = wide(text().service_body);
    let description = SERVICE_DESCRIPTIONW {
        lpDescription: body.as_mut_ptr(),
    };
    service.configure(SERVICE_CONFIG_DESCRIPTION, &description)?;
    let mut restart = [SC_ACTION {
        Type: SC_ACTION_RESTART,
        Delay: 5_000,
    }; 3];
    let failure = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 24 * 60 * 60,
        cActions: restart.len() as u32,
        lpsaActions: restart.as_mut_ptr(),
        ..Default::default()
    };
    service.configure(SERVICE_CONFIG_FAILURE_ACTIONS, &failure)?;
    // By default Windows only restarts a service that crashed, and not one that stopped reporting an error.
    let always = SERVICE_FAILURE_ACTIONS_FLAG {
        fFailureActionsOnNonCrashFailures: 1,
    };
    service.configure(SERVICE_CONFIG_FAILURE_ACTIONS_FLAG, &always)?;
    // Of everything SYSTEM can do, the service only needs to open the volume. The other privileges are removed from the process.
    let mut privileges = wide("SeChangeNotifyPrivilege\0");
    let privileges = SERVICE_REQUIRED_PRIVILEGES_INFOW {
        pmszRequiredPrivileges: privileges.as_mut_ptr(),
    };
    service.configure(SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO, &privileges)?;
    service.start()
}
