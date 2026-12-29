//! A tira das abas, em cima do campo de busca. Ela só existe enquanto há mais de uma aba.
//!
//! É o controle de abas do Windows, para um leitor de tela dizer quantas são e qual está na frente. O desenho é todo nosso, feito no lugar do dele e não por cima, e o mouse também, porque o dele não sabe fechar uma aba.

use super::{App, client_area, menu, repaint, send, unpacked};
use snout::design::*;
use snout::fold::to_utf16;
use snout::paint::{self, Ink};
use snout::pipe::wide;
use snout::text::{plain, text};
use std::cell::{Cell, RefCell};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Número da tira e do botão que abre uma aba, depois dos filtros.
const STRIP: usize = 120;
const PLUS: usize = 121;
const TABS: u32 = TCS_FIXEDWIDTH | TCS_SINGLELINE | TCS_FOCUSNEVER | TCS_TOOLTIPS;
/// O controle deixa esta folga antes da primeira aba, em qualquer escala.
const LEAD: i32 = 2;

/// O que há embaixo do mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Tab(usize),
    Close(usize),
}

impl Part {
    fn at(self) -> usize {
        match self {
            Self::Tab(at) | Self::Close(at) => at,
        }
    }
}

#[derive(Default)]
pub struct Strip {
    window: Cell<HWND>,
    plus: Cell<HWND>,
    /// A largura de cada aba.
    wide: Cell<i32>,
    hot: Cell<Option<Part>>,
    /// Onde o botão do mouse desceu.
    held: Cell<Option<Part>>,
    /// O texto da dica, que precisa durar mais que o aviso que pede por ele.
    tip: RefCell<Vec<u16>>,
}

/// A largura de cada aba para todas caberem.
fn share(room: i32, count: usize, most: i32) -> i32 {
    (room / count.max(1) as i32).min(most).max(1)
}

/// Diz ao controle o tamanho das abas, que é por onde ele sabe em qual delas o mouse e o leitor de tela estão.
fn fit(window: HWND, wide: i32, tall: i32) {
    send(window, TCM_SETMINTABWIDTH, 0, 1);
    let size = (tall as isize) << 16 | wide as isize;
    send(window, TCM_SETITEMSIZE, 0, size);
}

/// O botão de fechar, na ponta direita da aba.
fn close_area(tab: &RECT, tight: i32) -> RECT {
    let side = tab.bottom - tab.top - tight * 2;
    RECT {
        left: tab.right - tight - side,
        top: tab.top + tight,
        right: tab.right - tight,
        bottom: tab.bottom - tight,
    }
}

/// Se numa aba desta largura o botão de fechar ainda deixa lugar para o nome.
fn has_close(tab: &RECT) -> bool {
    tab.right - tab.left >= (tab.bottom - tab.top) * 2
}

/// O nome de uma aba: a busca ou, sem ela, o filtro.
fn name(search: &str, kind: Option<snout::kind::Kind>) -> String {
    match search.trim() {
        "" => plain(text().filters[menu::filter_place(kind)]),
        search => search.to_owned(),
    }
}

impl App {
    pub fn is_strip(&self, window: HWND) -> bool {
        !window.is_null() && window == self.tabs.strip.window.get()
    }

    /// O lugar que a tira ocupa acima do campo, já na escala do monitor.
    pub fn strip_height(&self) -> i32 {
        if self.tabs.count() > 1 {
            self.scale(ROW + TIGHT)
        } else {
            0
        }
    }

    pub fn strip_stop(&self) -> Option<HWND> {
        Some(self.tabs.strip.window.get()).filter(|window| !window.is_null())
    }

