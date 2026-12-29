//! As regras do visual: espaços, alturas, cantos, traços e símbolos. As cores ficam em `theme`, e o porquê de cada regra em `docs/design.md`.
//!
//! Tudo está em pixels de uma tela a 100%, e quem desenha multiplica pela escala do monitor.

use crate::pipe::wide;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontIndirectW, DEFAULT_CHARSET, DeleteObject, GGI_MARK_NONEXISTING_GLYPHS, GetDC,
    GetGlyphIndicesW, GetTextFaceW, HFONT, LOGFONTW, ReleaseDC, SelectObject,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging::{NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS};

/// Entre vizinhos do mesmo grupo.
pub const TIGHT: i32 = 4;
/// Dentro de um componente, e entre um componente e outro.
pub const SMALL: i32 = 8;
/// Da borda da janela até o conteúdo.
pub const MARGIN: i32 = 12;
/// Entre blocos.
pub const LARGE: i32 = 16;
/// Da borda de uma tela que abre por cima da janela, ou do instalador, até o conteúdo.
pub const EDGE: i32 = 24;

/// A altura de uma linha da lista, de um filtro e do rodapé.
pub const ROW: i32 = 28;
/// A altura do campo de busca, e o lado de um botão dentro dele.
pub const FIELD: i32 = 38;
pub const FIELD_BUTTON: i32 = FIELD - TIGHT * 2;
/// Um botão com texto. O campo de uma tela tem a mesma altura, porque costuma ficar ao lado de um.
pub const BUTTON: i32 = 34;
pub const BUTTON_WIDTH: i32 = 112;
/// O lado de uma caixa de marcar.
pub const BOX: i32 = 20;

/// O que cada linha de texto de uma tela ocupa: o título de um aviso, o de uma parte da tela e uma linha comum.
pub const HEAD: i32 = 36;
pub const TITLE: i32 = 28;
pub const LINE: i32 = 24;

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
/// O focinho de uma lista vazia, e o ícone de um aviso.
pub const EMPTY: i32 = 64;
pub const BADGE: i32 = 80;

/// A janela na primeira vez, e o menor tamanho em que ela ainda serve.
pub const FIRST_SIZE: (i32, i32) = (1100, 660);
pub const LEAST_SIZE: (i32, i32) = (560, 380);
/// O painel ao lado da lista na primeira vez, o mais estreito que ele e a lista podem ficar, e o ícone de quem não aparece por dentro.
pub const PANE: i32 = 320;
pub const PANE_LEAST: i32 = 200;
pub const LIST_LEAST: i32 = 320;
pub const PANE_ICON: i32 = 96;
/// A árvore de pastas do outro lado da lista: a largura na primeira vez, a menor, a maior que se guarda e o passo de um nível para o seguinte.
pub const TREE_WIDE: i32 = 240;
pub const TREE_LEAST: i32 = 160;
pub const MOST_WIDE: u32 = 4000;
pub const INDENT: i32 = 18;
/// Um aviso, que só cresce se o texto precisar, e a largura das outras telas, que têm a altura do que há nelas.
pub const PANEL_SIZE: (i32, i32) = (500, 264);
pub const OPTIONS_WIDE: i32 = 560;
/// A lista das partes, à esquerda do que há em cada uma.
pub const PARTS_WIDE: i32 = 168;
pub const ORGANIZE_WIDE: i32 = 620;
pub const MORE_WIDE: i32 = 620;
pub const RENAME_WIDE: i32 = 720;
pub const DATES_WIDE: i32 = 460;
pub const WEB_WIDE: i32 = 560;
pub const HELP_WIDE: i32 = 880;
pub const LATEST_WIDE: i32 = 880;
/// O lugar de um exemplo na ajuda, com o contorno dele. O que ele acha vem depois.
pub const EXAMPLE_WIDE: i32 = 148;
/// O lugar do que houve e o de quando foi, na lista do que mudou por último.
pub const EVENT_WIDE: i32 = 108;
pub const WHEN_WIDE: i32 = 132;
/// O sistema de arquivos de um disco e como ele está, na lista dos discos.
pub const SYSTEM_WIDE: i32 = 72;
pub const STANDING_WIDE: i32 = 128;

/// Uma aba, enquanto houver lugar para todas.
pub const TAB_WIDE: i32 = 200;
/// A lista das buscas sugeridas. Mais estreita que o campo, para não tapar a lista toda.
pub const HINTS_WIDE: i32 = 440;
/// A tela dos atalhos, e nela a coluna do nome de cada comando. O caminho pelos menus vem depois.
pub const SHORTCUTS_WIDE: i32 = 720;
pub const COMMAND_WIDE: i32 = 260;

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
pub const CHECK: u16 = 0xE73E;
pub const DOT: u16 = 0xE915;
/// A seta de uma linha que abre outro menu.
pub const NEXT: u16 = 0xE76C;

