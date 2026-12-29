//! A tela do que mudou por último: o que foi criado, renomeado, movido ou apagado, do mais novo para o mais antigo.
//!
//! Quem conta é o serviço, que lê o fim do diário dos discos na hora. A leitura fica em outra thread, para o campo não travar enquanto a pessoa escreve, e a lista só existe na memória com a tela aberta.

use super::field::flatten;
use super::form::{Form, Letter, Screen, TOP, list_tall};
use super::{App, is_down, repaint, send};
use crate::actions::{self, Action};
use crate::format::Local;
use snout::changes::{Event, News};
use snout::client;
use snout::design::*;
use snout::fold::to_utf16;
use snout::paint;
use snout::pipe::wide;
use snout::protocol::{MAX_NEWS, PIPE, Row};
use snout::text::{Text, text};
use std::cell::{Cell, RefCell};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_SETLIMITTEXT, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Medidas em pixels de uma tela a 100%. Cada parte começa onde a de cima acaba.
const WIDTH: i32 = LATEST_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const FIND_TOP: i32 = TOP + LINE + SMALL;
const FIELD_TOP: i32 = FIND_TOP + TITLE + TIGHT;
const ALL_TOP: i32 = FIELD_TOP + BUTTON + TIGHT;
const LIST_TOP: i32 = ALL_TOP + ROW + SMALL;
const LIST_TALL: i32 = list_tall(12);
const CLOSE_TOP: i32 = LIST_TOP + LIST_TALL + LARGE;
const HEIGHT: i32 = CLOSE_TOP + BUTTON + EDGE;
const FOOT_WIDE: i32 = ROOM - BUTTON_WIDTH - LARGE;

/// Número de cada controle nos avisos do Windows.
const FIND: usize = 1;
const ALL: usize = 2;
const LIST: usize = 3;
const CLOSE: usize = 4;

/// Uma lista acabou de chegar da outra thread.
const ARRIVED: u32 = WM_APP + 1;
/// Quem escreve depressa não faz um pedido a cada letra.
const PAUSE: u32 = 150;
const LONGEST: usize = 120;

/// A lista pedida por último, com o número do pedido.
type Mail = Arc<Mutex<Option<(u32, io::Result<Vec<News>>)>>>;

struct Latest<'a> {
    app: &'a App,
    form: Form,
    note: HWND,
    find_title: HWND,
    find: HWND,
    all: HWND,
    list: HWND,
    foot: HWND,
    close: HWND,
    news: RefCell<Vec<News>>,
    mail: Mail,
    asked: Cell<u32>,
    /// O que dizer no lugar da lista vazia.
    empty: Cell<&'static str>,
}

impl App {
    /// Abre a tela e só volta quando ela fecha.
    pub fn latest(&self) {
        super::warn_if(Latest::show(self).is_err());
    }
}

/// As pastas em que o Windows e os programas mexem o tempo todo sem ninguém pedir. O que a pessoa fez se perderia no meio disso.
fn busy_folders(read: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let names = [
        "SystemRoot",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ];
    let local = read("LOCALAPPDATA");
    let above = local.as_deref().and_then(|local| Path::new(local).parent());
    let above = above.and_then(Path::to_str).map(str::to_owned);
    names.into_iter().filter_map(read).chain(above).collect()
}

fn join(folder: &[u8], name: &[u8]) -> String {
    let folder = String::from_utf8_lossy(folder);
    format!("{folder}\\{}", String::from_utf8_lossy(name))
}

/// Onde foi e, para quem mudou de nome ou de lugar, como era antes.
fn place(t: &Text, news: &News) -> String {
    let now = String::from_utf8_lossy(&news.folder);
    let fill = |line: &str, old: &str| {
        // Um pedaço de cada vez, porque um nome pode ter o `#`.
        let (before, after) = line.split_once('#').unwrap_or((line, ""));
        before.replace('*', old) + &now + &after.replace('*', old)
    };
    match &news.before {
        None => now.into_owned(),
        Some((name, _)) if news.event == Event::Renamed => {
            fill(t.latest_renamed, &String::from_utf8_lossy(name))
        }
        Some((name, folder)) if *name == news.name => {
            fill(t.latest_moved, &String::from_utf8_lossy(folder))
        }
        Some((name, folder)) => fill(t.latest_moved, &join(folder, name)),
    }
}