    /// Cria ou desfaz a tira conforme o número de abas, e acerta o nome de cada uma.
    pub fn show_strip(&self) {
        let strip = &self.tabs.strip;
        let count = self.tabs.count();
        let old = strip.window.get();
        if count == 1 {
            if !old.is_null() {
                strip.window.set(std::ptr::null_mut());
                let plus = strip.plus.replace(std::ptr::null_mut());
                // SAFETY: as duas janelas são nossas.
                unsafe {
                    DestroyWindow(old);
                    DestroyWindow(plus);
                }
                self.arrange();
            }
            return;
        }
        if old.is_null() && !self.make_strip() {
            return super::warn_if(true);
        }
        let window = strip.window.get();
        let shown = send(window, TCM_GETITEMCOUNT, 0, 0);
        for at in 0..count {
            let mut name = wide(&self.tab_name(at));
            let item = TCITEMW {
                mask: TCIF_TEXT,
                pszText: name.as_mut_ptr(),
                ..Default::default()
            };
            let how = if (at as isize) < shown {
                TCM_SETITEMW
            } else {
                TCM_INSERTITEMW
            };
            send(window, how, at, (&raw const item) as isize);
        }
        for at in (count as isize..shown).rev() {
            send(window, TCM_DELETEITEM, at as usize, 0);
        }
        send(window, TCM_SETCURSEL, self.tabs.current(), 0);
        // Fechar uma aba traz outra para baixo do mouse sem ele se mexer.
        strip.hot.set(None);
        strip.held.set(None);
        if old.is_null() {
            self.arrange();
        } else {
            self.place_strip();
        }
        repaint(window);
    }

    /// Acerta o nome da aba da frente, que é o que está escrito no campo.
    pub fn name_tab(&self) {
        if !self.tabs.strip.window.get().is_null() && !self.tabs.is_moving() {
            self.show_strip();
        }
    }

    fn tab_name(&self, at: usize) -> String {
        self.tabs.read(at, |tab| match tab {
            Some(tab) => name(&tab.text, tab.kind),
            None => name(&self.asked.borrow(), self.kind.get()),
        })
    }

