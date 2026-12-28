//! A janela: um campo de busca, a lista e uma linha de situação, todos controles do próprio Windows.
//!
//! A lista é virtual. O controle só sabe quantas linhas existem e pergunta o texto das que estão na tela, então a janela guarda no máximo algumas centenas delas, seja qual for o tamanho do resultado.
//!
//! Os controles cuidam do teclado, da rolagem e dos leitores de tela. O desenho é nosso, porque o deles não tem tema escuro nem sabe grifar um pedaço do nome.

use crate::actions::{self, Action};
use crate::format::Local;
use crate::paint::{self, Ink};
use snout::client::{Client, Status, View};
use snout::fold::to_utf16;
use snout::pipe::wide;
use snout::protocol::{MAX_TEXT, PIPE, Row, Search};
use snout::search::{Order, Query};
use snout::text::text;
use snout::theme::{self, Palette};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontIndirectW, DC_BRUSH, DeleteObject, EndPaint, GetDC, GetStockObject, HDC,
    HFONT, InvalidateRect, PAINTSTRUCT, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow,
    ReleaseDC, SelectObject, SetBkColor, SetDCBrushColor, SetTextColor,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{SS_CENTERIMAGE, SS_NOPREFIX};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForWindow, GetSystemMetricsForDpi, SystemParametersInfoForDpi,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, SHACF_AUTOAPPEND_FORCE_OFF, SHACF_AUTOSUGGEST_FORCE_OFF, SHAutoComplete,
    SHFILEINFOW, SHGFI_SMALLICON, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
    SetWindowSubclass,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

const CLASS: windows_sys::core::PCWSTR = w!("snout_window");
/// Chegou resultado novo da thread que fala com o serviço.
const ARRIVED: u32 = WM_APP + 1;
/// Alguém abriu o Snout com ele já aberto.
const CALLED: u32 = WM_APP + 2;
/// Quanto a lista espera pelas linhas ao rolar. Passou disso, elas aparecem em branco e são preenchidas quando chegarem.
const PATIENCE: Duration = Duration::from_millis(50);

/// Número do ícone nos recursos do programa.
const ICON: windows_sys::core::PCWSTR = 1 as _;

const COLUMNS: [(i32, Order); 4] = [
    (340, Order::Name),
    (430, Order::Path),
    (96, Order::Size),
    (150, Order::Modified),
];
/// A coluna que cresce e encolhe com a janela.
const FOLDER: usize = 1;

const MENU: [(&str, Action); 4] = [
    ("Enter", Action::Open),
    ("Ctrl+Enter", Action::Reveal),
    ("Ctrl+C", Action::Copy),
    ("Ctrl+Shift+C", Action::CopyPath),
];

/// Medidas em pixels de uma tela a 100%.
const MARGIN: i32 = 12;
const FIELD_TOP: i32 = 4;
const FIELD: i32 = 38;
const LIST_TOP: i32 = FIELD_TOP + FIELD + 8;
const ROW: i32 = 28;
const FOOT: i32 = 28;
const PADDING: i32 = 8;

struct App {
    window: HWND,
    edit: HWND,
    list: HWND,
    foot: HWND,
    client: Client,
    view: RefCell<Arc<View>>,
    /// Número da busca mais recente. Enquanto o resultado dela não chega, a lista mostra a anterior.
    serial: Cell<u64>,
    order: Cell<(Order, bool)>,
    /// O item escolhido, e não só a posição: a lista muda sozinha, e abrir o que passou a ocupar o lugar seria um desastre.
    chosen: RefCell<Option<(u32, Row)>>,
    /// Alguém já escolheu um item nesta busca. Se ele sumir do disco, Enter não pode cair no primeiro da lista.
    picked: Cell<bool>,
    /// O texto da busca mais recente e, já separados, os termos da que está na tela. São eles que dizem o que grifar.
    asked: RefCell<String>,
    query: RefCell<Query>,
    palette: Cell<Palette>,
    /// A lista de ícones do sistema e a posição de cada extensão nela.
    images: Cell<HIMAGELIST>,
    icons: RefCell<HashMap<Vec<u8>, i32>>,
    /// Uma imagem vazia. A altura dela é o que dá a altura das linhas, e a largura guarda o lugar do ícone.
    spacer: Cell<HIMAGELIST>,
    badges: Cell<[HICON; 2]>,
    fonts: Cell<[HFONT; 2]>,
    dpi: Cell<u32>,
}

fn send(window: HWND, message: u32, w: usize, l: isize) -> isize {
    // SAFETY: quem chama passa uma mensagem cujos parâmetros valem durante a chamada.
    unsafe { SendMessageW(window, message, w, l) }
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: a chamada só consulta o teclado.
    unsafe { GetKeyState(key as i32) < 0 }
}