/// Os símbolos dos comandos. Num menu, ou todas as linhas têm um, ou nenhuma tem.
pub mod sign {
    pub const OPEN: u16 = 0xE8E5;
    pub const OPEN_WITH: u16 = 0xE7AC;
    pub const REVEAL: u16 = 0xE838;
    pub const LINK: u16 = 0xE71B;
    pub const RENAME: u16 = 0xE8AC;
    /// Um calendário com um relógio.
    pub const DATES: u16 = 0xEC92;
    pub const DELETE: u16 = 0xE74D;
    /// Do que apaga sem volta.
    pub const ERASE: u16 = 0xE75C;
    pub const PROPERTIES: u16 = 0xE90F;
    pub const CUT: u16 = 0xE8C6;
    pub const COPY: u16 = 0xE8C8;
    pub const PASTE: u16 = 0xE77F;
    pub const UNDO: u16 = 0xE7A7;
    pub const COPY_TO: u16 = 0xF413;
    pub const MOVE_TO: u16 = 0xE8DE;
    /// Uma etiqueta para o nome, e um `C:\` para o caminho.
    pub const COPY_NAME: u16 = 0xE8EC;
    pub const COPY_PATH: u16 = 0xE756;
    /// Uma prancheta com linhas.
    pub const COPY_MORE: u16 = 0xF0E3;
    /// Uma janela com ferramentas.
    pub const TERMINAL: u16 = 0xEC7A;
    pub const EXPORT: u16 = 0xEDE1;
    pub const STOP: u16 = 0xE71A;
    /// Livros numa estante, para uma lista guardada.
    pub const SAVED: u16 = 0xE8F1;
    pub const SELECT_ALL: u16 = 0xE8B3;
    pub const INVERT: u16 = 0xE746;
    pub const OPTIONS: u16 = 0xE713;
    pub const EXIT: u16 = 0xF3B1;
    pub const HELP: u16 = 0xE897;
    pub const ABOUT: u16 = 0xE946;
    pub const MORE: u16 = 0xE712;

    pub const VIEW: u16 = 0xE890;
    pub const DETAILS: u16 = 0xE8FD;
    pub const MEDIUM: u16 = 0xE80A;
    pub const LARGE: u16 = 0xF0E2;
    pub const HUGE: u16 = 0xE91B;
    pub const FILTER: u16 = 0xE71C;
    pub const SORT: u16 = 0xE8CB;
    pub const COLUMNS: u16 = 0xE8C0;
    pub const PANE: u16 = 0xE90D;
    pub const PIN: u16 = 0xE718;
    pub const THEME: u16 = 0xE790;
    pub const TEXT_SIZE: u16 = 0xE8E9;
    pub const TEXT_UP: u16 = 0xE8E8;
    pub const TEXT_DOWN: u16 = 0xE8E7;
    pub const TEXT_BACK: u16 = 0xE8D2;
    pub const NEW_WINDOW: u16 = 0xE78B;
    pub const TABS: u16 = 0xE7C4;
    pub const NEW_TAB: u16 = 0xE710;
    pub const CLOSE: u16 = 0xE711;
    pub const REOPEN: u16 = 0xE7A7;
    pub const FORTH: u16 = 0xE72A;
    pub const BACK: u16 = 0xE72B;
    pub const FRAME: u16 = 0xE737;
    pub const LIST: u16 = 0xEA37;
    pub const FULL_SCREEN: u16 = 0xE740;
    pub const KEYBOARD: u16 = 0xE765;
    pub const TREE: u16 = 0xE90C;
    pub const DISK: u16 = 0xEDA2;
    pub const SERVER: u16 = 0xE968;

    pub const EVERYTHING: u16 = 0xE71D;
    pub const FOLDER: u16 = 0xE8B7;
    pub const DOCUMENT: u16 = 0xE8A5;
    pub const PICTURE: u16 = 0xE8B9;
    pub const VIDEO: u16 = 0xE714;
    pub const AUDIO: u16 = 0xE8D6;
    pub const ARCHIVE: u16 = 0xF012;
    pub const PROGRAM: u16 = 0xECAA;
    pub const CODE: u16 = 0xE943;

    pub const SIZE: u16 = 0xED5E;
    pub const DATE: u16 = 0xE787;
    pub const REPEATED: u16 = 0xE81E;
    /// Uma folha com uma lupa.
    pub const INSIDE: u16 = 0xE8BC;
    pub const WARNING: u16 = 0xE7BA;
    /// Uma janela saindo para fora.
    pub const OUTSIDE: u16 = 0xE8A7;
    pub const HISTORY: u16 = 0xE81C;
    pub const COMPARING: u16 = 0xE8D2;
    pub const STAR_OFF: u16 = 0xE8D9;
    pub const ORGANIZE: u16 = 0xE70F;
    pub const LATEST: u16 = 0xE823;
    pub const DRIVES: u16 = 0xEDA2;
}

