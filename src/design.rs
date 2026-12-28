//! As regras do visual: espaços, alturas, cantos, traços e símbolos. As cores ficam em `theme`, e o porquê de cada regra em `docs/design.md`.
//!
//! Tudo está em pixels de uma tela a 100%, e quem desenha multiplica pela escala do monitor.

use crate::pipe::wide;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontIndirectW, DEFAULT_CHARSET, DeleteObject, GetDC, GetTextFaceW, HFONT, LOGFONTW,
    ReleaseDC, SelectObject,
};

/// Entre vizinhos do mesmo grupo.
pub const TIGHT: i32 = 4;
/// Dentro de um componente, e entre um componente e outro.
pub const SMALL: i32 = 8;
/// Da borda da janela até o conteúdo.
pub const MARGIN: i32 = 12;
/// Entre blocos.
pub const LARGE: i32 = 16;

/// A altura de uma linha da lista, de um filtro e do rodapé.
pub const ROW: i32 = 28;
/// A altura do campo de busca, e o lado de um botão dentro dele.
pub const FIELD: i32 = 38;
pub const FIELD_BUTTON: i32 = FIELD - TIGHT * 2;

/// O canto do que se clica ou se escolhe, e o do que é pequeno demais para ele.
pub const ROUND: i32 = 6;
pub const ROUND_SMALL: i32 = 4;

/// O contorno comum, o traço do campo em que se escreve e a marca do que está escolhido.
pub const HAIR: i32 = 1;
pub const THICK: i32 = 2;
pub const BAR: i32 = 3;

/// O lado de um símbolo, e o de uma seta.
pub const SYMBOL: i32 = 16;
pub const SYMBOL_SMALL: i32 = 10;
/// O focinho de uma lista vazia.
pub const EMPTY: i32 = 64;

/// A janela na primeira vez, e o menor tamanho em que ela ainda serve.
pub const FIRST_SIZE: (i32, i32) = (1100, 660);
pub const LEAST_SIZE: (i32, i32) = (560, 380);

/// A coluna mais estreita que ainda se lê, a dica mais larga que ainda se lê sem perder a linha, e o menor campo para renomear.
pub const COLUMN_LEAST: i32 = 160;
pub const TIP: i32 = 420;
pub const NAME_LEAST: i32 = 60;

/// Os símbolos que usamos, com o mesmo número nas duas fontes do Windows que os têm.
pub const SEARCH: u16 = 0xE721;
pub const STAR: u16 = 0xE734;
pub const STAR_FULL: u16 = 0xE735;
pub const DOWN: u16 = 0xE70D;
pub const UP: u16 = 0xE70E;

/// A do Windows 11, de traço mais fino, e a do 10.
const SYMBOLS: [&str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];

/// A letra dos símbolos, já no tamanho deste monitor. Quem pede apaga depois.
pub fn symbols(side: i32) -> HFONT {
    let make = |name: &str| {
        let mut font = LOGFONTW {
            lfHeight: -side,
            lfCharSet: DEFAULT_CHARSET,
            ..Default::default()
        };
        let name = wide(name);
        font.lfFaceName[..name.len()].copy_from_slice(&name);
        // SAFETY: a estrutura vive durante a chamada.
        unsafe { CreateFontIndirectW(&font) }
    };
    let fine = make(SYMBOLS[0]);
    if face(fine) == SYMBOLS[0] {
        return fine;
    }
    // SAFETY: a letra foi criada aqui e ninguém mais a tem.
    unsafe { DeleteObject(fine) };
    make(SYMBOLS[1])
}
/// O nome da letra que o Windows pôs no lugar da pedida. Sem a que se pediu, ele escolhe outra sem avisar.
fn face(font: HFONT) -> String {
    let mut name = [0; 32];
    // SAFETY: a folha é devolvida aqui com a letra que tinha, e o buffer tem o tamanho informado.
    let len = unsafe {
        let screen: HWND = std::ptr::null_mut();
        let dc = GetDC(screen);
        let old = SelectObject(dc, font);
        let len = GetTextFaceW(dc, name.len() as i32, name.as_mut_ptr());
        SelectObject(dc, old);
        ReleaseDC(screen, dc);
        len
    };
    String::from_utf16_lossy(&name[..(len as usize).saturating_sub(1)])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O que já segue as regras. As outras telas entram aqui quando passarem a seguir.
    const FOLLOWERS: [&str; 7] = [
        "window.rs",
        "window/bar.rs",
        "window/columns.rs",
        "window/field.rs",
        "window/filters.rs",
        "window/grid.rs",
        "window/rename.rs",
    ];

    /// As linhas de código com uma medida ou uma cor escrita ali mesmo, em vez de vir daqui ou do tema.
    fn loose(code: &str) -> Vec<&str> {
        let has_number = |line: &str| {
            ["scale(", " s("].iter().any(|call| {
                line.match_indices(call).any(|(at, _)| {
                    let inside = line[at + call.len()..].split(')').next().unwrap_or("");
                    let mut words =
                        inside.split(|c: char| !c.is_ascii_alphanumeric() && !"_.".contains(c));
                    words.any(|word| word.starts_with(|c: char| c.is_ascii_digit()))
                })
            })
        };
        let code = code.split("#[cfg(test)]").next().unwrap();
        code.lines()
            .map(str::trim)
            .filter(|line| !line.starts_with("//"))
            .filter(|line| has_number(line) || line.contains("rgb(") || line.contains("0x00"))
            .collect()
    }

    #[test]
    fn janela_principal_nao_inventa_medida_nem_cor() {
        for name in FOLLOWERS {
            let path = format!("{}/src/bin/snout/{name}", env!("CARGO_MANIFEST_DIR"));
            let code = std::fs::read_to_string(&path).expect(&path);
            assert_eq!(loose(&code), [""; 0], "{name}: use design ou theme");
        }
    }

    #[test]
    fn medida_solta_e_reconhecida() {
        let bad = [
            "let side = self.scale(64);",
            "let top = s(FIELD + 8);",
            "let back = rgb(0x1B1A18);",
        ];
        for line in bad {
            assert_eq!(loose(line), [line]);
        }
        for line in [
            "let side = self.scale(EMPTY);",
            "x: self.scale(FIRST_SIZE.0),",
            "// scale(8)",
            "let s = |n| self.scale(n);",
        ] {
            assert!(loose(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn espacos_andam_de_quatro_em_quatro() {
        for space in [TIGHT, SMALL, MARGIN, LARGE, ROW] {
            assert_eq!(space % 4, 0);
        }
        const { assert!(ROUND_SMALL < ROUND && ROUND * 2 < ROW) };
    }

    #[test]
    fn simbolos_existem_neste_windows() {
        let font = symbols(SYMBOL);
        let got = face(font);
        assert!(SYMBOLS.contains(&got.as_str()), "{got}");
        // SAFETY: a letra foi criada aqui.
        unsafe { DeleteObject(font) };
    }
}
