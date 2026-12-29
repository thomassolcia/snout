//! O desenho dos menus que se abrem.
//!
//! O teclado, os submenus e os leitores de tela continuam com o Windows: cada linha é uma linha comum de menu, com o texto dentro, e só a pintura dela é nossa. No alto contraste nem isso, porque lá quem escolhe as cores é a pessoa.

use snout::design::*;
use snout::paint::{self, Brush};
use snout::pipe::wide;
use snout::theme::Palette;
use std::cell::Cell;
use std::ops::RangeInclusive;
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    DRAW_TEXT_FORMAT, DT_CALCRECT, DT_HIDEPREFIX, DT_NOCLIP, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, DeleteObject, DrawTextW, ExcludeClipRect, GetDC, GetWindowDC, HBRUSH, HDC, HFONT,
    MapWindowPoints, OffsetRect, ReleaseDC, RestoreDC, SaveDC, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_CHECKED, ODS_DISABLED, ODS_GRAYED, ODS_NOACCEL,
    ODS_SELECTED,
};
use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Como uma linha mostra que está valendo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mark {
    /// Não mostra, porque só faz alguma coisa.
    #[default]
    Never,
    /// Liga e desliga.
    Check,
    /// Uma entre várias.
    Dot,
}

/// Uma linha a caminho de um menu.
#[derive(Default)]
pub struct Piece<'a> {
    /// Vazio para um risco.
    pub label: &'a str,
    pub id: u32,
    pub sub: Option<HMENU>,
    /// Zero para nenhum.
    pub symbol: u16,
    pub mark: Mark,
    pub is_off: bool,
    /// Já está valendo. Nos menus de comandos quem acerta isto é a abertura do menu.
    pub is_on: bool,
}

impl Piece<'_> {
    /// Põe a linha no fim do menu. Com `is_ours`, quem vai desenhá-la somos nós.
    pub fn add(&self, menu: HMENU, is_ours: bool) {
        let mut label = wide(self.label);
        let mut item = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_ID,
            wID: self.id,
            ..Default::default()
        };
        if self.label.is_empty() {
            item.fType |= MFT_SEPARATOR;
        } else {
            item.fMask |= MIIM_STRING | MIIM_STATE;
            item.dwTypeData = label.as_mut_ptr();
            item.fState = if self.is_off { MFS_DISABLED } else { 0 }
                | if self.is_on { MFS_CHECKED } else { 0 };
        }
        if self.mark == Mark::Dot {
            item.fType |= MFT_RADIOCHECK;
        }
        if let Some(sub) = self.sub {
            item.fMask |= MIIM_SUBMENU;
            item.hSubMenu = sub;
        }
        // SAFETY: o menu é nosso e o texto vive durante a chamada. O submenu passa a ser dele.
        unsafe {
            if is_ours {
                let tag = Tag {
                    symbol: self.symbol,
                    mark: self.mark,
                    at: GetMenuItemCount(menu).max(0) as u8,
                };
                item.fMask |= MIIM_DATA;
                item.fType |= MFT_OWNERDRAW;
                item.dwItemData = tag.pack();
            }
            InsertMenuItemW(menu, u32::MAX, 1, &item);
        }
    }
}

/// O que o Windows guarda em cada linha para nós. As do Explorer também passam pela nossa janela, e é por aqui que se sabe quais são as nossas.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tag {
    symbol: u16,
    mark: Mark,
    /// A posição no menu. Um risco e um submenu não têm número, então é por ela que se acha o texto.
    at: u8,
}

/// Fica na metade de cima do número. A de baixo leva o resto.
const OURS: usize = 0x534E_4F54;

impl Tag {
    fn pack(self) -> usize {
        OURS << 32 | (self.symbol as usize) << 16 | (self.mark as usize) << 8 | self.at as usize
    }

