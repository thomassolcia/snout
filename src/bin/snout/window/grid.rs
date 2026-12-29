//! A grade de miniaturas.
//!
//! É a mesma lista, em outro modo do controle do Windows, e por isso o teclado, a seleção, a rolagem e os leitores de tela continuam valendo. O controle acha que cada item é uma imagem vazia do tamanho da célula, e o desenho por cima é nosso.

use super::{App, LISTED, client_area, in_units, repaint, send};
use crate::format::Local;
use crate::icons;
use crate::image::Image;
use crate::thumbs::{Sides, Thumbs};
use snout::design::{BAR, MARGIN, SMALL, TIGHT, TIP};
use snout::fold::to_utf16;
use snout::kind::extension;
use snout::paint::{self, Ink};
use snout::protocol::Row;
use std::collections::HashMap;
use std::ops::Range;
use windows_sys::Win32::Foundation::{HWND, LRESULT, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Chegaram miniaturas novas.
pub const PICTURED: u32 = WM_APP + 4;

/// O que o controle soma à imagem, além de uma linha de texto, para dar a altura de um item.
const EXTRA: i32 = 7;
/// Folga em volta do que há na célula, e entre uma célula e outra.
const INSIDE: i32 = SMALL;
const BETWEEN: i32 = TIGHT;
/// Quantos ícones de tipo ficam guardados.
const ICONS: usize = 64;

/// Como a lista mostra os itens.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Look {
    #[default]
    Details,
    Medium,
    Large,
    Huge,
}

impl Look {
    pub const ALL: [Self; 4] = [Self::Details, Self::Medium, Self::Large, Self::Huge];

    pub fn is_grid(self) -> bool {
        self != Self::Details
    }

    /// O lado da miniatura e o do ícone, a 100%.
    fn sides(self) -> Sides {
        let (picture, icon) = match self {
            Self::Details | Self::Medium => (96, 64),
            Self::Large => (160, 96),
            Self::Huge => (256, 128),
        };
        Sides { picture, icon }
    }

    /// O tamanho vizinho, para a roda do mouse.
    pub fn next(self, is_larger: bool) -> Self {
        let at = self as usize;
        let to = if is_larger {
            at + 1
        } else {
            at.saturating_sub(1)
        };
        Self::ALL[to.min(Self::ALL.len() - 1)]
    }
}

/// As medidas da grade, em pixels deste monitor.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cells {
    pub columns: u32,
    /// De um item ao seguinte, na linha e na coluna.
    pub wide: i32,
    pub tall: i32,
    /// A altura do que se vê de um item. O resto até `tall` é intervalo.
    body: i32,
    picture: i32,
    line: i32,
}

impl Cells {
    /// `room` é a largura da lista, e `line` a altura de uma linha de texto. As colunas dividem entre si o que sobra dos lados.
    fn new(sides: Sides, room: i32, line: i32, scale: impl Fn(i32) -> i32) -> Self {
        let least = sides.picture + scale(INSIDE + BETWEEN) * 2;
        let columns = (room / least).max(1);
        let body = sides.picture + scale(INSIDE) * 3 + line * 2;
        Self {
            columns: columns as u32,
            wide: (room / columns).max(least),
            tall: body + scale(BETWEEN) * 2,
            body,
            picture: sides.picture,
            line,
        }
    }

    /// A altura da imagem vazia que faz a área de um item no controle ser igual à do desenho. Sem isso as áreas se sobrepõem, e o Shift com as setas pega uma fileira a mais.
    fn blank(&self) -> i32 {
        self.body - self.line - EXTRA
    }

    /// Os itens que aparecem com a lista rolada até `top`.
    fn visible(&self, top: i32, tall: i32, total: u32) -> Range<u32> {
        let row = |y: i32| (y.max(0) / self.tall) as u32;
        let end = (row(top + tall.max(1) - 1) + 1).saturating_mul(self.columns);
        row(top).saturating_mul(self.columns).min(total)..end.min(total)
    }

    /// Quantos itens passam em uma página, sem perder a fileira de vista.
    pub fn page(&self, tall: i32) -> u32 {
        (tall / self.tall).max(1) as u32 * self.columns
    }
}

/// Os ícones grandes, um por tipo. Vivem só enquanto a grade está aberta.
#[derive(Default)]
pub struct Icons(HashMap<Vec<u8>, Option<Image>>);

