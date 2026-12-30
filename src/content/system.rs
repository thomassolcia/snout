//! O que muda no Windows ao ler o texto de um arquivo: os que estão só na nuvem, o alfabeto antigo e os leitores de texto que ele tem para PDF, RTF, e-mails e os documentos antigos do Office.

use super::*;
use crate::com::{Object, This, check};
use crate::pipe::wide;
use std::fs::Metadata;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use windows_sys::Win32::Foundation::PROPERTYKEY;
use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_FLAG_SEQUENTIAL_SCAN,
};
use windows_sys::Win32::System::Com::{CLSIDFromString, STGM_READ, STGM_SHARE_DENY_NONE};
use windows_sys::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::UI::Shell::SHCreateStreamOnFileEx;
use windows_sys::core::{GUID, HRESULT, PCWSTR};

/// O texto que um leitor do Windows pode devolver de um arquivo só, em letras.
const MOST: usize = 256 << 20;

/// Os que têm um leitor no próprio Windows e que, lidos como texto, não diriam nada.
pub const FOREIGN: [&[u8]; 14] = [
    b"pdf", b"rtf", b"doc", b"dot", b"xls", b"xlt", b"xla", b"ppt", b"pps", b"pot", b"msg", b"eml",
    b"mht", b"mhtml",
];

/// Se o conteúdo está só na nuvem, e ler seria baixar.
pub fn is_away(attributes: u32) -> bool {
    let away = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    attributes & away != 0
}

/// Se dá para ler este sem baixar nada.
pub fn is_here(about: &Metadata) -> bool {
    !is_away(about.file_attributes())
}

/// Se há o que ler nele.
pub fn has_inside(about: &Metadata) -> bool {
    about.len() > 0
}

/// Quem não tem leitor neste Windows é olhado por fora, e isso é com o ajudante.
pub fn can_read(_: &Path) -> bool {
    true
}

pub fn open(path: &Path) -> io::Result<File> {
    let mut how = File::options();
    how.read(true).custom_flags(FILE_FLAG_SEQUENTIAL_SCAN);
    how.open(path)
}

/// Texto no alfabeto antigo deste Windows, em que cada letra é um byte.
pub fn widen(raw: &[u8], units: &mut Vec<u16>) {
    units.resize(raw.len(), 0);
    let (from, room) = (raw.len() as i32, units.len() as i32);
    // SAFETY: as duas pontas têm o tamanho informado, e nenhum alfabeto antigo gasta mais de uma unidade por byte.
    let len =
        unsafe { MultiByteToWideChar(CP_ACP, 0, raw.as_ptr(), from, units.as_mut_ptr(), room) };
    units.truncate(len as usize);
}

#[link(name = "query", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadIFilter(path: PCWSTR, outer: This, out: *mut This) -> HRESULT;
}

/// Um trecho do documento, como o Windows o descreve no filter.h.
#[repr(C)]
#[derive(Default)]
struct Chunk {
    id: u32,
    pause: i32,
    kind: u32,
    language: u32,
    set: GUID,
    how: u32,
    property: usize,
    source: u32,
    start: u32,
    len: u32,
}

/// O valor principal de uma chave da parte do registro em que os programas se apresentam.
fn registered(key: &str) -> io::Result<String> {
    let key = wide(key);
    let mut out = [0u16; 128];
    let mut size = size_of_val(&out) as u32;
    let none = std::ptr::null_mut();
    // SAFETY: a chave termina em zero, e o buffer tem o tamanho informado.
    let result = unsafe {
        let to = out.as_mut_ptr().cast();
        let name = std::ptr::null();
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            key.as_ptr(),
            name,
            RRF_RT_REG_SZ,
            none,
            to,
            &mut size,
        )
    };
    if result != 0 {
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    Ok(String::from_utf16_lossy(
        &out[..(size as usize / 2).saturating_sub(1)],
    ))
}