    fn read(data: usize) -> Option<Self> {
        (data >> 32 == OURS).then(|| Self {
            symbol: (data >> 16) as u16,
            mark: [Mark::Never, Mark::Check, Mark::Dot][(data >> 8 & 0xFF).min(2)],
            at: data as u8,
        })
    }
}

/// Uma linha que já está num menu.
struct Line {
    label: Vec<u16>,
    /// O atalho ou, nos favoritos, o filtro.
    keys: Vec<u16>,
    is_rule: bool,
    is_default: bool,
    opens: bool,
}

/// O maior texto que uma linha nossa tem, com folga: um favorito com o nome mais comprido e o filtro ao lado.
const LONGEST: usize = 256;

fn tag(menu: HMENU, at: u32) -> Option<Tag> {
    let mut item = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_DATA,
        ..Default::default()
    };
    // SAFETY: a chamada só preenche a estrutura.
    let found = unsafe { GetMenuItemInfoW(menu, at, 1, &mut item) } != 0;
    Tag::read(item.dwItemData).filter(|_| found)
}

impl Line {
    fn read(menu: HMENU, tag: Tag) -> Self {
        let mut units = [0; LONGEST];
        let mut item = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_STRING | MIIM_STATE | MIIM_SUBMENU | MIIM_FTYPE,
            dwTypeData: units.as_mut_ptr(),
            cch: units.len() as u32,
            ..Default::default()
        };
        // SAFETY: o buffer tem o tamanho informado. Se a linha não existir mais, tudo continua vazio.
        unsafe { GetMenuItemInfoW(menu, tag.at as u32, 1, &mut item) };
        let text = &units[..(item.cch as usize).min(LONGEST)];
        let mut parts = text.splitn(2, |unit| *unit == b'\t' as u16);
        let mut part = || parts.next().unwrap_or_default().to_vec();
        Self {
            label: part(),
            keys: part(),
            is_rule: item.fType & MFT_SEPARATOR != 0,
            is_default: item.fState & MFS_DEFAULT != 0,
            opens: !item.hSubMenu.is_null(),
        }
    }
}

/// As colunas à esquerda do texto. Cada menu só tem as que usa, e uma linha sem nada nelas deixa o lugar vazio para os textos ficarem alinhados.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sides {
    has_marks: bool,
    has_symbols: bool,
}

impl Sides {
    fn of(menu: HMENU) -> Self {
        // SAFETY: a chamada só consulta.
        let count = unsafe { GetMenuItemCount(menu) }.max(0) as u32;
        Self::among((0..count).filter_map(|at| tag(menu, at)))
    }

    fn among(tags: impl Iterator<Item = Tag>) -> Self {
        tags.fold(Self::default(), |sides, tag| Self {
            has_marks: sides.has_marks || tag.mark != Mark::Never,
            has_symbols: sides.has_symbols || tag.symbol != 0,
        })
    }

    /// Onde começam a marca, o símbolo e o texto, contados da borda do menu.
    fn places(self) -> [i32; 3] {
        let step = |is_there: bool| if is_there { SYMBOL + SMALL } else { 0 };
        let symbol = MARGIN + step(self.has_marks);
        [MARGIN, symbol, symbol + step(self.has_symbols)]
    }
}

/// As cores de uma linha: o fundo, o texto, o símbolo, a marca e o atalho.
fn colors(p: &Palette, state: u32) -> [COLORREF; 5] {
    if state & (ODS_DISABLED | ODS_GRAYED) != 0 {
        [p.back, p.muted, p.line, p.line, p.muted]
    } else if state & ODS_SELECTED != 0 {
        let front = p.on_chosen;
        [p.chosen, front, front, front, p.muted_on_chosen]
    } else {
        [p.back, p.text, p.muted, p.accent, p.muted]
    }
}

