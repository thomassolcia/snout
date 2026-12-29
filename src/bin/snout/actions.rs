//! O que dá para fazer com um item achado: abrir, mostrar na pasta, copiar, renomear, excluir, criar atalho.

use crate::batch::{self, Step};
use crate::dates::{self, Dates, Missed};
use crate::picker::CHANGED;
use crate::shell::{self, Bin};
use snout::fold::to_utf16;
use snout::kind::extension;
use snout::pipe::wide;
use snout::protocol::Row;
use snout::runs;
use snout::setup::{SETTINGS, known_folder, units};
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::Mutex;
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT, DROPEFFECT_COPY, DROPEFFECT_MOVE};
use windows_sys::Win32::UI::Shell::{
    CFSTR_PREFERREDDROPEFFECT, DROPFILES, FOLDERID_LocalAppData, FOLDERID_System,
    SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, SW_SHOWNORMAL, WM_APP};
use windows_sys::core::{PCWSTR, w};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open,
    OpenWith,
    Reveal,
    Cut,
    Copy,
    /// Copiar e mover para uma pasta que a pessoa escolhe.
    CopyTo,
    MoveTo,
    CopyName,
    CopyPath,
    CopyFolder,
    CopyStem,
    /// As colunas da lista, com o título de cada uma, para colar numa planilha.
    CopyTable,
    /// O terminal, na pasta do item ou dentro dele, se for uma.
    Terminal,
    /// Um atalho na área de trabalho.
    Link,
    Rename,
    /// Mudar as datas que o disco guarda.
    Dates,
    Delete,
    /// Excluir sem passar pela Lixeira.
    Erase,
    Properties,
}

impl Action {
    /// Se vale para o primeiro da lista quando ninguém escolheu nada. O que mexe no arquivo ou cria outro só vale para um item escolhido de propósito.
    pub fn may_guess(self) -> bool {
        !matches!(
            self,
            Self::Cut
                | Self::CopyTo
                | Self::MoveTo
                | Self::Link
                | Self::Rename
                | Self::Dates
                | Self::Delete
                | Self::Erase
        )
    }
}

pub fn with_zero(raw: &[u8]) -> Vec<u16> {
    let mut out = to_utf16(raw);
    out.push(0);
    out
}

pub fn paths<'a>(rows: impl IntoIterator<Item = &'a Row>) -> Vec<Vec<u16>> {
    let path = |row: &Row| with_zero(&row.path());
    rows.into_iter().map(path).collect()
}

pub fn run(action: Action, rows: &[Row], window: HWND) -> io::Result<()> {
    match action {
        Action::Open => {
            let folders: Vec<_> = rows.iter().map(|r| with_zero(&r.folder)).collect();
            let paths = paths(rows);
            in_background(move || {
                for (path, folder) in paths.iter().zip(&folders) {
                    open(path, folder);
                }
            });
            Ok(())
        }
        Action::Reveal => {
            let groups: Vec<_> = by_folder(rows).into_iter().map(paths).collect();
            in_background(move || {
                for group in groups {
                    if shell::reveal(&group).is_err() {
                        // O arquivo sumiu entre a busca e o clique. Abrir o caminho faz o Windows explicar isso.
                        open(&group[0], &[]);
                    }
                }
            });
            Ok(())
        }
        Action::OpenWith => {
            let path = with_zero(&rows[0].path());
            in_background(move || launch(&path, &[], w!("openas"), SEE_MASK_INVOKEIDLIST));
            Ok(())
        }
        // A janela de propriedades vive na thread que a pediu, então precisa ser a principal.
        Action::Properties => match &paths(rows)[..] {
            [path] => {
                launch(path, &[], w!("properties"), SEE_MASK_INVOKEIDLIST);
                Ok(())
            }
            paths => shell::properties(paths),
        },
        Action::Cut => copy_files(window, &outermost(rows), DROPEFFECT_MOVE),
        Action::Copy => copy_files(window, &rows.iter().collect::<Vec<_>>(), DROPEFFECT_COPY),
        Action::CopyPath => copy(window, &lines(rows.iter().map(Row::path)), None),
        Action::CopyName => copy(window, &lines(rows.iter().map(|r| r.name.clone())), None),
        Action::CopyFolder => copy(window, &lines(places(rows).into_iter()), None),
        Action::CopyStem => copy(window, &lines(rows.iter().map(stem)), None),
        Action::Terminal => {
            let folder = with_zero(&terminal_place(&rows[0]));
            in_background(move || {
                let is_open = terminals().is_ok_and(|[first, last]| {
                    start_in(&folder, &first, w!("-d ."), SW_SHOWNORMAL, true)
                        || start_in(&folder, &last, w!(""), SW_SHOWNORMAL, false)
                });
                if !is_open {
                    // SAFETY: a chamada só toca um som.
                    unsafe { MessageBeep(MB_ICONWARNING) };
                }
            });
            Ok(())
        }
        Action::Delete | Action::Erase => {
            let bin = if action == Action::Delete {
                Bin::Recycle
            } else {
                Bin::Forever
            };
            let paths = paths(outermost(rows));
            change(window, move |window| shell::delete(window, &paths, bin));
            Ok(())
        }
        // Precisam do nome novo, que vem da edição na lista, do processo de `picker` ou das colunas da janela.
        Action::CopyTable
        | Action::Dates
        | Action::Rename
        | Action::CopyTo
        | Action::MoveTo
        | Action::Link => Err(io::ErrorKind::InvalidInput.into()),
    }
}

