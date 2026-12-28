//! O que o painel de visualização mostra de um arquivo: a imagem, a página de um PDF ou o começo do texto.
//!
//! Tudo é lido numa thread só, que esquece o pedido anterior quando chega outro. Quem desce a lista com a seta passa por dezenas de arquivos, e só interessa o último.

use crate::actions::with_zero;
use crate::icons;
use crate::image::{FROM_CACHE, Image, Picture, THUMBNAIL};
use crate::pdf;
use crate::thumbs::is_away;
use snout::com::{Object, This, check};
use snout::fold::folded;
use snout::kind::{Kind, extension};
use snout::memory::give_back;
use snout::protocol::Row;
use std::ffi::OsString;
use std::io::Read;
use std::os::windows::ffi::OsStringExt;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use windows_sys::Win32::Foundation::{PROPERTYKEY, SIZE};
use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
use windows_sys::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::UI::Shell::SHCreateItemFromParsingName;
use windows_sys::core::{GUID, HRESULT};

/// Quanto de um arquivo de texto aparece. Dá umas mil linhas, e o campo do Windows fica lento com muito mais que isso.
const START: usize = 64 * 1024;
/// Quanto esperar antes de um tipo demorado, para quem está só passando por ele.
const PASSING: Duration = Duration::from_millis(150);

const ITEM: GUID = GUID::from_u128(0x7e9fb0d3_919f_4307_ab2e_9b1860310c93);
const IMAGE: GUID = GUID::from_u128(0x6444048f_4c8b_11d1_8b70_080036b11a03);
const VIDEO: GUID = GUID::from_u128(0x64440491_4c8b_11d1_8b70_080036b11a03);
const MEDIA: GUID = GUID::from_u128(0x64440490_4c8b_11d1_8b70_080036b11a03);

/// O arquivo, o tamanho em que ele vai aparecer e a página, se tiver páginas.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub row: Row,
    pub room: (i32, i32),
    /// O lado do ícone de quem não tem imagem.
    pub icon: i32,
    pub page: u32,
}

/// Por que o arquivo não aparece por dentro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// Não há nada para mostrar de uma pasta.
    Folder,
    /// Está só na nuvem, e mostrar seria baixar.
    Away,
    Empty,
    Unknown,
}

pub enum Body {
    Image(Image),
    /// A página e quantas há.
    Page(Image, u32, u32),
    /// O começo do texto, e se ficou alguma coisa de fora.
    Text(Vec<u16>, bool),
    Icon(Option<Image>, Why),
}

pub struct Found {
    pub body: Body,
    /// Largura e altura de uma imagem ou de um vídeo.
    pub sides: Option<(u32, u32)>,
    /// A duração em segundos.
    pub lasts: Option<u64>,
}

/// O tipo do item, para decidir como olhar dentro dele.
fn kind(row: &Row) -> Kind {
    Kind::of(row.is_dir, &folded(extension(&row.name)))
}

fn is_pdf(row: &Row) -> bool {
    extension(&row.name).eq_ignore_ascii_case(b"pdf")
}

/// Se vale esperar um pouco antes de abrir este.
fn is_slow(row: &Row) -> bool {
    is_pdf(row) || kind(row) == Kind::Video
}