/// Quanto cada texto é maior que a letra do Windows, como fração: o da lista, o das telas, o do campo de busca e o título de um aviso.
pub const LIST_TEXT: (i32, i32) = (1, 1);
pub const SCREEN_TEXT: (i32, i32) = (7, 6);
pub const FIELD_TEXT: (i32, i32) = (5, 4);
pub const HEAD_TEXT: (i32, i32) = (7, 4);
const STRONG: i32 = 600;

/// A letra que a pessoa escolheu no Windows, neste tamanho. Quem pede apaga depois.
pub fn letter(dpi: u32, (up, down): (i32, i32), is_strong: bool) -> HFONT {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    // SAFETY: a estrutura tem o tamanho informado, e a descrição da letra vive durante a chamada.
    unsafe {
        let (what, size) = (SPI_GETNONCLIENTMETRICS, metrics.cbSize);
        SystemParametersInfoForDpi(what, size, (&raw mut metrics).cast(), 0, dpi);
        let mut font = metrics.lfMessageFont;
        font.lfHeight = font.lfHeight * up / down;
        if is_strong {
            font.lfWeight = STRONG;
        }
        CreateFontIndirectW(&font)
    }
}

/// A escala do monitor em que a janela está: 96 é 100%.
#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "HWND é só o número de uma janela, e o Windows recusa um que não exista"
)]
pub fn dpi_of(window: HWND) -> u32 {
    // Para ver as telas em outra escala sem mexer no Windows. Não existe na versão final.
    #[cfg(debug_assertions)]
    if let Some(dpi) = std::env::var("SNOUT_ESCALA")
        .ok()
        .and_then(|n| n.parse::<u32>().ok())
    {
        return dpi * 96 / 100;
    }
    // SAFETY: a chamada só consulta.
    unsafe { GetDpiForWindow(window) }
}

/// A do Windows 11, de traço mais fino, e a do 10.
pub const SYMBOLS: [&str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];