/// Os itens juntos por pasta, na ordem em que aparecem. Cada disco fica sozinho: a pasta dele é o computador.
pub fn by_folder(rows: &[Row]) -> Vec<Vec<&Row>> {
    let mut out: Vec<Vec<&Row>> = Vec::new();
    let mut places = HashMap::new();
    for row in rows {
        let next = out.len();
        let at = if row.folder.is_empty() {
            next
        } else {
            *places.entry(&row.folder).or_insert(next)
        };
        if at == next {
            out.push(Vec::new());
        }
        out[at].push(row);
    }
    out
}

/// Os itens sem os que estão dentro de uma pasta também escolhida, que vão junto com ela. Pedir os dois daria erro no segundo.
pub fn outermost(rows: &[Row]) -> Vec<&Row> {
    // O caminho de um disco termina em barra, e a pasta de quem está nele, não.
    let full = |row: &Row| {
        row.path()
            .strip_suffix(b"\\")
            .map_or_else(|| row.path(), Vec::from)
    };
    let folders: HashSet<Vec<u8>> = rows.iter().filter(|r| r.is_dir).map(full).collect();
    let is_inside = |row: &Row| {
        let mut above = &row.folder[..];
        loop {
            if folders.contains(above) {
                return true;
            }
            match above.iter().rposition(|b| *b == b'\\') {
                Some(end) => above = &above[..end],
                None => return false,
            }
        }
    };
    rows.iter().filter(|row| !is_inside(row)).collect()
}

/// As pastas em que os itens estão, uma vez cada. Um disco não está em nenhuma, e fica ele mesmo.
fn places(rows: &[Row]) -> Vec<Vec<u8>> {
    let place = |row: &Row| {
        if row.folder.is_empty() {
            row.path()
        } else {
            // A pasta de quem está na raiz de um disco vem sem a barra, e `C:` sozinho não é a raiz.
            terminal_place(&Row {
                is_dir: false,
                ..row.clone()
            })
        }
    };
    let mut seen = HashSet::new();
    let places = rows.iter().map(place);
    places.filter(|place| seen.insert(place.clone())).collect()
}

/// O nome sem a extensão. Um que é só ela, como `.config`, fica inteiro.
fn stem(row: &Row) -> Vec<u8> {
    let extension = if row.is_dir {
        &[]
    } else {
        extension(&row.name)
    };
    let end = row.name.len() - extension.len();
    match row.name[..end].strip_suffix(b".") {
        Some(stem) if !stem.is_empty() && !extension.is_empty() => stem.to_vec(),
        _ => row.name.clone(),
    }
}

fn terminal_place(row: &Row) -> Vec<u8> {
    if row.is_dir {
        return row.path();
    }
    let mut place = row.folder.clone();
    if place.ends_with(b":") {
        place.push(b'\\');
    }
    place
}

