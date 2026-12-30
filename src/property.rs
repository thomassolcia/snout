//! O que um arquivo diz de si mesmo: a largura de uma foto, o artista de uma música, as páginas de um documento. E as somas de verificação, que dizem se dois arquivos são iguais por dentro.
//!
//! Quem lê é o sistema de propriedades do Windows, o mesmo das colunas do Explorer. Ele chama os leitores que cada programa instalou, então isto só roda num processo preso, que pode cair. Uma propriedade é pedida pelo nome que ela tem no Windows, como `System.Image.HorizontalSize`, e as que são daqui começam por `Snout.`.

use crate::build::EPOCH;
use crate::com::{Object, This, check};
use crate::content::is_away;
use crate::fold::{cmp_names, folded};
use crate::kind::{Kind, extension};
use crate::pipe::wide;
use crate::protocol::{Reader, put_text};
use crate::runs::Run;
use crate::search::Order;
use crate::text::Text;
use std::cmp::Ordering;
use std::fs::File;
use std::io::{self, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use windows_sys::Win32::Foundation::{FILETIME, PROPERTYKEY};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_HASH_HANDLE, BCRYPT_MD5_ALG_HANDLE, BCRYPT_SHA1_ALG_HANDLE, BCRYPT_SHA256_ALG_HANDLE,
    BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData,
};
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_SEQUENTIAL_SCAN;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PropVariantClear, PropVariantToDouble, PropVariantToFileTime,
    PropVariantToStringAlloc,
};
use windows_sys::Win32::System::Variant::{
    PSTF_UTC, VT_BSTR, VT_EMPTY, VT_FILETIME, VT_LPSTR, VT_LPWSTR, VT_NULL, VT_R8, VT_UINT,
    VT_VECTOR,
};
use windows_sys::Win32::UI::Shell::PropertiesSystem::{
    GPS_DEFAULT, PDEF_COLUMN, PDFF_DEFAULT, PSEnumeratePropertyDescriptions,
    PSFormatForDisplayAlloc, PSGetPropertyDescription, PSGetPropertyKeyFromName,
    SHGetPropertyStoreFromParsingName,
};
use windows_sys::core::{GUID, HRESULT, PWSTR};

pub const WIDTH: &str = "Snout.Width";
pub const HEIGHT: &str = "Snout.Height";
pub const DIMENSIONS: &str = "Snout.Dimensions";
pub const BITRATE: &str = "Snout.Bitrate";
pub const CRC32: &str = "Snout.CRC32";
pub const MD5: &str = "Snout.MD5";
pub const SHA1: &str = "Snout.SHA1";
pub const SHA256: &str = "Snout.SHA256";

/// Quantas vezes o item foi aberto pelo Snout e quando foi a última. Quem sabe é [`crate::runs`], e não o arquivo.
pub const RUNS: &str = "Snout.Runs";
pub const LAST_RUN: &str = "Snout.LastRun";

/// As que são daqui, na ordem dos nomes delas em [`Text::own_fields`].
pub const OWN: [&str; 10] = [
    RUNS, LAST_RUN, WIDTH, HEIGHT, DIMENSIONS, BITRATE, CRC32, MD5, SHA1, SHA256,
];

/// As que o índice já responde, com a ordem de cada uma. Ler de novo em cada arquivo daria o mesmo valor, bem mais devagar, e duas colunas iguais.
const IN_INDEX: [(&str, Order); 9] = [
    ("System.ItemNameDisplay", Order::Name),
    ("System.FileName", Order::Name),
    ("System.ItemFolderPathDisplay", Order::Path),
    ("System.ItemTypeText", Order::Kind),
    ("System.Size", Order::Size),
    ("System.DateModified", Order::Modified),
    ("System.DateCreated", Order::Created),
    ("System.DateAccessed", Order::Accessed),
    ("System.FileAttributes", Order::Attributes),
];

/// A ordem do índice que vale por esta propriedade, se houver uma.
pub fn in_index(field: &str) -> Option<Order> {
    let mut all = IN_INDEX.iter();
    all.find(|known| known.0.eq_ignore_ascii_case(field))
        .map(|known| known.1)
}

