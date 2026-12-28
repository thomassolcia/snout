//! O serviço do Windows: instalar, remover e rodar.
//!
//! Ele roda como SYSTEM, porque só assim lê um volume direto. Por isso o executável fica em Arquivos de Programas e o índice numa pasta ao lado, fechada para usuários comuns: quem pudesse trocar um dos dois ganharia o computador, e quem lesse o índice veria os nomes dos arquivos de todo mundo.

use crate::pipe::{Access, Listener, wide};
use crate::protocol::PIPE;
use crate::server::Engine;
use crate::volume::Disks;
use std::ffi::OsString;
use std::io::{self, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_CALL_NOT_IMPLEMENTED, ERROR_SERVICE_ALREADY_RUNNING,
    ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_NOT_ACTIVE, NO_ERROR, SYSTEMTIME,
};
use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath};

const NAME: &str = "snout";
/// Pasta em Arquivos de Programas e nome que a pessoa vê.
const FOLDER: &str = "Snout";
const TITLE: &str = "Snout (file search)";
const DESCRIPTION: &str =
    "Keeps the file index up to date and answers searches from the Snout window.";
/// Argumento com que o Windows chama o executável.
pub const ARGUMENT: &str = "service";
const PROGRAMS: [&str; 2] = ["snout.exe", "snout-service.exe"];
const DATA: &str = "data";
const INDEX: &str = "index.snout";
const LOG: &str = "service.log";
const LOG_LIMIT: u64 = 256 << 10;
/// Acesso total para o sistema e administradores, e nenhum para os outros.
const DATA_ACCESS: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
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
    let engine = ENGINE.get_or_init(|| Engine::new(folder.join(INDEX), Disks::new(), log));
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
                return Err(io::Error::other("the service did not respond in time"));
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

/// Pasta da instalação. Pergunta ao Windows em vez de ler a variável de ambiente, que um programa sem privilégio consegue trocar.
pub fn install_folder() -> io::Result<PathBuf> {
    let mut raw = std::ptr::null_mut();
    // SAFETY: em caso de sucesso `raw` aponta para um texto terminado em zero, liberado logo depois de copiado.
    unsafe {
        let result =
            SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, std::ptr::null_mut(), &mut raw);
        let path = (result >= 0).then(|| {
            let len = (0..).take_while(|i| *raw.add(*i) != 0).count();
            OsString::from_wide(std::slice::from_raw_parts(raw, len))
        });
        CoTaskMemFree(raw.cast());
        path.map(|p| PathBuf::from(p).join(FOLDER))
            .ok_or_else(|| io::Error::other("could not find the Program Files folder"))
    }
}

/// Copia mesmo que o executável antigo esteja aberto: o Windows não deixa trocar o arquivo, mas deixa mudar o nome dele.
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    let old = to.with_extension("old");
    _ = std::fs::remove_file(&old);
    if std::fs::copy(from, to).is_ok() {
        return Ok(());
    }
    std::fs::rename(to, &old)?;
    if let Err(e) = std::fs::copy(from, to) {
        std::fs::rename(&old, to)?;
        return Err(e);
    }
    _ = std::fs::remove_file(&old);
    Ok(())
}

fn create_data_folder(path: &Path) -> io::Result<()> {
    let access = Access::new(DATA_ACCESS)?;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: o nome termina em zero e as permissões vivem durante a chamada.
    match check(unsafe { CreateDirectoryW(name.as_ptr(), &access.attributes()) }) {
        Err(e) if !is_code(&e, ERROR_ALREADY_EXISTS) => Err(e),
        _ => Ok(()),
    }
}

