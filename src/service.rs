//! O serviço do Windows: registrar, retirar e rodar.
//!
//! Ele roda como SYSTEM, porque só assim lê um volume direto. Por isso o executável fica em Arquivos de Programas e o índice numa pasta ao lado, fechada para usuários comuns: quem pudesse trocar um dos dois ganharia o computador, e quem lesse o índice veria os nomes dos arquivos de todo mundo.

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
/// Argumento com que o Windows chama o executável.
pub const ARGUMENT: &str = "service";
pub const DATA: &str = "data";
pub const INDEX: &str = "index.snout";
pub const LOG: &str = "service.log";
const LOG_LIMIT: u64 = 256 << 10;
const PATIENCE: Duration = Duration::from_secs(30);

static ENGINE: OnceLock<Engine<Disks>> = OnceLock::new();
static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
static STATUS: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
/// Pediram para parar. Fica anotado aqui porque o pedido pode chegar antes de o motor existir.
static STOPPING: AtomicBool = AtomicBool::new(false);

/// Acrescenta uma linha ao registro. Sem onde escrever, a linha se perde: não há a quem reclamar.
fn log(text: &str) {
    let Some(path) = LOG_PATH.get() else { return };
    let mut now = SYSTEMTIME::default();
    // SAFETY: a função só preenche a estrutura.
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

/// Mantém o índice em `folder` e atende as janelas até alguém pedir para parar.
fn attend(folder: &Path) -> io::Result<()> {
    let path = folder.join(LOG);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT) {
        _ = std::fs::remove_file(&path);
    }
    _ = LOG_PATH.set(path);
    // O canal vem antes do índice, para a janela saber que o serviço existe e está trabalhando.
    let mut listener = Listener::new(PIPE)?;
    let engine = ENGINE.get_or_init(|| Engine::new(folder.join(INDEX), Disks::new(folder), log));
    std::thread::spawn(move || {
        loop {
            match listener.accept() {
                Ok(mut stream) => {
                    // Uma janela que fecha no meio de uma resposta não é problema do serviço.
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

/// Faz o papel do serviço no terminal, para testar sem instalar.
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
    // SAFETY: o identificador veio do registro do serviço e vale enquanto o processo existir.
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
    // SAFETY: o nome termina em zero e `control` vive tanto quanto o processo.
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

/// Entrega o processo ao gerenciador de serviços. Só funciona quando é ele quem chama.
pub fn run() -> io::Result<()> {
    let mut name = wide(NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_mut_ptr(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: a tabela termina numa entrada vazia e vive durante a chamada, que só volta quando o serviço para.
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
        // SAFETY: nomes nulos querem dizer esta máquina e o banco de serviços em uso.
        Self::new(unsafe {
            OpenSCManagerW(
                std::ptr::null(),
                std::ptr::null(),
                SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE,
            )
        })
    }

    /// `None` se o serviço não estiver instalado.
    fn service(&self) -> io::Result<Option<Self>> {
        // SAFETY: o identificador é válido e o nome termina em zero.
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
        // SAFETY: o buffer é a própria estrutura, com o tamanho dela.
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
        // SAFETY: o identificador é válido e a estrutura só é preenchida.
        match check(unsafe { ControlService(self.0, SERVICE_CONTROL_STOP, &mut status) }) {
            Err(e) if is_code(&e, ERROR_SERVICE_NOT_ACTIVE) => Ok(()),
            Err(e) => Err(e),
            Ok(()) => self.wait(SERVICE_STOPPED),
        }
    }

    fn start(&self) -> io::Result<()> {
        // SAFETY: o identificador é válido e não há argumentos.
        match check(unsafe { StartServiceW(self.0, 0, std::ptr::null()) }) {
            Err(e) if !is_code(&e, ERROR_SERVICE_ALREADY_RUNNING) => Err(e),
            _ => self.wait(SERVICE_RUNNING),
        }
    }

    fn configure<T>(&self, what: SERVICE_CONFIG, value: &T) -> io::Result<()> {
        // SAFETY: cada chamada abaixo passa a estrutura que corresponde a `what`.
        check(unsafe { ChangeServiceConfig2W(self.0, what, (&raw const *value).cast()) })
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: o identificador é nosso e não é usado depois daqui.
        unsafe { CloseServiceHandle(self.0) };
    }
}

/// Desliga o serviço, se ele existir.
pub fn halt() -> io::Result<()> {
    match Handle::manager()?.service()? {
        Some(service) => service.stop(),
        None => Ok(()),
    }
}

/// Liga de novo um serviço já registrado.
pub fn resume() -> io::Result<()> {
    match Handle::manager()?.service()? {
        Some(service) => service.start(),
        None => Ok(()),
    }
}

/// Desliga e retira o serviço da lista do Windows.
pub fn unregister() -> io::Result<()> {
    if let Some(service) = Handle::manager()?.service()? {
        service.stop()?;
        // SAFETY: o identificador é válido.
        check(unsafe { DeleteService(service.0) })?;
    }
    Ok(())
}

/// Registra o serviço, ou acerta o que já existe, e liga.
pub fn register(program: &Path) -> io::Result<()> {
    let manager = Handle::manager()?;
    let old = manager.service()?;
    // As aspas importam: sem elas, o Windows tentaria antes um C:\Program.exe.
    let command = format!("\"{}\" {ARGUMENT}", program.display());
    let (command, title) = (wide(&command), wide(text().service));
    let none = std::ptr::null();
    let service = match old {
        Some(service) => {
            // SAFETY: os textos terminam em zero e o identificador é válido. Nulo mantém o que já estava.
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
        // SAFETY: os textos terminam em zero. Conta nula quer dizer SYSTEM.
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
    // Por padrão o Windows só religa um serviço que caiu, e não um que parou avisando de um erro.
    let always = SERVICE_FAILURE_ACTIONS_FLAG {
        fFailureActionsOnNonCrashFailures: 1,
    };
    service.configure(SERVICE_CONFIG_FAILURE_ACTIONS_FLAG, &always)?;
    // De tudo que o SYSTEM pode, o serviço só precisa abrir o volume. O resto dos privilégios é retirado do processo.
    let mut privileges = wide("SeChangeNotifyPrivilege\0");
    let privileges = SERVICE_REQUIRED_PRIVILEGES_INFOW {
        pmszRequiredPrivileges: privileges.as_mut_ptr(),
    };
    service.configure(SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO, &privileges)?;
    service.start()
}
