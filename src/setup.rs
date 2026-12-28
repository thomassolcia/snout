//! Instalar, atualizar e remover o Snout deste computador.
//!
//! Tudo aqui pede administrador, menos `elevate`, que é por onde uma janela comum pede ao Windows para rodar o resto.

use crate::pipe::{Access, wide};
use crate::service::{self, DATA, INDEX, LOG};
use crate::text::text;
use std::ffi::{OsString, c_void};
use std::fmt::Display;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW,
};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, REG_DWORD, REG_SZ, RegDeleteTreeW, RegSetKeyValueW,
};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_ProgramFiles, FOLDERID_Windows, SEE_MASK_NOASYNC,
    SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, SW_HIDE, WM_CLOSE};
use windows_sys::core::{BOOL, GUID, HRESULT, PCWSTR, w};

/// Classe da janela de busca, por onde ela é achada quando já está aberta.
pub const WINDOW: PCWSTR = w!("snout_window");
/// Pasta em Arquivos de Programas.
const FOLDER: &str = "Snout";
const PROGRAMS: [&str; 2] = ["snout.exe", "snout-service.exe"];
/// Onde o Windows guarda a lista de aplicativos instalados.
const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Snout";
/// Acesso total para o sistema e administradores, e nenhum para os outros.
const DATA_ACCESS: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";

/// Um erro do Windows e a etapa em que ele aconteceu.
#[derive(Debug)]
struct Step {
    what: String,
    error: io::Error,
}

impl Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}: {}", self.what, self.error)
    }
}

impl std::error::Error for Step {}

fn during(what: impl Display) -> impl FnOnce(io::Error) -> io::Error {
    move |error| {
        let what = what.to_string();
        io::Error::new(error.kind(), Step { what, error })
    }
}

/// O código do Windows para este erro, que é o que um processo consegue contar a outro ao terminar. Sem código, 1.
pub fn code(error: &io::Error) -> i32 {
    let inner = || error.get_ref()?.downcast_ref::<Step>();
    error
        .raw_os_error()
        .or_else(|| inner()?.error.raw_os_error())
        .unwrap_or(1)
}

fn check(ok: BOOL) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn check_com(result: HRESULT) -> io::Result<()> {
    if result < 0 {
        Err(io::Error::from_raw_os_error(result))
    } else {
        Ok(())
    }
}

fn check_registry(result: u32) -> io::Result<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result as i32))
    }
}

fn units(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Pergunta ao Windows em vez de ler a variável de ambiente, que um programa sem privilégio consegue trocar.
fn known_folder(id: &GUID) -> io::Result<PathBuf> {
    let mut raw = std::ptr::null_mut();
    // SAFETY: em caso de sucesso `raw` aponta para um texto terminado em zero, liberado logo depois de copiado.
    unsafe {
        let result = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut raw);
        let path = check_com(result).map(|()| {
            let len = (0..).take_while(|i| *raw.add(*i) != 0).count();
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, len)))
        });
        CoTaskMemFree(raw.cast());
        path
    }
}

pub fn install_folder() -> io::Result<PathBuf> {
    Ok(known_folder(&FOLDERID_ProgramFiles)?.join(FOLDER))
}

/// A janela de busca, no lugar em que a instalação a deixa.
pub fn installed_program() -> io::Result<PathBuf> {
    Ok(install_folder()?.join(PROGRAMS[0]))
}

/// O serviço que veio junto com este programa.
pub fn service_beside() -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(PROGRAMS[1]))
}

fn shortcut() -> io::Result<PathBuf> {
    Ok(known_folder(&FOLDERID_CommonPrograms)?.join("Snout.lnk"))
}