/// O Terminal do Windows, que pode ter sido removido, e o PowerShell, que vem com todo Windows. Sempre o caminho inteiro: só com o nome, o Windows procura primeiro na pasta aberta, e um programa que alguém deixou lá rodaria no lugar deles.
fn terminals() -> io::Result<[Vec<u16>; 2]> {
    let [apps, system] = [
        (&FOLDERID_LocalAppData, r"Microsoft\WindowsApps\wt.exe"),
        (&FOLDERID_System, r"WindowsPowerShell\v1.0\powershell.exe"),
    ]
    .map(|(folder, program)| known_folder(folder).map(|folder| units(&folder.join(program))));
    Ok([apps?, system?])
}

/// Abre um programa com esta pasta como a de trabalho, e diz se ele abriu. `program` é o caminho inteiro dele. A pasta não vai na linha de comando, onde um `;` ou uma barra no fim mudariam o sentido.
fn start_in(folder: &[u16], program: &[u16], words: PCWSTR, show: i32, is_quiet: bool) -> bool {
    let quiet = if is_quiet { SEE_MASK_FLAG_NO_UI } else { 0 };
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | quiet,
        lpFile: program.as_ptr(),
        lpParameters: words,
        lpDirectory: folder.as_ptr(),
        nShow: show,
        ..Default::default()
    };
    // SAFETY: os textos terminam em zero e vivem durante a chamada, que espera o programa abrir.
    unsafe { ShellExecuteExW(&mut info) != 0 }
}

/// Um item por linha, no formato da área de transferência.
fn lines(items: impl Iterator<Item = Vec<u8>>) -> Vec<u16> {
    with_zero(&items.collect::<Vec<_>>().join(&b"\r\n"[..]))
}

pub fn rename(row: &Row, name: &str, window: HWND) {
    let (old, path) = (row.path(), with_zero(&row.path()));
    let new = Row {
        name: name.into(),
        ..row.clone()
    };
    let (new, name) = (new.path(), wide(name));
    change(window, move |window| {
        let result = shell::rename(window, &path, &name);
        if was_renamed(&old, &new) {
            runs::rename(SETTINGS, &old, &new);
        }
        result
    });
}

/// O que uma thread deixou para a janela que a mandou trabalhar. Há várias no mesmo processo, e uma não pode contar o problema da outra.
struct Mail<T>(Mutex<Vec<(isize, T)>>);

impl<T> Mail<T> {
    const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    /// Fica no lugar do que ainda houvesse para esta janela.
    fn leave(&self, window: isize, what: Option<T>) {
        let mut all = self.0.lock().unwrap();
        all.retain(|(to, _)| *to != window);
        all.extend(what.map(|what| (window, what)));
    }

    fn take(&self, window: isize) -> Option<T> {
        let mut all = self.0.lock().unwrap();
        let at = all.iter().position(|(to, _)| *to == window)?;
        Some(all.swap_remove(at).1)
    }
}

/// Os nomes novos de vários terminaram de ser postos. `w` é quantos.
pub const RENAMED: u32 = WM_APP + 22;

/// Por que os nomes de vários não mudaram.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    /// O item em que o Windows parou.
    pub name: String,
    /// O nome que ele teria já era de outro.
    pub is_taken: bool,
    /// Os que já tinham mudado voltaram a se chamar como antes.
    pub is_undone: bool,
}

static FAILURES: Mail<Failure> = Mail::new();

pub fn rename_failure(window: HWND) -> Option<Failure> {
    FAILURES.take(window as isize)
}

/// O caminho de antes e o de depois de cada item que muda de nome.
fn moves(rows: &[Row], names: &[String]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let pairs = rows.iter().zip(names);
    let changed = pairs.filter(|(row, name)| batch::is_changed(row, name));
    let new = |(row, name): (&Row, &String)| {
        let new = Row {
            name: name.clone().into(),
            ..row.clone()
        };
        (row.path(), new.path())
    };
    changed.map(new).collect()
}

/// Põe os nomes novos em todos ou em nenhum: se um não der, os que já mudaram voltam.
pub fn rename_many(rows: &[Row], names: &[String], window: HWND) {
    let mut spares = 0;
    let steps = batch::steps(rows, names, || {
        spares += 1;
        format!("~snout-{}-{spares}", std::process::id())
    });
    let moves = moves(rows, names);
    let window = window as isize;
    in_background(move || {
        let window = window as HWND;
        let failure = rename_steps(window, &steps);
        let is_done = failure.is_none();
        FAILURES.leave(window as isize, failure);
        if is_done {
            // Os de um troca-troca não podem se ler depois de já trocados.
            runs::rename_many(SETTINGS, moves.iter());
        }
        // SAFETY: as chamadas só deixam recados, e uma janela que já fechou não os recebe.
        unsafe {
            PostMessageW(window, CHANGED, 0, 0);
            PostMessageW(window, RENAMED, moves.len(), 0);
        }
    });
}