/// O maior nome de propriedade que alguém pode pedir, e quantas de uma vez.
pub const LONGEST: usize = 200;
pub const MOST: usize = 40;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    /// O arquivo não tem essa propriedade.
    #[default]
    None,
    Number(f64),
    /// Em segundos desde 1970, como as datas do índice.
    Date(u64),
    Text(String),
}

impl Value {
    /// A ordem de uma coluna. Quem não tem a propriedade fica no fim nas duas direções, senão ordenar as fotos pela data esconderia todas embaixo do resto.
    pub fn compare(&self, other: &Self, is_descending: bool) -> Ordering {
        let rank = |value: &Self| match value {
            Self::Number(_) => 0,
            Self::Date(_) => 1,
            Self::Text(_) => 2,
            Self::None => 3,
        };
        let order = match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Date(a), Self::Date(b)) => a.cmp(b),
            (Self::Text(a), Self::Text(b)) => cmp_names(a.as_bytes(), b.as_bytes()),
            _ => return rank(self).cmp(&rank(other)),
        };
        if is_descending {
            order.reverse()
        } else {
            order
        }
    }
}

/// Um valor e como ele aparece na lista, que quem formata é o Windows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fact {
    pub value: Value,
    pub shown: String,
}

impl Fact {
    fn text(text: String) -> Self {
        Self {
            value: Value::Text(text.clone()),
            shown: text,
        }
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        match &self.value {
            Value::None => out.push(0),
            Value::Number(number) => {
                out.push(1);
                out.extend(number.to_bits().to_le_bytes());
            }
            Value::Date(seconds) => {
                out.push(2);
                out.extend(seconds.to_le_bytes());
            }
            Value::Text(text) => {
                out.push(3);
                put_text(out, text.as_bytes());
            }
        }
        put_text(out, self.shown.as_bytes());
    }

    pub(crate) fn decode(from: &mut Reader) -> Option<Self> {
        let text = |from: &mut Reader| String::from_utf8(from.text()?).ok();
        let value = match from.u8()? {
            0 => Value::None,
            1 => Value::Number(f64::from_bits(from.u64()?)),
            2 => Value::Date(from.u64()?),
            3 => Value::Text(text(from)?),
            _ => return None,
        };
        Some(Self {
            value,
            shown: text(from)?,
        })
    }
}

pub fn is_sum(field: &str) -> bool {
    [CRC32, MD5, SHA1, SHA256].contains(&field)
}

pub fn is_run(field: &str) -> bool {
    [RUNS, LAST_RUN].contains(&field)
}

/// O que há para mostrar das aberturas. A data vai sem texto, porque quem a escreve é a janela, como nas outras datas dela.
pub fn run_fact(field: &str, run: Run) -> Fact {
    if run == Run::default() {
        // Zero é uma resposta: `aberturas:0` acha o que nunca foi aberto.
        let is_count = field == RUNS;
        return Fact {
            value: if is_count {
                Value::Number(0.0)
            } else {
                Value::None
            },
            shown: String::new(),
        };
    }
    if field == RUNS {
        Fact {
            value: Value::Number(run.count.into()),
            shown: run.count.to_string(),
        }
    } else {
        Fact {
            value: Value::Date(run.last),
            shown: String::new(),
        }
    }
}

/// O nome para o título da coluna. `None` se for uma do Windows, que só ele sabe dizer.
pub fn own_name(t: &Text, field: &str) -> Option<&'static str> {
    let at = OWN.iter().position(|own| *own == field)?;
    Some(t.own_fields[at])
}

/// Se vale a pena abrir um arquivo deste tipo atrás desta propriedade. Sem isto, ordenar o disco pela largura abriria cada programa e cada texto dele.
pub fn may_have(field: &str, name: &[u8], is_dir: bool) -> bool {
    if is_dir && (is_sum(field) || OWN.contains(&field)) {
        return false;
    }
    let is_media = [WIDTH, HEIGHT, DIMENSIONS, BITRATE].contains(&field)
        || ["Image.", "Photo.", "Media.", "Music.", "Audio.", "Video."]
            .iter()
            .any(|group| {
                field
                    .strip_prefix("System.")
                    .is_some_and(|f| f.starts_with(group))
            });
    let kind = Kind::of(is_dir, &folded(extension(name)));
    !is_media || matches!(kind, Kind::Picture | Kind::Video | Kind::Audio)
}