pub fn run() -> io::Result<()> {
    // SAFETY: chamadas comuns da interface do Windows, todas na thread principal. Os textos de `w!` são constantes.
    unsafe {
        let old = FindWindowW(CLASS, std::ptr::null());
        if !old.is_null() {
            SetForegroundWindow(old);
            PostMessageW(old, CALLED, 0, 0);
            return Ok(());
        }
        theme::follow_in_menus();
        // A lista de ícones do sistema precisa do COM.
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES,
        };
        InitCommonControlsEx(&controls);
        let instance = GetModuleHandleW(std::ptr::null());
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hIcon: LoadIconW(instance, ICON),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return Err(io::Error::last_os_error());
        }
        let window = CreateWindowExW(
            0,
            CLASS,
            w!("Snout"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        let child = |class, style: u32, id: isize| {
            CreateWindowExW(
                0,
                class,
                std::ptr::null(),
                WS_CHILD | WS_VISIBLE | style,
                0,
                0,
                0,
                0,
                window,
                id as _,
                instance,
                std::ptr::null(),
            )
        };
        // Um rótulo sem tamanho: ninguém vê, mas é dele que o leitor de tela tira o nome do campo.
        SetWindowTextW(child(w!("STATIC"), 0, 4), wide(text().hint).as_ptr());
        let edit = child(w!("EDIT"), WS_TABSTOP | ES_AUTOHSCROLL as u32, 1);
        let list = child(
            WC_LISTVIEWW,
            WS_TABSTOP
                | LVS_REPORT
                | LVS_OWNERDATA
                | LVS_SINGLESEL
                | LVS_SHOWSELALWAYS
                | LVS_SHAREIMAGELISTS,
            2,
        );
        let foot = child(w!("STATIC"), SS_NOPREFIX | SS_CENTERIMAGE, 3);
        if edit.is_null() || list.is_null() || foot.is_null() {
            return Err(io::Error::last_os_error());
        }
        let target = window as isize;
        let app = Box::leak(Box::new(App {
            window,
            edit,
            list,
            foot,
            client: Client::start(PIPE.to_owned(), move || {
                PostMessageW(target as HWND, ARRIVED, 0, 0);
            }),
            view: RefCell::default(),
            serial: Cell::new(1),
            order: Cell::new((Order::Name, false)),
            chosen: RefCell::new(None),
            picked: Cell::new(false),
            asked: RefCell::default(),
            query: RefCell::default(),
            palette: Cell::new(Palette::current()),
            images: Cell::new(0),
            icons: RefCell::default(),
            spacer: Cell::new(0),
            badges: Cell::new([std::ptr::null_mut(); 2]),
            fonts: Cell::new([std::ptr::null_mut(); 2]),
            dpi: Cell::new(GetDpiForWindow(window)),
        }));
        app.prepare();
        SetWindowLongPtrW(window, GWLP_USERDATA, (&raw const *app) as isize);
        let size = |n: i32| app.scale(n);
        SetWindowPos(
            window,
            std::ptr::null_mut(),
            0,
            0,
            size(1040),
            size(620),
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        ShowWindow(window, SW_SHOWNORMAL);
        app.arrange();
        app.arrived();
        SetFocus(edit);

        let mut message = MSG::default();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            if !app.key(&message) {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    Ok(())
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: o endereço guardado é o de um `App` que nunca é liberado. Antes de ele existir, o valor é nulo. As estruturas de WM_NOTIFY são do tipo que o código do aviso diz.
    unsafe {
        let app = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const App).as_ref();
        if let Some(app) = app
            && let Some(result) = app.handle(message, w, l)
        {
            return result;
        }
        if message == WM_DESTROY {
            PostQuitMessage(0);
            return 0;
        }
        DefWindowProcW(window, message, w, l)
    }
}

/// Fica na frente da lista para desenhar o título das colunas, que só avisa a ela.
unsafe extern "system" fn list_procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    app: usize,
) -> LRESULT {
    // SAFETY: `app` é o endereço de um `App` que nunca é liberado, e o aviso é do tipo que o código dele diz.
    unsafe {
        let app = &*(app as *const App);
        if message == WM_NOTIFY && (*(l as *const NMHDR)).code == NM_CUSTOMDRAW {
            return app.draw_header(&*(l as *const NMCUSTOMDRAW));
        }
        DefSubclassProc(window, message, w, l)
    }
}

/// O campo de busca do Windows tem um texto de dica próprio, mas num cinza fixo que some no tema escuro.
unsafe extern "system" fn edit_procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    app: usize,
) -> LRESULT {
    // SAFETY: `app` é o endereço de um `App` que nunca é liberado.
    unsafe {
        let app = &*(app as *const App);
        let result = DefSubclassProc(window, message, w, l);
        if message == WM_PAINT && app.asked.borrow().is_empty() {
            // Sem esconder o cursor, a dica seria escrita por cima dele.
            HideCaret(window);
            app.with_dc(window, |dc| app.draw_hint(dc));
            ShowCaret(window);
        }
        result
    }
}

impl App {
    fn scale(&self, n: i32) -> i32 {
        n * self.dpi.get() as i32 / 96
    }