impl Icons {
    fn get(&mut self, row: &Row, side: i32) -> Option<&Image> {
        let key = if row.is_dir {
            b"\\".to_vec()
        } else {
            extension(&row.name).to_ascii_lowercase()
        };
        if self.0.len() >= ICONS && !self.0.contains_key(&key) {
            self.0.clear();
        }
        let icon = |key: &Vec<u8>| icons::of_type(key, row.is_dir, side);
        self.0.entry(key).or_insert_with_key(icon).as_ref()
    }
}
/// O que a dica conta de um item: na grade só o nome aparece, e às vezes cortado.
fn tip(row: &Row) -> Vec<u16> {
    let local = Local::current();
    let mut out = to_utf16(&row.name);
    if !row.folder.is_empty() {
        out.push(b'\n' as u16);
        out.extend(to_utf16(&row.folder));
    }
    let about = [local.size(row.size), local.date(row.modified)];
    let about: Vec<&str> = about
        .iter()
        .map(String::as_str)
        .filter(|a| !a.is_empty())
        .collect();
    out.extend(format!("\n{}", about.join(" · ")).encode_utf16());
    out
}

impl App {
    pub fn set_look(&self, look: Look) {
        if self.look.get() == look {
            return;
        }
        if !self.look.get().is_grid() {
            self.keep_widths();
        }
        let first = self.first_shown();
        self.look.set(look);
        self.drop_pictures();
        self.apply_look();
        self.scroll_to(first);
        if let Some(at) = self.current() {
            send(self.list, LVM_ENSUREVISIBLE, at as usize, 0);
        }
        repaint(self.list);
    }

    /// Põe o controle no modo da vez. Serve também para começar já na grade.
    pub fn apply_look(&self) {
        let is_grid = self.look.get().is_grid();
        let view = if is_grid {
            LV_VIEW_ICON
        } else {
            LV_VIEW_DETAILS
        };
        send(self.list, LVM_SETVIEW, view as usize, 0);
        let tips = LVS_EX_INFOTIP;
        let set = if is_grid { tips as isize } else { 0 };
        send(self.list, LVM_SETEXTENDEDLISTVIEWSTYLE, tips as usize, set);
        // Só com uma largura máxima a dica aceita mais de uma linha. Nos detalhes ela fica por cima do nome, e quebrar o tiraria do lugar.
        let wide = if is_grid {
            self.scale(TIP) as isize
        } else {
            -1
        };
        let tips = send(self.list, LVM_GETTOOLTIPS, 0, 0) as HWND;
        send(tips, TTM_SETMAXTIPWIDTH, 0, wide);
        self.lay_out();
        if !is_grid {
            self.insert_columns();
            self.fit_columns();
        }
    }

    /// Acerta as medidas da grade para a largura e a escala de agora.
    pub fn lay_out(&self) {
        let look = self.look.get();
        if !look.is_grid() {
            return;
        }
        // SAFETY: as chamadas só consultam a janela e o sistema.
        let bar = unsafe {
            if GetWindowLongW(self.list, GWL_STYLE) as u32 & WS_VSCROLL != 0 {
                0
            } else {
                GetSystemMetricsForDpi(SM_CXVSCROLL, self.dpi.get())
            }
        };
        let mut line = 0;
        self.with_dc(self.list, |dc| {
            self.with_font(dc, LISTED, || line = paint::height(dc));
        });
        let room = client_area(self.list).right - bar;
        let cells = Cells::new(self.sides(), room, line, |n| self.scale(n));
        if self.cells.get() == cells {
            return;
        }
        let first = self.first_shown();
        self.cells.set(cells);
        // SAFETY: a imagem antiga só é apagada depois de trocada.
        unsafe {
            // Uma cor só, porque ela nunca é desenhada.
            let blank = ImageList_Create(cells.picture, cells.blank(), ILC_COLOR, 1, 0);
            let kind = LVSIL_NORMAL as usize;
            send(self.list, LVM_SETIMAGELIST, kind, blank);
            let old = self.blank.replace(blank);
            if old != 0 {
                ImageList_Destroy(old);
            }
        }
        let step = (cells.tall as isize) << 16 | cells.wide as isize;
        send(self.list, LVM_SETICONSPACING, 0, step);
        self.scroll_to(first);
        repaint(self.list);
    }

    fn sides(&self) -> Sides {
        let sides = self.look.get().sides();
        Sides {
            picture: self.scale(sides.picture),
            icon: self.scale(sides.icon),
        }
    }