/// Todas as propriedades pedidas, na mesma ordem. A thread precisa ter ligado o COM. O erro diz que o arquivo não pôde ser lido, o que é diferente de ele não ter a propriedade.
pub fn read(path: &Path, fields: &[String]) -> io::Result<Vec<Fact>> {
    let about = std::fs::symlink_metadata(path)?;
    if is_away(about.file_attributes()) {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let sums = Sums::of(path, fields, about.is_dir())?;
    let store = if fields.iter().all(|field| is_sum(field)) {
        None
    } else {
        Some(open(path)?)
    };
    let one = |field: &String| match (sums.get(field), &store) {
        (Some(sum), _) => Fact::text(sum),
        (None, Some(store)) if !is_sum(field) => fact(store, field),
        _ => Fact::default(),
    };
    Ok(fields.iter().map(one).collect())
}

const STORE: GUID = GUID::from_u128(0x886d8eeb_8cf2_4446_8d02_cdba1dbdcf99);
const DESCRIPTION: GUID = GUID::from_u128(0x6f79d558_3e96_4549_a1d1_7d75d2288814);
const DESCRIPTIONS: GUID = GUID::from_u128(0x1f9fc1d0_c39b_4b26_817f_011967d3440e);

fn open(path: &Path) -> io::Result<Object> {
    let path = wide(&path.to_string_lossy());
    let none = std::ptr::null_mut();
    // SAFETY: o caminho termina em zero, e o objeto devolvido é nosso.
    unsafe {
        Object::from(|out| {
            SHGetPropertyStoreFromParsingName(path.as_ptr(), none, GPS_DEFAULT, &STORE, out)
        })
    }
}

fn fact(store: &Object, field: &str) -> Fact {
    let first = |fields: [&str; 2]| {
        let mut all = fields.into_iter().map(|field| one(store, field));
        all.find(|fact| fact.value != Value::None)
            .unwrap_or_default()
    };
    match field {
        WIDTH => first(["System.Image.HorizontalSize", "System.Video.FrameWidth"]),
        HEIGHT => first(["System.Image.VerticalSize", "System.Video.FrameHeight"]),
        BITRATE => first(["System.Video.TotalBitrate", "System.Audio.EncodingBitrate"]),
        DIMENSIONS => {
            let side = |field| match fact(store, field).value {
                Value::Number(side) => Some(side),
                _ => None,
            };
            let sides = side(WIDTH).zip(side(HEIGHT));
            sides.map_or_else(Fact::default, |(wide, tall)| Fact {
                value: Value::Number(area(wide, tall)),
                shown: format!("{wide} x {tall}"),
            })
        }
        field => one(store, field),
    }
}

/// As dimensões num número só, para comparar e ordenar pelo tamanho da imagem. A fração desempata: 1920 por 1080 e 1080 por 1920 têm a mesma área e não são iguais.
pub fn area(wide: f64, tall: f64) -> f64 {
    wide * tall + wide / f64::from(1 << 20)
}

/// Um texto que o Windows alocou, sem as marcas invisíveis de direção que ele põe nas datas e nas medidas.
///
/// # Safety
/// `raw` precisa ser nulo ou um texto terminado em zero, alocado para quem chamou.
unsafe fn taken(raw: PWSTR) -> String {
    if raw.is_null() {
        return String::new();
    }
    // SAFETY: quem chama garante o texto, que é liberado uma vez só.
    let text = unsafe {
        let len = (0..).take_while(|at| *raw.add(*at) != 0).count();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(raw, len));
        CoTaskMemFree(raw.cast());
        text
    };
    let is_mark = |c: char| matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}');
    text.replace(is_mark, "").trim().to_owned()
}

fn key_of(field: &str) -> Option<PROPERTYKEY> {
    // SAFETY: a estrutura só é preenchida, e zero em tudo é um valor válido dela.
    unsafe {
        let mut key: PROPERTYKEY = std::mem::zeroed();
        (PSGetPropertyKeyFromName(wide(field).as_ptr(), &mut key) >= 0).then_some(key)
    }
}