    fn make_strip(&self) -> bool {
        // SAFETY: os textos terminam em zero e vivem durante as chamadas. O `App` só sai da memória depois das janelas.
        unsafe {
            let controls = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_TAB_CLASSES,
            };
            InitCommonControlsEx(&controls);
            let child = |class, title: &str, style: u32, id: usize| {
                CreateWindowExW(
                    0,
                    class,
                    wide(title).as_ptr(),
                    WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | style,
                    0,
                    0,
                    0,
                    0,
                    self.window,
                    id as _,
                    GetModuleHandleW(std::ptr::null()),
                    std::ptr::null(),
                )
            };
            let window = child(WC_TABCONTROLW, text().tabs_title, TABS, STRIP);
            let title = plain(text().tabs[super::tabs::Tabbing::New as usize]);
            let plus = child(w!("BUTTON"), &title, BS_PUSHBUTTON as u32, PLUS);
            if window.is_null() || plus.is_null() {
                DestroyWindow(window);
                DestroyWindow(plus);
                return false;
            }
            let app = std::ptr::from_ref(self) as usize;
            SetWindowSubclass(window, Some(procedure), 1, app);
            self.tabs.strip.window.set(window);
            self.tabs.strip.plus.set(plus);
            self.dress_strip();
        }
        true
    }

    /// A dica é a única parte da tira que o Windows desenha.
    pub fn dress_strip(&self) {
        if let Some(window) = self.strip_stop() {
            let tips = send(window, TCM_GETTOOLTIPS, 0, 0) as HWND;
            self.palette.get().control(tips);
        }
    }

    /// Põe a tira no lugar, com todas as abas à vista.
    pub fn place_strip(&self) {
        let strip = &self.tabs.strip;
        let window = strip.window.get();
        if window.is_null() {
            return;
        }
        let s = |n| self.scale(n);
        let room = client_area(self.window).right - s(MARGIN) * 2 - s(ROW + TIGHT);
        let count = self.tabs.count();
        let (wide, tall) = (share(room, count, s(TAB_WIDE)), s(ROW));
        strip.wide.set(wide);
        fit(window, wide, tall);
        let all = wide * count as i32;
        let (left, top) = (s(MARGIN), s(TIGHT));
        // SAFETY: as janelas são nossas. A sobra é a folga do próprio controle, sem a qual ele põe setas para rolar.
        unsafe {
            let (wide, tall) = (all + LEAD * 2, tall + LEAD);
            MoveWindow(window, left - LEAD, top - LEAD, wide, tall, 1);
            MoveWindow(strip.plus.get(), left + all, top, s(ROW), s(ROW), 1);
        }
    }

    fn tab_area(&self, at: usize) -> RECT {
        let wide = self.tabs.strip.wide.get();
        let left = LEAD + wide * at as i32;
        RECT {
            left,
            top: LEAD,
            right: left + wide - self.scale(TIGHT),
            bottom: LEAD + self.scale(ROW),
        }
    }

    fn strip_part(&self, l: LPARAM) -> Option<Part> {
        let POINT { x, y } = unpacked(l);
        let is_in = |area: &RECT| {
            (area.left..area.right).contains(&x) && (area.top..area.bottom).contains(&y)
        };
        let at = (0..self.tabs.count()).find(|at| is_in(&self.tab_area(*at)))?;
        let area = self.tab_area(at);
        let is_close = has_close(&area) && is_in(&close_area(&area, self.scale(TIGHT)));
        Some(if is_close {
            Part::Close(at)
        } else {
            Part::Tab(at)
        })
    }

    fn draw_strip(&self, dc: HDC, area: &RECT) {
        let p = self.palette.get();
        paint::fill(dc, area, p.back);
        let strip = &self.tabs.strip;
        let window = strip.window.get();
        // SAFETY: a chamada só consulta.
        let has_focus = unsafe { GetFocus() } == window && paint::shows_focus(window);
        for at in 0..self.tabs.count() {
            let (is_on, hot) = (at == self.tabs.current(), strip.hot.get());
            let is_hot = hot.is_some_and(|part| part.at() == at);
            let (back, front) = if is_on {
                (p.chosen, p.on_chosen)
            } else if is_hot {
                (p.hover, p.text)
            } else {
                (p.back, p.muted)
            };
            let area = self.tab_area(at);
            self.brush()
                .body(dc, &area, back, is_on && has_focus, is_hot);
            let mut place = RECT {
                left: area.left + self.scale(SMALL),
                right: area.right - self.scale(SMALL),
                ..area
            };
            if (is_on || is_hot) && has_close(&area) {
                let close = close_area(&area, self.scale(TIGHT));
                place.right = close.left - self.scale(TIGHT);
                let is_lit = hot == Some(Part::Close(at));
                if is_lit {
                    let round = paint::Round {
                        back: if is_on { p.back } else { p.chosen },
                        line: p.line,
                        edge: self.scale(HAIR).max(1),
                        around: back,
                        radius: self.scale(ROUND_SMALL),
                        under: None,
                    };
                    round.draw(dc, &close);
                }
                let color = match (is_lit, is_on) {
                    (true, true) => p.text,
                    (true, false) => p.on_chosen,
                    (false, true) => p.muted_on_chosen,
                    (false, false) => p.muted,
                };
                self.with_font(dc, 3, || {
                    paint::symbol(dc, &close, sign::CLOSE, color);
                });
            }
            let units = to_utf16(self.tab_name(at).as_bytes());
            let ink = Ink {
                text: front,
                ..Ink::default()
            };
            self.with_font(dc, 0, || paint::text(dc, &place, &units, &[], ink));
        }
    }

    /// O botão que abre uma aba, com o desenho dos filtros.
    fn draw_plus(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        if !paint::is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let p = self.palette.get();
        let is_hot = paint::is_hot(draw);
        let (back, front) = if is_hot {
            (p.hover, p.text)
        } else {
            (p.back, p.muted)
        };
        paint::fill(draw.hdc, &draw.rc, p.back);
        self.brush().body(draw.hdc, &draw.rc, back, false, is_hot);
        self.with_font(draw.hdc, 3, || {
            paint::symbol(draw.hdc, &draw.rc, sign::NEW_TAB, front);
        });
        CDRF_SKIPDEFAULT as LRESULT
    }

    /// Um aviso da tira, do botão ou da dica. `None` se for de outro.
    ///
    /// # Safety
    /// `l` precisa ser o endereço que veio em um WM_NOTIFY.
    pub unsafe fn strip_notice(&self, l: LPARAM) -> Option<LRESULT> {
        let strip = &self.tabs.strip;
        let window = self.strip_stop()?;
        // SAFETY: todo aviso começa por um NMHDR, e o código dele diz qual é a estrutura inteira.
        unsafe {
            let header = &*(l as *const NMHDR);
            if header.hwndFrom == strip.plus.get() && header.code == NM_CUSTOMDRAW {
                return Some(self.draw_plus(&*(l as *const NMCUSTOMDRAW)));
            }
            if header.hwndFrom == window && header.code == TCN_SELCHANGE {
                // Só um leitor de tela troca por aqui.
                let to = send(window, TCM_GETCURSEL, 0, 0);
                self.go_to_tab(usize::try_from(to).ok()?);
                return Some(0);
            }
            let tips = send(window, TCM_GETTOOLTIPS, 0, 0) as HWND;
            if header.hwndFrom == tips && header.code == TTN_GETDISPINFOW {
                strip.tip.replace(self.strip_tip(header.idFrom));
                (*(l as *mut NMTTDISPINFOW)).lpszText = strip.tip.borrow_mut().as_mut_ptr();
                return Some(0);
            }
        }
        None
    }

    /// O nome inteiro da aba, se ele foi cortado. Vazio quer dizer nenhuma dica.
    fn strip_tip(&self, at: usize) -> Vec<u16> {
        if at >= self.tabs.count() {
            return vec![0];
        }
        let name = self.tab_name(at);
        let area = self.tab_area(at);
        let mut room = area.right - area.left - self.scale(SMALL) * 2;
        if has_close(&area) {
            room -= close_area(&area, self.scale(TIGHT)).bottom - area.top;
        }
        let mut wide_name = 0;
        self.with_dc(self.window, |dc| {
            self.with_font(dc, 0, || {
                wide_name = paint::width(dc, &to_utf16(name.as_bytes()));
            });
        });
        if wide_name > room {
            wide(&name)
        } else {
            vec![0]
        }
    }

    pub fn is_plus(&self, button: HWND) -> bool {
        !button.is_null() && button == self.tabs.strip.plus.get()
    }

    fn feel_strip(&self, part: Option<Part>) {
        let window = self.tabs.strip.window.get();
        if self.tabs.strip.hot.replace(part) == part {
            return;
        }
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: window,
            dwHoverTime: 0,
        };
        // SAFETY: a janela é nossa e a estrutura tem o tamanho informado.
        unsafe { TrackMouseEvent(&mut track) };
        repaint(window);
    }

    /// Uma mensagem da tira. `None` deixa com o Windows.
    fn strip_message(&self, message: u32, l: LPARAM) -> Option<LRESULT> {
        let strip = &self.tabs.strip;
        match message {
            WM_ERASEBKGND => return Some(1),
            WM_PAINT => {
                paint::buffered(strip.window.get(), |dc, area| self.draw_strip(dc, area));
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let part = self.strip_part(l);
                strip.held.set(part);
                if let Some(Part::Tab(at)) = part {
                    self.go_to_tab(at);
                }
            }
            WM_MBUTTONDOWN => strip.held.set(self.strip_part(l)),
            WM_LBUTTONUP => {
                let held = strip.held.take();
                if let Some(Part::Close(at)) = self.strip_part(l)
                    && held == Some(Part::Close(at))
                {
                    self.close_tab(at);
                }
            }
            WM_MBUTTONUP => {
                let held = strip.held.take().map(Part::at);
                if let Some(at) = self.strip_part(l).map(Part::at)
                    && held == Some(at)
                {
                    self.close_tab(at);
                }
            }
            WM_RBUTTONUP => {
                // Os comandos do menu falam da aba da frente, então a do clique vem para ela.
                if let Some(part) = self.strip_part(l) {
                    self.go_to_tab(part.at());
                }
                self.tabs_menu();
            }
            WM_MOUSEMOVE => {
                self.feel_strip(self.strip_part(l));
                // É por ele que o controle sabe a hora da dica.
                return None;
            }
            WM_MOUSELEAVE => self.feel_strip(None),
            WM_SETFOCUS | WM_KILLFOCUS => {
                repaint(strip.window.get());
                return None;
            }
            _ => return None,
        }
        Some(0)
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    app: usize,
) -> LRESULT {
    // SAFETY: `app` é o endereço de um `App`, que só sai da memória depois de todas as janelas dele.
    unsafe {
        let app = &*(app as *const App);
        // Enquanto a tira nasce ou some, ela ainda não é, ou já não é, a que está guardada.
        let ours = app
            .is_strip(window)
            .then(|| app.strip_message(message, l))
            .flatten();
        ours.unwrap_or_else(|| DefSubclassProc(window, message, w, l))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::kind::Kind;

    const TAB: RECT = RECT {
        left: 100,
        top: 2,
        right: 296,
        bottom: 30,
    };

    #[test]
    fn abas_encolhem_para_caber() {
        assert_eq!(share(1000, 2, 200), 200);
        assert_eq!(share(1000, 5, 200), 200);
        assert_eq!(share(1000, 8, 200), 125);
        assert_eq!(share(0, 3, 200), 1);
        for count in 1..=20 {
            assert!(share(500, count, 200) * count as i32 <= 500);
        }
    }

    /// O desenho é nosso e o lugar das abas é do controle. Se os dois não combinarem, a dica e o leitor de tela falam de uma aba e o olho vê outra.
    #[test]
    fn controle_poe_as_abas_onde_sao_desenhadas() {
        // SAFETY: a janela nunca aparece e é destruída aqui. Os textos vivem durante as chamadas.
        unsafe {
            let controls = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_TAB_CLASSES,
            };
            InitCommonControlsEx(&controls);
            let none = std::ptr::null_mut();
            for (count, wide_one, tall) in [(2, 200, 28), (20, 41, 28), (20, 17, 42), (3, 300, 56)]
            {
                let all = (wide_one * count + LEAD * 2, tall + LEAD);
                let window = CreateWindowExW(
                    0,
                    WC_TABCONTROLW,
                    std::ptr::null(),
                    WS_POPUP | TABS,
                    0,
                    0,
                    all.0,
                    all.1,
                    none,
                    none,
                    none,
                    std::ptr::null(),
                );
                let mut name = wide("um nome comprido o bastante para ser cortado");
                let item = TCITEMW {
                    mask: TCIF_TEXT,
                    pszText: name.as_mut_ptr(),
                    ..Default::default()
                };
                for at in 0..count {
                    let at = at as usize;
                    send(window, TCM_INSERTITEMW, at, (&raw const item) as isize);
                }
                fit(window, wide_one, tall);
                for at in 0..count {
                    let mut area = RECT::default();
                    let place = (&raw mut area) as isize;
                    send(window, TCM_GETITEMRECT, at as usize, place);
                    let left = LEAD + wide_one * at;
                    assert_eq!((area.left, area.right), (left, left + wide_one));
                    assert_eq!((area.top, area.bottom), (LEAD, LEAD + tall));
                }
                // As setas de rolar, que o controle cria quando sobra aba fora do lugar, precisam continuar escondidas.
                let arrows = GetWindow(window, GW_CHILD);
                let is_shown = GetWindowLongW(arrows, GWL_STYLE) as u32 & WS_VISIBLE != 0;
                assert!(!is_shown, "{count} de {wide_one}");
                DestroyWindow(window);
            }
        }
    }

    #[test]
    fn botao_de_fechar_fica_dentro_da_aba() {
        let close = close_area(&TAB, 4);
        assert_eq!(
            (close.left, close.top, close.right, close.bottom),
            (272, 6, 292, 26)
        );
        assert!(has_close(&TAB));
        assert!(!has_close(&RECT { right: 155, ..TAB }));
    }

    #[test]
    fn aba_tem_o_nome_da_busca_ou_do_filtro() {
        assert_eq!(name(" foto praia ", Some(Kind::Picture)), "foto praia");
        assert_eq!(name("", None), plain(text().filters[0]));
        let picture = plain(text().filters[menu::filter_place(Some(Kind::Picture))]);
        assert_eq!(name("  ", Some(Kind::Picture)), picture);
    }
}