/// As datas terminaram de mudar. `w` é em quantos.
pub const DATED: u32 = WM_APP + 23;

static MISSED: Mail<Missed> = Mail::new();

pub fn missed_dates(window: HWND) -> Option<Missed> {
    MISSED.take(window as isize)
}

pub fn change_dates(rows: &[Row], dates: Dates, window: HWND) {
    let (rows, window) = (rows.to_vec(), window as isize);
    in_background(move || {
        let (done, missed) = dates::write_all(&rows, dates);
        MISSED.leave(window, missed);
        // SAFETY: as chamadas só deixam recados, e uma janela que já fechou não os recebe.
        unsafe {
            PostMessageW(window as HWND, CHANGED, 0, 0);
            PostMessageW(window as HWND, DATED, done, 0);
        }
    });
}

fn rename_steps(window: HWND, steps: &[Step]) -> Option<Failure> {
    let raw = |step: &Step| [with_zero(&step.path), with_zero(&step.name)];
    let raws: Vec<_> = steps.iter().map(raw).collect();
    let reach = shell::rename_all(window, &raws, true).unwrap_or_default();
    let done = reach.done;
    let mut failed = steps.get(done)?;
    // Se parou num nome provisório, quem interessa é o item que estava nele.
    while let Some(before) = steps[..done].iter().find(|s| s.target() == failed.path) {
        failed = before;
    }
    let is_undone = undo(window, &steps[..done]) && !reach.is_lost;
    let name = failed.path.rsplit(|b| *b == b'\\').next().unwrap_or(&[]);
    Some(Failure {
        name: String::from_utf8_lossy(name).into_owned(),
        is_taken: reach.is_taken,
        is_undone,
    })
}

/// Devolve os nomes antigos, da última troca para a primeira, e diz se voltaram todos. Um que não possa voltar não segura os outros.
fn undo(window: HWND, steps: &[Step]) -> bool {
    let back = steps.iter().rev().map(|step| {
        let back = step.back();
        [with_zero(&back.path), with_zero(&back.name)]
    });
    let back: Vec<_> = back.collect();
    let (mut left, mut is_whole) = (&back[..], true);
    while !left.is_empty() {
        let done = shell::rename_all(window, left, false).map_or(0, |reach| reach.done);
        is_whole &= done == left.len();
        left = left.get(done + 1..).unwrap_or(&[]);
    }
    is_whole
}

pub fn exists(path: &[u8]) -> bool {
    // SAFETY: o caminho termina em zero e a chamada só consulta.
    unsafe { GetFileAttributesW(with_zero(path).as_ptr()) != INVALID_FILE_ATTRIBUTES }
}

/// Quem desiste numa pergunta do Explorer também volta sem erro, então quem diz é o disco.
fn was_renamed(old: &[u8], new: &[u8]) -> bool {
    let lower = |path: &[u8]| String::from_utf8_lossy(path).to_lowercase();
    exists(new) && (!exists(old) || lower(old) == lower(new))
}

/// Mexe em um arquivo sem travar a janela. O Explorer explica os próprios erros. O som é para quando ele nem chegou a começar, como num arquivo que acabou de sumir.
fn change(window: HWND, work: impl FnOnce(HWND) -> io::Result<()> + Send + 'static) {
    let window = window as isize;
    in_background(move || {
        let result = work(window as HWND);
        // SAFETY: as chamadas só tocam um som ou mandam um aviso, que uma janela que já fechou não recebe.
        unsafe {
            if result.is_err() {
                MessageBeep(MB_ICONWARNING);
            }
            PostMessageW(window as HWND, CHANGED, 0, 0);
        }
    });
}

static WORKING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// Espera o que ainda estiver em andamento. Sem isso, fechar o Snout no meio de uma exclusão grande a deixaria pela metade.
pub fn finish() {
    let working = std::mem::take(&mut *WORKING.lock().unwrap());
    for work in working {
        _ = work.join();
    }
}