    fn prepare(&self) {
        let style = LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_LABELTIP;
        send(
            self.list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            style as usize,
            style as isize,
        );
        // SAFETY: as janelas são nossas, e o `App` nunca é liberado.
        unsafe {
            SetWindowSubclass(
                self.list,
                Some(list_procedure),
                1,
                self as *const _ as usize,
            );
            SetWindowSubclass(
                self.edit,
                Some(edit_procedure),
                1,
                self as *const _ as usize,
            );
            // Desliga as sugestões, mas de quebra faz o Ctrl+Backspace apagar uma palavra em vez de escrever um quadradinho.
            SHAutoComplete(
                self.edit,
                SHACF_AUTOSUGGEST_FORCE_OFF | SHACF_AUTOAPPEND_FORCE_OFF,
            );
        }
        send(self.edit, EM_SETLIMITTEXT, MAX_TEXT / 4, 0);
        for (i, (width, order)) in COLUMNS.iter().enumerate() {
            let mut title = wide(text().columns[i]);
            let column = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH | LVCF_FMT,
                fmt: if *order == Order::Size {
                    LVCFMT_RIGHT
                } else {
                    LVCFMT_LEFT
                },
                cx: self.scale(*width),
                pszText: title.as_mut_ptr(),
                ..Default::default()
            };
            send(
                self.list,
                LVM_INSERTCOLUMNW,
                i,
                (&raw const column) as isize,
            );
        }
        self.mark_order();
        let mut info = SHFILEINFOW::default();
        // SAFETY: com SHGFI_USEFILEATTRIBUTES o caminho é só um exemplo, e a estrutura tem o tamanho informado. A lista de ícones é do sistema e não é liberada.
        let images = unsafe {
            SHGetFileInfoW(
                w!("x"),
                FILE_ATTRIBUTE_NORMAL,
                &mut info,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_SYSICONINDEX | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
            )
        };
        self.images.set(images as HIMAGELIST);
        self.fit_dpi();
        self.dress();
    }

    /// Tudo o que depende da escala do monitor.
    fn fit_dpi(&self) {
        self.set_fonts();
        // SAFETY: os ícones e a imagem antigos só são apagados depois de trocados.
        unsafe {
            let (mut wide, mut tall) = (0, 0);
            ImageList_GetIconSize(self.images.get(), &mut wide, &mut tall);
            let height = self.scale(ROW).max(tall + 2);
            let spacer = ImageList_Create(wide + self.scale(PADDING), height, ILC_COLOR32, 1, 0);
            let kind = LVSIL_SMALL as usize;
            send(self.list, LVM_SETIMAGELIST, kind, spacer);
            let old = self.spacer.replace(spacer);
            if old != 0 {
                ImageList_Destroy(old);
            }
            let badge = |metric| {
                let side = GetSystemMetricsForDpi(metric, self.dpi.get());
                load_icon(side)
            };
            let badges = [badge(SM_CXSMICON), badge(SM_CXICON)];
            for (which, icon) in [ICON_SMALL, ICON_BIG].into_iter().zip(badges) {
                send(self.window, WM_SETICON, which as usize, icon as isize);
            }
            for icon in self.badges.replace(badges) {
                DestroyIcon(icon);
            }
        }
    }

    /// Veste a janela com as cores do tema em uso.
    fn dress(&self) {
        let palette = Palette::current();
        self.palette.set(palette);
        palette.frame(self.window);
        palette.control(self.list);
        palette.control(send(self.list, LVM_GETTOOLTIPS, 0, 0) as HWND);
        for (message, color) in [
            (LVM_SETBKCOLOR, palette.back),
            (LVM_SETTEXTBKCOLOR, palette.back),
            (LVM_SETTEXTCOLOR, palette.text),
        ] {
            send(self.list, message, 0, color as isize);
        }
        let all = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
        // SAFETY: a janela é nossa, e as áreas nulas querem dizer ela toda.
        unsafe { RedrawWindow(self.window, std::ptr::null(), std::ptr::null_mut(), all) };
    }

    fn with_dc(&self, window: HWND, draw: impl FnOnce(HDC)) {
        // SAFETY: a folha é devolvida na mesma chamada.
        unsafe {
            let dc = GetDC(window);
            draw(dc);
            ReleaseDC(window, dc);
        }
    }

    /// Desenha com uma das nossas letras e deixa a anterior de volta no lugar.
    fn with_font(&self, dc: HDC, which: usize, draw: impl FnOnce()) {
        // SAFETY: a letra é nossa e está em uso enquanto a janela existir.
        unsafe {
            let old = SelectObject(dc, self.fonts.get()[which]);
            draw();
            SelectObject(dc, old);
        }
    }

    fn field(&self) -> RECT {
        let area = client_area(self.window);
        RECT {
            left: self.scale(MARGIN),
            top: self.scale(FIELD_TOP),
            right: area.right - self.scale(MARGIN),
            bottom: self.scale(FIELD_TOP + FIELD),
        }
    }

    fn paint(&self) {
        let p = self.palette.get();
        let area = client_area(self.window);
        let mut job = PAINTSTRUCT::default();
        // SAFETY: a folha vale entre as duas chamadas.
        unsafe {
            let dc = BeginPaint(self.window, &mut job);
            paint::fill(dc, &area, p.back);
            let is_active = GetFocus() == self.edit;
            let under = if is_active { p.accent } else { p.line };
            let thick = if is_active { self.scale(2) } else { 1 };
            paint::field(dc, &self.field(), p.field, p.line, under, p.back, thick);
            let top = area.bottom - self.scale(FOOT) - 1;
            let line = RECT {
                top,
                bottom: top + 1,
                ..area
            };
            paint::fill(dc, &line, p.line);
            EndPaint(self.window, &job);
        }
    }

    fn draw_hint(&self, dc: HDC) {
        let p = self.palette.get();
        let ink = Ink {
            text: p.muted,
            ..Default::default()
        };
        let units = to_utf16(text().hint.as_bytes());
        self.with_font(dc, 1, || {
            paint::text(dc, &client_area(self.edit), &units, &[], ink);
        });
    }

    /// A área abaixo da última linha. O tema do Windows risca as colunas até o fim dela.
    fn draw_rest(&self, dc: HDC) {
        let total = self.view.borrow().total;
        let mut rest = client_area(self.list);
        if total == 0 {
            let header = send(self.list, LVM_GETHEADER, 0, 0) as HWND;
            rest.top = client_area(header).bottom;
        } else {
            let mut last = RECT {
                left: LVIR_BOUNDS as i32,
                ..Default::default()
            };
            let at = total as usize - 1;
            send(self.list, LVM_GETITEMRECT, at, (&raw mut last) as isize);
            rest.top = last.bottom;
        }
        if rest.top < rest.bottom {
            paint::fill(dc, &rest, self.palette.get().back);
        }
        if total == 0 {
            self.draw_empty(dc);
        }
    }

    /// O focinho e o motivo de a lista estar vazia.
    fn draw_empty(&self, dc: HDC) {
        let why = self.explanation();
        if why.is_empty() {
            return;
        }
        let area = client_area(self.list);
        let side = self.scale(64);
        let units = to_utf16(why.as_bytes());
        let ink = Ink {
            text: self.palette.get().muted,
            ..Default::default()
        };
        self.with_font(dc, 1, || {
            let (wide, tall) = (paint::width(dc, &units), paint::height(dc));
            let gap = self.scale(16);
            let top = ((area.bottom - side - gap - tall) * 2 / 5).max(self.scale(40));
            let left = ((area.right - wide) / 2).max(self.scale(MARGIN));
            let line = RECT {
                left,
                top: top + side + gap,
                right: area.right - self.scale(MARGIN),
                bottom: top + side + gap + tall,
            };
            paint::text(dc, &line, &units, &[], ink);
            // SAFETY: o ícone é criado, usado e apagado aqui.
            unsafe {
                let icon = load_icon(side);
                let left = (area.right - side) / 2;
                DrawIconEx(
                    dc,
                    left,
                    top,
                    icon,
                    side,
                    side,
                    0,
                    std::ptr::null_mut(),
                    DI_NORMAL,
                );
                DestroyIcon(icon);
            }
        });
    }

    fn draw_header(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        let p = self.palette.get();
        let (dc, mut area) = (draw.hdc, draw.rc);
        match draw.dwDrawStage {
            CDDS_PREPAINT => return (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as LRESULT,
            CDDS_POSTPAINT => {
                // O que sobra à direita da última coluna.
                let header = draw.hdr.hwndFrom;
                let mut last = RECT::default();
                send(
                    header,
                    HDM_GETITEMRECT,
                    COLUMNS.len() - 1,
                    (&raw mut last) as isize,
                );
                let all = client_area(header);
                let rest = RECT {
                    left: last.right,
                    ..all
                };
                paint::fill(dc, &rest, p.back);
                let line = RECT {
                    top: all.bottom - 1,
                    ..all
                };
                paint::fill(dc, &line, p.line);
                return 0;
            }
            CDDS_ITEMPREPAINT => {}
            _ => return CDRF_DODEFAULT as LRESULT,
        }
        let column = draw.dwItemSpec;
        paint::fill(dc, &area, p.back);
        let edge = RECT {
            left: area.right - 1,
            top: area.top + self.scale(6),
            right: area.right,
            bottom: area.bottom - self.scale(6),
        };
        paint::fill(dc, &edge, p.line);
        let (current, descending) = self.order.get();
        let is_current = COLUMNS.get(column).is_some_and(|c| c.1 == current);
        let is_hot = draw.uItemState & (CDIS_HOT | CDIS_SELECTED) != 0;
        let ink = Ink {
            text: if is_hot || is_current {
                p.text
            } else {
                p.muted
            },
            ..Default::default()
        };
        let units = to_utf16(text().columns.get(column).unwrap_or(&"").as_bytes());
        area.left += self.scale(if column == 0 { MARGIN } else { PADDING });
        area.right -= self.scale(PADDING);
        self.with_font(dc, 0, || {
            let wide = paint::width(dc, &units);
            let (rows, gap) = (self.scale(4), self.scale(6));
            let arrow = rows * 2 + gap;
            if COLUMNS.get(column).is_some_and(|c| c.1 == Order::Size) {
                area.left = area.left.max(area.right - wide);
                if is_current {
                    let (left, middle) = (area.left - arrow, (area.top + area.bottom) / 2);
                    paint::arrow(dc, left, middle, rows, descending, p.accent);
                }
            } else if is_current {
                let left = area.left + wide + gap;
                if left + rows * 2 <= area.right {
                    let middle = (area.top + area.bottom) / 2;
                    paint::arrow(dc, left, middle, rows, descending, p.accent);
                }
            }
            paint::text(dc, &area, &units, &[], ink);
        });
        CDRF_SKIPDEFAULT as LRESULT
    }

    fn draw_row(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        match draw.dwDrawStage {
            CDDS_PREPAINT => return (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as LRESULT,
            CDDS_POSTPAINT => {
                self.draw_rest(draw.hdc);
                return 0;
            }
            CDDS_ITEMPREPAINT => {}
            _ => return CDRF_DODEFAULT as LRESULT,
        }
        let (dc, at) = (draw.hdc, draw.dwItemSpec);
        let mut area = RECT {
            left: LVIR_BOUNDS as i32,
            ..Default::default()
        };
        send(self.list, LVM_GETITEMRECT, at, (&raw mut area) as isize);
        let p = self.palette.get();
        // O estado que vem no aviso diz que toda linha está escolhida quando a lista perde o foco.
        let state = send(self.list, LVM_GETITEMSTATE, at, LVIS_SELECTED as isize);
        let is_chosen = state as u32 & LVIS_SELECTED != 0;
        let back = if is_chosen {
            p.chosen
        } else if draw.uItemState & CDIS_HOT != 0 {
            p.hover
        } else {
            p.back
        };
        let (front, muted) = if is_chosen {
            (p.on_chosen, p.muted_on_chosen)
        } else {
            (p.text, p.muted)
        };
        let row = RECT {
            left: 0,
            right: client_area(self.list).right,
            ..area
        };
        paint::fill(dc, &row, back);
        if is_chosen {
            let bar = RECT {
                right: self.scale(3),
                ..row
            };
            paint::fill(dc, &bar, p.accent);
        }
        if self.view.borrow().row(at as u32).is_none() {
            self.need(at as i32, at as i32);
        }
        let view = self.view.borrow();
        let Some(item) = view.row(at as u32) else {
            return CDRF_SKIPDEFAULT as LRESULT;
        };
        let local = Local::current();
        let ink = |text| Ink {
            text,
            mark: p.mark,
            on_mark: p.on_mark,
        };
        let [in_folder, in_name] = self.query.borrow().marks(&item.folder, &item.name);
        self.with_font(dc, 0, || {
            let mut left = area.left;
            for column in 0..COLUMNS.len() {
                let wide = send(self.list, LVM_GETCOLUMNWIDTH, column, 0) as i32;
                let mut cell = RECT {
                    left: left + self.scale(PADDING),
                    right: left + wide - self.scale(PADDING),
                    ..area
                };
                left += wide;
                match column {
                    0 => {
                        cell.left = area.left + self.scale(MARGIN);
                        self.draw_icon(dc, &mut cell, item);
                        paint::text(
                            dc,
                            &cell,
                            &to_utf16(&item.name),
                            &in_units(&item.name, &in_name),
                            ink(front),
                        );
                    }
                    FOLDER => paint::text(
                        dc,
                        &cell,
                        &to_utf16(&item.folder),
                        &in_units(&item.folder, &in_folder),
                        ink(muted),
                    ),
                    2 => {
                        let units = to_utf16(size_of_row(local, item).as_bytes());
                        cell.left = cell.left.max(cell.right - paint::width(dc, &units));
                        paint::text(dc, &cell, &units, &[], ink(muted));
                    }
                    _ => {
                        let units = to_utf16(local.date(item.modified).as_bytes());
                        paint::text(dc, &cell, &units, &[], ink(muted));
                    }
                }
            }
        });
        CDRF_SKIPDEFAULT as LRESULT
    }

    /// Desenha o ícone e empurra o começo do texto para depois dele.
    fn draw_icon(&self, dc: HDC, cell: &mut RECT, row: &Row) {
        let images = self.images.get();
        let (mut wide, mut tall) = (0, 0);
        let icon = self.icon(row);
        // SAFETY: a lista de ícones é do sistema e vale enquanto o programa existir.
        unsafe {
            ImageList_GetIconSize(images, &mut wide, &mut tall);
            if cell.left + wide <= cell.right {
                let top = cell.top + (cell.bottom - cell.top - tall) / 2;
                ImageList_Draw(images, icon, dc, cell.left, top, ILD_TRANSPARENT);
            }
        }
        cell.left += wide + self.scale(PADDING);
    }

    /// A pasta fica com a largura que as outras colunas deixarem.
    fn fit_columns(&self) {
        // SAFETY: as chamadas só consultam a janela e o sistema.
        let bar = unsafe {
            if GetWindowLongW(self.list, GWL_STYLE) as u32 & WS_VSCROLL != 0 {
                0
            } else {
                GetSystemMetricsForDpi(SM_CXVSCROLL, self.dpi.get())
            }
        };
        let others: i32 = (0..COLUMNS.len())
            .filter(|i| *i != FOLDER)
            .map(|i| send(self.list, LVM_GETCOLUMNWIDTH, i, 0) as i32)
            .sum();
        let room = client_area(self.list).right - bar - others;
        let width = room.max(self.scale(160)) as isize;
        if send(self.list, LVM_GETCOLUMNWIDTH, FOLDER, 0) != width {
            send(self.list, LVM_SETCOLUMNWIDTH, FOLDER, width);
        }
    }

    /// Usa a letra que a pessoa escolheu no Windows, um pouco maior no campo de busca.
    fn set_fonts(&self) {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        // SAFETY: a estrutura tem o tamanho informado, e as fontes antigas só são apagadas depois de trocadas.
        unsafe {
            SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS,
                metrics.cbSize,
                (&raw mut metrics).cast(),
                0,
                self.dpi.get(),
            );
            let mut font = metrics.lfMessageFont;
            let small = CreateFontIndirectW(&font);
            font.lfHeight = font.lfHeight * 5 / 4;
            let big = CreateFontIndirectW(&font);
            let old = self.fonts.replace([small, big]);
            for (window, font) in [(self.list, small), (self.foot, small), (self.edit, big)] {
                send(window, WM_SETFONT, font as usize, 1);
            }
            for font in old.into_iter().filter(|f| !f.is_null()) {
                DeleteObject(font);
            }
        }
    }

    fn arrange(&self) {
        let (area, field) = (client_area(self.window), self.field());
        let (margin, foot) = (self.scale(MARGIN), self.scale(FOOT));
        let mut tall = 0;
        self.with_dc(self.edit, |dc| {
            self.with_font(dc, 1, || tall = paint::height(dc));
        });
        let top = self.scale(LIST_TOP);
        let list = (area.bottom - foot - 1 - top).max(0);
        // SAFETY: as janelas são nossas.
        unsafe {
            MoveWindow(
                self.edit,
                field.left + margin,
                field.top + (field.bottom - field.top - tall) / 2,
                (field.right - field.left - margin * 2).max(0),
                tall,
                1,
            );
            MoveWindow(self.list, 0, top, area.right, list, 1);
            let wide = area.right - margin * 2;
            MoveWindow(self.foot, margin, area.bottom - foot, wide, foot, 1);
            InvalidateRect(self.window, std::ptr::null(), 0);
        }
        self.fit_columns();
    }

    fn repaint_field(&self) {
        // SAFETY: a janela é nossa e o retângulo vive durante a chamada.
        unsafe { InvalidateRect(self.window, &self.field(), 0) };
    }

    /// Cores dos controles que o próprio Windows desenha: o texto da busca e o rodapé.
    fn color_control(&self, dc: HDC, control: HWND) -> LRESULT {
        let p = self.palette.get();
        let (front, back) = if control == self.edit {
            (p.text, p.field)
        } else {
            (p.muted, p.back)
        };
        // SAFETY: a folha é a do controle que está perguntando, e o pincel é do sistema.
        unsafe {
            SetTextColor(dc, front);
            SetBkColor(dc, back);
            SetDCBrushColor(dc, back);
            GetStockObject(DC_BRUSH) as LRESULT
        }
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            ARRIVED => self.arrived(),
            CALLED => {
                // SAFETY: a janela é nossa.
                unsafe {
                    if IsIconic(self.window) != 0 {
                        ShowWindow(self.window, SW_RESTORE);
                    }
                    SetForegroundWindow(self.window);
                }
                self.focus_search();
            }
            WM_SIZE => {
                let is_hidden = w as u32 == SIZE_MINIMIZED;
                self.client.pause(is_hidden);
                if !is_hidden {
                    self.arrange();
                }
            }
            WM_SETFOCUS => {
                // SAFETY: a janela é nossa.
                unsafe { SetFocus(self.edit) };
            }
            WM_COMMAND if l == self.edit as isize => match (w >> 16) as u32 {
                EN_CHANGE => self.search(),
                EN_SETFOCUS | EN_KILLFOCUS => self.repaint_field(),
                _ => return None,
            },
            WM_ERASEBKGND => return Some(1),
            WM_PAINT => self.paint(),
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                return Some(self.color_control(w as HDC, l as HWND));
            }
            WM_GETMINMAXINFO => {
                // SAFETY: nesta mensagem `l` aponta para a estrutura que o Windows vai ler.
                let info = unsafe { &mut *(l as *mut MINMAXINFO) };
                info.ptMinTrackSize = POINT {
                    x: self.scale(560),
                    y: self.scale(320),
                };
            }
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                if self.palette.get() != Palette::current() {
                    theme::follow_in_menus();
                    self.dress();
                }
                return None;
            }
            WM_DPICHANGED => {
                let old = self.dpi.replace((w & 0xFFFF) as u32) as i32;
                for i in 0..COLUMNS.len() {
                    let width = send(self.list, LVM_GETCOLUMNWIDTH, i, 0) as i32;
                    let width = width * self.dpi.get() as i32 / old.max(1);
                    send(self.list, LVM_SETCOLUMNWIDTH, i, width as isize);
                }
                self.fit_dpi();
                // SAFETY: nesta mensagem `l` aponta para o retângulo sugerido pelo Windows.
                unsafe {
                    let to = *(l as *const RECT);
                    SetWindowPos(
                        self.window,
                        std::ptr::null_mut(),
                        to.left,
                        to.top,
                        to.right - to.left,
                        to.bottom - to.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                self.arrange();
            }
            // SAFETY: nesta mensagem `l` aponta para um aviso válido durante a chamada.
            WM_NOTIFY => return unsafe { self.notice(l) },
            _ => return None,
        }
        Some(0)
    }

    /// # Safety
    /// `l` precisa ser o endereço que veio em um WM_NOTIFY.
    unsafe fn notice(&self, l: LPARAM) -> Option<LRESULT> {
        // SAFETY: todo aviso começa por um NMHDR, e o código dele diz qual é a estrutura inteira.
        unsafe {
            let header = &*(l as *const NMHDR);
            if header.hwndFrom != self.list {
                return None;
            }
            match header.code {
                NM_CUSTOMDRAW => return Some(self.draw_row(&*(l as *const NMCUSTOMDRAW))),
                LVN_GETDISPINFOW => self.fill(&mut (*(l as *mut NMLVDISPINFOW)).item),
                LVN_ODCACHEHINT => {
                    let hint = &*(l as *const NMLVCACHEHINT);
                    self.need(hint.iFrom, hint.iTo);
                }
                LVN_ITEMCHANGED => {
                    let change = &*(l as *const NMLISTVIEW);
                    if change.uNewState & LVIS_SELECTED != 0 && change.iItem >= 0 {
                        self.choose(change.iItem as u32);
                    } else if self.selected().is_none() {
                        self.chosen.replace(None);
                    }
                }
                LVN_COLUMNCLICK => self.reorder((*(l as *const NMLISTVIEW)).iSubItem as usize),
                NM_DBLCLK => {
                    if (*(l as *const NMITEMACTIVATE)).iItem >= 0 {
                        self.act(Action::Open);
                    }
                }
                NM_RCLICK => {
                    if (*(l as *const NMITEMACTIVATE)).iItem >= 0 {
                        self.menu(None);
                    }
                }

                _ => return None,
            }
        }
        Some(0)
    }

    /// Por que a lista está vazia.
    fn explanation(&self) -> &'static str {
        match self.view.borrow().status {
            Status::Starting => "",
            Status::Offline => text().offline,
            Status::Busy => text().busy,
            Status::Ready => text().nothing,
        }
    }

    fn search(&self) {
        // SAFETY: o buffer tem o tamanho informado, contando o zero do fim.
        let text = unsafe {
            let mut units = vec![0; GetWindowTextLengthW(self.edit) as usize + 1];
            let len = GetWindowTextW(self.edit, units.as_mut_ptr(), units.len() as i32);
            String::from_utf16_lossy(&units[..len as usize])
        };
        if self.asked.replace(text.clone()).is_empty() != text.is_empty() {
            // O campo só redesenha as letras que mudaram, e a dica precisa sumir ou voltar inteira.
            // SAFETY: a janela é nossa, e o retângulo nulo quer dizer ela toda.
            unsafe { InvalidateRect(self.edit, std::ptr::null(), 1) };
        }
        let (order, descending) = self.order.get();
        self.serial.set(self.client.search(Search {
            text,
            order,
            descending,
        }));
    }

    fn arrived(&self) {
        let view = self.client.view();
        let old = self.view.replace(view.clone());
        let is_new = old.serial != view.serial;
        if is_new && view.serial == self.serial.get() {
            self.query.replace(Query::parse(&self.asked.borrow()));
        }
        if is_new || old.total != view.total || old.status != view.status {
            let keep = if is_new {
                0
            } else {
                LVSICF_NOSCROLL | LVSICF_NOINVALIDATEALL
            };
            send(
                self.list,
                LVM_SETITEMCOUNT,
                view.total as usize,
                keep as isize,
            );
        }
        if is_new {
            self.select(None);
            self.picked.set(false);
            if view.total > 0 {
                send(self.list, LVM_ENSUREVISIBLE, 0, 0);
            }
        } else {
            let chosen = self.chosen.borrow().clone();
            if let Some((at, row)) = chosen {
                let now = view.find(at, &row);
                // Fora do pedaço que chegou não dá para saber onde o item foi parar, e só a rolagem para longe causa isso.
                if now != Some(at) && (now.is_some() || view.row(at).is_some()) {
                    self.select(now);
                }
            }
        }
        // SAFETY: a janela é nossa, e o retângulo nulo quer dizer ela toda.
        unsafe { InvalidateRect(self.list, std::ptr::null(), 0) };
        if is_new || old.total != view.total || old.status != view.status {
            let now = match view.status {
                Status::Ready if view.total == 1 => format!("1 {}", text().item),
                Status::Ready => {
                    let count = Local::current().count(view.total as u64);
                    format!("{count} {}", text().items)
                }
                _ => self.explanation().to_owned(),
            };
            // SAFETY: a janela é nossa e o texto termina em zero.
            unsafe { SetWindowTextW(self.foot, wide(&now).as_ptr()) };
        }
    }

    fn need(&self, from: i32, to: i32) {
        let (from, to) = (from.max(0) as u32, to.max(0) as u32 + 1);
        let view = self.client.rows(from..to, PATIENCE);
        // Um resultado de outra busca muda o tamanho da lista, e isso é assunto do aviso que já está a caminho.
        if view.serial == self.view.borrow().serial && view.total == self.view.borrow().total {
            self.view.replace(view);
        }
    }

    /// O texto de uma célula, para quem não olha o desenho: leitores de tela e a dica de nome cortado.
    fn fill(&self, item: &mut LVITEMW) {
        let at = item.iItem.max(0) as u32;
        if self.view.borrow().row(at).is_none() {
            self.need(item.iItem, item.iItem);
        }
        let view = self.view.borrow();
        let row = view.row(at);
        if item.mask & LVIF_TEXT != 0 && item.cchTextMax > 0 && !item.pszText.is_null() {
            // SAFETY: o controle informa o endereço e o tamanho do buffer dele.
            let out =
                unsafe { std::slice::from_raw_parts_mut(item.pszText, item.cchTextMax as usize) };
            let local = Local::current();
            let units = match (row, item.iSubItem) {
                (Some(row), 0) => to_utf16(&row.name),
                (Some(row), 1) => to_utf16(&row.folder),
                (Some(row), 2) => to_utf16(size_of_row(local, row).as_bytes()),
                (Some(row), 3) => to_utf16(local.date(row.modified).as_bytes()),
                _ => Vec::new(),
            };
            copy_units(&units, out);
        }
    }

    /// Ícone pelo tipo, sem abrir o arquivo: olhar um por um acordaria discos e baixaria coisas da nuvem.
    fn icon(&self, row: &Row) -> i32 {
        let dot = row.name.iter().rposition(|b| *b == b'.');
        let key = match (row.is_dir, dot) {
            (true, _) => b"\\".to_vec(),
            (false, Some(dot)) => row.name[dot..].to_ascii_lowercase(),
            (false, None) => Vec::new(),
        };
        if let Some(icon) = self.icons.borrow().get(&key) {
            return *icon;
        }
        let mut example = to_utf16(b"x");
        let attributes = if row.is_dir {
            FILE_ATTRIBUTE_DIRECTORY
        } else {
            example.extend(to_utf16(&key));
            FILE_ATTRIBUTE_NORMAL
        };
        example.push(0);
        let mut info = SHFILEINFOW::default();
        // SAFETY: o exemplo termina em zero e a estrutura tem o tamanho informado.
        unsafe {
            SHGetFileInfoW(
                example.as_ptr(),
                attributes,
                &mut info,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_SYSICONINDEX | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
            );
        }
        let mut icons = self.icons.borrow_mut();
        // Há arquivo cuja "extensão" é um número qualquer. Sem limite, rolar a lista inteira encheria a memória com elas.
        if icons.len() >= 2000 {
            icons.clear();
        }
        icons.insert(key, info.iIcon);
        info.iIcon
    }

    fn selected(&self) -> Option<u32> {
        let at = send(
            self.list,
            LVM_GETNEXTITEM,
            usize::MAX,
            LVNI_SELECTED as isize,
        );
        u32::try_from(at).ok()
    }

    fn choose(&self, at: u32) {
        if self.view.borrow().row(at).is_none() {
            self.need(at as i32, at as i32);
        }
        let row = self.view.borrow().row(at).cloned();
        self.picked.set(true);
        self.chosen.replace(row.map(|row| (at, row)));
    }

    fn select(&self, at: Option<u32>) {
        let mask = LVIS_SELECTED | LVIS_FOCUSED;
        let mut item = LVITEMW {
            stateMask: mask,
            ..Default::default()
        };
        // Posição -1 vale para todos os itens.
        send(
            self.list,
            LVM_SETITEMSTATE,
            usize::MAX,
            (&raw const item) as isize,
        );
        self.chosen.replace(None);
        if let Some(at) = at {
            item.state = mask;
            send(
                self.list,
                LVM_SETITEMSTATE,
                at as usize,
                (&raw const item) as isize,
            );
        }
    }

    /// Anda na lista sem tirar o cursor do campo de busca.
    fn walk(&self, key: VIRTUAL_KEY) {
        let total = self.view.borrow().total;
        if total == 0 {
            return;
        }
        let page = send(self.list, LVM_GETCOUNTPERPAGE, 0, 0).max(1) as u32;
        let to = next_place(self.selected(), key, page, total);
        self.select(Some(to));
        send(self.list, LVM_ENSUREVISIBLE, to as usize, 0);
    }

    fn reorder(&self, column: usize) {
        let Some((_, order)) = COLUMNS.get(column) else {
            return;
        };
        self.order.set(next_order(self.order.get(), *order));
        self.mark_order();
        self.search();
    }

    /// Desenha a seta no título da coluna que ordena a lista.
    fn mark_order(&self) {
        let header = send(self.list, LVM_GETHEADER, 0, 0) as HWND;
        let (current, descending) = self.order.get();
        for (i, (_, order)) in COLUMNS.iter().enumerate() {
            let mut item = HDITEMW {
                mask: HDI_FORMAT,
                ..Default::default()
            };
            send(header, HDM_GETITEMW, i, (&raw mut item) as isize);
            item.fmt &= !(HDF_SORTUP | HDF_SORTDOWN);
            if *order == current {
                item.fmt |= if descending { HDF_SORTDOWN } else { HDF_SORTUP };
            }
            send(header, HDM_SETITEMW, i, (&raw const item) as isize);
        }
    }

    fn focus_search(&self) {
        // SAFETY: a janela é nossa.
        unsafe { SetFocus(self.edit) };
        send(self.edit, EM_SETSEL, 0, -1);
    }

    fn act(&self, action: Action) {
        // Com uma busca a caminho, o que está na tela ainda é da anterior.
        if self.view.borrow().serial != self.serial.get() {
            return;
        }
        if !self.picked.get() && self.view.borrow().total > 0 {
            self.select(Some(0));
        }
        let chosen = self.chosen.borrow().clone();
        if let Some((_, row)) = chosen {
            self.perform(action, &row);
        }
    }

    fn perform(&self, action: Action, row: &Row) {
        if actions::run(action, row, self.window).is_err() {
            // SAFETY: a chamada só toca um som.
            unsafe { MessageBeep(MB_ICONWARNING) };
        }
    }

    /// Menu do item escolhido, no lugar do clique ou, pelo teclado, ao lado do item.
    fn menu(&self, place: Option<POINT>) {
        // A lista continua se atualizando com o menu aberto. O que vale é o item em que ele foi aberto.
        let chosen = self.chosen.borrow().clone();
        let Some((_, row)) = chosen else { return };
        // SAFETY: o menu é criado, usado e destruído aqui, e os textos vivem durante as chamadas.
        unsafe {
            let mut at = POINT::default();
            match place {
                Some(place) => at = place,
                None => _ = GetCursorPos(&mut at),
            }
            let menu = CreatePopupMenu();
            let names = [text().open, text().reveal, text().copy, text().copy_path];
            for (i, (name, (key, _))) in names.iter().zip(&MENU).enumerate() {
                if i == 2 {
                    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                }
                let line = wide(&format!("{name}\t{key}"));
                AppendMenuW(menu, MF_STRING, i + 1, line.as_ptr());
            }
            SetMenuDefaultItem(menu, 1, 0);
            let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
            let picked = TrackPopupMenuEx(menu, flags, at.x, at.y, self.window, std::ptr::null());
            DestroyMenu(menu);
            if let Some((_, action)) = (picked as usize).checked_sub(1).and_then(|i| MENU.get(i)) {
                self.perform(*action, &row);
            }
        }
    }

    fn menu_by_key(&self) {
        let Some(at) = self.selected() else { return };
        let mut area = RECT {
            left: LVIR_LABEL as i32,
            ..Default::default()
        };
        send(
            self.list,
            LVM_GETITEMRECT,
            at as usize,
            (&raw mut area) as isize,
        );
        let mut place = POINT {
            x: area.left,
            y: area.bottom,
        };
        // SAFETY: a janela é nossa e o ponto só é convertido.
        unsafe { windows_sys::Win32::Graphics::Gdi::ClientToScreen(self.list, &mut place) };
        self.menu(Some(place));
    }

    fn has_selected_text(&self) -> bool {
        let range = send(self.edit, EM_GETSEL, 0, 0) as u32;
        range & 0xFFFF != range >> 16
    }

    /// Atalhos que valem em qualquer lugar da janela. Devolve se a tecla já foi atendida.
    fn key(&self, message: &MSG) -> bool {
        let in_edit = message.hwnd == self.edit;
        if !in_edit && message.hwnd != self.list {
            return false;
        }
        if message.message == WM_CHAR && !in_edit && message.wParam > b' ' as usize {
            // Começar a digitar com a lista em foco continua a busca.
            // SAFETY: a janela é nossa.
            unsafe { SetFocus(self.edit) };
            send(self.edit, EM_SETSEL, i32::MAX as usize, i32::MAX as isize);
            send(self.edit, WM_CHAR, message.wParam, message.lParam);
            return true;
        }
        if message.message != WM_KEYDOWN {
            return false;
        }
        let (ctrl, shift) = (is_down(VK_CONTROL), is_down(VK_SHIFT));
        // AltGr chega como Ctrl+Alt e serve para digitar, não para atalho.
        if ctrl && is_down(VK_MENU) {
            return false;
        }
        match message.wParam as VIRTUAL_KEY {
            VK_RETURN if ctrl => self.act(Action::Reveal),
            VK_RETURN => self.act(Action::Open),
            VK_C if ctrl && shift => self.act(Action::CopyPath),
            VK_C if ctrl && !(in_edit && self.has_selected_text()) => self.act(Action::Copy),
            VK_F if ctrl => self.focus_search(),
            VK_DOWN | VK_UP | VK_NEXT | VK_PRIOR if in_edit && !ctrl && !shift => {
                self.walk(message.wParam as VIRTUAL_KEY);
            }
            VK_APPS => self.menu_by_key(),
            VK_TAB => {
                let to = if in_edit { self.list } else { self.edit };
                // SAFETY: a janela é nossa.
                unsafe { SetFocus(to) };
            }
            VK_ESCAPE => {
                // SAFETY: a janela é nossa e o texto é constante.
                unsafe {
                    if GetWindowTextLengthW(self.edit) > 0 {
                        SetWindowTextW(self.edit, w!(""));
                        SetFocus(self.edit);
                    } else {
                        DestroyWindow(self.window);
                    }
                }
            }
            _ => return false,
        }
        true
    }
}