fn write(dc: HDC, area: &RECT, units: &[u16], color: COLORREF, how: DRAW_TEXT_FORMAT) {
    if units.is_empty() {
        return;
    }
    let mut area = *area;
    // A última letra de um texto forte passa um pouco da largura que o Windows calcula, e sem isto perderia a beirada.
    let how = how | DT_SINGLELINE | DT_VCENTER | DT_NOCLIP;
    // SAFETY: o texto tem o tamanho informado, e a área vive durante a chamada.
    unsafe {
        SetTextColor(dc, color);
        DrawTextW(dc, units.as_ptr(), units.len() as i32, &mut area, how);
    }
}

fn wide_of(dc: HDC, units: &[u16], how: DRAW_TEXT_FORMAT) -> i32 {
    if units.is_empty() {
        return 0;
    }
    let mut area = RECT::default();
    let how = how | DT_SINGLELINE | DT_CALCRECT;
    // SAFETY: como acima. Só mede, sem desenhar.
    unsafe { DrawTextW(dc, units.as_ptr(), units.len() as i32, &mut area, how) };
    area.right
}

thread_local! {
    /// As cores e a escala em uso, para a moldura, que não passa pela nossa janela. Sem elas, fica a do Windows.
    static FRAME: Cell<Option<Brush>> = const { Cell::new(None) };
}

/// Passa a receber as janelas dos menus assim que elas nascem. O Windows não tem outro jeito de chegar à moldura, que ele faz clara mesmo no tema escuro quando as linhas são desenhadas por outro.
pub fn follow_frames() {
    // SAFETY: o aviso só vale para esta thread, e a função existe enquanto o programa existir.
    unsafe {
        let thread = GetCurrentThreadId();
        SetWindowsHookExW(WH_CBT, Some(window_born), std::ptr::null_mut(), thread);
    }
}

pub fn dress_frames(brush: Brush) {
    FRAME.set(Some(brush).filter(|brush| !brush.palette.is_system));
}

/// O número que a janela de um menu tem no lugar do nome.
const MENU_CLASS: usize = 0x8000;
/// Os avisos com que a janela de um menu acompanha o mouse e o teclado. O Windows não os documenta, e só servem aqui para saber quando desenhar as setas de novo.
const MENU_MOVES: RangeInclusive<u32> = 0x1E5..=0x1EF;

unsafe extern "system" fn window_born(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: neste aviso `w` é a janela que está nascendo, e ela é desta thread.
    unsafe {
        let window = w as HWND;
        if code == HCBT_CREATEWND as i32 && GetClassLongPtrW(window, GCW_ATOM) == MENU_CLASS {
            SetWindowSubclass(window, Some(frame_procedure), 1, 0);
        }
        CallNextHookEx(std::ptr::null_mut(), code, w, l)
    }
}

unsafe extern "system" fn frame_procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: a janela é a do aviso, e a folha é devolvida aqui ou é a que veio nele.
    unsafe {
        let result = DefSubclassProc(window, message, w, l);
        let Some(brush) = FRAME.get() else {
            return result;
        };
        match message {
            WM_CREATE => brush.palette.popup(window),
            WM_PRINT if l as u32 & PRF_NONCLIENT as u32 != 0 => {
                draw_frame(window, w as HDC, &brush);
            }
            WM_NCPAINT => with_window_dc(window, |dc| draw_frame(window, dc, &brush)),
            // Ao rolar, o Windows desenha as setas dele por cima das nossas.
            WM_TIMER | WM_KEYDOWN => redraw_arrows(window, &brush),
            _ if MENU_MOVES.contains(&message) => redraw_arrows(window, &brush),
            _ => {}
        }
        result
    }
}

fn with_window_dc(window: HWND, draw: impl FnOnce(HDC)) {
    // SAFETY: a folha é devolvida na mesma chamada.
    unsafe {
        let dc = GetWindowDC(window);
        draw(dc);
        ReleaseDC(window, dc);
    }
}

/// O menu que uma janela está mostrando, se as linhas dele forem nossas. O do Explorer fica como o Windows o faz.
fn menu_in(window: HWND) -> Option<HMENU> {
    // SAFETY: a mensagem só consulta, e não leva endereço.
    let menu = unsafe { SendMessageW(window, MN_GETHMENU, 0, 0) } as HMENU;
    tag(menu, 0).map(|_| menu)
}

