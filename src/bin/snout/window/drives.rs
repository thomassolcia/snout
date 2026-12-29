//! A tela dos discos: quais estão na busca, tirar um inteiro, pôr de volta e ler todos de novo.
//!
//! O índice é de todos os usuários do computador, então quem muda é o serviço, e ele só atende um administrador. Esta janela não é um: ela pede ao Windows para abrir o `snout-service` com esse direito, e é aí que aparece a confirmação.

use super::errand::{ARRIVED, Errands};
use super::form::{Form, Letter, Screen, TOP, list_tall};
use super::{App, repaint, send};
use snout::client;
use snout::design::*;
use snout::fold::to_utf16;
use snout::paint;
use snout::panel::explain;
use snout::pipe::wide;
use snout::protocol::{Alter, DiskInfo, PIPE, Standing};
use snout::setup;
use snout::text::{Text, text};
use std::cell::{Cell, RefCell};
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;
use windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Medidas em pixels de uma tela a 100%. Cada parte começa onde a de cima acaba.
const WIDTH: i32 = ORGANIZE_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const LIST_WIDTH: i32 = ROOM - BUTTON_WIDTH - SMALL;
const LIST_TOP: i32 = TOP + LINE * 2 + SMALL;
const LIST_TALL: i32 = list_tall(6);
const NEWS_TOP: i32 = LIST_TOP + LIST_TALL + TIGHT;
const CLOSE_TOP: i32 = NEWS_TOP + LINE + LARGE;
const HEIGHT: i32 = CLOSE_TOP + BUTTON + EDGE;
const _: () = assert!(BUTTON * 2 + SMALL <= LIST_TALL);

/// Número de cada controle nos avisos do Windows.
const LIST: usize = 1;
const TURN: usize = 2;
const AGAIN: usize = 3;
const CLOSE: usize = 4;
/// De quanto em quanto tempo perguntar como os discos estão.
const LOOK: u32 = 1000;

/// Um disco, com o que só o Windows sabe dele.
#[derive(Clone, Debug, PartialEq)]
struct Drive {
    info: DiskInfo,
    label: String,
    system: String,
}

enum Answer {
    Drives(io::Result<Vec<Drive>>),
    /// O que o administrador mandou fazer acabou.
    Altered(io::Result<()>),
}

struct Drives<'a> {
    app: &'a App,
    form: Form,
    notes: [HWND; 2],
    list: HWND,
    /// Tira o disco escolhido da busca ou o põe de volta.
    turn: HWND,
    again: HWND,
    news: HWND,
    close: HWND,
    all: RefCell<Vec<Drive>>,
    errands: Errands<Answer>,
    /// O que foi pedido ao administrador e ainda não acabou.
    asked: Cell<Option<Alter>>,
    /// O que dizer no lugar da lista vazia.
    empty: Cell<&'static str>,
}

impl App {
    /// Abre a tela por cima desta janela e só volta quando ela fecha.
    pub fn drives(&self, owner: HWND) {
        super::warn_if(Drives::show(self, owner).is_err());
    }
}

fn drives() -> io::Result<Vec<Drive>> {
    let about = |info: DiskInfo| {
        // Um disco trancado pode não dizer nada, e continua na lista só com a letra.
        let (label, system) = about(info.letter).unwrap_or_default();
        Drive {
            info,
            label,
            system,
        }
    };
    let disks = client::disks(PIPE)?;
    Ok(disks.into_iter().map(about).collect())
}

/// O nome que a pessoa deu ao disco e o sistema de arquivos dele.
fn about(letter: char) -> Option<(String, String)> {
    let root = wide(&format!("{letter}:\\"));
    let (mut label, mut system) = ([0u16; 64], [0u16; 16]);
    let none = std::ptr::null_mut::<u32>();
    // SAFETY: o caminho termina em zero, e cada tamanho informado é o do buffer. O resto não interessa e vai nulo.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            none,
            none,
            none,
            system.as_mut_ptr(),
            system.len() as u32,
        )
    };
    let read = |units: &[u16]| {
        let end = units.iter().position(|unit| *unit == 0);
        String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
    };
    (ok != 0).then(|| (read(&label), read(&system)))
}

/// O que o `snout-service` recebe na linha de comando.
fn arguments(alter: Alter) -> String {
    match alter {
        Alter::LeaveOut(serial) => format!("leave-out {serial:08X}"),
        Alter::TakeIn(serial) => format!("take-in {serial:08X}"),
        Alter::Again => "rebuild".to_owned(),
    }
}

