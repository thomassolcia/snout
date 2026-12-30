//! Os ícones grandes da grade, tirados direto do arquivo em que estão.
//!
//! O caminho mais curto seria pedir a imagem ao Explorer, mas ele guarda dentro do programa cada ícone que faz, e não solta mais. Bastava rolar uma pasta de atalhos para a memória da janela ficar seis vezes maior.

use crate::image::{Icon, Image, Picture};
use snout::com::{Object, This, check};
use snout::fold::to_utf16;
use std::io;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, WIN32_FIND_DATAW,
};
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows_sys::Win32::UI::Shell::{
    SHDefExtractIconW, SHFILEINFOW, SHGFI_ICONLOCATION, SHGFI_USEFILEATTRIBUTES,
    SHGSI_ICONLOCATION, SHGetFileInfoW, SHGetStockIconInfo, SHSTOCKICONINFO, SIID_DOCNOASSOC,
    SIID_FOLDER,
};
use windows_sys::core::{GUID, HRESULT};

const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
const ISHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const PERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

/// Cada um destes traz o próprio desenho, em vez do ícone do tipo. Os `.url` também trazem, mas buscá-lo carrega metade do Internet Explorer e pode até ir à rede.
const WITH_OWN_ICON: [&[u8]; 5] = [b"exe", b"lnk", b"ico", b"cur", b"scr"];

/// O ícone do tipo. `ending` é a extensão, sem o ponto.
pub fn of_type(ending: &[u8], is_dir: bool, side: i32) -> Option<Image> {
    let mut example = to_utf16(b"C:\\x");
    let attributes = if is_dir {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        if !ending.is_empty() {
            example.push(b'.' as u16);
            example.extend(to_utf16(ending));
        }
        FILE_ATTRIBUTE_NORMAL
    };
    example.push(0);
    let mut place = SHFILEINFOW::default();
    let size = size_of::<SHFILEINFOW>() as u32;
    let how = SHGFI_ICONLOCATION | SHGFI_USEFILEATTRIBUTES;
    // SAFETY: o exemplo termina em zero e a estrutura tem o tamanho informado.
    unsafe { SHGetFileInfoW(example.as_ptr(), attributes, &mut place, size, how) };
    // Alguns programas, como os da Loja, desenham o ícone na hora em vez de dizer em que arquivo ele está. Esses só o Explorer sabe fazer, e são poucos tipos.
    extract(&place.szDisplayName, place.iIcon, side)
        .or_else(|| Picture::icon_of(&example, side).ok().map(Image::Picture))
        .or_else(|| unknown(is_dir, side))
}