/// A janela e a parte dela que tem as linhas, contadas da ponta da janela, e onde essa ponta está no monitor.
fn areas(window: HWND) -> (RECT, RECT, POINT) {
    let (mut outer, mut inner) = (RECT::default(), super::client_area(window));
    // SAFETY: as estruturas só são preenchidas, e um RECT é o mesmo que dois POINT.
    unsafe {
        GetWindowRect(window, &mut outer);
        let corners = (&raw mut inner).cast::<POINT>();
        MapWindowPoints(window, std::ptr::null_mut(), corners, 2);
        let corner = POINT {
            x: outer.left,
            y: outer.top,
        };
        OffsetRect(&mut inner, -corner.x, -corner.y);
        OffsetRect(&mut outer, -corner.x, -corner.y);
        (outer, inner, corner)
    }
}

/// O contorno, a folga entre ele e as linhas e, num menu mais alto que o monitor, as setas.
fn draw_frame(window: HWND, dc: HDC, brush: &Brush) {
    let Some(menu) = menu_in(window) else { return };
    let (outer, inner, corner) = areas(window);
    // SAFETY: o recorte da folha volta a ser o que era.
    unsafe {
        let saved = SaveDC(dc);
        ExcludeClipRect(dc, inner.left, inner.top, inner.right, inner.bottom);
        paint::fill(dc, &outer, brush.palette.line);
        paint::fill(dc, &paint::inset(&outer, HAIR), brush.palette.back);
        RestoreDC(dc, saved);
    }
    if let Some(strips) = strips(&outer, &inner) {
        draw_arrows(dc, brush, strips, hidden(menu, &inner, corner));
    }
}

fn redraw_arrows(window: HWND, brush: &Brush) {
    let (outer, inner, corner) = areas(window);
    if let Some(strips) = strips(&outer, &inner)
        && let Some(menu) = menu_in(window)
    {
        let hidden = hidden(menu, &inner, corner);
        with_window_dc(window, |dc| draw_arrows(dc, brush, strips, hidden));
    }
}

/// O lugar das duas setas, acima e abaixo das linhas. Só existe quando o menu não cabe no monitor.
fn strips(outer: &RECT, inner: &RECT) -> Option<[RECT; 2]> {
    let inside = paint::inset(outer, HAIR);
    let (above, below) = (
        RECT {
            bottom: inner.top,
            ..inside
        },
        RECT {
            top: inner.bottom,
            ..inside
        },
    );
    (above.bottom - above.top >= SYMBOL_SMALL).then_some([above, below])
}

/// Se há linhas escondidas acima e abaixo. O lugar que o Windows informa para cada linha não conta a rolagem, então a pergunta é qual delas está em cada ponta.
fn hidden(menu: HMENU, inner: &RECT, corner: POINT) -> [bool; 2] {
    let at = |y: i32| {
        let point = POINT {
            x: corner.x + (inner.left + inner.right) / 2,
            y: corner.y + y,
        };
        // SAFETY: a chamada só consulta. Menos um quer dizer nenhuma.
        unsafe { MenuItemFromPoint(std::ptr::null_mut(), menu, point) }
    };
    // SAFETY: a chamada só consulta.
    let last = unsafe { GetMenuItemCount(menu) } - 1;
    [at(inner.top) > 0, (0..last).contains(&at(inner.bottom - 1))]
}

fn draw_arrows(dc: HDC, brush: &Brush, strips: [RECT; 2], hidden: [bool; 2]) {
    let p = brush.palette;
    let font = symbols(brush.scale(SYMBOL_SMALL));
    // SAFETY: a letra é apagada depois de a anterior voltar ao lugar.
    unsafe {
        let old = SelectObject(dc, font);
        for ((strip, has_more), arrow) in strips.iter().zip(hidden).zip([UP, DOWN]) {
            paint::fill(dc, strip, p.back);
            paint::symbol(dc, strip, arrow, if has_more { p.text } else { p.line });
        }
        SelectObject(dc, old);
        DeleteObject(font);
    }
}

