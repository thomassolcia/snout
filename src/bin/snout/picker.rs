//! A pergunta por uma pasta e, se for o caso, a cópia ou a mudança para ela, num processo que existe só para isso. Os atalhos na área de trabalho também saem daqui, sem pergunta nenhuma, e a lista que vai para um arquivo, com a pergunta de onde guardar.
//!
//! O seletor e a cópia carregam partes do Explorer que não saem mais da memória, e na janela de busca elas ocupariam mais do que ela inteira. Um atalho só já custava 1,5 MB. Assim também dá para fechar o Snout no meio de uma cópia grande.

use crate::actions::bytes_of;
use crate::excluded;
use crate::export::{self, Extra, Format, List};
use crate::format::Local;
use crate::shell::{self, AnyFile, Question, Transfer};
use snout::efu;
use snout::panel::{Page, Panel, explain};
use snout::pipe::wide;
use snout::protocol::PIPE;
use snout::text::{Text, text};
use snout::theme;
use std::ffi::OsString;
use std::io::{self, Read};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, HWND, LPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MB_ICONWARNING, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SendMessageW, WM_APP,
    WM_COPYDATA,
};
use windows_sys::core::GUID;

/// O que faz o programa perguntar por uma pasta em vez de abrir a janela.
pub const ARGUMENT: &str = "--folder";
/// Marca a resposta, para não confundir com a mensagem de outro programa.
const MARK: usize = u32::from_le_bytes(*b"snot") as usize;
/// O Windows lembra a última pasta usada com cada número destes. Copiar e mover dividem a mesma.
const DESTINATIONS: GUID = GUID::from_u128(0x6f0b8c52_3d1e_4a97_9c44_51a7e2d08b36);

/// A pasta das listas exportadas não tem a ver com a das cópias.
const LISTS: GUID = GUID::from_u128(0x1c0d8a37_92fb_4e5e_8b61_7f3a9d2c4e18);

/// Os atalhos ficaram prontos. A mensagem leva quantos são.
pub const LINKED: u32 = WM_APP + 5;
/// A exportação terminou. A mensagem leva quantos itens foram e, depois, se deu certo.
pub const EXPORTED: u32 = WM_APP + 6;

/// Quantos itens a exportação já leu, e de quantos. A janela responde se é para parar.
pub const EXPORTING: u32 = WM_APP + 9;
/// Uma janela ocupada demais para responder não segura a exportação mais do que isto, em milésimos.
const REPLY_IN: u32 = 1000;

/// Um arquivo mudou de lugar ou de nome, ou sumiu, por ordem da janela. Onde não há diário, só relendo dá para ver.
pub const CHANGED: u32 = WM_APP + 8;

/// Para que o processo é aberto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Purpose {
    /// Só devolve a pasta, para a tela de opções.
    Folder,
    Copy,
    Move,
    /// Não pergunta nada: a pasta é a área de trabalho.
    Link,
    /// Guarda a lista num arquivo.
    Export,
    /// Pergunta qual lista guardada abrir.
    List,
}

impl Purpose {
    /// Na ordem em que são declarados, que é o número de cada um na linha de comando.
    const ALL: [Self; 6] = [
        Self::Folder,
        Self::Copy,
        Self::Move,
        Self::Link,
        Self::Export,
        Self::List,
    ];
}

/// O pedido que a janela faz ao processo.
#[derive(Debug, PartialEq)]
pub struct Request {
    pub purpose: Purpose,
    /// Quantos itens a pessoa escolheu. Os que chegam podem ser menos, porque o que está dentro de uma pasta escolhida vai com ela.
    pub count: usize,
    /// A janela que recebe a resposta e a que fica por baixo do seletor.
    pub reply: HWND,
    pub owner: HWND,
    /// De quem é a lista que vai para o arquivo: do serviço ou de uma lista guardada.
    pub pipe: String,
}

impl Request {
    pub fn arguments(&self) -> String {
        let (reply, owner) = (self.reply as isize, self.owner as isize);
        let purpose = self.purpose as usize;
        let (count, pipe) = (self.count, &self.pipe);
        format!("{ARGUMENT} {purpose} {count} {reply} {owner} {pipe}")
    }

    fn read(mut words: impl Iterator<Item = String>) -> Option<Self> {
        let mut number = || words.next()?.parse::<isize>().ok();
        let mut next = || number();
        Some(Self {
            purpose: *Purpose::ALL.get(usize::try_from(next()?).ok()?)?,
            count: usize::try_from(next()?).ok()?,
            reply: next()? as HWND,
            owner: next()? as HWND,
            pipe: words.next().unwrap_or_else(|| PIPE.to_owned()),
        })
    }