fn client_area(window: HWND) -> RECT {
    let mut area = RECT::default();
    // SAFETY: a estrutura só é preenchida.
    unsafe { GetClientRect(window, &mut area) };
    area
}

/// O nosso ícone, desenhado para este tamanho. Quem pede apaga depois.
fn load_icon(side: i32) -> HICON {
    // SAFETY: o ícone vem dos recursos do próprio programa.
    unsafe {
        let program = GetModuleHandleW(std::ptr::null());
        LoadImageW(program, ICON, IMAGE_ICON, side, side, 0) as HICON
    }
}

/// O NTFS não dá tamanho às pastas, e mostrar zero pareceria que estão vazias.
fn size_of_row(local: &Local, row: &Row) -> String {
    if row.is_dir {
        String::new()
    } else {
        local.size(row.size)
    }
}

/// Passa os trechos de bytes do nome para as posições em UTF-16, que é como o texto é desenhado.
fn in_units(name: &[u8], marks: &[Range<usize>]) -> Vec<Range<usize>> {
    let place = |at: usize| to_utf16(&name[..at]).len();
    marks.iter().map(|m| place(m.start)..place(m.end)).collect()
}

/// Copia o que couber e termina em zero, sem deixar metade de um emoji no fim.
fn copy_units(units: &[u16], out: &mut [u16]) {
    let Some(room) = out.len().checked_sub(1) else {
        return;
    };
    let mut len = units.len().min(room);
    if len < units.len() && len > 0 && (0xD800..0xDC00).contains(&units[len - 1]) {
        len -= 1;
    }
    out[..len].copy_from_slice(&units[..len]);
    out[len] = 0;
}