    /// Quanto a grade está rolada.
    fn top(&self) -> i32 {
        let mut origin = POINT::default();
        send(self.list, LVM_GETORIGIN, 0, (&raw mut origin) as isize);
        origin.y
    }

    fn visible(&self) -> Range<u32> {
        let tall = client_area(self.list).bottom;
        let total = self.view.borrow().total;
        self.cells.get().visible(self.top(), tall, total)
    }

    /// O primeiro item na tela, para ele continuar nela quando o tamanho ou o modo mudar.
    pub fn first_shown(&self) -> u32 {
        if !self.look.get().is_grid() {
            return send(self.list, LVM_GETTOPINDEX, 0, 0).max(0) as u32;
        }
        // Antes da primeira medida não há fileira nenhuma.
        if self.cells.get().tall == 0 {
            return 0;
        }
        self.visible().start
    }

    pub fn scroll_to(&self, at: u32) {
        let by = if self.look.get().is_grid() {
            let cells = self.cells.get();
            let row = (at / cells.columns.max(1)) as i32;
            row.saturating_mul(cells.tall) - self.top()
        } else {
            let mut area = RECT {
                left: LVIR_BOUNDS as i32,
                ..Default::default()
            };
            send(self.list, LVM_GETITEMRECT, 0, (&raw mut area) as isize);
            let top = send(self.list, LVM_GETTOPINDEX, 0, 0) as i32;
            (at as i32 - top).saturating_mul(area.bottom - area.top)
        };
        if by != 0 {
            send(self.list, LVM_SCROLL, 0, by as isize);
        }
    }

    /// Solta as miniaturas, os ícones grandes e as threads que os buscam.
    pub fn drop_pictures(&self) {
        self.icons_large.take();
        self.cells.set(Cells::default());
        if self.thumbs.replace(None).is_some() {
            snout::memory::give_back();
        }
    }

    /// Pede as miniaturas do que está na tela.
    pub fn want_pictures(&self) {
        let shown = self.visible();
        let mut thumbs = self.thumbs.borrow_mut();
        let thumbs = thumbs.get_or_insert_with(|| {
            let target = self.window as isize;
            Thumbs::start(self.sides(), move || {
                // SAFETY: se a janela já tiver fechado, a mensagem só não chega.
                unsafe { PostMessageW(target as HWND, PICTURED, 0, 0) };
            })
        });
        let view = self.view.borrow();
        thumbs.show(shown.filter_map(|at| view.row(at)));
    }

    pub fn pictured(&self) {
        let has_new = self
            .thumbs
            .borrow_mut()
            .as_mut()
            .is_some_and(|t| t.collect());
        if has_new {
            repaint(self.list);
        }
    }

    /// Onde fica o nome dentro da célula.
    pub fn name_area(&self, cell: &RECT) -> RECT {
        let (cells, inside) = (self.cells.get(), self.scale(INSIDE));
        let top = cell.top + inside * 2 + cells.picture;
        RECT {
            left: cell.left + self.scale(BETWEEN) + inside / 2,
            top,
            right: cell.right - self.scale(BETWEEN) - inside / 2,
            bottom: top + cells.line * 2,
        }
    }