/// Troca o programa mesmo que ele esteja aberto: o Windows não deixa escrever por cima, mas deixa mudar o nome do que está lá.
///
/// O novo é gravado inteiro antes de o antigo sair do lugar, então uma queda de energia ou um disco cheio não deixam a instalação sem programa.
fn replace(bytes: &[u8], to: &Path) -> io::Result<()> {
    let (new, old) = (to.with_extension("new"), to.with_extension("old"));
    _ = std::fs::remove_file(&old);
    if std::fs::read(to).is_ok_and(|current| current == bytes) {
        return Ok(());
    }
    let swap = || {
        std::fs::write(&new, bytes)?;
        if std::fs::rename(&new, to).is_ok() {
            return Ok(());
        }
        std::fs::rename(to, &old)?;
        if let Err(e) = std::fs::rename(&new, to) {
            std::fs::rename(&old, to)?;
            return Err(e);
        }
        _ = std::fs::remove_file(&old);
        Ok(())
    };
    let result = swap();
    if result.is_err() {
        _ = std::fs::remove_file(&new);
    }
    result
}

fn create_data_folder(path: &Path) -> io::Result<()> {
    let access = Access::new(DATA_ACCESS)?;
    // SAFETY: o nome termina em zero e as permissões vivem durante a chamada.
    match check(unsafe { CreateDirectoryW(units(path).as_ptr(), &access.attributes()) }) {
        Err(e) if e.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) => Err(e),
        _ => Ok(()),
    }
}

/// Põe os programas em Arquivos de Programas, na ordem de `PROGRAMS`, registra o serviço e aparece no menu Iniciar e na lista de aplicativos. Rodar de novo atualiza.
pub fn install(programs: [&[u8]; 2]) -> io::Result<PathBuf> {
    service::halt().map_err(during("could not stop the service"))?;
    let folder = install_folder()?;
    let copy = || {
        std::fs::create_dir_all(&folder)?;
        create_data_folder(&folder.join(DATA))?;
        for (name, bytes) in PROGRAMS.iter().zip(programs) {
            replace(bytes, &folder.join(name))
                .map_err(during(format_args!("could not write {name}")))?;
        }
        Ok(())
    };
    if let Err(e) = copy() {
        // A atualização falhou, mas a versão que estava aqui continua servindo.
        _ = service::resume();
        return Err(e);
    }
    service::register(&folder.join(PROGRAMS[1]))
        .map_err(during("could not register the service"))?;
    create_shortcut(&shortcut()?, &folder.join(PROGRAMS[0]))
        .map_err(during("could not create the Start menu shortcut"))?;
    let size = programs.iter().map(|bytes| bytes.len()).sum();
    add_entry(HKEY_LOCAL_MACHINE, ENTRY, &folder, size)
        .map_err(during("could not add Snout to the list of apps"))?;
    Ok(folder)
}

/// Instala os programas que estão ao lado deste.
pub fn install_from_here() -> io::Result<PathBuf> {
    let here = std::env::current_exe()?;
    let read = |name: &str| {
        std::fs::read(here.with_file_name(name))
            .map_err(during(format_args!("could not read {name}")))
    };
    install([&read(PROGRAMS[0])?, &read(PROGRAMS[1])?])
}

/// Desfaz a instalação. Só remove o que ela criou, pelo nome.
pub fn uninstall() -> io::Result<()> {
    service::unregister().map_err(during("could not remove the service"))?;
    let folder = install_folder()?;
    let data = folder.join(DATA);
    for name in [INDEX, "index.new", "index.merge", LOG] {
        let path = data.join(name);
        remove(&path, std::fs::remove_file(&path))?;
    }
    let aside = known_folder(&FOLDERID_Windows)?.join("Temp");
    for name in PROGRAMS {
        for extension in ["exe", "old", "new"] {
            discard(&folder.join(name).with_extension(extension), &aside)?;
        }
    }
    for path in [data, folder] {
        remove(&path, std::fs::remove_dir(&path))?;
    }
    let shortcut = shortcut()?;
    remove(&shortcut, std::fs::remove_file(&shortcut))?;
    // Por último, para a pessoa ainda ter por onde tentar de novo se algo acima falhar.
    remove_entry(HKEY_LOCAL_MACHINE, ENTRY)
        .map_err(during("could not take Snout off the list of apps"))
}

fn remove(path: &Path, result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(during(format_args!(
            "could not delete {}",
            path.display()
        ))(e)),
        _ => Ok(()),
    }
}