/// O leitor de texto deste tipo de arquivo, já com o arquivo dentro.
fn reader(path: &Path, ending: &[u8]) -> io::Result<Object> {
    type Initialize = unsafe extern "system" fn(This, This, u32) -> HRESULT;
    const WITH_STREAM: GUID = GUID::from_u128(0xb824b49d_22ac_4161_ac8a_9916e8fa3f7f);
    let units = wide(&path.to_string_lossy());
    // SAFETY: os textos terminam em zero, `Initialize` é o método 3 de IInitializeWithStream no propsys.h, e os objetos vivem durante as chamadas.
    unsafe {
        let ready = Object::from(|out| LoadIFilter(units.as_ptr(), std::ptr::null_mut(), out));
        if let Ok(filter) = ready {
            return filter.query(&FILTER);
        }
        // O de PDF só aceita o arquivo já aberto, e a função de cima não sabe fazer isso.
        let ending = String::from_utf8_lossy(ending);
        let handler = registered(&format!(".{ending}\\PersistentHandler"))?;
        let place = "PersistentAddinsRegistered\\{89BCB740-6119-101A-BCB7-00DD010655AF}";
        let class = wide(&registered(&format!("CLSID\\{handler}\\{place}"))?);
        let mut id = GUID::from_u128(0);
        check(CLSIDFromString(class.as_ptr(), &mut id))?;
        let filter = Object::create(&id, &FILTER)?;
        let how = STGM_READ | STGM_SHARE_DENY_NONE;
        let none = std::ptr::null_mut();
        let stream =
            Object::from(|out| SHCreateStreamOnFileEx(units.as_ptr(), how, 0, 0, none, out))?;
        let start = filter.query(&WITH_STREAM)?;
        let initialize: Initialize = start.method(3);
        check(initialize(start.raw(), stream.raw(), how))?;
        Ok(filter)
    }
}

const FILTER: GUID = GUID::from_u128(0x89bcb740_6119_101a_bcb7_00dd010655af);

/// O texto do documento pelo leitor que o Windows tem para este tipo. A thread precisa ter ligado o COM.
pub fn filtered(path: &Path, ending: &[u8], hunt: &mut Hunt) -> io::Result<()> {
    type Init = unsafe extern "system" fn(This, u32, u32, *const PROPERTYKEY, *mut u32) -> HRESULT;
    type GetChunk = unsafe extern "system" fn(This, *mut Chunk) -> HRESULT;
    type GetText = unsafe extern "system" fn(This, *mut u32, *mut u16) -> HRESULT;
    /// Parágrafos, linhas, traços e espaços do jeito de sempre, e o que o arquivo diz de si mesmo.
    const HOW: u32 = 1 | 2 | 4 | 8 | 16 | 32;
    const IS_TEXT: u32 = 1;
    const NO_MORE_CHUNKS: HRESULT = 0x8004_1700_u32 as HRESULT;
    /// Um trecho que não dá para ler não impede os seguintes.
    const SKIPS: [HRESULT; 3] = [
        0x8004_1705_u32 as HRESULT,
        0x8004_1707_u32 as HRESULT,
        0x8004_1708_u32 as HRESULT,
    ];
    let filter = reader(path, ending)?;
    let mut text = Vec::new();
    let mut total = 0;
    // SAFETY: as posições são as de IFilter no filter.h: Init 3, GetChunk 4 e GetText 5. O texto tem o tamanho informado, e o objeto só é usado nesta thread.
    unsafe {
        let (init, chunk): (Init, GetChunk) = (filter.method(3), filter.method(4));
        let get: GetText = filter.method(5);
        let mut flags = 0;
        check(init(filter.raw(), HOW, 0, std::ptr::null(), &mut flags))?;
        // Um leitor com defeito poderia dar o mesmo trecho para sempre.
        for _ in 0..1_000_000 {
            let mut now = Chunk::default();
            match chunk(filter.raw(), &mut now) {
                NO_MORE_CHUNKS => return Ok(()),
                skip if SKIPS.contains(&skip) => continue,
                result => check(result)?,
            }
            if now.kind & IS_TEXT == 0 {
                continue;
            }
            if now.pause != 0 && !hunt.see(b"\n") {
                return Ok(());
            }
            loop {
                let mut room = [0u16; 4096];
                let mut len = room.len() as u32;
                if get(filter.raw(), &mut len, room.as_mut_ptr()) < 0 || len == 0 {
                    break;
                }
                let words = &room[..(len as usize).min(room.len())];
                text.clear();
                utf16_into(words, &mut text);
                total += words.len();
                if !hunt.see(&text) || total > MOST {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}