/// O que o botão faria com este disco. O último que resta não sai.
fn turn(all: &[Drive], at: usize) -> Option<Alter> {
    let info = &all.get(at)?.info;
    if info.standing == Standing::Out {
        return Some(Alter::TakeIn(info.serial));
    }
    let stays = |other: &&Drive| other.info.standing != Standing::Out;
    let is_last = all
        .iter()
        .filter(stays)
        .all(|other| other.info.serial == info.serial);
    (!is_last).then_some(Alter::LeaveOut(info.serial))
}

fn title(drive: &Drive) -> String {
    format!("{}: {}", drive.info.letter, drive.label)
        .trim_end()
        .to_owned()
}

/// A linha como um leitor de tela a diz.
fn spoken(t: &Text, drive: &Drive) -> String {
    let standing = t.drives_standing[drive.info.standing as usize];
    let parts = [title(drive), drive.system.clone(), standing.to_owned()];
    let parts: Vec<String> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join(", ")
}

/// O que dizer depois de uma mudança que deu certo.
fn done(t: &Text, alter: Alter) -> &'static str {
    match alter {
        Alter::LeaveOut(_) => t.drives_left,
        Alter::TakeIn(_) => t.drives_back,
        Alter::Again => t.drives_reading,
    }
}

impl<'a> Drives<'a> {
    fn show(app: &'a App, owner: HWND) -> io::Result<()> {
        let t = text();
        let form = Form::new::<Drives>(w!("snout_drives"), t.drives_title, owner, [WIDTH, HEIGHT])?;
        // A ordem de criação é a do Tab, e o leitor de tela dá à lista o nome do rótulo que vem antes dela.
        let drives = Drives {
            app,
            notes: t.drives_notes.map(|note| form.line(note)),
            list: form.list(LIST),
            turn: form.button(t.take, TURN),
            again: form.button(t.drives_again, AGAIN),
            news: form.line(""),
            close: form.main_button(t.close, CLOSE),
            all: RefCell::default(),
            errands: Errands::new(form.window),
            asked: Cell::new(None),
            empty: Cell::new(t.busy),
            form,
        };
        Form::prepare(&drives);
        drives.fill(Vec::new());
        drives.errands.start(|| Answer::Drives(self::drives()));
        // SAFETY: a janela é nossa, e o despertador some com ela.
        unsafe { SetTimer(drives.form.window, LIST, LOOK, None) };
        Form::run(&drives, drives.close);
        Ok(())
    }

    fn chosen(&self) -> Option<usize> {
        let at = usize::try_from(send(self.list, LB_GETCURSEL, 0, 0)).ok();
        at.filter(|at| *at < self.all.borrow().len())
    }

    fn fill(&self, all: Vec<Drive>) {
        if !all.is_empty() && *self.all.borrow() == all {
            return self.picked();
        }
        let is_first = self.all.borrow().is_empty();
        let old = self.chosen().map(|at| self.all.borrow()[at].info.serial);
        let at = all.iter().position(|drive| Some(drive.info.serial) == old);
        send(self.list, WM_SETREDRAW, 0, 0);
        send(self.list, LB_RESETCONTENT, 0, 0);
        for drive in &all {
            let line = wide(&spoken(text(), drive));
            send(self.list, LB_ADDSTRING, 0, line.as_ptr() as isize);
        }
        send(self.list, LB_SETCURSEL, at.unwrap_or(0), 0);
        send(self.list, WM_SETREDRAW, 1, 0);
        let is_empty = all.is_empty();
        self.all.replace(all);
        // SAFETY: a lista e o botão são nossos.
        unsafe {
            ShowWindow(self.list, if is_empty { SW_HIDE } else { SW_SHOWNA });
            // A lista nasce vazia, e o teclado só pode ir para ela agora.
            if is_first && !is_empty && GetFocus() == self.close {
                SetFocus(self.list);
            }
        }
        self.picked();
        repaint(self.form.window);
        repaint(self.list);
    }

    /// Acerta os botões com o disco escolhido e com o que estiver em andamento.
    fn picked(&self) {
        let (t, all) = (text(), self.all.borrow());
        let chosen = self.chosen();
        let next = chosen.and_then(|at| turn(&all, at));
        let is_out = chosen.is_some_and(|at| all[at].info.standing == Standing::Out);
        let label = to_utf16(if is_out { t.drives_put } else { t.take }.as_bytes());
        if paint::label(self.turn) != label {
            let label = wide(&String::from_utf16_lossy(&label));
            // SAFETY: o botão é nosso e o texto termina em zero.
            unsafe { SetWindowTextW(self.turn, label.as_ptr()) };
        }
        let is_free = self.asked.get().is_none();
        let instead = if all.is_empty() {
            self.close
        } else {
            self.list
        };
        self.form
            .enable(self.turn, is_free && next.is_some(), instead);
        self.form
            .enable(self.again, is_free && !all.is_empty(), instead);
    }

