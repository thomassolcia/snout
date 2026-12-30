//! Abrir outro programa. A biblioteca padrão também faz isto, mas sozinha ela aumentaria o Snout em mais de um décimo.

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

/// O que um processo que lê os arquivos dos outros pode ocupar. Um documento feito para encher a memória derruba só a ele.
const MEMORY: usize = 1 << 30;

/// Um programa que não consegue abrir, ou um leitor de cartão vazio, faz o Windows pôr um aviso na tela e esperar alguém fechar. Depois disto o erro volta calado para quem pediu, neste processo e nos que ele abrir.
pub fn keep_quiet() {
    // SAFETY: a chamada só muda o que o Windows faz com os erros deste processo.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | GetErrorMode()) };
}

/// O bastante para encerrar um processo de outra thread, enquanto o dono dele não o solta.
pub type Grip = isize;

/// Encerra o processo sem esperar por ele.
///
/// # Safety
///
/// O dono ainda não pode ter soltado o processo, senão o identificador já pode ser de outro.
pub unsafe fn cut(grip: Grip) {
    // SAFETY: quem chamou garante que o identificador ainda é dele, e um processo que já terminou só faz a chamada falhar.
    unsafe { TerminateProcess(grip as HANDLE, 1) };
}

/// Este mesmo programa, para abrir outro dele.
pub fn own() -> io::Result<PathBuf> {
    std::env::current_exe()
}

/// A entrada ou a saída deste processo como um arquivo, que pode ir de uma thread para outra.
pub fn standard(stream: impl AsHandle) -> io::Result<File> {
    Ok(stream.as_handle().try_clone_to_owned()?.into())
}

/// Este processo é o que lê os arquivos, e cede a vez aos outros. Os ajudantes dele nascem com a mesma prioridade.
pub fn become_sieve() {
    // SAFETY: a chamada só muda a prioridade deste processo.
    unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };
}

/// Este processo é um ajudante, e os leitores do Windows precisam do COM.
pub fn become_hand() {
    // SAFETY: a chamada só prepara esta thread, que vive até o processo terminar.
    unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
}

pub struct Process {
    handle: OwnedHandle,
    /// Enquanto existir, o processo pode continuar aberto.
    _cage: Option<OwnedHandle>,
    pub id: u32,
}

/// Um processo com quem se conversa: o que se escreve em `to` ele lê na entrada, e o que ele escreve na saída chega em `from`.
pub struct Talk {
    pub process: Process,
    pub to: File,
    pub from: File,
}

impl Process {
    pub fn start(program: &Path, arguments: &str) -> io::Result<Self> {
        Self::launch(program, arguments, [None, None], false)
    }

    /// Abre o programa e manda `data` pela entrada padrão dele. Só volta quando ele leu tudo.
    pub fn feed(program: &Path, arguments: &str, data: &[u8]) -> io::Result<Self> {
        let (read, write) = pipe()?;
        let child = Self::launch(program, arguments, [Some(read), None], false)?;
        // Só falha se ele já tiver terminado, e aí o número com que terminou diz mais do que este erro.
        _ = File::from(write).write_all(data);
        Ok(child)
    }

    /// O mesmo com o que `pour` escrever, de outra thread, para quando os dados são muitos ou demoram a chegar.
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

    /// Abre o programa para conversar com ele. Com `is_caged`, ele vai lidar com arquivos de qualquer um pelas mãos de bibliotecas que não são nossas: não escreve em lugar nenhum da pessoa, não abre outro programa, tem um limite de memória e termina junto com quem o abriu.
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
            // Quem conversa conosco não tem o que mostrar num terminal, e um programa de terminal abriria um.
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
        // Ele não abre janela nenhuma, mas as bibliotecas do Windows só começam a funcionar numa área de trabalho que o aceite. A comum aceita processos de integridade baixa, e outra pode não aceitar.
        let mut desktop = wide("winsta0\\default");
        if is_caged {
            setup.StartupInfo.lpDesktop = desktop.as_mut_ptr();
        }
        // SAFETY: a linha termina em zero e pode ser mexida pela chamada. As listas de `extra` e o nome da área de trabalho vivem até o fim dela. Os dois identificadores devolvidos são nossos, e cada um ganha um dono só. Sem um token, a chamada usa o deste processo.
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

    /// Para esperar por ele junto com outras coisas.
    pub fn raw(&self) -> HANDLE {
        self.handle.as_raw_handle()
    }