/// Copia os programas para Arquivos de Programas, registra o serviço e liga. Rodar de novo atualiza a instalação.
pub fn install() -> io::Result<PathBuf> {
    let manager = Handle::manager()?;
    let old = manager.service()?;
    if let Some(service) = &old {
        service.stop()?;
    }
    let folder = install_folder()?;
    std::fs::create_dir_all(&folder)?;
    create_data_folder(&folder.join(DATA))?;
    let exe = std::env::current_exe()?;
    let source = exe.parent().unwrap_or(Path::new("."));
    // Comparar o texto não basta: o mesmo lugar pode vir escrito com outra caixa.
    if source.canonicalize()? != folder.canonicalize()? {
        for program in PROGRAMS {
            replace(&source.join(program), &folder.join(program))
                .map_err(|e| io::Error::new(e.kind(), format!("could not copy {program}: {e}")))?;
        }
    }
    // As aspas importam: sem elas, o Windows tentaria antes um C:\Program.exe.
    let command = format!(
        "\"{}\" {ARGUMENT}",
        folder.join("snout-service.exe").display()
    );
    let (command, title) = (wide(&command), wide(TITLE));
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
    let mut text = wide(DESCRIPTION);
    let description = SERVICE_DESCRIPTIONW {
        lpDescription: text.as_mut_ptr(),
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
    service.start()?;
    Ok(folder)
}

/// Desliga e apaga o serviço, os programas e o índice. Só remove o que a instalação criou, pelo nome.
pub fn uninstall() -> io::Result<()> {
    let manager = Handle::manager()?;
    if let Some(service) = manager.service()? {
        service.stop()?;
        // SAFETY: o identificador é válido.
        check(unsafe { DeleteService(service.0) })?;
    }
    let folder = install_folder()?;
    let data = folder.join(DATA);
    let files = [INDEX, "index.new", "index.merge", LOG]
        .map(|name| data.join(name))
        .into_iter()
        .chain(PROGRAMS.map(|name| folder.join(name)))
        .chain(PROGRAMS.map(|name| folder.join(name).with_extension("old")));
    for path in files {
        remove(&path, std::fs::remove_file(&path))?;
    }
    for path in [data, folder] {
        remove(&path, std::fs::remove_dir(&path))?;
    }
    Ok(())
}

fn remove(path: &Path, result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(io::Error::new(
            e.kind(),
            format!("could not delete {}: {e}", path.display()),
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instala_onde_so_administrador_escreve() {
        let folder = install_folder().unwrap();
        assert!(folder.is_absolute());
        assert_eq!(folder.file_name().unwrap(), FOLDER);
        let parent = folder.parent().unwrap();
        assert!(parent.is_dir());
        assert!(!parent.starts_with(std::env::var_os("USERPROFILE").unwrap()));
    }

    #[test]
    fn executavel_em_uso_e_trocado() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = std::env::temp_dir().join(format!("snout-teste-troca-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (from, to) = (folder.join("novo.exe"), folder.join("snout.exe"));
        std::fs::write(&from, b"novo").unwrap();
        std::fs::write(&to, b"antigo").unwrap();
        // Só leitura e exclusão compartilhadas, como o Windows faz com um programa aberto.
        let open = std::fs::File::options()
            .read(true)
            .share_mode(1 | 4)
            .open(&to)
            .unwrap();
        replace(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"novo");
        drop(open);
        // O programa antigo não pode ser apagado enquanto roda. Quem limpa a sobra é a atualização seguinte.
        let old = folder.join("snout.old");
        std::fs::write(&old, b"sobra").unwrap();
        replace(&from, &to).unwrap();
        assert!(!old.exists());
        for name in ["novo.exe", "snout.exe", "snout.old"] {
            _ = std::fs::remove_file(folder.join(name));
        }
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn copia_que_falha_nao_deixa_a_instalacao_sem_programa() {
        let folder = std::env::temp_dir().join(format!("snout-teste-falha-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let to = folder.join("snout.exe");
        std::fs::write(&to, b"antigo").unwrap();
        assert!(replace(&folder.join("nao-existe.exe"), &to).is_err());
        assert_eq!(std::fs::read(&to).unwrap(), b"antigo");
        std::fs::remove_file(&to).unwrap();
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn permissoes_da_pasta_sao_aceitas_pelo_windows() {
        assert!(Access::new(DATA_ACCESS).is_ok());
        assert!(Access::new("isto não é SDDL").is_err());
    }
}