    fn turn(&self) {
        let next = self.chosen().and_then(|at| turn(&self.all.borrow(), at));
        if let Some(alter) = next {
            self.alter(alter);
        }
    }

    fn alter(&self, alter: Alter) {
        if self.asked.replace(Some(alter)).is_some() {
            return;
        }
        self.picked();
        self.form.tell(self.news, text().drives_asking, false);
        self.errands.start(move || {
            let service = setup::service_beside();
            let done = service.and_then(|service| setup::elevate(&service, &arguments(alter)));
            Answer::Altered(done)
        });
    }

    fn look(&self) {
        // Com a confirmação do Windows aberta, um pedido novo tomaria o lugar da resposta dela.
        if self.asked.get().is_none() {
            self.errands.start(|| Answer::Drives(drives()));
        }
    }

    fn arrived(&self) {
        let t = text();
        match self.errands.collect() {
            None => {}
            Some(Answer::Drives(Ok(all))) => self.fill(all),
            Some(Answer::Drives(Err(_))) => {
                self.empty.set(t.offline);
                self.fill(Vec::new());
            }
            Some(Answer::Altered(result)) => {
                let alter = self.asked.take();
                match result {
                    Ok(()) => {
                        let line = alter.map_or("", |alter| done(t, alter));
                        self.form.tell(self.news, line, false);
                        // A lista atrás ainda tem, ou ainda não tem, o que mudou.
                        self.app.search();
                    }
                    Err(error) if setup::was_refused(&error) => {
                        self.form.tell(self.news, "", false);
                    }
                    Err(error) => self.form.tell(self.news, &explain(&error), true),
                }
                self.picked();
                self.look();
            }
        }
    }

    fn list_area(&self) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(EDGE),
            top: s(LIST_TOP),
            right: s(EDGE + LIST_WIDTH),
            bottom: s(LIST_TOP + LIST_TALL),
        }
    }

    fn paint(&self) {
        let words = to_utf16(self.empty.get().as_bytes());
        let empty = self.all.borrow().is_empty().then_some(&words[..]);
        let mut job = PAINTSTRUCT::default();
        // SAFETY: a folha vale entre as duas chamadas.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, self.form.palette.get().back);
            self.form.draw_list_frame(dc, &self.list_area(), empty);
            EndPaint(self.form.window, &job);
        }
    }

    /// O disco, o sistema de arquivos e como ele está.
    fn draw_drive(&self, item: &DRAWITEMSTRUCT) {
        let all = self.all.borrow();
        let Some(drive) = all.get(item.itemID as usize) else {
            return;
        };
        let (p, s) = (self.form.palette.get(), |n| self.form.scale(n));
        let (area, is_chosen) = self.form.draw_row(item);
        let (front, muted) = if is_chosen {
            (p.on_chosen, p.muted_on_chosen)
        } else {
            (p.text, p.muted)
        };
        let write = |left: i32, right: i32, line: &str, color| {
            let area = RECT {
                left,
                right,
                ..area
            };
            let units = to_utf16(line.as_bytes());
            self.form
                .write(item.hDC, &area, &units, Letter::Normal, color);
        };
        let gap = s(SMALL);
        let standing_left = area.right - s(STANDING_WIDE);
        let system_left = standing_left - s(SYSTEM_WIDE);
        // Um disco fora da busca fica apagado, como o que há nele.
        let is_out = drive.info.standing == Standing::Out;
        let color = if is_out { muted } else { front };
        write(area.left, system_left - gap, &title(drive), color);
        write(system_left, standing_left - gap, &drive.system, muted);
        let standing = text().drives_standing[drive.info.standing as usize];
        write(standing_left, area.right, standing, muted);
    }
}

