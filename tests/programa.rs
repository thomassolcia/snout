//! Confere os programas já compilados. O ícone e a ficha são montados byte a byte no build.rs, e um erro ali não quebra a compilação: o Windows só deixa de mostrar.

#![cfg(windows)]

use snout::hotkey::{self, Flaw, HotKey};
use snout::pipe::wide;
use snout::process::Process;
use snout::protocol::{Reply, Row, read_message, write_message};
use snout::sieve::{Job, SIEVE, Told};
#[cfg(debug_assertions)]
use std::io::Write;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Command;
#[cfg(debug_assertions)]
use std::process::Stdio;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{GENERIC_ALL, HWND, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::System::StationsAndDesktops::{CreateDesktopW, SetThreadDesktop};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, PROCESS_INFORMATION, STARTUPINFOW, WaitForSingleObject,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_F23;
use windows_sys::Win32::UI::Shell::ExtractIconExW;
#[cfg(debug_assertions)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, MSG, PM_REMOVE, PeekMessageW, WM_APP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE, PostMessageW, WM_CLOSE,
};

const PROGRAMS: [(&str, &str); 3] = [
    (env!("CARGO_BIN_EXE_snout"), "Snout"),
    (env!("CARGO_BIN_EXE_snout-service"), "Snout search service"),
    (env!("CARGO_BIN_EXE_snout-cli"), "Snout command line"),
];