/// Lê o que der para mostrar. Pode demorar, e a thread precisa ter ligado o COM.
fn load(wish: &Wish) -> Found {
    let row = &wish.row;
    let ending = extension(&row.name).to_ascii_lowercase();
    let bare = |why| Found {
        body: Body::Icon(icons::of_type(&ending, row.is_dir, wish.icon), why),
        sides: None,
        lasts: None,
    };
    if row.is_dir {
        return bare(Why::Folder);
    }
    let path = with_zero(&row.path());
    // SAFETY: o caminho termina em zero.
    let attributes = unsafe { GetFileAttributesW(path.as_ptr()) };
    if attributes == INVALID_FILE_ATTRIBUTES {
        return bare(Why::Unknown);
    }
    let thumbnail = |how| {
        let (cx, cy) = wish.room;
        let picture = Picture::of_file(&path, SIZE { cx, cy }, THUMBNAIL | how);
        picture.ok().map(|p| Body::Image(Image::Picture(p)))
    };
    let whole = |body| {
        let (sides, lasts) = about(&path);
        Found { body, sides, lasts }
    };
    if is_away(attributes) {
        return thumbnail(FROM_CACHE).map_or_else(
            || bare(Why::Away),
            |body| Found {
                body,
                sides: None,
                lasts: None,
            },
        );
    }
    if row.size == 0 {
        return bare(Why::Empty);
    }
    if icons::is_own(&ending) {
        let icon = icons::of_file(&path, &ending, wish.icon);
        return icon.map_or_else(
            || bare(Why::Unknown),
            |icon| Found {
                body: Body::Icon(Some(icon), Why::Unknown),
                sides: None,
                lasts: None,
            },
        );
    }
    if ending == b"pdf" {
        let page = pdf::page(&path[..path.len() - 1], wish.page, wish.room.0, wish.room.1);
        return page.map_or_else(
            |_| bare(Why::Unknown),
            |page| Found {
                body: Body::Page(Image::Picture(page.picture), page.at, page.count),
                sides: None,
                lasts: None,
            },
        );
    }
    let text = || {
        // Por dentro é um texto, mas cheio de comandos de formatação.
        let is_plain = ending != b"rtf";
        is_plain.then(|| start(&path)).flatten()
    };
    let is_media = matches!(
        kind(row),
        Kind::Picture | Kind::Video | Kind::Audio | Kind::Archive
    );
    // Um desenho em SVG não tem miniatura no Windows, e um código em TypeScript tem a extensão de um tipo de vídeo.
    let body = if is_media {
        thumbnail(0).or_else(text)
    } else {
        text().or_else(|| thumbnail(0))
    };
    body.map_or_else(|| bare(Why::Unknown), whole)
}

/// O começo de um arquivo de texto, ou `None` se ele não puder ser aberto ou não for texto.
fn start(path: &[u16]) -> Option<Body> {
    let path = OsString::from_wide(&path[..path.len() - 1]);
    let file = std::fs::File::open(path).ok()?;
    let mut raw = Vec::with_capacity(START + 1);
    file.take(START as u64 + 1).read_to_end(&mut raw).ok()?;
    let is_cut = raw.len() > START;
    raw.truncate(START);
    Some(Body::Text(words(&raw)?, is_cut))
}

/// Os bytes de um arquivo de texto como o campo do Windows os quer, ou `None` se eles não forem de um texto. O fim pode estar cortado no meio de uma letra.
fn words(raw: &[u8]) -> Option<Vec<u16>> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let pairs = rest.as_chunks().0.iter();
        pairs.map(|pair| unit(*pair)).collect::<Vec<u16>>()
    };
    let units = match raw {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => narrow(rest)?,
        _ => narrow(raw)?,
    };
    let mut out = Vec::with_capacity(units.len() + units.len() / 16);
    let mut before = 0;
    for unit in units {
        const RETURN: u16 = b'\r' as u16;
        const LINE: u16 = b'\n' as u16;
        // O campo só muda de linha com os dois sinais juntos, e um zero encerraria o texto ali.
        match unit {
            LINE if before == RETURN => {}
            LINE | RETURN => out.extend([RETURN, LINE]),
            0 => out.push(b' ' as u16),
            _ => out.push(unit),
        }
        before = unit;
    }
    Some(out)
}

/// Texto com um byte ou mais por letra: UTF-8 ou, se não for, o alfabeto antigo deste Windows.
fn narrow(raw: &[u8]) -> Option<Vec<u16>> {
    // Um arquivo de texto não tem estes sinais. O ESC fica de fora da conta por causa das cores nos registros de alguns programas.
    let is_odd = |b: &u8| matches!(b, 0..=8 | 14..=26 | 28..=31);
    if raw.iter().any(is_odd) {
        return None;
    }
    match std::str::from_utf8(raw) {
        Ok(text) => return Some(text.encode_utf16().collect()),
        Err(error) if error.error_len().is_none() => {
            let good = std::str::from_utf8(&raw[..error.valid_up_to()]).ok()?;
            return Some(good.encode_utf16().collect());
        }
        Err(_) => {}
    }
    let mut out = vec![0; raw.len()];
    let (from, room) = (raw.len() as i32, out.len() as i32);
    // SAFETY: as duas pontas têm o tamanho informado, e nenhum alfabeto antigo gasta mais de uma unidade por byte.
    let len = unsafe { MultiByteToWideChar(CP_ACP, 0, raw.as_ptr(), from, out.as_mut_ptr(), room) };
    out.truncate(len as usize);
    (len > 0).then_some(out)
}