/// Abrir um programa pode levar segundos, e a janela não precisa esperar por isso.
fn in_background(work: impl FnOnce() + Send + 'static) {
    let work = std::thread::spawn(|| {
        let mode = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32;
        // SAFETY: o COM é ligado e desligado na mesma thread.
        unsafe {
            let ready = CoInitializeEx(std::ptr::null(), mode) >= 0;
            work();
            if ready {
                CoUninitialize();
            }
        }
    });
    let mut working = WORKING.lock().unwrap();
    working.retain(|w| !w.is_finished());
    working.push(work);
}

fn open(path: &[u16], folder: &[u16]) {
    launch(path, folder, std::ptr::null(), 0);
}

/// Abre um endereço no navegador de sempre.
pub fn browse(address: &str) {
    let address = wide(address);
    in_background(move || open(&address, &[]));
}

/// Se algo der errado, quem avisa é o próprio Windows, com a mesma mensagem do Explorer. `verb` nulo quer dizer abrir com o programa de sempre.
fn launch(path: &[u16], folder: &[u16], verb: PCWSTR, mask: u32) {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | mask,
        lpVerb: verb,
        lpFile: path.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    if folder.len() > 1 {
        info.lpDirectory = folder.as_ptr();
    }
    // SAFETY: os textos terminam em zero e vivem durante a chamada, que espera o fim da abertura.
    unsafe { ShellExecuteExW(&mut info) };
}

pub fn bytes_of(units: &[u16]) -> Vec<u8> {
    units.iter().flat_map(|u| u.to_le_bytes()).collect()
}

/// Um texto pronto na área de transferência.
pub fn copy_text(window: HWND, text: &[u8]) -> io::Result<()> {
    copy(window, &with_zero(text), None)
}

/// A lista de arquivos no formato que o Explorer cola. Cada caminho já vem com o zero do fim.
fn drop_list(paths: &[Vec<u16>]) -> Vec<u8> {
    let start = size_of::<DROPFILES>();
    let mut out = vec![0; start];
    out[..4].copy_from_slice(&(start as u32).to_le_bytes());
    // O último campo diz que os nomes estão em UTF-16.
    out[start - 4..].copy_from_slice(&1u32.to_le_bytes());
    for path in paths {
        out.extend(bytes_of(path));
    }
    out.extend([0, 0]);
    out
}

/// Copia ou recorta os arquivos. O caminho deles vai junto, em texto: o Explorer cola o arquivo e um editor cola o caminho.
fn copy_files(window: HWND, rows: &[&Row], effect: u32) -> io::Result<()> {
    let list = drop_list(&paths(rows.iter().copied()));
    let text = lines(rows.iter().map(|r| r.path()));
    copy(window, &text, Some((list, effect)))
}

/// Põe um texto na área de transferência e, com `files`, também a lista de arquivos e se colar é copiar ou mover.
fn copy(window: HWND, text: &[u16], files: Option<(Vec<u8>, u32)>) -> io::Result<()> {
    // SAFETY: a área de transferência fica aberta só dentro deste bloco.
    unsafe {
        if OpenClipboard(window) == 0 {
            return Err(io::Error::last_os_error());
        }
        EmptyClipboard();
        let mut result = put(CF_UNICODETEXT as u32, &bytes_of(text));
        if let Some((list, effect)) = files {
            let format = RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT);
            result = result
                .and_then(|()| put(CF_HDROP as u32, &list))
                .and_then(|()| put(format, &effect.to_le_bytes()));
        }
        CloseClipboard();
        result
    }
}