/// Apaga um programa mesmo que ele esteja aberto, que é o caso de quem está desinstalando.
///
/// O Windows não apaga um programa em uso, mas deixa mudar de lugar no mesmo disco. Ele vai para a pasta `aside` e some quando o computador reiniciar.
fn discard(path: &Path, aside: &Path) -> io::Result<()> {
    let result = std::fs::remove_file(path);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let away = aside.join(format!("snout-{}-{name}", std::process::id()));
    let is_busy = matches!(&result, Err(e) if e.kind() == io::ErrorKind::PermissionDenied);
    if is_busy && std::fs::rename(path, &away).is_ok() {
        // SAFETY: o nome termina em zero, e destino nulo quer dizer apagar. Se falhar, sobra um arquivo sem uso na pasta temporária.
        unsafe {
            MoveFileExW(
                units(&away).as_ptr(),
                std::ptr::null(),
                MOVEFILE_DELAY_UNTIL_REBOOT,
            );
        }
        return Ok(());
    }
    remove(path, result)
}

/// Um objeto COM. O `windows-sys` traz as funções soltas do Windows, mas não estas interfaces, então os métodos são chamados pela posição na tabela.
struct Object(*mut c_void);

impl Object {
    /// # Safety
    /// `index` e `F` precisam ser a posição e a assinatura do método nesta interface.
    unsafe fn method<F: Copy>(&self, index: usize) -> F {
        // SAFETY: todo objeto COM começa pelo endereço da tabela de métodos.
        unsafe { self.0.cast::<*const F>().read().add(index).read() }
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: `Release` é o terceiro método de toda interface, e o objeto não é usado depois daqui.
        unsafe {
            let release: unsafe extern "system" fn(*mut c_void) -> u32 = self.method(2);
            release(self.0);
        }
    }
}

fn create_shortcut(link: &Path, target: &Path) -> io::Result<()> {
    type Set = unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT;
    type Query = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
    type Save = unsafe extern "system" fn(*mut c_void, PCWSTR, BOOL) -> HRESULT;
    const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
    const ISHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    const IPERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
    // SAFETY: as posições são as de IShellLinkW (SetDescription 7, SetPath 20) e IPersistFile (Save 6) no shobjidl_core.h e no objidl.h. Os textos terminam em zero e vivem durante as chamadas.
    unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut raw = std::ptr::null_mut();
        check_com(CoCreateInstance(
            &SHELL_LINK,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &ISHELL_LINK,
            &mut raw,
        ))?;
        let shell = Object(raw);
        let set_description: Set = shell.method(7);
        check_com(set_description(shell.0, wide(text().tagline).as_ptr()))?;
        let set_path: Set = shell.method(20);
        check_com(set_path(shell.0, units(target).as_ptr()))?;
        let query: Query = shell.method(0);
        let mut raw = std::ptr::null_mut();
        check_com(query(shell.0, &IPERSIST_FILE, &mut raw))?;
        let file = Object(raw);
        let save: Save = file.method(6);
        check_com(save(file.0, units(link).as_ptr(), 1))
    }
}

/// Escreve a ficha que o Windows mostra na lista de aplicativos. É dela que sai o botão de desinstalar.
fn add_entry(root: HKEY, key: &str, folder: &Path, size: usize) -> io::Result<()> {
    let key = wide(key);
    let (window, service) = (folder.join(PROGRAMS[0]), folder.join(PROGRAMS[1]));
    let set = |name: &str, kind: u32, data: &[u8]| {
        let name = wide(name);
        // SAFETY: os textos terminam em zero e os dados têm o tamanho informado.
        check_registry(unsafe {
            RegSetKeyValueW(
                root,
                key.as_ptr(),
                name.as_ptr(),
                kind,
                data.as_ptr().cast(),
                data.len() as u32,
            )
        })
    };
    for (name, value) in [
        ("DisplayName", "Snout".to_owned()),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").to_owned()),
        ("Publisher", "Thomas Solcia".to_owned()),
        ("DisplayIcon", window.display().to_string()),
        ("InstallLocation", folder.display().to_string()),
        (
            "UninstallString",
            format!("\"{}\" --uninstall", window.display()),
        ),
        (
            "QuietUninstallString",
            format!("\"{}\" uninstall", service.display()),
        ),
    ] {
        let data: Vec<u8> = wide(&value)
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        set(name, REG_SZ, &data)?;
    }
    let kilobytes = size.div_ceil(1024) as u32;
    for (name, value) in [
        ("EstimatedSize", kilobytes),
        ("NoModify", 1),
        ("NoRepair", 1),
    ] {
        set(name, REG_DWORD, &value.to_le_bytes())?;
    }
    Ok(())
}