fn symbols_named(name: &str, side: i32) -> HFONT {
    let mut font = LOGFONTW {
        lfHeight: -side,
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    let name = wide(name);
    font.lfFaceName[..name.len()].copy_from_slice(&name);
    // SAFETY: a estrutura vive durante a chamada.
    unsafe { CreateFontIndirectW(&font) }
}

/// A letra dos símbolos, já no tamanho deste monitor. Quem pede apaga depois.
pub fn symbols(side: i32) -> HFONT {
    let make = |name: &str| symbols_named(name, side);
    let fine = make(SYMBOLS[0]);
    if face(fine) == SYMBOLS[0] {
        return fine;
    }
    // SAFETY: a letra foi criada aqui e ninguém mais a tem.
    unsafe { DeleteObject(fine) };
    make(SYMBOLS[1])
}

/// Os símbolos que faltam na letra com este nome. Todos, se o Windows não tiver a própria letra. Só os testes perguntam.
pub fn missing(name: &str, symbols: &[u16]) -> Vec<u16> {
    let font = symbols_named(name, SYMBOL);
    let mut places = vec![0; symbols.len()];
    let is_there = face(font) == name;
    // SAFETY: a folha e a letra são devolvidas aqui, e as duas listas têm o mesmo tamanho.
    unsafe {
        let screen: HWND = std::ptr::null_mut();
        let dc = GetDC(screen);
        let old = SelectObject(dc, font);
        let (count, out) = (symbols.len() as i32, places.as_mut_ptr());
        GetGlyphIndicesW(
            dc,
            symbols.as_ptr(),
            count,
            out,
            GGI_MARK_NONEXISTING_GLYPHS,
        );
        SelectObject(dc, old);
        ReleaseDC(screen, dc);
        DeleteObject(font);
    }
    let pairs = symbols.iter().zip(places);
    pairs
        .filter(|(_, place)| !is_there || *place == u16::MAX)
        .map(|(symbol, _)| *symbol)
        .collect()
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

    /// Tudo o que desenha alguma coisa. Arquivo novo que desenhe entra aqui.
    const FOLLOWERS: [&str; 31] = [
        "paint.rs",
        "panel.rs",
        "bin/snout-setup.rs",
        "bin/snout/window.rs",
        "bin/snout/window/bar.rs",
        "bin/snout/window/choice.rs",
        "bin/snout/window/columns.rs",
        "bin/snout/window/dates.rs",
        "bin/snout/window/extras.rs",
        "bin/snout/window/field.rs",
        "bin/snout/window/filters.rs",
        "bin/snout/window/drives.rs",
        "bin/snout/window/form.rs",
        "bin/snout/window/grid.rs",
        "bin/snout/tray.rs",
        "bin/snout/window/help.rs",
        "bin/snout/window/latest.rs",
        "bin/snout/window/hints.rs",
        "bin/snout/window/more.rs",
        "bin/snout/window/options.rs",
        "bin/snout/window/organize.rs",
        "bin/snout/window/popup.rs",
        "bin/snout/window/press.rs",
        "bin/snout/window/preview.rs",
        "bin/snout/window/rename.rs",
        "bin/snout/window/rename_many.rs",
        "bin/snout/window/shortcuts.rs",
        "bin/snout/window/strip.rs",
        "bin/snout/window/tree.rs",
        "bin/snout/window/web.rs",
        "bin/snout/window/zoom.rs",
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
        // Uma folga somada na hora de definir o lugar de alguma coisa, como em `TOP + 6`.
        let has_extra = |line: &str| {
            line.contains("const ")
                && line.contains(": i32 =")
                && ["+ ", "- "].iter().any(|sign| {
                    line.match_indices(sign)
                        .any(|(at, _)| line[at + 2..].starts_with(|c: char| c.is_ascii_digit()))
                })
        };
        let code = code.split("#[cfg(test)]").next().unwrap();
        code.lines()
            .map(str::trim)
            .filter(|line| !line.starts_with("//"))
            .filter(|line| {
                has_number(line)
                    || has_extra(line)
                    || line.contains("rgb(")
                    || line.contains("0x00")
            })
            .collect()
    }

    #[test]
    fn nenhuma_tela_inventa_medida_nem_cor() {
        let mut wrong = Vec::new();
        for name in FOLLOWERS {
            let path = format!("{}/src/{name}", env!("CARGO_MANIFEST_DIR"));
            let code = std::fs::read_to_string(&path).expect(&path);
            wrong.extend(loose(&code).iter().map(|line| format!("{name}: {line}")));
        }
        assert!(
            wrong.is_empty(),
            "use design ou theme:\n{}",
            wrong.join("\n")
        );
    }

    #[test]
    fn letras_crescem_na_ordem_das_regras() {
        let sizes = [LIST_TEXT, SCREEN_TEXT, FIELD_TEXT, HEAD_TEXT];
        for dpi in [96, 144, 192] {
            // SAFETY: a folha é devolvida aqui, com a letra que tinha, e as letras são apagadas depois do uso.
            let tall = sizes.map(|size| unsafe {
                let font = letter(dpi, size, false);
                let dc = GetDC(std::ptr::null_mut());
                let old = SelectObject(dc, font);
                let tall = crate::paint::height(dc);
                SelectObject(dc, old);
                ReleaseDC(std::ptr::null_mut(), dc);
                DeleteObject(font);
                tall
            });
            // A das telas e a do campo de busca são tão próximas que, conforme o monitor, dão no mesmo.
            let is_ordered = tall[0] < tall[1] && tall[1] <= tall[2] && tall[2] < tall[3];
            assert!(is_ordered, "{dpi}: {tall:?}");
            // Cada uma cabe na linha que as regras dão a ela.
            let fits = |tall: i32, room: i32| tall <= room * dpi as i32 / 96;
            assert!(fits(tall[1], LINE) && fits(tall[2], FIELD) && fits(tall[3], HEAD));
        }
    }

    #[test]
    fn cada_tela_tem_um_botao_principal() {
        for name in ["help", "options", "organize", "shortcuts"] {
            let path = format!(
                "{}/src/bin/snout/window/{name}.rs",
                env!("CARGO_MANIFEST_DIR")
            );
            let code = std::fs::read_to_string(&path).expect(&path);
            assert_eq!(code.matches(".main_button(").count(), 1, "{name}");
        }
    }

    #[test]
    fn medida_solta_e_reconhecida() {
        let bad = [
            "let side = self.scale(64);",
            "let top = s(FIELD + 8);",
            "let back = rgb(0x1B1A18);",
            "const TOP: i32 = EDGE + LINE + 6;",
        ];
        for line in bad {
            assert_eq!(loose(line), [line]);
        }
        for line in [
            "let side = self.scale(EMPTY);",
            "x: self.scale(FIRST_SIZE.0),",
            "// scale(8)",
            "let s = |n| self.scale(n);",
            "const TALL: i32 = ROW * 8 + TIGHT * 2;",
        ] {
            assert!(loose(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn espacos_andam_de_quatro_em_quatro() {
        for space in [TIGHT, SMALL, MARGIN, LARGE, EDGE, ROW, HEAD, TITLE, LINE] {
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
        for name in SYMBOLS {
            let all = [SEARCH, STAR, STAR_FULL, DOWN, UP, CHECK, DOT, NEXT];
            assert_eq!(missing(name, &all), [], "{name}");
            // Um número que nenhuma das duas usa.
            assert_eq!(missing(name, &[CHECK, 0xE000]), [0xE000], "{name}");
        }
    }
}