    fn question(&self, t: &Text) -> Question {
        let (title, button, memory) = match self.purpose {
            Purpose::Folder | Purpose::Link => return Question::default(),
            Purpose::Copy => (t.copy_into, Some(t.copy_here), DESTINATIONS),
            Purpose::Move => (t.move_into, Some(t.move_here), DESTINATIONS),
            Purpose::Export => (t.export_title, None, LISTS),
            Purpose::List => (t.open_list_title, None, LISTS),
        };
        let efu = |name| [wide(name), wide(&format!("*.{}", efu::EXTENSION))];
        let file = match self.purpose {
            Purpose::Export => Some(AnyFile {
                is_new: true,
                name: wide(&format!("{}.csv", t.export_name)),
                extension: wide("csv"),
                types: vec![
                    [wide(t.export_sheet), wide("*.csv")],
                    [wide(t.export_paths), wide("*.txt")],
                    efu(t.export_efu),
                ],
            }),
            Purpose::List => Some(AnyFile {
                is_new: false,
                name: wide(""),
                extension: wide(efu::EXTENSION),
                types: vec![efu(t.list_types)],
            }),
            _ => None,
        };
        let items = if self.count == 1 { t.item } else { t.items };
        let count = Local::current().count(self.count as u64);
        Question {
            title: Some(wide(&title.replace('*', &format!("{count} {items}")))),
            button: button.map(wide),
            memory: Some(memory),
            file,
        }
    }
}

/// Os itens que vão para a pasta, que chegam pela entrada padrão. Na linha de comando não caberiam todos.
pub fn pack(paths: &[Vec<u16>]) -> Vec<u8> {
    paths.iter().flat_map(|path| bytes_of(path)).collect()
}

fn unpack(bytes: &[u8]) -> Vec<Vec<u16>> {
    let pairs = bytes.as_chunks().0.iter();
    let units: Vec<u16> = pairs.map(|pair| u16::from_le_bytes(*pair)).collect();
    units.split_inclusive(|u| *u == 0).map(Vec::from).collect()
}

/// Pergunta, manda a resposta para a janela e, daí em diante sem ela, leva os itens. O erro vira o número com que o processo termina.
pub fn ask(words: impl Iterator<Item = String>) -> io::Result<()> {
    let request = Request::read(words).ok_or(io::ErrorKind::InvalidInput)?;
    let mut bytes = Vec::new();
    if ![Purpose::Folder, Purpose::List].contains(&request.purpose) {
        io::stdin().read_to_end(&mut bytes)?;
    }
    shell::start();
    if request.purpose == Purpose::Link {
        return link(&unpack(&bytes), request.reply);
    }
    theme::follow_in_menus();
    let gave_up = || io::Error::from_raw_os_error(ERROR_CANCELLED as i32);
    let question = request.question(text());
    let folder = shell::pick(request.owner, &question)?.ok_or_else(gave_up)?;
    let is_move = match request.purpose {
        Purpose::Folder | Purpose::List => return answer(request.reply, &folder),
        Purpose::Export => {
            let (extras, list) = export::unpack(&bytes).ok_or(io::ErrorKind::InvalidInput)?;
            answer(request.reply, &folder)?;
            return export(&request, &folder, &extras, &list);
        }
        purpose => purpose == Purpose::Move,
    };
    let paths = unpack(&bytes);
    // O índice guarda o caminho real, e a pessoa pode ter chegado à pasta por um atalho.
    let real = excluded::real_path(&folder).ok().flatten();
    let real = real.unwrap_or_else(|| folder.to_string_lossy().into_owned());
    let parts = parts(paths, &real, is_move);
    if parts.is_empty() {
        let page = Page {
            title: text().nothing_to_move,
            body: text().nothing_to_move_body,
            secondary: text().close,
            ..Page::default()
        };
        Panel::open_over(request.owner)?.ask(&page);
        return Err(gave_up());
    }
    answer(request.reply, &folder)?;
    let to: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    for (paths, how) in &parts {
        // O Explorer explica os próprios erros. O som é para quando ele nem chegou a começar, e um problema numa parte não impede a outra.
        if shell::transfer(request.owner, paths, &to, *how).is_err() {
            // SAFETY: a chamada só toca um som.
            unsafe { MessageBeep(MB_ICONWARNING) };
        }
    }
    // SAFETY: a chamada só manda um aviso, que uma janela que já fechou não recebe.
    unsafe { PostMessageW(request.reply, CHANGED, 0, 0) };
    Ok(())
}