/// Clicar de novo na mesma coluna inverte. Tamanho e data começam pelo maior e pelo mais novo, que é o que se procura.
fn next_order(now: (Order, bool), clicked: Order) -> (Order, bool) {
    if now.0 == clicked {
        (clicked, !now.1)
    } else {
        (clicked, matches!(clicked, Order::Size | Order::Modified))
    }
}

fn next_place(now: Option<u32>, key: VIRTUAL_KEY, page: u32, total: u32) -> u32 {
    let last = total.saturating_sub(1);
    let Some(now) = now else { return 0 };
    match key {
        VK_DOWN => now.saturating_add(1),
        VK_UP => now.saturating_sub(1),
        VK_NEXT => now.saturating_add(page),
        _ => now.saturating_sub(page),
    }
    .min(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clique_na_coluna_inverte_ou_troca() {
        let start = (Order::Name, false);
        assert_eq!(next_order(start, Order::Name), (Order::Name, true));
        assert_eq!(next_order(start, Order::Path), (Order::Path, false));
        assert_eq!(next_order(start, Order::Size), (Order::Size, true));
        let newest = next_order(start, Order::Modified);
        assert_eq!(newest, (Order::Modified, true));
        assert_eq!(
            next_order(newest, Order::Modified),
            (Order::Modified, false)
        );
    }

    #[test]
    fn setas_param_nas_pontas() {
        assert_eq!(next_place(None, VK_DOWN, 10, 100), 0);
        assert_eq!(next_place(Some(0), VK_UP, 10, 100), 0);
        assert_eq!(next_place(Some(0), VK_DOWN, 10, 100), 1);
        assert_eq!(next_place(Some(95), VK_NEXT, 10, 100), 99);
        assert_eq!(next_place(Some(5), VK_PRIOR, 10, 100), 0);
        assert_eq!(next_place(Some(50), VK_DOWN, 10, 3), 2);
    }

    #[test]
    fn grifo_em_utf16_conta_letras_e_emoji() {
        let name = "ação🎉x";
        let at = |part: &str| {
            let start = name.find(part).unwrap();
            start..start + part.len()
        };
        let marks = in_units(name.as_bytes(), &[at("çã"), at("🎉"), at("x")]);
        assert_eq!(marks, [1..3, 4..6, 6..7]);
    }

    #[test]
    fn pasta_nao_mostra_tamanho() {
        let mut row = Row {
            is_dir: true,
            size: 0,
            modified: 0,
            name: Vec::new(),
            folder: Vec::new(),
        };
        assert_eq!(size_of_row(Local::current(), &row), "");
        row.is_dir = false;
        assert_eq!(size_of_row(Local::current(), &row), "0 B");
    }

    #[test]
    fn texto_cortado_nao_parte_um_emoji() {
        let units = to_utf16("ab🎉".as_bytes());
        let mut out = [9; 4];
        copy_units(&units, &mut out);
        assert_eq!(out[..3], [b'a' as u16, b'b' as u16, 0]);
        let mut out = [9; 5];
        copy_units(&units, &mut out);
        assert_eq!(out[..4], units[..]);
        assert_eq!(out[4], 0);
        copy_units(&units, &mut []);
    }
}