fn one(store: &Object, field: &str) -> Fact {
    type GetValue =
        unsafe extern "system" fn(This, *const PROPERTYKEY, *mut PROPVARIANT) -> HRESULT;
    let Some(key) = key_of(field) else {
        return Fact::default();
    };
    // SAFETY: `GetValue` é o método 5 de IPropertyStore no propsys.h. A variante é limpa no fim, e os textos são liberados por `taken`.
    unsafe {
        let get: GetValue = store.method(5);
        let mut raw: PROPVARIANT = std::mem::zeroed();
        if get(store.raw(), &key, &mut raw) < 0 {
            return Fact::default();
        }
        let value = value_of(&raw);
        let mut shown = std::ptr::null_mut();
        if value != Value::None {
            PSFormatForDisplayAlloc(&key, &raw, PDFF_DEFAULT, &mut shown);
        }
        PropVariantClear(&mut raw);
        Fact {
            value,
            shown: taken(shown),
        }
    }
}

/// # Safety
/// `raw` precisa ser uma variante preenchida pelo Windows.
unsafe fn value_of(raw: &PROPVARIANT) -> Value {
    // SAFETY: o tipo está sempre no começo da estrutura, e as conversões só leem.
    unsafe {
        let kind = raw.Anonymous.Anonymous.vt;
        match kind {
            VT_EMPTY | VT_NULL => Value::None,
            VT_FILETIME => {
                let mut at = FILETIME::default();
                if PropVariantToFileTime(raw, PSTF_UTC, &mut at) < 0 {
                    return Value::None;
                }
                let ticks = (at.dwHighDateTime as u64) << 32 | at.dwLowDateTime as u64;
                Value::Date((ticks / 10_000_000).saturating_sub(EPOCH))
            }
            _ if kind <= VT_R8 || (VT_BSTR < kind && kind <= VT_UINT) => {
                let mut number = 0.0;
                match PropVariantToDouble(raw, &mut number) {
                    result if result < 0 => Value::None,
                    _ => Value::Number(number),
                }
            }
            _ if [VT_BSTR, VT_LPSTR, VT_LPWSTR].contains(&(kind & !VT_VECTOR)) => {
                let mut text = std::ptr::null_mut();
                PropVariantToStringAlloc(raw, &mut text);
                match taken(text) {
                    text if text.is_empty() => Value::None,
                    text => Value::Text(text),
                }
            }
            // Uma miniatura, um identificador ou outra coisa que não se lê numa lista.
            _ => Value::None,
        }
    }
}

/// O nome com que o Windows mostra esta propriedade, na língua dele.
pub fn label(field: &str) -> Option<String> {
    let key = key_of(field)?;
    // SAFETY: a chave vive durante a chamada, e o objeto devolvido é nosso.
    let about = unsafe { Object::from(|out| PSGetPropertyDescription(&key, &DESCRIPTION, out)) };
    named(&about.ok()?).map(|(_, label)| label)
}

fn named(about: &Object) -> Option<(String, String)> {
    type GetText = unsafe extern "system" fn(This, *mut PWSTR) -> HRESULT;
    // SAFETY: GetCanonicalName é o método 4 de IPropertyDescription no propsys.h, e GetDisplayName, o 6. Os textos são liberados por `taken`.
    unsafe {
        let read = |at| {
            let get: GetText = about.method(at);
            let mut raw = std::ptr::null_mut();
            let result = get(about.raw(), &mut raw);
            (result >= 0).then(|| taken(raw)).filter(|t| !t.is_empty())
        };
        Some((read(4)?, read(6)?))
    }
}