impl Screen for Drives<'_> {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let s = |n| self.form.scale(n);
        let place = |window, left, top, wide, tall| {
            // SAFETY: o controle é nosso.
            unsafe { MoveWindow(window, left, top, wide, tall, 0) };
        };
        for (at, note) in self.notes.into_iter().enumerate() {
            place(note, s(EDGE), s(TOP + LINE * at as i32), s(ROOM), s(LINE));
        }
        place(self.news, s(EDGE), s(NEWS_TOP), s(ROOM), s(LINE));
        self.form.place_list(self.list, &self.list_area());
        let side = s(WIDTH - EDGE - BUTTON_WIDTH);
        let button = |window, top| place(window, side, s(top), s(BUTTON_WIDTH), s(BUTTON));
        button(self.turn, LIST_TOP);
        button(self.again, LIST_TOP + BUTTON + SMALL);
        button(self.close, CLOSE_TOP);
    }

    fn key(&self, message: &MSG) -> bool {
        let is_down = message.message == WM_KEYDOWN;
        let is_take = is_down && message.wParam as VIRTUAL_KEY == VK_DELETE;
        // SAFETY: a chamada só consulta.
        let can = unsafe { IsWindowEnabled(self.turn) } != 0;
        let all = self.all.borrow();
        let next = self.chosen().and_then(|at| turn(&all, at));
        drop(all);
        match next {
            Some(alter @ Alter::LeaveOut(_)) if is_take && can && message.hwnd == self.list => {
                self.alter(alter);
                true
            }
            _ => false,
        }
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND => match (w & 0xFFFF, (w >> 16) as u32) {
                (LIST, LBN_SELCHANGE) => self.picked(),
                (TURN, BN_CLICKED) => self.turn(),
                (AGAIN, BN_CLICKED) => self.alter(Alter::Again),
                (CLOSE, BN_CLICKED) => self.form.close(),
                _ => return None,
            },
            WM_TIMER => self.look(),
            ARRIVED => self.arrived(),
            WM_PAINT => self.paint(),
            WM_DRAWITEM => {
                // SAFETY: nesta mensagem `l` aponta para a descrição do que desenhar, que aqui é sempre uma linha da lista.
                self.draw_drive(unsafe { &*(l as *const DRAWITEMSTRUCT) });
                return Some(1);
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

    fn drive(letter: char, serial: u32, standing: Standing) -> Drive {
        Drive {
            info: DiskInfo {
                letter,
                serial,
                has_journal: true,
                standing,
            },
            label: "Fotos".into(),
            system: "NTFS".into(),
        }
    }

    #[test]
    fn textos_cabem_na_tela() {
        let ruler = Ruler::new();
        for t in BOTH {
            let lines = [
                t.drives_asking,
                t.drives_left,
                t.drives_back,
                t.drives_reading,
            ];
            for line in t.drives_notes.into_iter().chain(lines) {
                ruler.fits(line, Letter::Normal, ROOM);
            }
            for line in [t.offline, t.busy] {
                ruler.fits(line, Letter::Normal, LIST_WIDTH - MARGIN * 2);
            }
            for label in [t.take, t.drives_put, t.drives_again, t.close] {
                ruler.fits(label, Letter::Normal, BUTTON_WIDTH - LARGE);
            }
            for standing in t.drives_standing {
                ruler.fits(standing, Letter::Normal, STANDING_WIDE);
            }
        }
        for system in ["NTFS", "exFAT", "FAT32", "ReFS"] {
            ruler.fits(system, Letter::Normal, SYSTEM_WIDE - SMALL);
        }
    }

    #[test]
    fn ultimo_disco_nao_sai() {
        let mut all = vec![
            drive('C', 1, Standing::Ready),
            drive('D', 2, Standing::Reading),
            drive('E', 3, Standing::Out),
        ];
        assert_eq!(turn(&all, 0), Some(Alter::LeaveOut(1)));
        assert_eq!(turn(&all, 2), Some(Alter::TakeIn(3)));
        assert_eq!(turn(&all, 3), None);
        all[1].info.standing = Standing::Out;
        assert_eq!(turn(&all, 0), None);
        assert_eq!(turn(&all, 1), Some(Alter::TakeIn(2)));
    }

    #[test]
    fn linha_de_um_disco_sem_nome_nem_resposta() {
        let [t, english] = BOTH;
        let mut one = drive('D', 2, Standing::Out);
        assert_eq!(spoken(t, &one), "D: Fotos, NTFS, Fora da busca");
        (one.label, one.system) = Default::default();
        one.info.standing = Standing::Closed;
        assert_eq!(spoken(english, &one), "D:, Couldn't be read");
    }

    #[test]
    fn disco_do_sistema_diz_o_que_e() {
        let system = std::env::var("SystemDrive").unwrap();
        assert_eq!(about(system.chars().next().unwrap()).unwrap().1, "NTFS");
        assert_eq!(about('?'), None);
    }
}