/// A linha como um leitor de tela a diz.
fn spoken(t: &Text, local: &Local, news: &News) -> String {
    let event = t.latest_events[news.event as usize];
    let name = String::from_utf8_lossy(&news.name);
    let (place, date) = (place(t, news), local.date(news.time));
    format!("{event}, {name}, {place}, {date}")
}

/// O que há embaixo da lista.
fn foot(t: &Text, local: &Local, many: usize) -> String {
    let line = match many {
        0 => return String::new(),
        1 => t.latest_one.to_owned(),
        many if many == MAX_NEWS as usize => t.latest_most.replace('*', &local.count(many as u64)),
        many => t.latest_many.replace('*', &local.count(many as u64)),
    };
    format!("{line} · {}", t.latest_keys)
}

/// O item de uma linha, para o que se faz com ele.
fn item(news: &News) -> Row {
    Row {
        is_dir: news.is_dir,
        name: news.name.clone(),
        folder: news.folder.clone(),
        ..Row::default()
    }
}

/// A pasta em que ele estava.
fn folder(news: &News) -> Row {
    let folder = &news.folder;
    let (above, name) = match folder.iter().rposition(|b| *b == b'\\') {
        Some(at) => (&folder[..at], &folder[at + 1..]),
        None => (&b""[..], &folder[..]),
    };
    Row {
        is_dir: true,
        name: name.to_vec(),
        folder: above.to_vec(),
        ..Row::default()
    }
}

impl<'a> Latest<'a> {
    fn show(app: &'a App) -> io::Result<()> {
        let t = text();
        let size = [WIDTH, HEIGHT];
        let form = Form::new::<Latest>(w!("snout_latest"), t.latest_title, app.window, size)?;
        // A ordem de criação é a do Tab, e o leitor de tela dá ao campo e à lista o nome do rótulo que vem antes deles.
        let latest = Latest {
            app,
            find_title: form.title(t.latest_find),
            find: form.child(w!("EDIT"), "", ES_AUTOHSCROLL as u32 | WS_TABSTOP, FIND),
            all: form.tick(t.latest_all, ALL),
            note: form.line(t.latest_note),
            list: form.list(LIST),
            foot: form.line(""),
            close: form.main_button(t.close, CLOSE),
            news: RefCell::default(),
            mail: Mail::default(),
            asked: Cell::new(0),
            empty: Cell::new(t.latest_reading),
            form,
        };
        send(latest.find, EM_SETLIMITTEXT, LONGEST, 0);
        Form::prepare(&latest);
        latest.show_list(Vec::new(), t.latest_reading);
        latest.ask();
        Form::run(&latest, latest.find);
        Ok(())
    }

    fn ask(&self) {
        let serial = self.asked.get() + 1;
        self.asked.set(serial);
        let words = String::from_utf16_lossy(&paint::label(self.find));
        let mut without = self.app.without.borrow().clone();
        if send(self.all, BM_GETCHECK, 0, 0) == 0 {
            without.extend(busy_folders(|name| std::env::var(name).ok()));
        }
        let (window, mail) = (self.form.window as isize, self.mail.clone());
        std::thread::spawn(move || {
            let news = client::news(PIPE, &words, &without);
            {
                let mut mail = mail.lock().unwrap();
                if mail.as_ref().is_some_and(|old| old.0 > serial) {
                    return;
                }
                *mail = Some((serial, news));
            }
            // SAFETY: a chamada só manda um aviso, que uma janela que já fechou não recebe.
            unsafe { PostMessageW(window as HWND, ARRIVED, 0, 0) };
        });
    }

    fn arrived(&self) {
        let mail = self.mail.lock().unwrap().take();
        let Some((_, news)) = mail.filter(|mail| mail.0 == self.asked.get()) else {
            return;
        };
        match news {
            Ok(news) => self.show_list(news, text().latest_none),
            Err(_) => self.show_list(Vec::new(), text().offline),
        }
    }