/// As medidas e a duração, como o Explorer as mostraria.
fn about(path: &[u16]) -> (Option<(u32, u32)>, Option<u64>) {
    type GetSmall = unsafe extern "system" fn(This, *const PROPERTYKEY, *mut u32) -> HRESULT;
    type GetLarge = unsafe extern "system" fn(This, *const PROPERTYKEY, *mut u64) -> HRESULT;
    let none = std::ptr::null_mut();
    // SAFETY: o caminho termina em zero. As posições são as de IShellItem2 no shobjidl_core.h: GetUInt32 18 e GetUInt64 19.
    unsafe {
        let item = Object::from(|o| SHCreateItemFromParsingName(path.as_ptr(), none, &ITEM, o));
        let Ok(item) = item else { return (None, None) };
        let (small, large): (GetSmall, GetLarge) = (item.method(18), item.method(19));
        let side = |fmtid, pid| {
            let mut n = 0;
            check(small(item.raw(), &PROPERTYKEY { fmtid, pid }, &mut n)).ok()?;
            (n > 0).then_some(n)
        };
        let sides = |group| side(group, 3).zip(side(group, 4));
        let mut lasts = 0;
        let key = PROPERTYKEY {
            fmtid: MEDIA,
            pid: 3,
        };
        let has_time = check(large(item.raw(), &key, &mut lasts)).is_ok();
        // Em centésimos de milésimo de milésimo de segundo.
        let lasts = lasts.div_ceil(10_000_000);
        let sides = sides(IMAGE).or_else(|| sides(VIDEO));
        (sides, (has_time && lasts > 0).then_some(lasts))
    }
}

/// O que a janela e a thread dividem.
#[derive(Default)]
struct Desk {
    wanted: Option<Wish>,
    done: Option<(Wish, Found)>,
    is_closed: bool,
}

type Shared = (Mutex<Desk>, Condvar);

pub struct Reader(Arc<Shared>);

impl Reader {
    /// `notify` é chamado de outra thread quando há o que buscar com [`Reader::take`].
    pub fn start(notify: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::new(Shared::default());
        let theirs = shared.clone();
        std::thread::spawn(move || {
            let mode = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32;
            // SAFETY: o COM é ligado e desligado na mesma thread, e nada dele sobra depois de `work`.
            unsafe {
                CoInitializeEx(std::ptr::null(), mode);
                work(&theirs, load, notify);
                CoUninitialize();
            }
            drop(theirs);
            give_back();
        });
        Self(shared)
    }

    /// Troca o pedido. O que ainda não começou é esquecido.
    pub fn ask(&self, wish: Option<Wish>) {
        let (desk, changed) = &*self.0;
        let mut desk = desk.lock().unwrap();
        desk.wanted = wish;
        desk.done = None;
        changed.notify_all();
    }

    pub fn take(&self) -> Option<(Wish, Found)> {
        self.0.0.lock().unwrap().done.take()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().is_closed = true;
        self.0.1.notify_all();
    }
}