#[test]
fn programas_tem_icone() {
    for (path, _) in PROGRAMS {
        // SAFETY: o caminho termina em zero, e com índice -1 a chamada só conta os ícones.
        let count = unsafe {
            ExtractIconExW(
                wide(path).as_ptr(),
                -1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(count, 1, "{path}");
    }
}

/// As bibliotecas que o Windows carrega antes de o programa começar, tiradas do próprio arquivo.
fn libraries(path: &str) -> Vec<String> {
    let raw = std::fs::read(path).unwrap();
    let long = |at: usize| u32::from_le_bytes(raw[at..at + 4].try_into().unwrap()) as usize;
    let word = |at: usize| u16::from_le_bytes([raw[at], raw[at + 1]]) as usize;
    let head = long(0x3C) + 24;
    let sections = head + word(head - 4);
    // Um endereço na memória e o lugar dele no arquivo.
    let place = |address: usize| {
        let all = (0..word(head - 18)).map(|at| sections + at * 40);
        let mut all =
            all.filter(|at| (long(at + 12)..long(at + 12) + long(at + 16)).contains(&address));
        let at = all.next().unwrap();
        address - long(at + 12) + long(at + 20)
    };
    // A segunda tabela do programa de 64 bits é a das importações, e o nome é o quarto número de cada uma.
    let table = place(long(head + 120));
    let names = (0..)
        .map(|at| long(table + at * 20 + 12))
        .take_while(|name| *name > 0);
    let name = |address| {
        let text = raw[place(address)..].split(|b| *b == 0).next().unwrap();
        String::from_utf8(text.to_vec()).unwrap().to_lowercase()
    };
    names.map(name).collect()
}

/// Cada uma ocupa a janela de todo mundo, e estas só servem a quem usa certos recursos.
#[test]
fn janela_abre_sem_as_bibliotecas_dos_recursos_raros() {
    let all = libraries(PROGRAMS[0].0);
    assert!(all.iter().any(|name| name == "user32.dll"), "{all:?}");
    for late in ["bcrypt.dll", "query.dll", "ws2_32.dll"] {
        assert!(!all.iter().any(|name| name == late), "{late}: {all:?}");
    }
}

/// A janela invisível deste processo, por onde ele é fechado. Quem roda os testes pode ter o seu próprio Snout esperando a tecla.
fn waiter_of(process: u32) -> Option<HWND> {
    let mut window = std::ptr::null_mut();
    loop {
        // SAFETY: a classe termina em zero, e a janela anterior nula quer dizer começar do início.
        unsafe {
            window = FindWindowExW(
                HWND_MESSAGE,
                window,
                wide("snout_key").as_ptr(),
                std::ptr::null(),
            );
            let mut owner = 0;
            GetWindowThreadProcessId(window, &mut owner);
            if window.is_null() || owner == process {
                return (!window.is_null()).then_some(window);
            }
        }
    }
}

#[test]
fn quem_espera_a_tecla_fica_com_ela_ate_ser_fechado() {
    // Ctrl+Alt+Shift+F23, que quase nenhum teclado tem.
    let key = HotKey {
        ctrl: true,
        alt: true,
        shift: true,
        key: VK_F23,
    };
    assert_eq!(key.check(), Ok(()));
    let open = |code: u32| {
        Command::new(PROGRAMS[0].0)
            .args([hotkey::ARGUMENT, &code.to_string()])
            .spawn()
            .unwrap()
    };
    let mut first = open(key.code());
    let start = Instant::now();
    let window = loop {
        if let Some(window) = waiter_of(first.id()) {
            break window;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "não ficou esperando"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(key.check(), Err(Flaw::Taken));
    // Um segundo processo com a mesma tecla, ou com uma que não serve, não fica por aí.
    assert!(!open(key.code()).wait().unwrap().success());
    assert!(!open(0).wait().unwrap().success());
    // SAFETY: a janela é do processo que este teste abriu.
    unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
    assert!(first.wait().unwrap().success());
    assert_eq!(key.check(), Ok(()));
}

/// Abre o programa numa área de trabalho que ninguém vê, para o ícone não aparecer perto do relógio de quem roda os testes, e procura lá a janela de quem espera.
fn on_hidden_desktop(job: impl FnOnce(&dyn Fn(&str) -> OwnedHandle) + Send + 'static) {
    let run = move || {
        let name = wide(&format!("snout-teste-{}", std::process::id()));
        // SAFETY: os textos terminam em zero e as estruturas têm o tamanho informado. A área de trabalho é desta thread até o fim dela, e some com o último que a usa.
        unsafe {
            let none = std::ptr::null();
            let desktop = CreateDesktopW(
                name.as_ptr(),
                none,
                none.cast(),
                0,
                GENERIC_ALL,
                none.cast(),
            );
            assert!(!desktop.is_null());
            assert_ne!(SetThreadDesktop(desktop), 0);
            job(&|arguments: &str| {
                let mut line = wide(&format!("\"{}\" {arguments}", PROGRAMS[0].0));
                let mut place = name.clone();
                let setup = STARTUPINFOW {
                    cb: size_of::<STARTUPINFOW>() as u32,
                    lpDesktop: place.as_mut_ptr(),
                    ..Default::default()
                };
                let mut out = PROCESS_INFORMATION::default();
                let (line, none) = (line.as_mut_ptr(), std::ptr::null());
                let ok = CreateProcessW(
                    none,
                    line,
                    none.cast(),
                    none.cast(),
                    0,
                    0,
                    none.cast(),
                    none,
                    &setup,
                    &mut out,
                );
                assert_ne!(ok, 0);
                drop(OwnedHandle::from_raw_handle(out.hThread));
                OwnedHandle::from_raw_handle(out.hProcess)
            });
        }
    };
    std::thread::spawn(run).join().unwrap();
}

/// Com que número o processo terminou, ou `None` se em dez segundos ele não terminou.
fn end_of(process: &OwnedHandle) -> Option<u32> {
    let mut code = 0;
    // SAFETY: o processo é nosso, e o número só é preenchido.
    unsafe {
        let ended = WaitForSingleObject(process.as_raw_handle(), 10_000) == WAIT_OBJECT_0;
        GetExitCodeProcess(process.as_raw_handle(), &mut code);
        ended.then_some(code)
    }
}

#[test]
fn icone_perto_do_relogio_tem_um_dono_so_e_nao_depende_da_combinacao() {
    on_hidden_desktop(|open| {
        let first = open("--key 0 --icon");
        let start = Instant::now();
        while !hotkey::has_icon() {
            assert!(start.elapsed() < Duration::from_secs(10), "não ficou lá");
            std::thread::sleep(Duration::from_millis(5));
        }
        // Ele está lá só pelo ícone, e a tela de opções não pode dizer que há uma combinação valendo.
        assert!(hotkey::is_there() && !hotkey::is_waiting());
        assert_eq!(end_of(&open("--key 0 --icon")), Some(1));
        hotkey::stop();
        assert_eq!(end_of(&first), Some(0));
        assert!(!hotkey::is_there());
    });
}

/// O pedido da janela, o processo à parte e o aviso de volta. Só na versão de desenvolvimento dá para trocar a área de trabalho por outra pasta, e a de quem roda os testes não pode encher de atalhos.
#[cfg(debug_assertions)]
#[test]
fn atalhos_saem_do_processo_a_parte_e_a_janela_fica_sabendo() {
    const LINK: &str = "3";
    const LINKED: u32 = WM_APP + 5;
    let folder = std::env::temp_dir().join(format!("snout-mesa-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&folder);
    let desktop = folder.join("mesa");
    std::fs::create_dir_all(&desktop).unwrap();
    let mut data = Vec::new();
    for name in ["ação.txt", "sumiu.txt", "outro.txt"] {
        let path = folder.join(name);
        if name != "sumiu.txt" {
            std::fs::write(&path, b"").unwrap();
        }
        let units = wide(path.to_str().unwrap());
        data.extend(units.iter().flat_map(|u| u.to_le_bytes()));
    }
    let none = std::ptr::null_mut();
    // SAFETY: uma janela que só recebe mensagens, criada e destruída nesta thread.
    let window = unsafe {
        let (class, name) = (wide("STATIC"), std::ptr::null());
        CreateWindowExW(
            0,
            class.as_ptr(),
            name,
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            none,
            none,
            std::ptr::null(),
        )
    };
    let reply = (window as isize).to_string();
    let ask = |data: &[u8]| {
        let mut child = Command::new(PROGRAMS[0].0)
            .args(["--folder", LINK, "3", &reply, &reply])
            .env("SNOUT_MESA", &desktop)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(data).unwrap();
        let is_good = child.wait().unwrap().success();
        let mut message = MSG::default();
        // SAFETY: a estrutura só é preenchida.
        let came = unsafe { PeekMessageW(&mut message, window, LINKED, LINKED, PM_REMOVE) };
        (is_good, (came != 0).then_some(message.wParam))
    };
    assert_eq!(ask(&data), (true, Some(2)));
    let made = std::fs::read_dir(&desktop).unwrap();
    let made: Vec<_> = made.map(|entry| entry.unwrap().path()).collect();
    assert_eq!(made.len(), 2, "{made:?}");
    assert!(made.iter().all(|p| p.extension().unwrap() == "lnk"));
    // Sem ninguém para receber um atalho, a janela não pode dizer que ele foi criado.
    let gone = wide(folder.join("sumiu.txt").to_str().unwrap());
    let gone: Vec<u8> = gone.iter().flat_map(|u| u.to_le_bytes()).collect();
    assert_eq!(ask(&gone), (false, None));
    // SAFETY: a janela é deste teste.
    unsafe { DestroyWindow(window) };
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn programas_tem_ficha_com_nome_e_versao() {
    let read = |path: &str, name: &str| {
        let path = wide(path);
        let name = wide(&format!(r"\StringFileInfo\040904B0\{name}"));
        let (mut value, mut len) = (std::ptr::null_mut(), 0);
        // SAFETY: os textos terminam em zero, o buffer tem o tamanho pedido e `value` aponta para dentro dele.
        unsafe {
            let size = GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut());
            let mut data = vec![0_u8; size as usize];
            assert_ne!(
                GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()),
                0
            );
            assert_ne!(
                VerQueryValueW(data.as_ptr().cast(), name.as_ptr(), &mut value, &mut len),
                0
            );
            let units = std::slice::from_raw_parts(value.cast::<u16>(), len as usize - 1);
            String::from_utf16(units).unwrap()
        }
    };
    for (path, title) in PROGRAMS {
        assert_eq!(read(path, "FileDescription"), title);
        assert_eq!(read(path, "ProductVersion"), env!("CARGO_PKG_VERSION"));
    }
}

/// A página de um PDF é desenhada por um processo à parte, que recebe o caminho pela entrada e devolve a imagem pela saída.
#[test]
fn programa_desenha_a_pagina_de_um_pdf_e_termina() {
    use std::io::Write;
    use std::process::Stdio;
    let run = |path: &str, words: [&str; 4]| {
        let mut child = Command::new(PROGRAMS[0].0)
            .args(words)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let units: Vec<u8> = path.encode_utf16().flat_map(u16::to_le_bytes).collect();
        child.stdin.take().unwrap().write_all(&units).unwrap();
        child.wait_with_output().unwrap()
    };
    let sample = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/duas-paginas.pdf").replace('/', "\\");
    let done = run(&sample, ["--page", "1", "80", "80"]);
    assert!(done.status.success());
    // A posição, o total e então um BMP de 40 por 80.
    let number = |at: usize| u32::from_le_bytes(done.stdout[at..at + 4].try_into().unwrap());
    assert_eq!((number(0), number(4)), (1, 2));
    assert_eq!(&done.stdout[8..10], b"BM");
    assert_eq!((number(26), number(30) as i32), (40, 80));
    let gone = run(r"C:\não existe.pdf", ["--page", "0", "80", "80"]);
    assert!(!gone.status.success() && gone.stdout.is_empty());
}

/// O que o programa abrir herda dele o silêncio: um leitor que não consegue começar termina com erro em vez de pôr um aviso do Windows na frente da pessoa.
#[test]
fn erros_do_windows_nao_viram_aviso_na_tela() {
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_DEFAULT_ERROR_MODE;
    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtQueryInformationProcess(
            process: *mut std::ffi::c_void,
            what: i32,
            out: *mut u32,
            size: u32,
            used: *mut u32,
        ) -> i32;
    }
    // O ProcessDefaultHardErrorMode, em que o primeiro bit ligado quer dizer mostrar os avisos.
    const MODE: i32 = 12;
    // Quem roda os testes pode já ter desligado os avisos, e o programa não pode depender disso. Como peneira, ele fica esperando a entrada.
    let mut child = Command::new(PROGRAMS[0].0)
        .arg(snout::sieve::SIEVE)
        .stdin(std::process::Stdio::piped())
        .creation_flags(CREATE_DEFAULT_ERROR_MODE)
        .spawn()
        .unwrap();
    let start = Instant::now();
    loop {
        let mut mode = u32::MAX;
        // SAFETY: o processo é deste teste, e o número tem o tamanho informado.
        let status = unsafe {
            let process = child.as_raw_handle();
            NtQueryInformationProcess(process, MODE, &mut mode, 4, std::ptr::null_mut())
        };
        assert_eq!(status, 0);
        if mode & 1 == 0 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "modo {mode}");
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(child.stdin.take());
    child.wait().unwrap();
}

/// O que a peneira diz de tudo o que recebeu. Com uma ordem pedida, vale a última lista que ela mandou.
fn sift(job: &Job, rows: Vec<Row>) -> Told {
    let mut talk = Process::talk(PROGRAMS[0].0.as_ref(), SIEVE, false).unwrap();
    write_message(&mut talk.to, &job.encode()).unwrap();
    write_message(&mut talk.to, &Reply::Taken(rows).encode()).unwrap();
    drop(talk.to);
    let mut all = Told::default();
    while let Some(raw) = read_message(&mut talk.from, 1 << 20).unwrap() {
        let told = Told::decode(&raw).unwrap();
        all.seen += told.seen;
        all.unread += told.unread;
        if told.is_ranked {
            all.places = told.places;
        } else {
            all.places.extend(told.places);
        }
    }
    all
}

/// Os leitores de fotos e de músicas trazem bibliotecas de outros programas, e por isso também ficam no ajudante, que mesmo sem poder escrever nada precisa conseguir usá-los.
#[test]
fn peneira_filtra_e_ordena_pelo_que_o_arquivo_diz_de_si() {
    let folder = std::env::temp_dir().join(format!("snout-diz-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let samples = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/");
    let photo = std::fs::read(format!("{samples}foto.jpg")).unwrap();
    let sound = std::fs::read(format!("{samples}som.wav")).unwrap();
    let files: [(&str, &[u8]); 4] = [
        ("nota.txt", b"abc"),
        ("foto.jpg", &photo),
        ("som.wav", &sound),
        ("falsa.jpg", b"isto nao e uma foto"),
    ];
    let row = |(name, data): &(&str, &[u8])| {
        std::fs::write(folder.join(name), data).unwrap();
        Row {
            name: name.as_bytes().to_vec(),
            folder: folder.to_str().unwrap().into(),
            size: data.len() as u64,
            ..Default::default()
        }
    };
    let rows: Vec<Row> = files.iter().map(row).collect();
    let ask = |text: &str, order: Option<(&str, bool)>| {
        let job = Job {
            text: text.into(),
            order: order.map(|(field, is_descending)| (field.into(), is_descending)),
            ..Default::default()
        };
        let mut told = sift(&job, rows.clone());
        assert_eq!(told.seen, 4, "{text}");
        if job.order.is_none() {
            told.places.sort_unstable();
        }
        told.places
    };
    assert_eq!(ask("width:48", None), [1]);
    assert_eq!(ask("largura:>48", None), [0u32; 0]);
    assert_eq!(ask("duração:<1s", None), [2]);
    assert_eq!(ask("câmera:focinho", None), [1]);
    let md5 = "md5:900150983cd24fb0d6963f7d28e17f72";
    assert_eq!(ask(md5, None), [0]);
    assert_eq!(ask(&format!("{md5}|width:<50"), None), [0, 1]);
    // Quem não tem a propriedade fica no fim nos dois sentidos, na ordem em que veio.
    let width = "System.Image.HorizontalSize";
    assert_eq!(ask("", Some((width, false))), [1, 0, 2, 3]);
    assert_eq!(ask("", Some((width, true))), [1, 0, 2, 3]);
    let mut by_sum = ask("", Some(("Snout.MD5", false)));
    let up = by_sum.clone();
    by_sum.reverse();
    assert_eq!(ask("", Some(("Snout.MD5", true))), by_sum);
    assert_eq!(up.len(), 4);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A peneira lê os arquivos com a permissão da pessoa. O PDF e o RTF passam pelos leitores do Windows, num ajudante que ela mesma abre e que não pode escrever nada.
#[test]
fn peneira_acha_o_texto_dentro_dos_documentos() {
    let folder = std::env::temp_dir().join(format!("snout-dentro-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let samples = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/");
    let page = std::fs::read(format!("{samples}texto.pdf")).unwrap();
    let letter = std::fs::read(format!("{samples}carta.docx")).unwrap();
    let files: [(&str, &[u8]); 6] = [
        ("contrato.pdf", &page),
        ("estragado.pdf", b"%PDF-1.4 contrato de aluguel"),
        (
            "contrato.rtf",
            br"{\rtf1\ansi Contrato de {\b aluguel}\par}",
        ),
        ("carta.docx", &letter),
        ("contrato.txt", "o CONTRATO de Aluguél".as_bytes()),
        ("outro.txt", b"nada"),
    ];
    let row = |(name, data): &(&str, &[u8])| {
        std::fs::write(folder.join(name), data).unwrap();
        Row {
            name: name.as_bytes().to_vec(),
            folder: folder.to_str().unwrap().into(),
            ..Default::default()
        }
    };
    let rows: Vec<Row> = files.iter().map(row).collect();
    let mut all = sift(
        &Job {
            text: "content:\"contrato de aluguel\"|content:atenciosamente".into(),
            ..Default::default()
        },
        rows,
    );
    all.places.sort_unstable();
    // O estragado o Windows não abre como PDF, e aí ele é lido como o texto que é.
    assert_eq!(
        (all.seen, all.unread, all.places),
        (6, 0, vec![0, 1, 2, 3, 4])
    );
    std::fs::remove_dir_all(&folder).unwrap();
}