    pub fn draw_cell(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        match draw.dwDrawStage {
            CDDS_PREPAINT => return (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as LRESULT,
            CDDS_POSTPAINT => {
                if self.view.borrow().total == 0 {
                    self.draw_rest(draw.hdc);
                }
                self.want_pictures();
                return 0;
            }
            CDDS_ITEMPREPAINT => {}
            _ => return CDRF_DODEFAULT as LRESULT,
        }
        let (dc, at) = (draw.hdc, draw.dwItemSpec);
        let mut cell = RECT {
            left: LVIR_BOUNDS as i32,
            ..Default::default()
        };
        send(self.list, LVM_GETITEMRECT, at, (&raw mut cell) as isize);
        let p = self.palette.get();
        let mask = LVIS_SELECTED | LVIS_FOCUSED;
        let state = send(self.list, LVM_GETITEMSTATE, at, mask as isize) as u32;
        let is_chosen = state & LVIS_SELECTED != 0;
        let is_hot = draw.uItemState & CDIS_HOT != 0;
        let (back, front) = if is_chosen {
            (p.chosen, p.on_chosen)
        } else if is_hot {
            (p.hover, p.text)
        } else {
            (p.back, p.text)
        };
        paint::fill(dc, &cell, p.back);
        let body = RECT {
            left: cell.left + self.scale(BETWEEN),
            right: cell.right - self.scale(BETWEEN),
            ..cell
        };
        // SAFETY: a chamada só consulta.
        let has_focus = state & LVIS_FOCUSED != 0
            && unsafe { GetFocus() } == self.list
            && self.selection.borrow().items.only() != Some(at as u32);
        self.brush().body(dc, &body, back, has_focus, is_hot);
        // No alto contraste a marca seria da cor da célula e cobriria o contorno.
        if is_chosen && !p.is_system {
            let aside = (body.right - body.left) / 3;
            let bar = RECT {
                left: body.left + aside,
                right: body.right - aside,
                top: body.bottom - self.scale(BAR),
                ..body
            };
            paint::fill(dc, &bar, p.accent);
        }
        if self.view.borrow().row(at as u32).is_none() {
            self.need(at as i32, at as i32);
        }
        let view = self.view.borrow();
        let Some(row) = view.row(at as u32) else {
            self.has_blank.set(true);
            return CDRF_SKIPDEFAULT as LRESULT;
        };
        let top = cell.top + self.scale(INSIDE);
        let place = RECT {
            top,
            bottom: top + self.cells.get().picture,
            ..body
        };
        self.draw_picture(dc, &place, row);
        let ink = Ink {
            text: front,
            back,
            mark: p.mark,
            on_mark: p.on_mark,
        };
        let [_, marks] = self.query.borrow().marks(&row.folder, &row.name);
        let (units, marks) = (to_utf16(&row.name), in_units(&row.name, &marks));
        let area = self.name_area(&cell);
        self.with_font(dc, LISTED, || paint::name(dc, &area, &units, &marks, ink));
        CDRF_SKIPDEFAULT as LRESULT
    }

    fn draw_picture(&self, dc: HDC, place: &RECT, row: &Row) {
        let thumbs = self.thumbs.borrow();
        if let Some(picture) = thumbs.as_ref().and_then(|t| t.get(row)) {
            return picture.draw(dc, place);
        }
        let side = self.sides().icon;
        if let Some(icon) = self.icons_large.borrow_mut().get(row, side) {
            icon.draw(dc, place);
        }
    }

    /// O texto da dica de um item da grade.
    pub fn fill_tip(&self, about: &mut NMLVGETINFOTIPW) {
        let view = self.view.borrow();
        let row = u32::try_from(about.iItem).ok().and_then(|at| view.row(at));
        if let Some(row) = row
            && about.cchTextMax > 0
            && !about.pszText.is_null()
        {
            // SAFETY: o controle informa o endereço e o tamanho do buffer dele.
            let out =
                unsafe { std::slice::from_raw_parts_mut(about.pszText, about.cchTextMax as usize) };
            super::copy_units(&tip(row), out);
        }
    }

    /// Margem do texto quando a lista está vazia, em qualquer modo.
    pub fn empty_top(&self) -> i32 {
        if self.look.get().is_grid() {
            return self.scale(MARGIN);
        }
        let header = send(self.list, LVM_GETHEADER, 0, 0) as HWND;
        client_area(header).bottom
    }
}

#[cfg(test)]
mod tests {
    use super::super::choice::tests::{hold, list, shown};
    use super::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_HOME, VK_RIGHT};

    fn rect(list: HWND, at: usize) -> RECT {
        let mut area = RECT {
            left: LVIR_BOUNDS as i32,
            ..Default::default()
        };
        send(list, LVM_GETITEMRECT, at, (&raw mut area) as isize);
        area
    }

    /// Põe a lista do teste em modo de grade, com as contas que o programa faz.
    fn as_grid(list: HWND, look: Look) -> Cells {
        send(list, LVM_SETVIEW, LV_VIEW_ICON as usize, 0);
        let mut line = 0;
        // SAFETY: a folha é devolvida aqui mesmo, com a letra de antes.
        unsafe {
            use windows_sys::Win32::Graphics::Gdi::{GetDC, ReleaseDC, SelectObject};
            let dc = GetDC(list);
            let font = send(list, WM_GETFONT, 0, 0);
            let old = SelectObject(dc, font as _);
            line += paint::height(dc);
            SelectObject(dc, old);
            ReleaseDC(list, dc);
        }
        let cells = Cells::new(look.sides(), client_area(list).right, line, |n| n);
        // SAFETY: a lista fica com a imagem até o fim do teste.
        let blank = unsafe { ImageList_Create(cells.picture, cells.blank(), ILC_COLOR, 1, 0) };
        send(list, LVM_SETIMAGELIST, LVSIL_NORMAL as usize, blank);
        let step = (cells.tall as isize) << 16 | cells.wide as isize;
        send(list, LVM_SETICONSPACING, 0, step);
        cells
    }