    fn show_list(&self, news: Vec<News>, empty: &'static str) {
        let (t, local) = (text(), Local::current());
        send(self.list, WM_SETREDRAW, 0, 0);
        send(self.list, LB_RESETCONTENT, 0, 0);
        for one in &news {
            let line = wide(&spoken(t, local, one));
            send(self.list, LB_ADDSTRING, 0, line.as_ptr() as isize);
        }
        send(self.list, LB_SETCURSEL, 0, 0);
        send(self.list, WM_SETREDRAW, 1, 0);
        // SAFETY: a lista é nossa. O teclado não pode ficar numa lista escondida.
        unsafe {
            if news.is_empty() && GetFocus() == self.list {
                SetFocus(self.find);
            }
            ShowWindow(self.list, if news.is_empty() { SW_HIDE } else { SW_SHOWNA });
        }
        self.form
            .tell(self.foot, &foot(t, local, news.len()), false);
        self.news.replace(news);
        self.empty.set(empty);
        repaint(self.form.window);
        repaint(self.list);
    }

    fn chosen(&self) -> Option<News> {
        let at = send(self.list, LB_GETCURSEL, 0, 0);
        let at = usize::try_from(at).ok()?;
        self.news.borrow().get(at).cloned()
    }

    /// Mostra o item na pasta dele ou, se ele não está mais lá, só a pasta.
    fn reveal(&self) {
        let Some(news) = self.chosen() else {
            return super::warn_if(true);
        };
        let item = item(&news);
        let is_there = std::str::from_utf8(&item.path())
            .is_ok_and(|path| std::fs::symlink_metadata(path).is_ok());
        let (action, row) = match is_there {
            true => (Action::Reveal, item),
            false => (Action::Open, folder(&news)),
        };
        self.act(action, row);
    }

    fn act(&self, action: Action, row: Row) {
        super::warn_if(actions::run(action, &[row], self.form.window).is_err());
    }

    fn field(&self) -> RECT {
        self.area(FIELD_TOP, BUTTON)
    }

    fn area(&self, top: i32, tall: i32) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(EDGE),
            top: s(top),
            right: s(EDGE + ROOM),
            bottom: s(top + tall),
        }
    }

    fn paint(&self) {
        let p = self.form.palette.get();
        let words = to_utf16(self.empty.get().as_bytes());
        let empty = self.news.borrow().is_empty().then_some(&words[..]);
        let mut job = PAINTSTRUCT::default();
        // SAFETY: a folha vale entre as duas chamadas.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, p.back);
            let frame = self.area(LIST_TOP, LIST_TALL);
            self.form.draw_list_frame(dc, &frame, empty);
            let has_focus = GetFocus() == self.find;
            self.form.brush().field(dc, &self.field(), has_focus, false);
            EndPaint(self.form.window, &job);
        }
    }

    /// O que houve, com quem, onde e quando.
    fn draw_news(&self, item: &DRAWITEMSTRUCT) {
        let all = self.news.borrow();
        let Some(news) = all.get(item.itemID as usize) else {
            return;
        };
        let (t, p, s) = (text(), self.form.palette.get(), |n| self.form.scale(n));
        let (area, is_chosen) = self.form.draw_row(item);
        let (front, muted) = if is_chosen {
            (p.on_chosen, p.muted_on_chosen)
        } else {
            (p.text, p.muted)
        };
        let write = |left: i32, right: i32, units: &[u16], color| {
            let area = RECT {
                left,
                right,
                ..area
            };
            self.form
                .write(item.hDC, &area, units, Letter::Normal, color);
        };
        let gap = s(MARGIN);
        let name_left = area.left + s(EVENT_WIDE);
        let when_left = area.right - s(WHEN_WIDE);
        let place_left = name_left + (when_left - name_left) * 2 / 5;
        let event = to_utf16(t.latest_events[news.event as usize].as_bytes());
        write(area.left, name_left - gap, &event, muted);
        write(name_left, place_left - gap, &to_utf16(&news.name), front);
        let place = to_utf16(place(t, news).as_bytes());
        write(place_left, when_left - gap, &place, muted);
        let when = to_utf16(Local::current().date(news.time).as_bytes());
        write(when_left, area.right, &when, muted);
    }
}

