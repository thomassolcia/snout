//! Instalar, atualizar e remover o Snout deste computador.
//!
//! Tudo aqui pede administrador, menos `elevate`, que é por onde uma janela comum pede ao Windows para rodar o resto.

use crate::com::{self, Object, This};
use crate::explorer;
use crate::hotkey;
use crate::pipe::{Access, wide};
use crate::service::{self, DATA, INDEX, LOG};
use crate::text::text;
use crate::web;
use std::ffi::OsString;
use std::fmt::Display;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, HWND,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW,
};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_DWORD, REG_SZ, RRF_NOEXPAND,
    RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_ProgramFiles, FOLDERID_Windows, SEE_MASK_NOASYNC,
    SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, HWND_BROADCAST,
    IsWindowVisible, PostMessageW, SMTO_ABORTIFHUNG, SW_HIDE, SendMessageTimeoutW,
    SetForegroundWindow, WM_APP, WM_CLOSE, WM_SETTINGCHANGE,
};
use windows_sys::core::{BOOL, GUID, HRESULT, PCWSTR, w};

/// Classe da janela de busca, por onde ela é achada quando já está aberta.
pub const WINDOW: PCWSTR = w!("snout_window");
/// Alguém abriu o Snout com ele já aberto.
pub const CALLED: u32 = WM_APP + 2;
/// Pasta em Arquivos de Programas.
const FOLDER: &str = "Snout";
const PROGRAMS: [&str; 3] = ["snout.exe", "snout-service.exe", "snout-cli.exe"];
/// Onde o Windows guarda as variáveis de ambiente do computador inteiro.
const ENVIRONMENT: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
/// O `cmd` não entende uma lista de pastas maior que esta, e um computador em que ela já não cabe fica como está.
const LONGEST_PATH: usize = 8191;
/// Onde o Windows guarda a lista de aplicativos instalados.
const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Snout";
/// Onde a janela guarda o que lembra, na parte do registro de quem usa.
/// Como em [`crate::protocol::PIPE`], uma versão de teste pode ter as preferências dela.
pub const SETTINGS: &str = match option_env!("SNOUT_CHAVE") {
    Some(other) if cfg!(debug_assertions) => other,
    _ => r"Software\Snout",
};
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
pub fn known_folder(id: &GUID) -> io::Result<PathBuf> {
    let mut raw = std::ptr::null_mut();
    // SAFETY: em caso de sucesso `raw` aponta para um texto terminado em zero, liberado logo depois de copiado.
    unsafe {
        let result = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut raw);
        let path = com::check(result).map(|()| {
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

/// Como se chama a versão que saiu do lugar e ainda está aberta. São várias porque o programa que espera o atalho de teclado atravessa as atualizações, e a janela pode ter vindo de outra depois dele.
const OLD: [&str; 4] = ["old", "old2", "old3", "old4"];

/// Troca o programa mesmo que ele esteja aberto: o Windows não deixa escrever por cima, mas deixa mudar o nome do que está lá.
///
/// O novo é gravado inteiro antes de o antigo sair do lugar, então uma queda de energia ou um disco cheio não deixam a instalação sem programa.
fn replace(bytes: &[u8], to: &Path) -> io::Result<()> {
    let new = to.with_extension("new");
    // Todas as sobras que já dá para apagar saem agora, e a que ainda está aberta não cede o nome.
    let mut free = Vec::from(OLD.map(|extension| to.with_extension(extension)));
    free.retain(|old| remove(old, std::fs::remove_file(old)).is_ok());
    if std::fs::read(to).is_ok_and(|current| current == bytes) {
        return Ok(());
    }
    let swap = || {
        std::fs::write(&new, bytes)?;
        if std::fs::rename(&new, to).is_ok() {
            return Ok(());
        }
        let old = free.first().ok_or(io::ErrorKind::ResourceBusy)?;
        std::fs::rename(to, old)?;
        if let Err(e) = std::fs::rename(&new, to) {
            std::fs::rename(old, to)?;
            return Err(e);
        }
        _ = std::fs::remove_file(old);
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
pub fn install(programs: [&[u8]; 3]) -> io::Result<PathBuf> {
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
    // Sem isto só falta chamar o do terminal pelo caminho inteiro, e não é motivo para a instalação falhar.
    if change_path(HKEY_LOCAL_MACHINE, ENVIRONMENT, &folder, true).is_ok_and(|changed| changed) {
        announce_path();
    }
    Ok(folder)
}

/// Instala os programas que estão ao lado deste.
pub fn install_from_here() -> io::Result<PathBuf> {
    let here = std::env::current_exe()?;
    let read = |name: &str| {
        std::fs::read(here.with_file_name(name))
            .map_err(during(format_args!("could not read {name}")))
    };
    let [window, service, terminal] = PROGRAMS;
    install([&read(window)?, &read(service)?, &read(terminal)?])
}

/// Desfaz a instalação. Só remove o que ela criou, pelo nome.
pub fn uninstall() -> io::Result<()> {
    service::unregister().map_err(during("could not remove the service"))?;
    close_all();
    let folder = install_folder()?;
    let data = folder.join(DATA);
    for name in [INDEX, "index.new", "index.merge", LOG] {
        let path = data.join(name);
        remove(&path, std::fs::remove_file(&path))?;
    }
    let aside = known_folder(&FOLDERID_Windows)?.join("Temp");
    for name in PROGRAMS {
        for extension in ["exe", "new"].into_iter().chain(OLD) {
            discard(&folder.join(name).with_extension(extension), &aside)?;
        }
    }
    for path in [data, folder] {
        remove(&path, std::fs::remove_dir(&path))?;
    }
    let shortcut = shortcut()?;
    remove(&shortcut, std::fs::remove_file(&shortcut))?;
    if change_path(HKEY_LOCAL_MACHINE, ENVIRONMENT, &install_folder()?, false).is_ok_and(|c| c) {
        announce_path();
    }
    _ = forget_settings();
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

fn create_shortcut(link: &Path, target: &Path) -> io::Result<()> {
    type Set = unsafe extern "system" fn(This, PCWSTR) -> HRESULT;
    type Save = unsafe extern "system" fn(This, PCWSTR, BOOL) -> HRESULT;
    const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
    const ISHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    const IPERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
    // SAFETY: as posições são as de IShellLinkW (SetDescription 7, SetPath 20) e IPersistFile (Save 6) no shobjidl_core.h e no objidl.h. Os textos terminam em zero e vivem durante as chamadas.
    unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let shell = Object::create(&SHELL_LINK, &ISHELL_LINK)?;
        let set_description: Set = shell.method(7);
        com::check(set_description(shell.raw(), wide(text().tagline).as_ptr()))?;
        let set_path: Set = shell.method(20);
        com::check(set_path(shell.raw(), units(target).as_ptr()))?;
        let file = shell.query(&IPERSIST_FILE)?;
        let save: Save = file.method(6);
        com::check(save(file.raw(), units(link).as_ptr(), 1))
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

/// A lista de pastas com esta no fim, ou sem ela. As outras ficam exatamente como estavam. `None` se não há o que mudar.
fn path_with(all: &str, folder: &str, is_in: bool) -> Option<String> {
    let is_ours = |part: &&str| {
        let part = part.trim().trim_matches('"').trim_end_matches('\\');
        part.eq_ignore_ascii_case(folder)
    };
    if all.split(';').any(|part| is_ours(&part)) == is_in {
        return None;
    }
    if !is_in {
        let left: Vec<&str> = all.split(';').filter(|part| !is_ours(part)).collect();
        return Some(left.join(";"));
    }
    let between = if all.is_empty() || all.ends_with(';') {
        ""
    } else {
        ";"
    };
    Some(format!("{all}{between}{folder}")).filter(|all| all.len() <= LONGEST_PATH)
}

/// Põe a pasta do Snout na lista em que o terminal procura os programas, ou a tira de lá. Devolve se mudou.
///
/// O valor volta com o mesmo tipo e com os `%SystemRoot%` por trocar. Um que não possa ser lido inteiro fica como está, porque dele depende tudo o que se digita num terminal.
fn change_path(root: HKEY, key: &str, folder: &Path, is_in: bool) -> io::Result<bool> {
    let (key, name) = (wide(key), w!("Path"));
    let (mut kind, mut size) = (0, 0);
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    let mut read = |to: *mut std::ffi::c_void, size: &mut u32| {
        // SAFETY: os textos terminam em zero e `to` é nulo ou tem o tamanho informado.
        check_registry(unsafe {
            RegGetValueW(root, key.as_ptr(), name, flags, &mut kind, to, size)
        })
    };
    read(std::ptr::null_mut(), &mut size)?;
    let mut units = vec![0u16; size.div_ceil(2) as usize];
    size = units.len() as u32 * 2;
    read(units.as_mut_ptr().cast(), &mut size)?;
    units.truncate(size as usize / 2);
    let end = units.iter().position(|unit| *unit == 0);
    units.truncate(end.unwrap_or(units.len()));
    let all = String::from_utf16(&units).map_err(|_| io::ErrorKind::InvalidData)?;
    let Some(new) = path_with(&all, &folder.to_string_lossy(), is_in) else {
        return Ok(false);
    };
    let new = wide(&new);
    // SAFETY: os textos terminam em zero e os dados têm o tamanho informado.
    check_registry(unsafe {
        let size = new.len() as u32 * 2;
        RegSetKeyValueW(root, key.as_ptr(), name, kind, new.as_ptr().cast(), size)
    })?;
    Ok(true)
}

/// Conta ao Explorer que as variáveis mudaram, para o próximo terminal já nascer com elas.
fn announce_path() {
    let mut answer = 0;
    // SAFETY: o texto é constante, e uma janela que não responda não segura a chamada além do prazo.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            w!("Environment") as isize,
            SMTO_ABORTIFHUNG,
            2000,
            &mut answer,
        );
    }
}

/// Apaga o que a janela lembra de quem está rodando isto. Quem se tornou administrador com outra conta tem outra parte do registro, então a janela do desinstalador chama de novo como a pessoa que a abriu.
pub fn forget_settings() -> io::Result<()> {
    hotkey::forget();
    web::forget();
    _ = explorer::forget();
    remove_entry(HKEY_CURRENT_USER, SETTINGS)
}

/// As janelas de listas guardadas. São outra classe para que quem abre o Snout de novo não caia numa delas.
pub const LIST_WINDOW: PCWSTR = w!("snout_list");

fn list_window() -> HWND {
    // SAFETY: o nome da classe é constante.
    unsafe { FindWindowW(LIST_WINDOW, std::ptr::null()) }
}

fn search_window() -> HWND {
    // SAFETY: o nome da classe é constante.
    unsafe { FindWindowW(WINDOW, std::ptr::null()) }
}

/// Traz para a frente a janela de busca que já está aberta, se houver uma.
pub fn show_window() -> bool {
    let window = search_window();
    if window.is_null() {
        return false;
    }
    // SAFETY: uma janela que já fechou só faz as chamadas não terem efeito.
    unsafe {
        // Uma que está escondida só pode ir para a frente depois de aparecer, e quem sabe fazer isso é ela.
        let mut owner = 0;
        GetWindowThreadProcessId(window, &mut owner);
        AllowSetForegroundWindow(owner);
        if IsWindowVisible(window) != 0 {
            SetForegroundWindow(window);
        }
        PostMessageW(window, CALLED, 0, 0);
    }
    true
}

/// Fecha as janelas de busca, também a que estiver guardada no ícone perto do relógio.
pub fn close_windows() {
    close(search_window);
}

/// Fecha o que estiver aberto do Snout, para não ficar rodando uma versão que já saiu do disco.
pub fn close_all() {
    close_windows();
    close(list_window);
    hotkey::stop();
    web::stop();
}

/// Pede a uma janela para fechar e espera ela sumir.
pub(crate) fn close(find: fn() -> HWND) {
    let start = Instant::now();
    loop {
        let window = find();
        if window.is_null() || start.elapsed() > Duration::from_secs(2) {
            return;
        }
        // SAFETY: uma janela que já fechou só faz o aviso se perder.
        unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
        std::thread::sleep(Duration::from_millis(20));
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
    use windows_sys::Win32::System::Registry::{REG_EXPAND_SZ, RRF_RT_ANY};

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
        // Pode haver resto de uma rodada que falhou com o mesmo número de processo.
        _ = std::fs::remove_dir_all(&folder);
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

    /// Quem espera o atalho de teclado fica aberto de uma atualização para a outra, e a janela pode ser de uma versão mais nova que a dele.
    #[test]
    fn programa_e_trocado_com_duas_versoes_abertas() {
        let folder = scratch("duas");
        let to = folder.join("snout.exe");
        let mut first = running(&to);
        replace(b"novo", &to).unwrap();
        let mut second = running(&to);
        replace(b"mais novo", &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"mais novo");
        for child in [&mut first, &mut second] {
            child.kill().unwrap();
            child.wait().unwrap();
        }
        // Fechadas as duas, a atualização seguinte não deixa sobra de nenhuma.
        replace(b"o ultimo", &to).unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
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
    fn pasta_do_snout_entra_na_lista_do_terminal_sem_mexer_nas_outras() {
        const OURS: &str = r"C:\Program Files\Snout";
        let with = |all: &str| path_with(all, OURS, true);
        let without = |all: &str| path_with(all, OURS, false);
        let windows = r"%SystemRoot%;;C:\a b\;";
        assert_eq!(with(windows), Some(format!("{windows}{OURS}")));
        assert_eq!(with(r"C:\a").unwrap(), format!(r"C:\a;{OURS}"));
        assert_eq!(with("").unwrap(), OURS);
        for there in [OURS, r#"C:\a;"c:\program files\SNOUT\""#] {
            assert_eq!(with(there), None, "{there}");
        }
        assert_eq!(
            without(&with(windows).unwrap()).unwrap(),
            r"%SystemRoot%;;C:\a b\"
        );
        assert_eq!(without(&format!(r"{OURS}\;C:\b")).unwrap(), r"C:\b");
        // Uma pasta que só começa igual é de outro programa.
        assert_eq!(without(r"C:\Program Files\Snout2;C:\a"), None);
        assert_eq!(with(&"x".repeat(LONGEST_PATH)), None);
    }

    #[test]
    fn lista_do_terminal_guarda_o_tipo_e_as_variaveis() {
        let key = format!(r"Software\snout-teste-caminho-{}", std::process::id());
        let folder = Path::new(r"C:\Program Files\Snout");
        assert!(change_path(HKEY_CURRENT_USER, &key, folder, true).is_err());
        let old = wide(r"%SystemRoot%\system32;C:\São João");
        // SAFETY: os textos terminam em zero e os dados têm o tamanho informado.
        check_registry(unsafe {
            let (data, size) = (old.as_ptr().cast(), old.len() as u32 * 2);
            let key = wide(&key);
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                w!("Path"),
                REG_EXPAND_SZ,
                data,
                size,
            )
        })
        .unwrap();
        let bytes =
            |units: &[u16]| -> Vec<u8> { units.iter().flat_map(|u| u.to_le_bytes()).collect() };
        let raw = || read(&key, "Path", RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND).unwrap();
        for _ in 0..2 {
            _ = change_path(HKEY_CURRENT_USER, &key, folder, true).unwrap();
            let new = wide(r"%SystemRoot%\system32;C:\São João;C:\Program Files\Snout");
            assert_eq!(raw(), bytes(&new));
        }
        assert!(change_path(HKEY_CURRENT_USER, &key, folder, false).unwrap());
        assert!(!change_path(HKEY_CURRENT_USER, &key, folder, false).unwrap());
        assert_eq!(raw(), bytes(&old));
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
