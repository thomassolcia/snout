//! Confere os programas já compilados. O ícone e a ficha são montados byte a byte no build.rs, e um erro ali não quebra a compilação: o Windows só deixa de mostrar.

#![cfg(windows)]

use snout::pipe::wide;
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::UI::Shell::ExtractIconExW;

const PROGRAMS: [(&str, &str); 2] = [
    (env!("CARGO_BIN_EXE_snout"), "Snout"),
    (env!("CARGO_BIN_EXE_snout-service"), "Snout search service"),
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