/// Tudo o que pode virar coluna: o nome no Windows e o que ele mostra. Vem em ordem alfabética.
pub fn all() -> io::Result<Vec<(String, String)>> {
    type GetCount = unsafe extern "system" fn(This, *mut u32) -> HRESULT;
    type GetAt = unsafe extern "system" fn(This, u32, *const GUID, *mut This) -> HRESULT;
    let mut out = Vec::new();
    // SAFETY: GetCount e GetAt são os métodos 3 e 4 de IPropertyDescriptionList no propsys.h, e cada objeto devolvido é nosso.
    unsafe {
        let list =
            Object::from(|out| PSEnumeratePropertyDescriptions(PDEF_COLUMN, &DESCRIPTIONS, out))?;
        let (count, get): (GetCount, GetAt) = (list.method(3), list.method(4));
        let mut total = 0;
        check(count(list.raw(), &mut total))?;
        for at in 0..total {
            let about = Object::from(|out| get(list.raw(), at, &DESCRIPTION, out));
            out.extend(about.ok().and_then(|about| named(&about)));
        }
    }
    out.sort_by(|a, b| cmp_names(a.1.as_bytes(), b.1.as_bytes()).then_with(|| a.0.cmp(&b.0)));
    Ok(out)
}

/// As somas de um arquivo, todas numa leitura só.
#[derive(Default)]
struct Sums {
    crc: Option<u32>,
    others: Vec<(&'static str, Hash)>,
    is_done: bool,
}

impl Sums {
    fn of(path: &Path, fields: &[String], is_dir: bool) -> io::Result<Self> {
        let mut sums = Self::default();
        let wants = |field| fields.iter().any(|f| f == field);
        if is_dir || !fields.iter().any(|field| is_sum(field)) {
            return Ok(sums);
        }
        sums.crc = wants(CRC32).then_some(!0);
        for (field, kind) in [
            (MD5, BCRYPT_MD5_ALG_HANDLE),
            (SHA1, BCRYPT_SHA1_ALG_HANDLE),
            (SHA256, BCRYPT_SHA256_ALG_HANDLE),
        ] {
            if wants(field) {
                sums.others.push((field, Hash::new(kind)?));
            }
        }
        let mut how = File::options();
        how.read(true).custom_flags(FILE_FLAG_SEQUENTIAL_SCAN);
        let mut file = how.open(path)?;
        let mut piece = vec![0; 1 << 20];
        loop {
            let len = file.read(&mut piece)?;
            if len == 0 {
                break;
            }
            let piece = &piece[..len];
            sums.crc = sums.crc.map(|crc| crc32(crc, piece));
            for (_, hash) in &sums.others {
                hash.add(piece)?;
            }
        }
        sums.is_done = true;
        Ok(sums)
    }

    fn get(&self, field: &str) -> Option<String> {
        if !self.is_done {
            return None;
        }
        if field == CRC32 {
            return self.crc.map(|crc| format!("{:08x}", !crc));
        }
        let hash = self.others.iter().find(|other| other.0 == field)?;
        hash.1.end()
    }
}

struct Hash {
    raw: BCRYPT_HASH_HANDLE,
    size: usize,
}

impl Hash {
    fn new(kind: *mut std::ffi::c_void) -> io::Result<Self> {
        let size = match kind {
            BCRYPT_MD5_ALG_HANDLE => 16,
            BCRYPT_SHA1_ALG_HANDLE => 20,
            _ => 32,
        };
        let mut raw = std::ptr::null_mut();
        let none = std::ptr::null_mut();
        // SAFETY: sem um buffer nosso, o Windows aloca o dele, que `drop` libera.
        check(unsafe { BCryptCreateHash(kind, &mut raw, none, 0, std::ptr::null(), 0, 0) })?;
        Ok(Self { raw, size })
    }

    fn add(&self, piece: &[u8]) -> io::Result<()> {
        // SAFETY: o pedaço tem o tamanho informado.
        check(unsafe { BCryptHashData(self.raw, piece.as_ptr(), piece.len() as u32, 0) })
    }