/// Põe um fundo atrás das linhas, que precisa existir enquanto o menu existir.
pub fn paper(menu: HMENU, back: HBRUSH) {
    let info = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32,
        fMask: MIM_BACKGROUND,
        hbrBack: back,
        ..Default::default()
    };
    // SAFETY: a estrutura vive durante a chamada.
    unsafe { SetMenuInfo(menu, &info) };
}

/// Com o que as linhas são medidas e desenhadas. A janela que recebe os avisos do menu é quem o tem.
pub struct Sheet {
    pub window: HWND,
    pub brush: Brush,
    /// A letra do texto, a dos símbolos e a das setas.
    pub fonts: [HFONT; 3],
}

impl Sheet {
    fn scale(&self, n: i32) -> i32 {
        self.brush.scale(n)
    }

    fn with_font(&self, dc: HDC, which: usize, draw: impl FnOnce()) {
        // SAFETY: a letra é de quem fez a folha e existe enquanto o menu existir. A de antes volta para o lugar.
        unsafe {
            let old = SelectObject(dc, self.fonts[which]);
            draw();
            SelectObject(dc, old);
        }
    }

    /// Diz ao Windows o tamanho de uma linha nossa. O aviso não conta de que menu ela é, mas só vem quando um acabou de abrir, e é esse `menu`.
    pub fn measure(&self, menu: HMENU, item: &mut MEASUREITEMSTRUCT) -> bool {
        let Some(tag) = Tag::read(item.itemData) else {
            return false;
        };
        let line = Line::read(menu, tag);
        if line.is_rule {
            item.itemHeight = (self.scale(SMALL) + self.scale(HAIR).max(1)) as u32;
            return true;
        }
        let [_, _, text] = Sides::of(menu).places();
        let mut wide = self.scale(text + MARGIN);
        // SAFETY: a folha é devolvida no fim.
        unsafe {
            let dc = GetDC(self.window);
            self.with_line_font(dc, line.is_default, || wide += wide_of(dc, &line.label, 0));
            if !line.keys.is_empty() {
                wide += self.scale(EDGE);
                self.with_font(dc, 0, || wide += wide_of(dc, &line.keys, DT_NOPREFIX));
            }
            ReleaseDC(self.window, dc);
        }
        if line.opens {
            wide += self.scale(EDGE + SYMBOL_SMALL);
        }
        // O Windows soma por conta própria o lugar do visto dele, que não usamos.
        // SAFETY: a chamada só consulta.
        let spare = unsafe { GetSystemMetricsForDpi(SM_CXMENUCHECK, self.brush.dpi) };
        item.itemWidth = (wide - spare).max(0) as u32;
        item.itemHeight = self.scale(ROW) as u32;
        true
    }