fn remove_entry(root: HKEY, key: &str) -> io::Result<()> {
    // SAFETY: o nome termina em zero.
    match unsafe { RegDeleteTreeW(root, wide(key).as_ptr()) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        result => check_registry(result),
    }
}

/// Fecha a janela de busca, se houver uma aberta, para não ficar rodando uma versão que já saiu do disco.
pub fn close_window() {
    let start = Instant::now();
    loop {
        // SAFETY: o nome da classe é constante, e uma janela que já fechou só faz o aviso se perder.
        unsafe {
            let window = FindWindowW(WINDOW, std::ptr::null());
            if window.is_null() || start.elapsed() > Duration::from_secs(2) {
                return;
            }
            PostMessageW(window, WM_CLOSE, 0, 0);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Roda um programa como administrador, escondido, e espera terminar. É aqui que o Windows pede a confirmação.
pub fn elevate(program: &Path, arguments: &str) -> io::Result<()> {
    let (program, arguments) = (units(program), wide(arguments));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: program.as_ptr(),
        lpParameters: arguments.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    let mut result = 1;
    // SAFETY: os textos terminam em zero e vivem durante a chamada. O identificador do processo é nosso e é fechado depois do uso.
    unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        check(ShellExecuteExW(&mut info))?;
        WaitForSingleObject(info.hProcess, INFINITE);
        GetExitCodeProcess(info.hProcess, &mut result);
        CloseHandle(info.hProcess);
    }
    match result {
        0 => Ok(()),
        1 => Err(io::Error::other(text().unknown)),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

/// A pessoa respondeu "Não" quando o Windows pediu a confirmação.
pub fn was_refused(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_CANCELLED as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, RRF_RT_ANY, RRF_RT_REG_SZ, RegGetValueW,
    };

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Um programa de verdade, aberto e parado esperando a entrada.
    fn running(at: &Path) -> Child {
        let shell = known_folder(&FOLDERID_Windows).unwrap();
        std::fs::copy(shell.join(r"System32\cmd.exe"), at).unwrap();
        let child = Command::new(at)
            .arg("/k")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        assert!(std::fs::remove_file(at).is_err(), "deveria estar em uso");
        child
    }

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
    fn programa_aberto_e_trocado() {
        let folder = scratch("troca");
        let to = folder.join("snout.exe");
        let mut child = running(&to);
        replace(b"novo", &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"novo");
        // O programa antigo não pode ser apagado enquanto roda. Quem limpa a sobra é a atualização seguinte.
        let old = folder.join("snout.old");
        assert!(old.exists());
        child.kill().unwrap();
        child.wait().unwrap();
        replace(b"mais novo", &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"mais novo");
        assert!(!old.exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn sobra_sai_mesmo_quando_a_versao_e_a_mesma() {
        let folder = scratch("sobra");
        let (to, old) = (folder.join("snout.exe"), folder.join("snout.old"));
        std::fs::write(&to, b"igual").unwrap();
        std::fs::write(&old, b"sobra").unwrap();
        replace(b"igual", &to).unwrap();
        assert!(!old.exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn copia_que_falha_nao_deixa_a_instalacao_sem_programa() {
        let folder = scratch("falha");
        let to = folder.join("snout.exe");
        std::fs::write(&to, b"antigo").unwrap();
        // Uma pasta no caminho do arquivo novo faz a gravação falhar, como um disco cheio faria.
        std::fs::create_dir(folder.join("snout.new")).unwrap();
        assert!(replace(b"novo", &to).is_err());
        assert_eq!(std::fs::read(&to).unwrap(), b"antigo");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn programa_aberto_sai_da_pasta_ao_desinstalar() {
        let (folder, aside) = (scratch("remove"), scratch("remove-fora"));
        let path = folder.join("snout.exe");
        let mut child = running(&path);
        discard(&path, &aside).unwrap();
        // É a pasta vazia que importa: é ela que a pessoa vê, e sem isso o Windows não deixaria apagá-la.
        std::fs::remove_dir(&folder).unwrap();
        assert_eq!(std::fs::read_dir(&aside).unwrap().count(), 1);
        child.kill().unwrap();
        child.wait().unwrap();
        discard(&path, &aside).unwrap();
        std::fs::remove_dir_all(&aside).unwrap();
    }

    #[test]
    fn permissoes_da_pasta_sao_aceitas_pelo_windows() {
        assert!(Access::new(DATA_ACCESS).is_ok());
        assert!(Access::new("isto não é SDDL").is_err());
    }

    #[test]
    fn atalho_aponta_para_o_programa() {
        let folder = scratch("atalho");
        let (link, target) = (folder.join("Snout.lnk"), folder.join("snout.exe"));
        std::fs::write(&target, b"").unwrap();
        create_shortcut(&link, &target).unwrap();
        let bytes = std::fs::read(&link).unwrap();
        // Todo atalho começa pelo tamanho do cabeçalho.
        assert_eq!(bytes[..4], 0x4C_u32.to_le_bytes());
        let name: Vec<u8> = "snout.exe"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(bytes.windows(name.len()).any(|part| part == name));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Lê um valor do registro como bytes, ou o erro do Windows.
    fn read(key: &str, name: &str, kind: u32) -> Result<Vec<u8>, u32> {
        let (mut data, mut size) = (vec![0; 1024], 1024);
        // SAFETY: os textos terminam em zero e o buffer tem o tamanho informado.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                wide(key).as_ptr(),
                wide(name).as_ptr(),
                kind,
                std::ptr::null_mut(),
                data.as_mut_ptr().cast(),
                &mut size,
            )
        };
        data.truncate(size as usize);
        if result == 0 { Ok(data) } else { Err(result) }
    }

    #[test]
    fn ficha_na_lista_de_aplicativos_vai_e_volta() {
        let key = format!(r"Software\snout-teste-{}", std::process::id());
        let folder = Path::new(r"C:\Program Files\Snout");
        add_entry(HKEY_CURRENT_USER, &key, folder, 1025).unwrap();
        let text = |name| {
            let units: Vec<u16> = read(&key, name, RRF_RT_REG_SZ)
                .unwrap()
                .chunks(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            String::from_utf16(&units).unwrap()
        };
        // As aspas importam: o caminho tem espaço.
        assert_eq!(
            text("UninstallString"),
            "\"C:\\Program Files\\Snout\\snout.exe\" --uninstall\0"
        );
        assert_eq!(text("DisplayName"), "Snout\0");
        assert_eq!(
            read(&key, "EstimatedSize", RRF_RT_ANY),
            Ok(vec![2, 0, 0, 0])
        );
        remove_entry(HKEY_CURRENT_USER, &key).unwrap();
        assert_eq!(
            read(&key, "DisplayName", RRF_RT_ANY),
            Err(ERROR_FILE_NOT_FOUND)
        );
        // Remover o que não existe não é erro: a desinstalação pode ter parado no meio da primeira vez.
        remove_entry(HKEY_CURRENT_USER, &key).unwrap();
    }

    #[test]
    fn codigo_do_erro_sobrevive_ao_nome_da_etapa() {
        let error = during("could not write snout.exe")(io::Error::from_raw_os_error(112));
        assert_eq!(code(&error), 112);
        assert!(error.to_string().starts_with("could not write snout.exe: "));
        assert_eq!(code(&io::Error::from_raw_os_error(5)), 5);
        assert_eq!(code(&io::Error::other("sem código")), 1);
    }
}