fn work(shared: &Shared, load: impl Fn(&Wish) -> Found, notify: impl Fn()) {
    let (desk, changed) = shared;
    let mut now = desk.lock().unwrap();
    while !now.is_closed {
        let Some(wish) = now.wanted.take() else {
            now = changed.wait(now).unwrap();
            continue;
        };
        if is_slow(&wish.row) {
            let is_same = |now: &mut Desk| now.wanted.is_none() && !now.is_closed;
            now = changed.wait_timeout_while(now, PASSING, is_same).unwrap().0;
            if now.wanted.is_some() || now.is_closed {
                continue;
            }
        }
        drop(now);
        let found = load(&wish);
        now = desk.lock().unwrap();
        // Quem pediu outro no meio do caminho não quer mais este.
        if now.wanted.is_none() && !now.is_closed {
            now.done = Some((wish, found));
            notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::tests::Com;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{Receiver, channel};

    fn text(raw: &[u8]) -> Option<String> {
        words(raw).map(|units| String::from_utf16(&units).unwrap())
    }

    #[test]
    fn texto_e_reconhecido_em_qualquer_alfabeto() {
        let same = "ação\r\nfim";
        assert_eq!(text("ação\nfim".as_bytes()).as_deref(), Some(same));
        assert_eq!(
            text("\u{FEFF}ação\r\nfim".as_bytes()).as_deref(),
            Some(same)
        );
        let wide: Vec<u16> = "\u{FEFF}ação\rfim".encode_utf16().collect();
        let little: Vec<u8> = wide.iter().flat_map(|u| u.to_le_bytes()).collect();
        let big: Vec<u8> = wide.iter().flat_map(|u| u.to_be_bytes()).collect();
        assert_eq!(text(&little).as_deref(), Some(same));
        assert_eq!(text(&big).as_deref(), Some(same));
        // O alfabeto de antes do UTF-8, em que cada letra é um byte.
        let old = text(b"a\xE7\xE3o").unwrap();
        assert_eq!(old.chars().count(), 4);
        assert!(!old.contains('\u{FFFD}'));
    }

    #[test]
    fn letra_cortada_no_fim_nao_estraga_o_texto() {
        let raw = "não há".as_bytes();
        assert_eq!(text(&raw[..raw.len() - 1]).as_deref(), Some("não h"));
    }

    #[test]
    fn o_que_nao_e_texto_e_recusado() {
        for raw in [&b"MZ\x90\x00\x03"[..], b"\x89PNG\r\n\x1a\n", b"ID3\x04\x00"] {
            assert_eq!(text(raw), None, "{raw:?}");
        }
        // As cores do terminal passam.
        assert!(text(b"\x1b[32mok\x1b[0m").is_some());
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn wish(&self, name: &str, data: &[u8]) -> Wish {
            std::fs::write(self.0.join(name), data).unwrap();
            wish(&self.0, name, data.len() as u64)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn wish(folder: &Path, name: &str, size: u64) -> Wish {
        Wish {
            row: Row {
                name: name.into(),
                folder: folder.to_str().unwrap().into(),
                size,
                ..Default::default()
            },
            room: (120, 90),
            icon: 48,
            page: 0,
        }
    }

    /// Uma imagem azul em BMP, que o Windows sabe abrir.
    fn bitmap(wide: u32, tall: u32) -> Vec<u8> {
        let mut raw = b"BM".to_vec();
        let points = wide * tall * 4;
        for n in [54 + points, 0, 54, 40, wide, tall, 32 << 16 | 1, 0, points] {
            raw.extend(n.to_le_bytes());
        }
        raw.extend([0; 16]);
        raw.extend((0..wide * tall).flat_map(|_| 0xFF20_80F0_u32.to_le_bytes()));
        raw
    }

    #[test]
    fn cada_tipo_aparece_do_seu_jeito() {
        let _com = Com::start();
        let folder = Folder::new("painel");
        let photo = load(&folder.wish("praia.bmp", &bitmap(400, 100)));
        let Body::Image(Image::Picture(picture)) = &photo.body else {
            panic!("a imagem não apareceu");
        };
        assert_eq!((picture.wide, picture.tall), (120, 30));
        assert_eq!((photo.sides, photo.lasts), (Some((400, 100)), None));

        let note = load(&folder.wish("nota.txt", "olá\nmundo".as_bytes()));
        let hello: Vec<u16> = "olá\r\nmundo".encode_utf16().collect();
        assert!(matches!(&note.body, Body::Text(text, false) if *text == hello));
        // A extensão é de vídeo, mas o que há dentro é código.
        let code = load(&folder.wish("tela.ts", b"export const x = 1;"));
        assert!(matches!(code.body, Body::Text(_, false)));
        let long = load(&folder.wish("longo.log", &[b'a'; START + 1]));
        assert!(matches!(&long.body, Body::Text(text, true) if text.len() == START));

        let why = |found: Found| match found.body {
            Body::Icon(icon, why) => (icon.is_some(), why),
            _ => panic!("era para ser só o ícone"),
        };
        let odd = folder.wish("dados.qualquercoisa", &[0, 1, 2, 3]);
        assert_eq!(why(load(&odd)), (true, Why::Unknown));
        assert_eq!(why(load(&folder.wish("nada.txt", b""))), (true, Why::Empty));
        let rich = folder.wish("carta.rtf", br"{\rtf1 oi}");
        assert_eq!(why(load(&rich)).1, Why::Unknown);
        assert_eq!(why(load(&wish(&folder.0, "sumiu.txt", 3))).1, Why::Unknown);
        let mut inside = wish(&folder.0, "", 0);
        inside.row.is_dir = true;
        assert_eq!(why(load(&inside)), (true, Why::Folder));
    }

    /// Um arquivo que está só na nuvem não pode ser baixado por alguém ter passado por ele.
    #[test]
    fn arquivo_so_na_nuvem_nao_e_aberto() {
        use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};
        let _com = Com::start();
        let folder = Folder::new("nuvem");
        let away = folder.wish("nota.txt", b"segredo");
        let path = with_zero(&away.row.path());
        // SAFETY: o caminho termina em zero.
        assert_ne!(
            unsafe { SetFileAttributesW(path.as_ptr(), FILE_ATTRIBUTE_OFFLINE) },
            0
        );
        let found = load(&away);
        assert!(matches!(found.body, Body::Icon(Some(_), Why::Away)));
    }

    /// Uma thread com um leitor de mentira, que só anda quando o teste deixa.
    fn slow() -> (Reader, Receiver<Vec<u8>>, impl Fn(), Receiver<()>) {
        let shared = Arc::new(Shared::default());
        let ((began, hear), (go, may)) = (channel(), channel());
        let (told, notice) = channel();
        let theirs = shared.clone();
        std::thread::spawn(move || {
            let load = |wish: &Wish| {
                began.send(wish.row.name.clone()).unwrap();
                may.recv().unwrap();
                Found {
                    body: Body::Icon(None, Why::Unknown),
                    sides: None,
                    lasts: None,
                }
            };
            work(&theirs, load, move || _ = told.send(()));
        });
        (Reader(shared), hear, move || go.send(()).unwrap(), notice)
    }

    #[test]
    fn so_o_ultimo_pedido_e_entregue() {
        const LONG: Duration = Duration::from_secs(10);
        let (reader, began, go, notice) = slow();
        let ask = |name: &str| reader.ask(Some(wish(Path::new("C:"), name, 1)));
        ask("um");
        assert_eq!(began.recv_timeout(LONG).unwrap(), b"um");
        ask("dois");
        ask("três");
        go();
        // O segundo nem é aberto.
        assert_eq!(began.recv_timeout(LONG).unwrap(), "três".as_bytes());
        assert!(reader.take().is_none(), "o primeiro já não interessava");
        go();
        notice.recv_timeout(LONG).unwrap();
        assert_eq!(reader.take().unwrap().0.row.name, "três".as_bytes());
        assert!(reader.take().is_none());
        // Desistir também vale para o que está pronto.
        ask("quatro");
        began.recv_timeout(LONG).unwrap();
        go();
        notice.recv_timeout(LONG).unwrap();
        reader.ask(None);
        assert!(reader.take().is_none());
    }

    #[test]
    fn quem_so_passa_por_um_pdf_nao_o_abre() {
        let (reader, began, go, _notice) = slow();
        for at in 0..5 {
            reader.ask(Some(wish(Path::new("C:"), &format!("{at}.pdf"), 1)));
        }
        reader.ask(Some(wish(Path::new("C:"), "fim.pdf", 1)));
        let first = began.recv_timeout(Duration::from_secs(10)).unwrap();
        go();
        assert_eq!(first, b"fim.pdf");
        assert!(began.recv_timeout(PASSING * 2).is_err());
    }
}