/// Escreve o arquivo e conta à janela como foi. Ela já voltou a responder, porque a lista inteira do computador leva alguns segundos.
fn export(request: &Request, path: &Path, extras: &[Extra], list: &List) -> io::Result<()> {
    // Um número de janela pode ir para outra thread, mas o tipo dele não sabe disso.
    let (reply, count) = (request.reply as isize, request.count as isize);
    let tell = |done: usize| {
        let mut is_over = 0;
        // SAFETY: a chamada só leva dois números, e uma janela que já fechou não responde.
        unsafe {
            let how = SMTO_ABORTIFHUNG;
            let to = reply as HWND;
            SendMessageTimeoutW(to, EXPORTING, done, count, how, REPLY_IN, &mut is_over);
        }
        is_over != 0
    };
    let result = export::save(path, Format::of(path), extras, list, &request.pipe, &tell);
    let count = *result.as_ref().unwrap_or(&0);
    // SAFETY: a chamada só manda dois números, que uma janela que já fechou não recebe.
    unsafe { PostMessageW(request.reply, EXPORTED, count, result.is_ok() as isize) };
    let Err(trouble) = result else { return Ok(()) };
    let why = match trouble {
        export::Trouble::Stopped => return Ok(()),
        export::Trouble::Service => text().export_lost.to_owned(),
        export::Trouble::File(error) => explain(&error),
    };
    let page = Page {
        title: text().export_failed,
        body: &why,
        secondary: text().close,
        ..Page::default()
    };
    Panel::open_over(request.owner)?.ask(&page);
    Ok(())
}

/// Põe os atalhos na área de trabalho e conta à janela quantos foram. Eles costumam nascer escondidos atrás dela.
fn link(paths: &[Vec<u16>], reply: HWND) -> io::Result<()> {
    let result = shell::desktop().and_then(|to| {
        let to: Vec<u16> = to.as_os_str().encode_wide().chain([0]).collect();
        shell::link(paths, &to)
    });
    // SAFETY: as chamadas só tocam um som ou mandam um número, que uma janela que já fechou não recebe.
    unsafe {
        match result {
            Ok(count) => _ = PostMessageW(reply, LINKED, count, 0),
            Err(_) => _ = MessageBeep(MB_ICONWARNING),
        }
    }
    result.map(|_| ())
}

/// O que fazer com os itens. Mover para onde eles já estão não é nada, e copiar para lá precisa de outro nome.
fn parts(paths: Vec<Vec<u16>>, folder: &str, is_move: bool) -> Vec<(Vec<Vec<u16>>, Transfer)> {
    let (here, others): (Vec<_>, _) = paths.into_iter().partition(|path| is_in(path, folder));
    let mut out = if is_move {
        vec![(others, Transfer::Move)]
    } else {
        vec![(others, Transfer::Copy), (here, Transfer::Duplicate)]
    };
    out.retain(|(paths, _)| !paths.is_empty());
    out
}

/// Se o item está direto nesta pasta. A de um disco termina em barra, e a de quem está nele, não.
fn is_in(path: &[u16], folder: &str) -> bool {
    let path = String::from_utf16_lossy(path).to_lowercase();
    let folder = folder.trim_end_matches('\\').to_lowercase();
    path.rsplit_once('\\').is_some_and(|(at, _)| at == folder)
}

fn answer(to: HWND, folder: &Path) -> io::Result<()> {
    let units: Vec<u16> = folder.as_os_str().encode_wide().collect();
    let data = COPYDATASTRUCT {
        dwData: MARK,
        cbData: size_of_val(&units[..]) as u32,
        lpData: units.as_ptr().cast_mut().cast(),
    };
    let from = std::process::id() as usize;
    // SAFETY: os dados vivem durante a chamada, que espera a janela copiar.
    let took = unsafe { SendMessageW(to, WM_COPYDATA, from, (&raw const data) as isize) };
    if took == 0 {
        return Err(io::ErrorKind::BrokenPipe.into());
    }
    Ok(())
}