    pub fn draw(&self, item: &DRAWITEMSTRUCT) -> bool {
        let Some(tag) = Tag::read(item.itemData) else {
            return false;
        };
        let (brush, dc, menu) = (&self.brush, item.hDC, item.hwndItem as HMENU);
        let (p, area, state) = (brush.palette, item.rcItem, item.itemState);
        let line = Line::read(menu, tag);
        let tight = brush.scale(TIGHT);
        let body = RECT {
            left: area.left + tight,
            right: area.right - tight,
            ..area
        };
        paint::fill(dc, &area, p.back);
        if line.is_rule {
            let top = area.top + (area.bottom - area.top) / 2;
            let bottom = top + brush.scale(HAIR).max(1);
            paint::fill(
                dc,
                &RECT {
                    top,
                    bottom,
                    ..body
                },
                p.line,
            );
        } else {
            let [back, text, symbol, mark, keys] = colors(&p, state);
            // Uma linha apagada não muda de cor, e quem anda pelo teclado se perderia nela.
            let is_lost = back == p.back && state & ODS_SELECTED != 0 && state & ODS_NOACCEL == 0;
            brush.body(dc, &body, back, is_lost, false);
            let places = Sides::of(menu).places().map(|n| area.left + brush.scale(n));
            let right = area.right - brush.scale(MARGIN);
            let cell = |left: i32, side: i32| RECT {
                left,
                right: left + brush.scale(side),
                ..area
            };
            self.with_font(dc, 1, || {
                if state & ODS_CHECKED != 0 {
                    let sign = if tag.mark == Mark::Dot { DOT } else { CHECK };
                    paint::symbol(dc, &cell(places[0], SYMBOL), sign, mark);
                }
                if tag.symbol != 0 {
                    paint::symbol(dc, &cell(places[1], SYMBOL), tag.symbol, symbol);
                }
            });
            if line.opens {
                let arrow = cell(right - brush.scale(SYMBOL_SMALL), SYMBOL_SMALL);
                self.with_font(dc, 2, || paint::symbol(dc, &arrow, NEXT, symbol));
            }
            // O risco embaixo da letra só aparece para quem está usando o teclado.
            let hide = if state & ODS_NOACCEL != 0 {
                DT_HIDEPREFIX
            } else {
                0
            };
            let room = RECT {
                left: places[2],
                right,
                ..area
            };
            // SAFETY: a chamada só muda como o texto é desenhado.
            unsafe { SetBkMode(dc, TRANSPARENT as i32) };
            self.with_line_font(dc, line.is_default, || {
                write(dc, &room, &line.label, text, hide)
            });
            let how = DT_RIGHT | DT_NOPREFIX;
            self.with_font(dc, 0, || write(dc, &room, &line.keys, keys, how));
        }
        // O que vier depois é do Windows, que desenharia a seta dele por cima da nossa.
        // SAFETY: a chamada só diminui onde se pode desenhar nesta folha.
        unsafe { ExcludeClipRect(dc, area.left, area.top, area.right, area.bottom) };
        true
    }