/// # Safety
/// A área de transferência precisa estar aberta por esta thread.
unsafe fn put(format: u32, bytes: &[u8]) -> io::Result<()> {
    // SAFETY: o bloco tem o tamanho do que é copiado nele. Depois de entregue, o dono é o Windows.
    unsafe {
        let block = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if block.is_null() {
            return Err(io::Error::last_os_error());
        }
        let place = GlobalLock(block).cast::<u8>();
        if !place.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), place, bytes.len());
            GlobalUnlock(block);
            if !SetClipboardData(format, block).is_null() {
                return Ok(());
            }
        }
        let error = io::Error::last_os_error();
        GlobalFree(block);
        Err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_janela_so_ouve_o_que_e_dela() {
        let mail = Mail::new();
        mail.leave(1, Some("um"));
        mail.leave(2, Some("dois"));
        assert_eq!(mail.take(3), None);
        assert_eq!(mail.take(1), Some("um"));
        assert_eq!(mail.take(1), None);
        // Quando a segunda tentativa dá certo, o problema da primeira não pode aparecer.
        mail.leave(2, None);
        assert_eq!(mail.take(2), None);
    }

    #[test]
    fn so_o_que_nao_mexe_no_arquivo_vale_sem_escolher() {
        for action in [Action::Open, Action::Reveal, Action::Copy, Action::CopyPath] {
            assert!(action.may_guess(), "{action:?}");
        }
        let risky = [
            Action::Cut,
            Action::Rename,
            Action::Dates,
            Action::Delete,
            Action::Erase,
        ];
        let others = [Action::CopyTo, Action::MoveTo, Action::Link];
        for action in risky.into_iter().chain(others) {
            assert!(!action.may_guess(), "{action:?}");
        }
    }

    #[test]
    fn lista_de_arquivos_no_formato_do_explorer() {
        let two = [r"C:\ação.txt", r"D:\b"].map(|p| with_zero(p.as_bytes()));
        for (paths, wanted) in [
            (&two[..1], "C:\\ação.txt\0\0"),
            (&two[..], "C:\\ação.txt\0D:\\b\0\0"),
        ] {
            let list = drop_list(paths);
            assert_eq!(list[..4], 20u32.to_le_bytes());
            assert_eq!(list[16..20], 1u32.to_le_bytes());
            let units: Vec<u16> = list[20..]
                .as_chunks()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            assert_eq!(String::from_utf16(&units).unwrap(), wanted);
        }
    }

    fn row(folder: &str, name: &str, is_dir: bool) -> Row {
        Row {
            is_dir,
            name: name.into(),
            folder: folder.into(),
            ..Default::default()
        }
    }

    #[test]
    fn outros_dados_do_item() {
        let text = |all: Vec<Vec<u8>>| {
            all.into_iter()
                .map(|t| String::from_utf8(t).unwrap())
                .collect::<Vec<_>>()
        };
        let rows = [
            row(r"C:\a", "nota.final.txt", false),
            row(r"C:\a", "pasta.v2", true),
            row("D:", "solto", false),
            row("", "E:", true),
            row(r"C:\a", ".config", false),
        ];
        assert_eq!(text(places(&rows)), [r"C:\a", r"D:\", r"E:\"]);
        assert_eq!(
            text(rows.iter().map(terminal_place).collect()),
            [r"C:\a", r"C:\a\pasta.v2", r"D:\", r"E:\", r"C:\a"]
        );
        let stems = text(rows.iter().map(stem).collect());
        assert_eq!(stems, ["nota.final", "pasta.v2", "solto", "E:", ".config"]);
    }

    /// O terminal de verdade abriria uma janela, então quem responde é um programa que só escreve onde está.
    #[test]
    fn programa_abre_na_pasta_mesmo_com_nome_estranho() {
        let folder =
            std::env::temp_dir().join(format!("snout-aqui; -x & ação-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let raw = wide(folder.to_str().unwrap());
        assert!(start_in(
            &raw,
            &units(&known_folder(&FOLDERID_System).unwrap().join("cmd.exe")),
            w!("/c echo aqui> marca.txt"),
            0,
            true
        ));
        let mark = folder.join("marca.txt");
        let start = std::time::Instant::now();
        while !std::fs::read_to_string(&mark).is_ok_and(|t| t.starts_with("aqui")) {
            assert!(
                start.elapsed().as_secs() < 20,
                "o programa não abriu na pasta"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!start_in(
            &raw,
            &wide("snout-que-nao-existe.exe"),
            w!(""),
            0,
            true
        ));
        // O programa ainda pode estar saindo da pasta.
        while std::fs::remove_dir_all(&folder).is_err() && start.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// Quem põe um `powershell.exe` numa pasta que a pessoa baixou não pode ganhar a vez do verdadeiro.
    #[test]
    fn terminal_nao_e_um_programa_que_esteja_na_pasta() {
        let folder = std::env::temp_dir().join(format!("snout-plantado-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let raw = wide(folder.to_str().unwrap());
        let mark = folder.join("marca.txt");
        // O programa plantado é o `cmd`. O PowerShell de verdade não entende este `if`, e sai sem fazer nada.
        let shell = std::env::var_os("ComSpec").unwrap();
        let words = w!("/nop /c if exist . echo x> marca.txt");
        let run = |program: &[u16]| {
            let start = std::time::Instant::now();
            let is_open = start_in(&raw, program, words, 0, true);
            while is_open && !mark.exists() && start.elapsed().as_secs() < 2 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            // Ele aparece antes de estar escrito, e até lá não sai.
            while mark.exists() && std::fs::remove_file(&mark).is_err() {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            is_open && start.elapsed().as_secs() < 2
        };
        for name in ["hostname.exe", "wt.exe", "powershell.exe"] {
            std::fs::copy(&shell, folder.join(name)).unwrap();
        }
        // É isto que acontece com quem chama só pelo nome.
        assert!(run(&wide("hostname.exe")));
        let [first, last] = terminals().unwrap();
        assert!(!run(&last), "rodou o programa da pasta");
        // Sem o Terminal do Windows instalado, o da pasta também não serve no lugar dele. O verdadeiro abriria uma janela.
        let gone = String::from_utf16(&first)
            .unwrap()
            .replace("Local", "Sumiu");
        assert!(!run(&wide(gone.trim_end_matches('\0'))));
        for program in [first, last] {
            let path = std::path::PathBuf::from(String::from_utf16(&program).unwrap());
            assert!(path.is_absolute(), "{path:?}");
        }
        let start = std::time::Instant::now();
        while std::fs::remove_dir_all(&folder).is_err() && start.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    fn names(rows: &[&Row]) -> Vec<String> {
        let name = |r: &&Row| String::from_utf8(r.name.clone()).unwrap();
        rows.iter().map(name).collect()
    }

    #[test]
    fn um_que_nao_da_devolve_o_nome_dos_outros() {
        use std::os::windows::fs::OpenOptionsExt;
        shell::start();
        let folder = std::env::temp_dir().join(format!("snout-todos-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let names = ["a", "b", "c", "d"];
        for name in names {
            std::fs::write(folder.join(name), name).unwrap();
        }
        let rows = names.map(|name| row(folder.to_str().unwrap(), name, false));
        let read = || names.map(|n| std::fs::read_to_string(folder.join(n)).unwrap_or_default());
        let mut open = std::fs::OpenOptions::new();
        let open = open
            .read(true)
            .share_mode(0)
            .open(folder.join("d"))
            .unwrap();
        // A e B trocam de lugar, C muda e D está preso.
        let steps = |to: [&str; 4]| {
            let mut spares = 0;
            batch::steps(&rows, &to.map(str::to_owned), || {
                spares += 1;
                format!("~{spares}")
            })
        };
        let none = std::ptr::null_mut();
        let failure = rename_steps(none, &steps(["b", "a", "x", "y"])).unwrap();
        assert_eq!((&*failure.name, failure.is_undone), ("d", true));
        drop(open);
        assert_eq!(read(), names);
        assert_eq!(rename_steps(none, &steps(["b", "a", "d", "c"])), None);
        assert_eq!(read(), ["b", "a", "d", "c"]);
        // O nome provisório não aparece no aviso: `z` não existe mais quando chega a vez dele.
        let step = |from: &str, to: &str| Step {
            path: rows[0]
                .path()
                .strip_suffix(b"a")
                .unwrap()
                .iter()
                .copied()
                .chain(from.bytes())
                .collect(),
            name: to.into(),
        };
        let bad = [step("a", "~9"), step("~9", "nome?")];
        let failure = rename_steps(none, &bad).unwrap();
        assert_eq!((&*failure.name, failure.is_undone), ("a", true));
        assert_eq!(read(), ["b", "a", "d", "c"]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn so_entra_na_conta_quem_muda_de_nome() {
        let mut rows = ["a", "b", ""].map(|name| row(r"C:\x", name, false));
        rows[2].name = b"c\xED\xA0\x80".to_vec();
        let names = ["a", "B", "c\u{FFFD}\u{FFFD}\u{FFFD}"].map(str::to_owned);
        let wanted = (br"C:\x\b".to_vec(), br"C:\x\B".to_vec());
        assert_eq!(moves(&rows, &names), [wanted]);
    }

    #[test]
    fn nome_que_alguem_tomou_nao_se_perde_na_ida_nem_na_volta() {
        shell::start();
        let folder = std::env::temp_dir().join(format!("snout-tomado-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let names = ["a", "b", "c"];
        for name in ["a", "b", "c", "dono"] {
            std::fs::write(folder.join(name), name).unwrap();
        }
        let rows = names.map(|name| row(folder.to_str().unwrap(), name, false));
        let read = |names: [&str; 4]| {
            names.map(|n| std::fs::read_to_string(folder.join(n)).unwrap_or_default())
        };
        let steps = |to: [&str; 3]| batch::steps(&rows, &to.map(str::to_owned), String::new);
        let none = std::ptr::null_mut();
        let failure = rename_steps(none, &steps(["x", "dono", "z"])).unwrap();
        let wanted = Failure {
            name: "b".to_owned(),
            is_taken: true,
            is_undone: true,
        };
        assert_eq!(failure, wanted);
        assert_eq!(read(["a", "b", "c", "dono"]), ["a", "b", "c", "dono"]);
        // Antes de os nomes voltarem, alguém cria outro `b`.
        let steps = steps(["x", "y", "z"]);
        assert_eq!(rename_steps(none, &steps), None);
        std::fs::write(folder.join("b"), "outro").unwrap();
        assert!(!undo(none, &steps));
        assert_eq!(read(["a", "b", "c", "y"]), ["a", "outro", "c", "b"]);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 5);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn so_conta_como_renomeado_o_que_o_disco_confirma() {
        let folder = std::env::temp_dir().join(format!("snout-nome-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = |name: &str| folder.join(name).to_str().unwrap().as_bytes().to_vec();
        std::fs::write(folder.join("b.txt"), "").unwrap();
        assert!(was_renamed(&path("a.txt"), &path("b.txt")));
        assert!(was_renamed(&path("b.txt"), &path("B.txt")));
        assert!(!was_renamed(&path("b.txt"), &path("c.txt")));
        // O nome novo já era de outro, e a pessoa desistiu.
        std::fs::write(folder.join("a.txt"), "").unwrap();
        assert!(!was_renamed(&path("a.txt"), &path("b.txt")));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn varios_itens_viram_uma_linha_cada_um() {
        let rows = [row(r"C:\a", "ação.txt", false), row("", "D:", true)];
        let text = |units: Vec<u16>| String::from_utf16(&units).unwrap();
        let of_paths = text(lines(rows.iter().map(Row::path)));
        assert_eq!(of_paths, "C:\\a\\ação.txt\r\nD:\\\0");
        assert_eq!(
            text(lines(rows[..1].iter().map(Row::path))),
            "C:\\a\\ação.txt\0"
        );
    }

    #[test]
    fn o_que_esta_dentro_de_uma_pasta_escolhida_vai_com_ela() {
        let rows = [
            row(r"C:\fotos\praia", "1.jpg", false),
            row(r"C:\fotos", "praia", true),
            row(r"C:\fotos", "praia 2.jpg", false),
            row(r"C:\fotos\praia 2", "2.jpg", false),
            row(r"C:\fotos\praia\dia\tarde", "3.jpg", false),
            row(r"D:\fotos\praia", "4.jpg", false),
            // Um arquivo não leva nada com ele, mesmo que o nome pareça o de uma pasta.
            row(r"D:\fotos", "praia", false),
        ];
        let left = names(&outermost(&rows));
        assert_eq!(left, ["praia", "praia 2.jpg", "2.jpg", "4.jpg", "praia"]);
        let disk = [row("", "C:", true), row(r"C:\fotos", "1.jpg", false)];
        assert_eq!(names(&outermost(&disk)), ["C:"]);
    }

    #[test]
    fn itens_da_mesma_pasta_se_juntam() {
        let rows = [
            row(r"C:\a", "1", false),
            row("", "C:", true),
            row(r"C:\b", "2", false),
            row(r"C:\a", "3", false),
            row("", "D:", true),
        ];
        let groups: Vec<_> = by_folder(&rows).iter().map(|g| names(g)).collect();
        assert_eq!(groups, [vec!["1", "3"], vec!["C:"], vec!["2"], vec!["D:"]]);
    }
}