/// O desenho do Windows para o que ele não conhece. Para um arquivo sem extensão, às vezes ele responde que o ícone não está em arquivo nenhum, e daí em diante responde sempre assim, até o programa fechar.
fn unknown(is_dir: bool, side: i32) -> Option<Image> {
    let which = if is_dir { SIID_FOLDER } else { SIID_DOCNOASSOC };
    let mut place = SHSTOCKICONINFO {
        cbSize: size_of::<SHSTOCKICONINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a estrutura tem o tamanho informado. Se a chamada falhar, o caminho continua vazio e nada é tirado dele.
    unsafe { SHGetStockIconInfo(which, SHGSI_ICONLOCATION, &mut place) };
    extract(&place.szPath, place.iIcon, side)
}

pub fn is_own(ending: &[u8]) -> bool {
    WITH_OWN_ICON.contains(&ending)
}

/// O desenho que o próprio arquivo traz. `path` termina em zero.
pub fn of_file(path: &[u16], ending: &[u8], side: i32) -> Option<Image> {
    if ending == b"lnk" {
        return of_link(path, side).ok().flatten();
    }
    extract(path, 0, side)
}

/// Tira de `file` o ícone de número `at`. O nome termina em zero.
fn extract(file: &[u16], at: i32, side: i32) -> Option<Image> {
    if file.first().is_none_or(|unit| *unit == 0) || !file.contains(&0) {
        return None;
    }
    let (mut icon, none) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: o nome termina em zero e a saída só é preenchida.
    unsafe { SHDefExtractIconW(file.as_ptr(), at, 0, &mut icon, none, side as u32) };
    Icon::of(icon, side).map(Image::Icon)
}

/// Um caminho com `%SystemRoot%` e parecidos já trocados.
fn expand(path: &[u16]) -> Vec<u16> {
    let mut out = vec![0; 1024];
    // SAFETY: o texto termina em zero e a saída tem o tamanho informado.
    let len = unsafe { ExpandEnvironmentStringsW(path.as_ptr(), out.as_mut_ptr(), 1024) };
    if len == 0 || len > 1024 {
        out = path.to_vec();
    }
    out
}

/// O ícone escolhido para o atalho, ou o do destino dele.
fn of_link(path: &[u16], side: i32) -> io::Result<Option<Image>> {
    type Load = unsafe extern "system" fn(This, *const u16, u32) -> HRESULT;
    type GetIcon = unsafe extern "system" fn(This, *mut u16, i32, *mut i32) -> HRESULT;
    type GetPath =
        unsafe extern "system" fn(This, *mut u16, i32, *mut WIN32_FIND_DATAW, u32) -> HRESULT;
    const LEN: usize = 1024;
    let (mut place, mut target) = (vec![0u16; LEN], vec![0u16; LEN]);
    let (mut at, mut about) = (0, WIN32_FIND_DATAW::default());
    // SAFETY: as posições são as de IPersistFile (Load 5) no objidl.h e de IShellLinkW (GetPath 3, GetIconLocation 16) no shobjidl_core.h. O caminho termina em zero, e as saídas têm o tamanho informado.
    unsafe {
        let link = Object::create(&SHELL_LINK, &ISHELL_LINK)?;
        let file = link.query(&PERSIST_FILE)?;
        let load: Load = file.method(5);
        check(load(file.raw(), path.as_ptr(), 0))?;
        let get_icon: GetIcon = link.method(16);
        check(get_icon(
            link.raw(),
            place.as_mut_ptr(),
            LEN as i32,
            &mut at,
        ))?;
        let get_path: GetPath = link.method(3);
        check(get_path(
            link.raw(),
            target.as_mut_ptr(),
            LEN as i32,
            &mut about,
            0,
        ))?;
    }
    let is_away = |path: &[u16]| path.starts_with(&[b'\\' as u16; 2]);
    let (place, target) = (expand(&place), expand(&target));
    // Um ícone em outro computador faria a grade esperar pela rede, e daria a ele o nome de quem está usando.
    if place[0] != 0 && !is_away(&place) {
        let icon = extract(&place, at, side);
        if icon.is_some() {
            return Ok(icon);
        }
    }
    let len = target.iter().position(|unit| *unit == 0).unwrap_or(0);
    let name = String::from_utf16_lossy(&target[..len]).to_ascii_lowercase();
    let ending = snout::kind::extension(name.as_bytes());
    if name.is_empty() {
        return Ok(None);
    }
    if about.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        return Ok(of_type(b"", true, side));
    }
    let own = is_own(ending) && ending != b"lnk" && !is_away(&target);
    let icon = own.then(|| extract(&target, 0, side)).flatten();
    Ok(icon.or_else(|| of_type(ending, false, side)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::tests::Com;
    use snout::pipe::wide;

    #[test]
    fn todo_tipo_tem_um_icone_grande() {
        let _com = Com::start();
        for (ending, is_dir) in [("", true), ("", false), ("txt", false), ("zzz9", false)] {
            let icon = of_type(ending.as_bytes(), is_dir, 64);
            assert!(icon.is_some(), "{ending:?} {is_dir}");
        }
    }

    #[test]
    fn o_que_o_windows_nao_conhece_tambem_tem_icone() {
        let _com = Com::start();
        for is_dir in [false, true] {
            for side in [16, 48, 256] {
                assert!(unknown(is_dir, side).is_some(), "{is_dir} {side}");
            }
        }
    }

    fn write_link(path: &str, target: &str, icon: &str) {
        type Set = unsafe extern "system" fn(This, *const u16) -> HRESULT;
        type SetIcon = unsafe extern "system" fn(This, *const u16, i32) -> HRESULT;
        type Save = unsafe extern "system" fn(This, *const u16, i32) -> HRESULT;
        // SAFETY: SetPath é o 20 e SetIconLocation o 17 de IShellLinkW, e Save o 6 de IPersistFile. Os textos vivem durante as chamadas.
        unsafe {
            let link = Object::create(&SHELL_LINK, &ISHELL_LINK).unwrap();
            let set: Set = link.method(20);
            check(set(link.raw(), wide(target).as_ptr())).unwrap();
            if !icon.is_empty() {
                let set: SetIcon = link.method(17);
                check(set(link.raw(), wide(icon).as_ptr(), 0)).unwrap();
            }
            let file = link.query(&PERSIST_FILE).unwrap();
            let save: Save = file.method(6);
            check(save(file.raw(), wide(path).as_ptr(), 1)).unwrap();
        }
    }

    #[test]
    fn atalho_mostra_o_icone_dele_ou_o_do_destino() {
        let _com = Com::start();
        let folder = std::env::temp_dir().join(format!("snout-atalhos-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let windows = std::env::var("SystemRoot").unwrap();
        let note = folder.join("nota.txt");
        std::fs::write(&note, "oi").unwrap();
        let here = |name: &str| folder.join(name).to_str().unwrap().to_owned();
        let cases = [
            (format!("{windows}\\explorer.exe"), ""),
            (here("nota.txt"), ""),
            (windows.clone(), ""),
            (here("nota.txt"), "%SystemRoot%\\explorer.exe"),
            // Um ícone na rede nem é procurado, e fica o do destino.
            (here("nota.txt"), "\\\\outro.invalid\\x\\y.ico"),
        ];
        let mut found = Vec::new();
        for (at, (target, icon)) in cases.iter().enumerate() {
            let path = here(&format!("{at}.lnk"));
            write_link(&path, target, icon);
            found.push(of_file(&wide(&path), b"lnk", 48).is_some());
        }
        std::fs::write(folder.join("falso.lnk"), "não sou um atalho").unwrap();
        let fake = of_file(&wide(&here("falso.lnk")), b"lnk", 48);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, [true; 5]);
        assert!(fake.is_none());
    }
}