    /// A letra das linhas. A da que vale para o duplo clique é mais forte.
    fn with_line_font(&self, dc: HDC, is_default: bool, draw: impl FnOnce()) {
        if !is_default {
            return self.with_font(dc, 0, draw);
        }
        let font = letter(self.brush.dpi, LIST_TEXT, true);
        // SAFETY: a letra é criada e apagada aqui, depois de a anterior voltar ao lugar.
        unsafe {
            let old = SelectObject(dc, font);
            draw();
            SelectObject(dc, old);
            DeleteObject(font);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::theme::{DARK, LIGHT};
    use windows_sys::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC};

    fn with_menu(pieces: &[Piece], check: impl FnOnce(HMENU)) {
        // SAFETY: o menu é criado e destruído aqui.
        unsafe {
            let menu = CreatePopupMenu();
            for piece in pieces {
                piece.add(menu, true);
            }
            check(menu);
            DestroyMenu(menu);
        }
    }

    #[test]
    fn o_que_vai_na_linha_volta_igual() {
        for mark in [Mark::Never, Mark::Check, Mark::Dot] {
            for (symbol, at) in [(0, 0), (CHECK, 7), (0xFFFF, 255)] {
                let tag = Tag { symbol, mark, at };
                assert_eq!(Tag::read(tag.pack()), Some(tag));
            }
        }
        // O que os outros programas põem no menu do Explorer: nada, um número pequeno ou um endereço.
        for other in [0, 1, 0x7FFF_1234_5678, usize::MAX] {
            assert_eq!(Tag::read(other), None);
        }
    }

    /// O texto continua no menu, que é de onde o teclado e os leitores de tela o tiram.
    #[test]
    fn linha_desenhada_por_nos_guarda_o_texto() {
        let pieces = [
            Piece {
                label: "&Copiar\tCtrl+C",
                id: 7,
                symbol: CHECK,
                ..Piece::default()
            },
            Piece::default(),
            Piece {
                label: "&Nenhum",
                is_off: true,
                ..Piece::default()
            },
        ];
        with_menu(&pieces, |menu| {
            let line = |at| Line::read(menu, tag(menu, at).unwrap());
            let text = |units: &[u16]| String::from_utf16(units).unwrap();
            let copy = line(0);
            assert_eq!(
                (text(&copy.label), text(&copy.keys)),
                ("&Copiar".into(), "Ctrl+C".into())
            );
            assert!(!copy.is_rule && !copy.opens);
            assert_eq!(tag(menu, 0).unwrap().symbol, CHECK);
            assert!(line(1).is_rule && line(1).label.is_empty());
            assert!(line(2).keys.is_empty());
            // SAFETY: as chamadas só consultam.
            unsafe {
                assert_eq!(GetMenuItemID(menu, 0), 7);
                let state = GetMenuState(menu, 2, MF_BYPOSITION);
                assert!(state & MF_OWNERDRAW != 0 && state & (MF_GRAYED | MF_DISABLED) != 0);
            }
            assert_eq!(tag(menu, 3), None);
        });
    }

    #[test]
    fn menu_so_tem_as_colunas_que_usa() {
        let sides = |tags: &[(u16, Mark)]| {
            let tag = |(symbol, mark): &(u16, Mark)| Tag {
                symbol: *symbol,
                mark: *mark,
                at: 0,
            };
            Sides::among(tags.iter().map(tag)).places()
        };
        let step = SYMBOL + SMALL;
        assert_eq!(sides(&[(0, Mark::Never)]), [MARGIN; 3]);
        assert_eq!(
            sides(&[(0, Mark::Never), (CHECK, Mark::Never)]),
            [MARGIN, MARGIN, MARGIN + step]
        );
        assert_eq!(
            sides(&[(0, Mark::Dot)]),
            [MARGIN, MARGIN + step, MARGIN + step]
        );
        assert_eq!(
            sides(&[(CHECK, Mark::Never), (0, Mark::Check)]),
            [MARGIN, MARGIN + step, MARGIN + step * 2]
        );
    }

    /// O Windows olha o endereço do texto mesmo quando o tamanho é zero, e uma linha sem atalho derrubava o programa.
    #[test]
    fn texto_vazio_nao_chega_ao_windows() {
        // SAFETY: a folha é criada e apagada aqui.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            assert_eq!(wide_of(dc, &[], DT_NOPREFIX), 0);
            write(dc, &RECT::default(), &[], 0, 0);
            assert!(wide_of(dc, &[b'a' as u16], 0) > 0);
            DeleteDC(dc);
        }
    }

    #[test]
    fn setas_so_aparecem_no_menu_que_nao_cabe() {
        let outer = RECT {
            left: 0,
            top: 0,
            right: 200,
            bottom: 900,
        };
        assert!(strips(&outer, &paint::inset(&outer, BAR)).is_none());
        let inner = RECT {
            top: 20,
            bottom: 880,
            ..paint::inset(&outer, BAR)
        };
        let [above, below] = strips(&outer, &inner).unwrap();
        assert_eq!((above.top, above.bottom), (HAIR, 20));
        assert_eq!((below.top, below.bottom), (880, 900 - HAIR));
    }

    #[test]
    fn linha_apontada_se_destaca_e_a_apagada_nao_responde() {
        for p in [DARK, LIGHT] {
            let (normal, on) = (colors(&p, 0), colors(&p, ODS_SELECTED));
            assert!(normal[0] != on[0]);
            let off = colors(&p, ODS_DISABLED | ODS_GRAYED);
            assert_eq!(off, colors(&p, ODS_DISABLED | ODS_GRAYED | ODS_SELECTED));
            assert!(off[0] == p.back && off[1] != normal[1] && off[2] != normal[2]);
        }
    }
}