    /// As contas daqui e as do controle precisam ser as mesmas, senão as miniaturas pedidas não são as que estão na tela.
    #[test]
    fn contas_da_grade_batem_com_as_do_controle() {
        for look in [Look::Medium, Look::Large, Look::Huge] {
            let list = list();
            send(list, LVM_SETITEMCOUNT, 740_000, 0);
            let cells = as_grid(list, look);
            let tall = client_area(list).bottom;
            for target in [0, 1, 4_321, 370_000, 739_999] {
                send(list, LVM_ENSUREVISIBLE, target, 0);
                let mut origin = POINT::default();
                send(list, LVM_GETORIGIN, 0, (&raw mut origin) as isize);
                let seen = cells.visible(origin.y, tall, 740_000);
                assert!(
                    seen.contains(&(target as u32)),
                    "{look:?} {target} {seen:?}"
                );
                for at in seen.clone() {
                    let area = rect(list, at as usize);
                    assert_eq!(area.bottom - area.top, cells.body, "{look:?} {at}");
                    assert_eq!(area.right - area.left, cells.wide, "{look:?} {at}");
                    assert_eq!(area.left, (at % cells.columns) as i32 * cells.wide);
                    assert!(area.top < tall && area.bottom + cells.tall > 0, "{at}");
                }
                if seen.start > 0 {
                    let above = rect(list, seen.start as usize - 1);
                    assert!(above.bottom <= 0, "{look:?} {target}: falta um em cima");
                }
                if seen.end < 740_000 {
                    let below = rect(list, seen.end as usize);
                    assert!(below.top >= tall, "{look:?} {target}: falta um embaixo");
                }
            }
        }
    }

    #[test]
    fn shift_na_grade_pega_so_ate_o_item_de_chegada() {
        let list = list();
        let cells = as_grid(list, Look::Medium);
        assert_eq!(cells.columns, 3);
        send(list, WM_KEYDOWN, VK_HOME as usize, 0);
        assert_eq!(shown(list), [0]);
        hold(false, true);
        for (key, last) in [(VK_DOWN, 3), (VK_RIGHT, 4), (VK_DOWN, 7)] {
            send(list, WM_KEYDOWN, key as usize, 0);
            assert_eq!(shown(list), (0..=last).collect::<Vec<_>>());
        }
        hold(false, false);
    }

    #[test]
    fn colunas_dividem_a_largura_e_nunca_somem() {
        let sides = Look::Medium.sides();
        for room in [0, 50, 120, 383, 1084, 2543] {
            let cells = Cells::new(sides, room, 15, |n| n);
            assert!(cells.columns >= 1);
            let used = cells.columns as i32 * cells.wide;
            assert!(used <= room.max(cells.wide), "{room}: {used}");
            // O controle refaz esta divisão, e tem de chegar ao mesmo número de colunas.
            assert_eq!((room / cells.wide).max(1), cells.columns as i32, "{room}");
            assert!(cells.blank() > sides.picture, "{room}");
        }
    }

    #[test]
    fn roda_do_mouse_para_nas_pontas() {
        assert_eq!(Look::Details.next(false), Look::Details);
        assert_eq!(Look::Details.next(true), Look::Medium);
        assert_eq!(Look::Large.next(true), Look::Huge);
        assert_eq!(Look::Huge.next(true), Look::Huge);
        assert_eq!(Look::Medium.next(false), Look::Details);
    }

    #[test]
    fn dica_traz_o_que_a_grade_nao_mostra() {
        let row = Row {
            name: "praia.jpg".into(),
            folder: "C:\\Fotos".into(),
            size: 2048,
            ..Default::default()
        };
        let read = |row: &Row| String::from_utf16(&tip(row)).unwrap();
        assert!(read(&row).starts_with("praia.jpg\nC:\\Fotos\n2"));
        assert!(!read(&row).ends_with(" · "));
        let disk = Row {
            name: "C:".into(),
            folder: Vec::new(),
            ..row
        };
        assert!(read(&disk).starts_with("C:\n2"));
    }
}