    fn end(&self) -> Option<String> {
        let mut out = [0u8; 32];
        let out = &mut out[..self.size];
        // SAFETY: o buffer tem o tamanho que esta soma ocupa.
        let result = unsafe { BCryptFinishHash(self.raw, out.as_mut_ptr(), out.len() as u32, 0) };
        (result >= 0).then(|| out.iter().map(|b| format!("{b:02x}")).collect())
    }
}

impl Drop for Hash {
    fn drop(&mut self) {
        // SAFETY: o identificador é nosso e não é usado depois daqui.
        unsafe { BCryptDestroyHash(self.raw) };
    }
}

/// Oito tabelas, para andar oito bytes por vez.
const TABLES: [[u32; 256]; 8] = {
    let mut out = [[0; 256]; 8];
    let mut n = 0;
    while n < 256 {
        let (mut crc, mut bit) = (n as u32, 0);
        while bit < 8 {
            crc = crc >> 1 ^ if crc & 1 == 1 { 0xEDB8_8320 } else { 0 };
            bit += 1;
        }
        out[0][n] = crc;
        n += 1;
    }
    let mut table = 1;
    while table < 8 {
        let mut n = 0;
        while n < 256 {
            let before = out[table - 1][n];
            out[table][n] = before >> 8 ^ out[0][(before & 0xFF) as usize];
            n += 1;
        }
        table += 1;
    }
    out
};

fn crc32(mut crc: u32, data: &[u8]) -> u32 {
    let (eights, rest) = data.as_chunks::<8>();
    for eight in eights {
        let mixed = u64::from_le_bytes(*eight) ^ crc as u64;
        let bytes = mixed.to_le_bytes();
        crc = (0..8).fold(0, |sum, at| sum ^ TABLES[7 - at][bytes[at] as usize]);
    }
    for byte in rest {
        crc = crc >> 8 ^ TABLES[0][(crc as u8 ^ byte) as usize];
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    fn start() {
        // SAFETY: a chamada só prepara esta thread.
        unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    }

    fn sample(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join(name)
    }

    fn read_all(name: &str, fields: &[&str]) -> Vec<Fact> {
        let fields: Vec<String> = fields.iter().map(|f| f.to_string()).collect();
        read(&sample(name), &fields).unwrap()
    }

    #[test]
    fn foto_e_musica_dizem_o_que_sao() {
        start();
        let facts = read_all(
            "foto.jpg",
            &[
                WIDTH,
                HEIGHT,
                DIMENSIONS,
                "System.Photo.CameraModel",
                "System.Photo.DateTaken",
                "System.Music.Artist",
                "Nao.Existe",
            ],
        );
        assert_eq!(facts[0].value, Value::Number(48.0));
        assert_eq!(facts[1].value, Value::Number(32.0));
        assert_eq!(facts[2].value, Value::Number(area(48.0, 32.0)));
        assert_eq!(facts[2].shown, "48 x 32");
        assert_eq!(facts[3].value, Value::Text("Focinho 3000".into()));
        let Value::Date(taken) = facts[4].value else {
            panic!("{:?}", facts[4]);
        };
        let taken = crate::calendar::local_time(taken).unwrap();
        assert_eq!((taken.wYear, taken.wMonth, taken.wDay), (2024, 6, 15));
        assert!(facts[4].shown.contains("2024") && !facts[4].shown.contains('\u{200E}'));
        assert_eq!(facts[5], Fact::default());
        assert_eq!(facts[6], Fact::default());

        let facts = read_all(
            "som.wav",
            &["System.Media.Duration", BITRATE, "System.Audio.SampleRate"],
        );
        // Meio segundo, em unidades de 100 ns.
        assert_eq!(facts[0].value, Value::Number(5_000_000.0));
        assert_eq!(facts[1].value, Value::Number(64_000.0));
        assert_eq!(facts[2].value, Value::Number(8_000.0));
    }

    #[test]
    fn arquivo_que_nao_abre_e_erro_e_nao_falta_de_valor() {
        start();
        let fields = [WIDTH.to_owned()];
        assert!(read(Path::new(r"C:\nao existe.jpg"), &fields).is_err());
        let sum = [SHA1.to_owned()];
        assert!(read(Path::new(r"C:\nao existe.jpg"), &sum).is_err());
        // De uma pasta não há soma.
        let folder = std::env::temp_dir();
        assert_eq!(read(&folder, &sum).unwrap(), [Fact::default()]);
    }

    #[test]
    fn somas_batem_com_as_conhecidas() {
        let folder = std::env::temp_dir().join(format!("snout-somas-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("a.txt");
        let fields = [CRC32, MD5, SHA1, SHA256].map(str::to_owned);
        let sums = |data: &[u8]| {
            std::fs::write(&file, data).unwrap();
            let facts = read(&file, &fields).unwrap();
            facts.into_iter().map(|f| f.shown).collect::<Vec<_>>()
        };
        assert_eq!(
            sums(b"The quick brown fox jumps over the lazy dog"),
            [
                "414fa339",
                "9e107d9d372bb6826bd81d3542a419d6",
                "2fd4e1c67a2d28fced849ee1bb76e7391b93eb12",
                "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592",
            ]
        );
        let empty = sums(b"");
        assert_eq!(empty[..2], ["00000000", "d41d8cd98f00b204e9800998ecf8427e"]);
        // Num arquivo maior do que um pedaço, a conta tem de ser a mesma feita de uma vez.
        let big: Vec<u8> = (0..3_000_001u32).map(|n| ((n * 7) >> 3) as u8).collect();
        let slow = big.iter().fold(!0u32, |mut crc, byte| {
            crc ^= *byte as u32;
            for _ in 0..8 {
                crc = crc >> 1 ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            }
            crc
        });
        assert_eq!(sums(&big)[0], format!("{:08x}", !slow));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn valores_passam_inteiros_de_um_processo_para_o_outro() {
        let facts = [
            Fact::default(),
            Fact::text("ação 🎉".into()),
            Fact {
                value: Value::Number(-1.5),
                shown: "-1,5".into(),
            },
            Fact {
                value: Value::Date(13_000_000_000),
                shown: String::new(),
            },
        ];
        let mut raw = Vec::new();
        facts.iter().for_each(|fact| fact.encode(&mut raw));
        let mut from = Reader(&raw);
        for fact in facts {
            assert_eq!(Fact::decode(&mut from), Some(fact));
        }
        assert_eq!(Fact::decode(&mut from), None);
        assert_eq!(Fact::decode(&mut Reader(&[9, 0, 0, 0, 0])), None);
    }

    #[test]
    fn quem_nao_tem_a_propriedade_fica_no_fim() {
        let text = |t: &str| Value::Text(t.into());
        let mut values = vec![Value::None, text("b"), text("Á"), Value::None, text("c")];
        values.sort_by(|a, b| a.compare(b, false));
        assert_eq!(
            values,
            [text("Á"), text("b"), text("c"), Value::None, Value::None]
        );
        values.sort_by(|a, b| a.compare(b, true));
        assert_eq!(
            values,
            [text("c"), text("b"), text("Á"), Value::None, Value::None]
        );
        let (a, b) = (Value::Number(2.0), Value::Number(10.0));
        assert_eq!(a.compare(&b, false), Ordering::Less);
        assert_eq!(a.compare(&b, true), Ordering::Greater);
    }

    #[test]
    fn so_abre_quem_pode_ter_a_propriedade() {
        assert!(may_have(WIDTH, b"a.jpg", false) && may_have(WIDTH, b"a.MKV", false));
        assert!(!may_have(WIDTH, b"a.rs", false) && !may_have(WIDTH, b"a.jpg", true));
        assert!(!may_have("System.Music.Artist", b"a.exe", false));
        assert!(may_have("System.Author", b"a.docx", false));
        assert!(may_have(MD5, b"a.exe", false) && !may_have(MD5, b"a", true));
    }

    #[test]
    fn windows_diz_o_nome_das_colunas() {
        start();
        let all = all().unwrap();
        assert!(all.len() > 100, "{}", all.len());
        let camera = all.iter().find(|a| a.0 == "System.Photo.CameraModel");
        let camera = &camera.expect("a câmera pode virar coluna").1;
        assert_eq!(label("System.Photo.CameraModel").as_ref(), Some(camera));
        assert_eq!(label("Nao.Existe"), None);
        // Um nome errado aqui deixaria a coluna repetida.
        for (field, _) in IN_INDEX {
            assert!(all.iter().any(|a| a.0 == field), "{field}");
        }
        for t in crate::text::BOTH {
            for field in OWN {
                assert!(own_name(t, field).is_some_and(|name| !name.is_empty()));
            }
            assert_eq!(own_name(t, "System.Title"), None);
        }
    }
}