/// A pasta que chegou num WM_COPYDATA.
///
/// # Safety
/// `l` precisa ser o dessa mensagem.
pub unsafe fn answered(l: LPARAM) -> Option<PathBuf> {
    // SAFETY: na mensagem, `l` aponta para a estrutura, e o Windows já copiou os dados para cá.
    unsafe {
        let data = &*(l as *const COPYDATASTRUCT);
        if data.dwData != MARK || data.cbData == 0 {
            return None;
        }
        let bytes = std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize);
        let pairs = bytes.as_chunks().0.iter();
        let units: Vec<u16> = pairs.map(|pair| u16::from_le_bytes(*pair)).collect();
        Some(OsString::from_wide(&units).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::text::BOTH;

    fn request(purpose: Purpose, count: usize) -> Request {
        Request {
            purpose,
            count,
            reply: 0x1234 as HWND,
            // Um número de janela pode vir negativo.
            owner: -56_isize as HWND,
            pipe: PIPE.into(),
        }
    }

    #[test]
    fn pedido_passa_de_um_processo_ao_outro() {
        for purpose in Purpose::ALL {
            let sent = request(purpose, 50_000);
            let line = sent.arguments();
            let mut words = line.split(' ').map(str::to_owned);
            assert_eq!(words.next().as_deref(), Some(ARGUMENT));
            assert_eq!(Request::read(words), Some(sent));
        }
        for wrong in [
            "",
            "1 2 3",
            "9 1 1 1 x",
            "-1 1 1 1 x",
            "copy 1 1 1 x",
            "1 -1 1 1 x",
        ] {
            let words = wrong.split(' ').map(str::to_owned);
            assert_eq!(Request::read(words), None, "{wrong}");
        }
        let paths = [r"C:\ação.txt", r"D:\b", r"\\casa\c"].map(wide);
        assert_eq!(unpack(&pack(&paths)), paths);
        assert_eq!(unpack(&[]), [[0_u16; 0]; 0]);
    }

    #[test]
    fn titulo_diz_o_que_vai_acontecer_e_com_quantos() {
        for t in BOTH {
            let title = |purpose, count| {
                let title = request(purpose, count).question(t).title.unwrap();
                String::from_utf16(&title[..title.len() - 1]).unwrap()
            };
            assert!(title(Purpose::Copy, 1).contains(&format!("1 {}", t.item)));
            assert!(title(Purpose::Move, 7).contains(&format!("7 {}", t.items)));
            assert_ne!(title(Purpose::Copy, 7), title(Purpose::Move, 7));
            assert!(title(Purpose::Export, 7).contains(&format!("7 {}", t.items)));
            assert!(request(Purpose::Folder, 0).question(t).title.is_none());
            // Só a exportação pergunta por um arquivo, e o nome sugerido já traz a extensão.
            assert!(request(Purpose::Copy, 1).question(t).file.is_none());
            let file = request(Purpose::Export, 1).question(t).file.unwrap();
            assert!(file.name.ends_with(&wide(".csv")) && file.types.len() == 3 && file.is_new);
            let file = request(Purpose::List, 0).question(t).file.unwrap();
            assert!(!file.is_new && file.types.len() == 1);
        }
    }

    #[test]
    fn item_que_ja_esta_na_pasta_e_reconhecido() {
        let file = wide(r"C:\Fotos\São João\1.jpg");
        assert!(is_in(&file, r"C:\Fotos\São João"));
        assert!(is_in(&file, r"c:\fotos\SÃO JOÃO\"));
        for other in [r"C:\Fotos", r"C:\Fotos\São João 2", r"D:\Fotos\São João"] {
            assert!(!is_in(&file, other), "{other}");
        }
        let in_disk = wide(r"C:\a.txt");
        assert!(is_in(&in_disk, r"C:\") && !is_in(&in_disk, r"C:\a"));
    }

    /// Mover para onde o item já está não pode virar uma pergunta sobre nomes repetidos.
    #[test]
    fn quem_ja_esta_na_pasta_nao_se_move_e_se_copia_com_outro_nome() {
        let [here, other] = [r"C:\a\1.txt", r"C:\b\1.txt"].map(wide);
        let both = || vec![here.clone(), other.clone()];
        let moved = parts(both(), r"C:\a", true);
        assert_eq!(moved, [(vec![other.clone()], Transfer::Move)]);
        assert_eq!(parts(vec![here.clone()], r"C:\a", true), []);
        let copied = parts(both(), r"C:\a", false);
        let expected = [
            (vec![other.clone()], Transfer::Copy),
            (vec![here.clone()], Transfer::Duplicate),
        ];
        assert_eq!(copied, expected);
        assert_eq!(parts(both(), r"C:\c", false), [(both(), Transfer::Copy)]);
    }
    #[test]
    fn mensagem_de_outro_programa_nao_vira_pasta() {
        let read = |mark, units: &[u16]| {
            let data = COPYDATASTRUCT {
                dwData: mark,
                cbData: size_of_val(units) as u32,
                lpData: units.as_ptr().cast_mut().cast(),
            };
            // SAFETY: a estrutura é igual à da mensagem e vive durante a chamada.
            unsafe { answered((&raw const data) as isize) }
        };
        let path: Vec<u16> = r"\\casa\fotos\São João".encode_utf16().collect();
        let folder = PathBuf::from(r"\\casa\fotos\São João");
        assert_eq!(read(MARK, &path), Some(folder));
        assert_eq!(read(MARK + 1, &path), None);
        assert_eq!(read(MARK, &[]), None);
    }
}