    pub fn grip(&self) -> Grip {
        self.raw() as Grip
    }

    /// Encerra sem esperar por ele.
    pub fn end(&self) {
        // SAFETY: ele é nosso, e só é solto quando esta estrutura acaba.
        unsafe { cut(self.grip()) };
    }

    /// O número com que ele terminou, ou `None` se ainda está aberto.
    pub fn result(&self) -> Option<u32> {
        let mut code = 0;
        // SAFETY: o identificador é nosso, e com espera zero a primeira chamada só consulta.
        unsafe {
            if WaitForSingleObject(self.raw(), 0) != WAIT_OBJECT_0 {
                return None;
            }
            GetExitCodeProcess(self.raw(), &mut code);
        }
        Some(code)
    }
}

/// Um cano: a ponta de onde se lê e a em que se escreve. Quem nasce daqui só recebe a que for posta na lista dele, senão a leitura nunca chegaria ao fim.
fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: as duas pontas são nossas, e cada uma ganha um dono só.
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

/// O que mais dizer ao Windows sobre o processo que vai nascer.
struct Extra(Vec<usize>);

impl Extra {
    fn new() -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: a primeira chamada só diz o tamanho, e a segunda preenche um bloco desse tamanho.
        unsafe {
            InitializeProcThreadAttributeList(std::ptr::null_mut(), 2, 0, &mut size);
            let mut list = vec![0usize; size.div_ceil(size_of::<usize>())];
            if InitializeProcThreadAttributeList(list.as_mut_ptr().cast(), 2, 0, &mut size) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(list))
        }
    }

    /// `handles` precisa durar até o processo nascer.
    fn add(&mut self, what: u32, handles: &[HANDLE]) -> io::Result<()> {
        if handles.is_empty() {
            return Ok(());
        }
        let (list, none) = (self.0.as_mut_ptr().cast(), std::ptr::null_mut());
        let (from, size) = (handles.as_ptr().cast(), size_of_val(handles));
        // SAFETY: a lista foi preparada em `new`, e os identificadores têm o tamanho informado.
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
        // SAFETY: a lista foi preparada em `new`.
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
    // SAFETY: o objeto é nosso, e a estrutura tem o tamanho informado.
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

/// A mesma conta deste processo, com integridade baixa: lê o que a pessoa lê e não escreve em nada dela.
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
    // SAFETY: os dois tokens são nossos e cada um ganha um dono só. A etiqueta aponta para `low`, que vive até o fim.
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

    /// O findstr só termina quando a entrada chega ao fim, e aí conta se achou.
    #[test]
    fn dados_chegam_inteiros_e_com_fim() {
        let shell = std::env::var_os("ComSpec").unwrap();
        let mut data = b"linha qualquer\r\n".repeat(20_000);
        data.extend(b"a ultima\r\n");
        for (what, code) in [("ultima", 0), ("nenhuma", 1)] {
            let line = format!("/d /c findstr {what} >nul");
            let child = Process::feed(Path::new(&shell), &line, &data).unwrap();
            assert_eq!(end_of(&child), code, "{what}");
        }
        // Quem não lê nada não pode travar quem mandou.
        let child = Process::feed(Path::new(&shell), "/d /c exit 3", &data).unwrap();
        assert_eq!(end_of(&child), 3);
    }

    #[test]
    fn conversa_vai_e_volta() {
        let shell = std::env::var_os("ComSpec").unwrap();
        for is_caged in [false, true] {
            let line = "/d /c sort";
            // Preso ele não abre outro programa, então quem responde é o próprio cmd.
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

    /// Quem abre os arquivos dos outros não escreve nos da pessoa, não abre outros programas e não sobra depois de quem o abriu.
    #[test]
    fn processo_preso_nao_escreve_nem_fica_para_tras() {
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
    fn numero_do_fim_chega_a_quem_abriu() {
        let shell = std::env::var_os("ComSpec").unwrap();
        let child = Process::start(Path::new(&shell), "/c exit 7").unwrap();
        assert_eq!(end_of(&child), 7);
        // Este ficaria aberto esperando alguém digitar.
        let child = Process::start(Path::new(&shell), "/d /c pause").unwrap();
        child.end();
        assert_eq!(end_of(&child), 1);
        assert!(Process::start(Path::new(r"C:\não existe.exe"), "").is_err());
    }
}