impl Screen for Latest<'_> {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let s = |n| self.form.scale(n);
        let place = |window, left, top, wide, tall| {
            // SAFETY: o controle é nosso.
            unsafe { MoveWindow(window, left, top, wide, tall, 0) };
        };
        let line = |window, top, wide, tall| place(window, s(EDGE), s(top), s(wide), s(tall));
        line(self.note, TOP, ROOM, LINE);
        line(self.find_title, FIND_TOP, ROOM, TITLE);
        // Um pouco para fora, porque o contorno do foco passa em volta da caixa, e é a caixa que se alinha com o resto.
        place(self.all, s(EDGE - TIGHT), s(ALL_TOP), s(ROOM), s(ROW));
        line(self.foot, CLOSE_TOP, FOOT_WIDE, BUTTON);
        self.form
            .place_list(self.list, &self.area(LIST_TOP, LIST_TALL));
        let side = s(WIDTH - EDGE - BUTTON_WIDTH);
        place(self.close, side, s(CLOSE_TOP), s(BUTTON_WIDTH), s(BUTTON));
        let (field, tall) = (self.field(), self.form.letter_height());
        let top = field.top + (field.bottom - field.top - tall) / 2;
        let wide = field.right - field.left - s(MARGIN) * 2;
        place(self.find, field.left + s(MARGIN), top, wide, tall);
        // Senão o que se escreve não fica alinhado com a lista.
        flatten(self.find);
    }

    fn key(&self, message: &MSG) -> bool {
        if message.message != WM_KEYDOWN {
            return false;
        }
        let in_list = message.hwnd == self.list;
        match message.wParam as VIRTUAL_KEY {
            VK_F5 => self.ask(),
            // SAFETY: a lista é nossa.
            VK_RETURN | VK_DOWN if message.hwnd == self.find => unsafe {
                if !self.news.borrow().is_empty() {
                    SetFocus(self.list);
                }
            },
            VK_RETURN if in_list => self.reveal(),
            VK_C if in_list && is_down(VK_CONTROL) => match self.chosen() {
                Some(news) => self.act(Action::CopyPath, item(&news)),
                None => super::warn_if(true),
            },
            _ => return false,
        }
        true
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND => match (w & 0xFFFF, (w >> 16) as u32) {
                // SAFETY: a janela é nossa. Marcar de novo o mesmo despertador só o atrasa.
                (FIND, EN_CHANGE) => unsafe {
                    SetTimer(self.form.window, FIND, PAUSE, None);
                },
                (FIND, EN_SETFOCUS | EN_KILLFOCUS) => {
                    // SAFETY: a janela é nossa e o retângulo vive durante a chamada.
                    unsafe { InvalidateRect(self.form.window, &self.field(), 0) };
                }
                (ALL, BN_CLICKED) => self.ask(),
                (LIST, LBN_DBLCLK) => self.reveal(),
                (CLOSE, BN_CLICKED) => self.form.close(),
                _ => return None,
            },
            WM_TIMER => {
                // SAFETY: a janela é nossa.
                unsafe { KillTimer(self.form.window, FIND) };
                self.ask();
            }
            ARRIVED => self.arrived(),
            WM_PAINT => self.paint(),
            WM_DRAWITEM => {
                // SAFETY: nesta mensagem `l` aponta para a descrição do que desenhar, que aqui é sempre uma linha da lista.
                self.draw_news(unsafe { &*(l as *const DRAWITEMSTRUCT) });
                return Some(1);
            }
            WM_NOTIFY => {
                // SAFETY: todo aviso começa por um NMHDR, e o código dele diz qual é a estrutura inteira.
                unsafe {
                    let header = &*(l as *const NMHDR);
                    if header.code != NM_CUSTOMDRAW || header.hwndFrom != self.all {
                        return None;
                    }
                    return Some(self.form.draw_tick(&*(l as *const NMCUSTOMDRAW)));
                }
            }
            _ => return None,
        }
        Some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::form::Ruler;
    use super::*;
    use snout::text::BOTH;

    fn news(event: Event, before: Option<(&str, &str)>) -> News {
        News {
            event,
            is_dir: false,
            time: 1_700_000_000,
            name: "nota #1.txt".into(),
            folder: r"C:\Casa".into(),
            before: before.map(|(name, folder)| (name.into(), folder.into())),
        }
    }

    #[test]
    fn textos_cabem_na_tela() {
        let ruler = Ruler::new();
        let local = Local::current();
        for t in BOTH {
            ruler.fits(t.latest_find, Letter::Strong, ROOM);
            ruler.fits(t.latest_note, Letter::Normal, ROOM);
            ruler.fits(t.latest_all, Letter::Normal, ROOM - BOX - LARGE);
            ruler.fits(t.close, Letter::Normal, BUTTON_WIDTH - LARGE);
            for event in t.latest_events {
                ruler.fits(event, Letter::Normal, EVENT_WIDE - MARGIN);
            }
            for many in [1, 2, MAX_NEWS as usize] {
                ruler.fits(&foot(t, local, many), Letter::Normal, FOOT_WIDE);
            }
            for line in [t.latest_none, t.latest_reading, t.offline] {
                ruler.fits(line, Letter::Normal, ROOM - MARGIN * 2);
            }
        }
        // A data mais larga que o formato do Windows costuma dar.
        ruler.fits("28/12/2028 22:58", Letter::Normal, WHEN_WIDE);
    }

    #[test]
    fn linha_diz_como_era_antes() {
        let [t, english] = BOTH;
        assert_eq!(place(t, &news(Event::Created, None)), r"C:\Casa");
        let renamed = news(Event::Renamed, Some(("velha *#.txt", r"C:\Casa")));
        assert_eq!(place(t, &renamed), r"era velha *#.txt, em C:\Casa");
        assert_eq!(place(english, &renamed), r"was velha *#.txt, in C:\Casa");
        let moved = news(Event::Moved, Some(("nota #1.txt", "D:")));
        assert_eq!(place(t, &moved), r"C:\Casa, veio de D:");
        let both = news(Event::Moved, Some(("velha.txt", r"D:\Avulsos")));
        assert_eq!(
            place(english, &both),
            r"C:\Casa, came from D:\Avulsos\velha.txt"
        );
        let local = Local::current();
        let line = spoken(t, local, &moved);
        assert!(
            line.starts_with(r"Movido, nota #1.txt, C:\Casa, veio de D:, "),
            "{line}"
        );
    }

    #[test]
    fn rodape_avisa_quando_ha_mais_do_que_cabe() {
        let local = Local::current();
        for t in BOTH {
            assert_eq!(foot(t, local, 0), "");
            let lines = [1, 2, MAX_NEWS as usize - 1, MAX_NEWS as usize].map(|n| foot(t, local, n));
            assert!(
                lines
                    .iter()
                    .all(|line| line.ends_with(t.latest_keys) && !line.contains('*'))
            );
            assert!(lines[0].starts_with(t.latest_one));
            let [first, _] = [t.latest_most, t.latest_many].map(|line| line.split('*').next());
            assert!(lines[3].starts_with(first.unwrap()));
        }
    }

    #[test]
    fn item_que_se_foi_abre_a_pasta_em_que_estava() {
        let mut one = news(Event::Deleted, None);
        assert_eq!(item(&one).path(), br"C:\Casa\nota #1.txt");
        assert_eq!(folder(&one).path(), br"C:\Casa");
        one.folder = r"C:\Casa\Contas".into();
        assert_eq!(folder(&one).path(), br"C:\Casa\Contas");
        one.folder = "D:".into();
        assert_eq!(folder(&one).path(), br"D:\");
    }

    #[test]
    fn pastas_dos_programas_saem_do_windows() {
        let read = |name: &str| match name {
            "SystemRoot" => Some(r"C:\Windows".to_owned()),
            "ProgramData" => Some(r"D:\Dados".to_owned()),
            "LOCALAPPDATA" => Some(r"C:\Users\ana\AppData\Local".to_owned()),
            _ => None,
        };
        let wanted = [r"C:\Windows", r"D:\Dados", r"C:\Users\ana\AppData"];
        assert_eq!(busy_folders(read), wanted);
        assert!(busy_folders(|_| None).is_empty());
        let all = busy_folders(|name| std::env::var(name).ok());
        assert!(all.len() <= snout::protocol::MAX_NEWS_WITHOUT - snout::protocol::MAX_WITHOUT);
    }
}
