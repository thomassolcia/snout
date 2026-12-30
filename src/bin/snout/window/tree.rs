//! A árvore de discos e pastas à esquerda da lista. Escolher uma pasta escreve o caminho dela no campo de busca, e mexer no campo leva a árvore até a pasta que está escrita lá.
//!
//! É o controle do Windows, criado só enquanto o painel está aberto, com o desenho nosso. Ele guarda o nome de cada pasta, e o caminho se monta subindo por elas. Um nível é lido quando se abre e esquecido quando se fecha, então abrir de novo sempre mostra o que há no disco.

use super::menu::Command;
use super::preview::fit;
use super::{App, client_area, is_inside, repaint, send, unpacked};
use crate::branches::{self, Branch, Root};
use crate::format::Local;
use crate::network;
use crate::tastes::Taste;
use crate::within;
use snout::design::*;
use snout::fold::to_utf16;
use snout::hotkey::HotKey;
use snout::how::Manner;
use snout::memory::give_back;
use snout::paint::{self, Ink};
use snout::pipe::wide;
use snout::prefs;
use snout::setup::SETTINGS;
use snout::text::text;
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Uma leitura terminou.
pub const GROWN: u32 = WM_APP + 31;
/// Um nível acabou de se fechar, e o que havia nele pode sair.
pub const FOLDED: u32 = WM_APP + 32;

/// O número do controle nos avisos do Windows, depois da tira das abas.
const TREE: usize = 122;
const STYLE: u32 = TVS_HASBUTTONS
    | TVS_LINESATROOT
    | TVS_SHOWSELALWAYS
    | TVS_FULLROWSELECT
    | TVS_TRACKSELECT
    | TVS_NONEVENHEIGHT
    | TVS_DISABLEDRAGDROP;
/// A largura que a pessoa deu ao painel, numa tela a 100%.
const WIDTH: &str = "FolderWidth";
/// O maior nome que um disco aceita tem 255 letras.
const LONGEST: usize = 300;

/// O que cada linha é, guardado no próprio controle.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    /// A primeira linha, que solta a busca.
    Everything,
    Disk,
    Far,
    Folder,
    /// A que diz quantas pastas não couberam no nível.
    Rest,
}

impl Part {
    const ALL: [Self; 5] = [
        Self::Everything,
        Self::Disk,
        Self::Far,
        Self::Folder,
        Self::Rest,
    ];

    fn symbol(self) -> Option<u16> {
        match self {
            Self::Everything => Some(sign::EVERYTHING),
            Self::Disk => Some(sign::DISK),
            Self::Far => Some(sign::SERVER),
            Self::Folder => Some(sign::FOLDER),
            Self::Rest => None,
        }
    }
}

enum Arrival {
    Roots(Vec<Root>),
    /// O número do pedido, as pastas do nível e quantas ficaram de fora.
    Level(u64, Vec<Branch>, usize),
}

#[derive(Default)]
pub struct Tree {
    window: Cell<HWND>,
    /// A largura numa tela a 100%.
    width: Cell<i32>,
    /// A distância entre o mouse e a borda, enquanto a pessoa a puxa.
    pull: Cell<Option<i32>>,
    /// A linha e o caminho de cada disco e de cada pasta de rede.
    roots: RefCell<Vec<(HTREEITEM, String)>>,
    /// A pasta escrita no campo, e se a árvore ainda está abrindo os níveis até ela.
    goal: RefCell<Option<String>>,
    is_going: Cell<bool>,
    /// As linhas cujas pastas estão sendo lidas, com o número de cada pedido.
    reading: RefCell<Vec<(HTREEITEM, u64)>>,
    asked: Cell<u64>,
    arrivals: Arc<Mutex<Vec<Arrival>>>,
    /// A linha que está se fechando.
    folded: Cell<HTREEITEM>,
    /// A imagem vazia que guarda o lugar do símbolo, para o controle saber onde o nome começa.
    blank: Cell<HIMAGELIST>,
    /// Quanto há de uma linha antes do nome: a seta e o símbolo.
    lead: Cell<i32>,
}

impl Tree {
    pub fn window(&self) -> Option<HWND> {
        Some(self.window.get()).filter(|window| !window.is_null())
    }

    /// O controle, se ele estiver à vista.
    pub fn stop(&self) -> Option<HWND> {
        // SAFETY: a chamada só consulta.
        self.window()
            .filter(|window| unsafe { IsWindowVisible(*window) } != 0)
    }

    pub fn is_pulling(&self) -> bool {
        self.pull.get().is_some()
    }

    fn send(&self, message: u32, w: usize, l: isize) -> isize {
        send(self.window.get(), message, w, l)
    }

    fn next(&self, how: u32, item: HTREEITEM) -> Option<HTREEITEM> {
        let next = self.send(TVM_GETNEXTITEM, how as usize, item) as HTREEITEM;
        Some(next).filter(|item| *item != NONE)
    }

    fn children(&self, item: HTREEITEM) -> impl Iterator<Item = HTREEITEM> {
        std::iter::successors(self.next(TVGN_CHILD, item), |item| {
            self.next(TVGN_NEXT, *item)
        })
    }

    /// O que o controle sabe de uma linha.
    fn about(&self, item: HTREEITEM) -> (Part, String, TVITEMW) {
        let mut name = [0u16; LONGEST];
        let mut about = TVITEMW {
            mask: TVIF_HANDLE | TVIF_TEXT | TVIF_PARAM | TVIF_STATE | TVIF_CHILDREN,
            hItem: item,
            stateMask: TVIS_EXPANDED,
            pszText: name.as_mut_ptr(),
            cchTextMax: name.len() as i32,
            ..Default::default()
        };
        self.send(TVM_GETITEMW, 0, (&raw mut about) as isize);
        let len = name.iter().position(|unit| *unit == 0);
        let name = String::from_utf16_lossy(&name[..len.unwrap_or(0)]);
        let part = Part::ALL.get(about.lParam as usize);
        (*part.unwrap_or(&Part::Rest), name, about)
    }

    fn insert(
        &self,
        parent: HTREEITEM,
        after: HTREEITEM,
        part: Part,
        name: &str,
        opens: bool,
    ) -> HTREEITEM {
        let mut name = wide(name);
        let new = TVINSERTSTRUCTW {
            hParent: parent,
            hInsertAfter: after,
            Anonymous: TVINSERTSTRUCTW_0 {
                item: TVITEMW {
                    mask: TVIF_TEXT | TVIF_PARAM | TVIF_CHILDREN,
                    pszText: name.as_mut_ptr(),
                    cChildren: opens as i32,
                    lParam: part as isize,
                    ..Default::default()
                },
            },
        };
        self.send(TVM_INSERTITEMW, 0, (&raw const new) as isize) as HTREEITEM
    }

    /// Diz ao controle se a linha tem o que abrir.
    fn set_opens(&self, item: HTREEITEM, opens: bool) {
        let about = TVITEMW {
            mask: TVIF_HANDLE | TVIF_CHILDREN,
            hItem: item,
            cChildren: opens as i32,
            ..Default::default()
        };
        self.send(TVM_SETITEMW, 0, (&raw const about) as isize);
    }

    /// O caminho da pasta de uma linha. `None` na primeira, que é de todas.
    fn path(&self, item: HTREEITEM) -> Option<String> {
        let (mut names, mut item) = (Vec::new(), item);
        loop {
            let roots = self.roots.borrow();
            if let Some((_, root)) = roots.iter().find(|(root, _)| *root == item) {
                let names = names.iter().rev().map(|name| format!("{name}\\"));
                return Some(format!("{root}{}", names.collect::<String>()));
            }
            drop(roots);
            names.push(self.about(item).1);
            item = self.next(TVGN_PARENT, item)?;
        }
    }

    fn select(&self, item: HTREEITEM) {
        self.send(TVM_SELECTITEM, TVGN_CARET as usize, item);
        self.bring(item);
    }

    /// Onde está o nome de uma linha. `None` se ela não estiver na parte que aparece.
    fn name_area(&self, item: HTREEITEM) -> Option<RECT> {
        let mut area = RECT::default();
        // O controle lê daqui a linha de que se fala, e escreve por cima a área do nome.
        // SAFETY: o retângulo é maior que o número da linha, e a escrita não depende do alinhamento.
        unsafe { (&raw mut area).cast::<HTREEITEM>().write_unaligned(item) };
        let found = self.send(TVM_GETITEMRECT, 1, (&raw mut area) as isize);
        (found != 0).then_some(area)
    }

    /// Rola para o lado até o nome da linha aparecer. O controle só faz isso para cima e para baixo, e uma pasta funda ficaria marcada sem ninguém ver qual é.
    fn bring(&self, item: HTREEITEM) {
        let window = self.window.get();
        let Some(name) = self.name_area(item) else {
            return;
        };
        // SAFETY: a chamada só consulta.
        let now = unsafe { GetScrollPos(window, SB_HORZ) };
        let start = name.left - self.lead.get();
        let to = now + aside(start, name.right, client_area(window).right);
        if to != now {
            let how = (to as usize) << 16 | SB_THUMBPOSITION as usize;
            self.send(WM_HSCROLL, how, 0);
        }
    }

    /// Lê fora desta thread, e avisa a janela quando acabar.
    fn read(&self, window: HWND, job: impl FnOnce() -> Arrival + Send + 'static) {
        let (arrivals, window) = (Arc::clone(&self.arrivals), window as isize);
        std::thread::spawn(move || {
            let arrival = job();
            arrivals.lock().unwrap().push(arrival);
            // SAFETY: a mensagem não leva endereço, e uma janela que já fechou só a recusa.
            unsafe { PostMessageW(window as HWND, GROWN, 0, 0) };
        });
    }

    /// Pede as pastas de dentro de uma linha, se elas já não estiverem a caminho.
    fn open(&self, window: HWND, item: HTREEITEM) {
        let mut reading = self.reading.borrow_mut();
        if reading.iter().any(|(old, _)| *old == item) {
            return;
        }
        if let Some(path) = self.path(item) {
            let number = self.asked.get() + 1;
            self.asked.set(number);
            reading.push((item, number));
            self.read(window, move || {
                let (all, left) = branches::read(&path);
                Arrival::Level(number, all, left)
            });
        }
    }

    fn put_level(&self, item: HTREEITEM, all: &[Branch], left: usize) {
        self.set_opens(item, !all.is_empty());
        if all.is_empty() {
            return repaint(self.window.get());
        }
        self.send(WM_SETREDRAW, 0, 0);
        for branch in all {
            self.insert(item, TVI_LAST, Part::Folder, &branch.name, branch.opens);
        }
        if left > 0 {
            let line = text()
                .more_folders
                .replace('*', &Local::current().count(left as u64));
            self.insert(item, TVI_LAST, Part::Rest, &line, false);
        }
        self.send(TVM_EXPAND, TVE_EXPAND as usize, item);
        self.send(WM_SETREDRAW, 1, 0);
    }

    /// Acerta os discos e as pastas de rede sem fechar os que continuam ali.
    fn put_roots(&self, new: Vec<Root>) {
        let mut old = self.roots.take();
        let mut after = self.next(TVGN_ROOT, NONE).unwrap_or(TVI_FIRST);
        let mut now = Vec::new();
        for root in new {
            let at = old.iter().position(|(_, path)| *path == root.path);
            let item = match at {
                Some(at) => old.swap_remove(at).0,
                None => {
                    let part = if root.is_far { Part::Far } else { Part::Disk };
                    self.insert(TVI_ROOT, after, part, &root.label, true)
                }
            };
            after = item;
            now.push((item, root.path));
        }
        self.roots.replace(now);
        for (gone, _) in old {
            self.send(TVM_DELETEITEM, 0, gone);
        }
    }

    /// A linha da pasta que está no campo ou, enquanto os níveis até ela não chegam, a da última que já existe e precisa ser aberta.
    fn find(&self, goal: &str) -> Step {
        let folded = goal.to_lowercase();
        let roots = self.roots.borrow();
        // Uma pasta de rede pode estar dentro de outra, e a mais comprida é a mais perto.
        let root = roots
            .iter()
            .filter(|(_, path)| folded.starts_with(&path.to_lowercase()))
            .max_by_key(|(_, path)| path.len());
        let Some((item, path)) = root else {
            return Step::Nowhere;
        };
        let (mut item, path) = (*item, path.to_lowercase());
        for name in folded[path.len()..]
            .split('\\')
            .filter(|name| !name.is_empty())
        {
            if self.next(TVGN_CHILD, item).is_none() {
                return if self.about(item).2.cChildren == 0 {
                    Step::Nowhere
                } else {
                    Step::Open(item)
                };
            }
            let is_this = |item: &HTREEITEM| self.about(*item).1.to_lowercase() == name;
            let Some(next) = self.children(item).find(is_this) else {
                return Step::Nowhere;
            };
            item = next;
        }
        Step::Here(item)
    }
}

/// Onde está a pasta que se procura na árvore.
enum Step {
    Here(HTREEITEM),
    Open(HTREEITEM),
    Nowhere,
}

const NONE: HTREEITEM = 0 as HTREEITEM;

/// Quanto rolar para uma linha que vai de `start` a `end` caber em `room`. Sem lugar para ela inteira, vale o começo.
fn aside(start: i32, end: i32, room: i32) -> i32 {
    if start < 0 {
        start
    } else {
        (end - room).clamp(0, start)
    }
}

/// Quanto ocupam a árvore e o painel do arquivo, cada um de um lado da lista. Numa janela estreita demais para os três quem some é a árvore, porque a pasta escolhida continua escrita no campo.
fn share(
    room: i32,
    tree: Option<i32>,
    pane: Option<i32>,
    [tree_least, pane_least, list]: [i32; 3],
) -> [i32; 2] {
    let beside = if pane.is_some() { pane_least } else { 0 };
    let tree = tree.filter(|_| room >= tree_least + beside + list);
    let aside = if tree.is_some() { tree_least } else { 0 };
    let pane = pane.map_or(0, |wanted| fit(wanted, room - aside, pane_least, list));
    let tree = tree.map_or(0, |wanted| fit(wanted, room - pane, tree_least, list));
    [tree, pane]
}

impl App {
    /// As larguras da árvore e do painel, já na escala do monitor. Zero é fechado, ou sem lugar.
    pub fn flanks(&self) -> [i32; 2] {
        let leasts = [TREE_LEAST, PANE_LEAST, LIST_LEAST].map(|n| self.scale(n));
        let tree = self
            .tree
            .window()
            .map(|_| self.scale(self.tree.width.get()));
        let pane = self.pane.is_on().then(|| self.scale(self.pane.width()));
        share(client_area(self.window).right, tree, pane, leasts)
    }

    /// A área da árvore, com a folga da borda que se puxa. `None` se ela não estiver à vista.
    pub fn tree_area(&self) -> Option<RECT> {
        let [right, _] = self.flanks();
        (right > 0).then(|| RECT {
            left: 0,
            top: self.list_top(),
            right,
            bottom: client_area(self.window).bottom - self.foot_height(),
        })
    }

    /// Cria ou desfaz o painel, conforme o que a pessoa escolheu.
    pub fn show_tree(&self) {
        // As pastas são as dos discos, e as de uma lista guardada podem ser de outro computador.
        let is_on = self.shelf.is_none() && self.tastes.get().has(Taste::Folders);
        let tree = &self.tree;
        if is_on == tree.window().is_some() {
            return;
        }
        if is_on {
            if !self.make_tree() {
                return super::warn_if(true);
            }
            self.arrange();
            return self.follow_tree();
        }
        let window = tree.window.replace(std::ptr::null_mut());
        tree.roots.take();
        tree.reading.take();
        tree.goal.take();
        tree.folded.set(NONE);
        // SAFETY: a janela é nossa, e a imagem só era usada por ela.
        unsafe {
            DestroyWindow(window);
            ImageList_Destroy(tree.blank.replace(0));
        }
        self.arrange();
        give_back();
    }

    fn make_tree(&self) -> bool {
        // SAFETY: os textos terminam em zero e vivem durante as chamadas.
        let window = unsafe {
            let controls = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_TREEVIEW_CLASSES,
            };
            InitCommonControlsEx(&controls);
            CreateWindowExW(
                0,
                WC_TREEVIEWW,
                wide(text().tree_title).as_ptr(),
                WS_CHILD | WS_TABSTOP | STYLE,
                0,
                0,
                0,
                0,
                self.window,
                TREE as _,
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        if window.is_null() {
            return false;
        }
        // SAFETY: a janela é nossa, e o `App` só sai da memória depois dela.
        unsafe {
            SetWindowSubclass(
                window,
                Some(procedure),
                1,
                std::ptr::from_ref(self) as usize,
            )
        };
        let tree = &self.tree;
        tree.window.set(window);
        let width =
            prefs::number(SETTINGS, WIDTH).map_or(TREE_WIDE, |wide| wide.min(MOST_WIDE) as i32);
        tree.width.set(width.max(TREE_LEAST));
        let double = TVS_EX_DOUBLEBUFFER;
        tree.send(TVM_SETEXTENDEDSTYLE, double as usize, double as isize);
        self.dress_tree();
        self.fit_tree();
        tree.insert(
            TVI_ROOT,
            TVI_LAST,
            Part::Everything,
            text().all_folders,
            false,
        );
        tree.is_going.set(true);
        self.reread_roots();
        true
    }

    pub fn dress_tree(&self) {
        let Some(window) = self.tree.window() else {
            return;
        };
        let p = self.palette.get();
        p.control(window);
        p.control(self.tree.send(TVM_GETTOOLTIPS, 0, 0) as HWND);
        self.tree.send(TVM_SETBKCOLOR, 0, p.back as isize);
        self.tree.send(TVM_SETTEXTCOLOR, 0, p.text as isize);
    }

    /// Acerta a letra e as medidas, que dependem do monitor.
    pub fn fit_tree(&self) {
        let tree = &self.tree;
        if tree.window().is_none() {
            return;
        }
        tree.send(WM_SETFONT, self.fonts.get()[0] as usize, 1);
        tree.send(TVM_SETITEMHEIGHT, self.scale(ROW) as usize, 0);
        tree.send(TVM_SETINDENT, self.scale(INDENT) as usize, 0);
        tree.lead.set(self.scale((SYMBOL + TIGHT) * 2));
        let side = self.scale(SYMBOL);
        // SAFETY: a imagem antiga só sai depois de trocada, e a chamada recusa uma que não existe.
        unsafe {
            let blank = ImageList_Create(side + self.scale(TIGHT), side, ILC_COLOR, 0, 1);
            tree.send(TVM_SETIMAGELIST, TVSIL_NORMAL as usize, blank);
            ImageList_Destroy(tree.blank.replace(blank));
        }
    }

    pub fn place_tree(&self) {
        let Some(window) = self.tree.window() else {
            return;
        };
        let area = self.tree_area();
        // SAFETY: a janela é nossa. Quem perde o lugar com o teclado nela o devolve ao campo.
        unsafe {
            if let Some(RECT {
                top, right, bottom, ..
            }) = area
            {
                let wide = right - self.scale(SMALL);
                MoveWindow(window, 0, top, wide, (bottom - top).max(0), 1);
            } else if GetFocus() == window {
                SetFocus(self.edit);
            }
            ShowWindow(window, if area.is_some() { SW_SHOWNA } else { SW_HIDE });
        }
    }

    /// Procura de novo os discos e as pastas de rede, que podem ter chegado ou saído.
    pub fn reread_roots(&self) {
        if self.tree.window().is_some() {
            self.tree.read(self.window, || {
                Arrival::Roots(branches::roots(
                    &network::load(SETTINGS).unwrap_or_default(),
                ))
            });
        }
    }

    /// Põe na árvore o que as leituras trouxeram.
    pub fn grown(&self) {
        let tree = &self.tree;
        let arrivals = std::mem::take(&mut *tree.arrivals.lock().unwrap());
        if tree.window().is_none() {
            return;
        }
        for arrival in arrivals {
            match arrival {
                Arrival::Roots(all) => tree.put_roots(all),
                Arrival::Level(number, all, left) => {
                    let mut reading = tree.reading.borrow_mut();
                    // Uma linha que saiu da árvore durante a leitura já não está na espera.
                    let at = reading.iter().position(|(_, this)| *this == number);
                    let item = at.map(|at| reading.swap_remove(at).0);
                    drop(reading);
                    if let Some(item) = item {
                        tree.put_level(item, &all, left);
                    }
                }
            }
        }
        if tree.is_going.get() {
            self.reveal();
        }
    }

    /// Leva a árvore até a pasta que o campo diz agora.
    pub fn follow_tree(&self) {
        let tree = &self.tree;
        if tree.window().is_none() {
            return;
        }
        // Com o campo inteiro sendo uma expressão, um caminho ali é só um pedaço dela.
        let is_regex = self.manners.get().has(Manner::Regex);
        let goal = within::folder(&self.asked.borrow()).filter(|_| !is_regex);
        let is_same = within::is_same(goal.as_deref(), tree.goal.borrow().as_deref());
        if !is_same || tree.is_going.get() {
            tree.goal.replace(goal);
            self.reveal();
        }
    }

    fn reveal(&self) {
        let tree = &self.tree;
        let goal = tree.goal.borrow().clone();
        let step = match &goal {
            None => Step::Here(tree.next(TVGN_ROOT, NONE).unwrap_or(NONE)),
            // Os discos ainda não chegaram.
            Some(_) if tree.roots.borrow().is_empty() => return tree.is_going.set(true),
            Some(goal) => tree.find(goal),
        };
        tree.is_going.set(matches!(step, Step::Open(_)));
        match step {
            Step::Here(item) => tree.select(item),
            // Marcar outra pasta diria que a busca está presa nela.
            Step::Nowhere => tree.select(NONE),
            Step::Open(item) => tree.open(self.window, item),
        }
    }

    /// A pessoa escolheu uma pasta: o limite antigo sai do campo e o novo entra.
    fn pick_folder(&self, item: HTREEITEM) {
        let folder = self.tree.path(item);
        let now = within::held(&self.asked.borrow(), self.manners.get(), folder.as_deref());
        let (text, manners) = now;
        self.manners.set(manners);
        self.tree.goal.replace(folder);
        self.tree.is_going.set(false);
        self.tree.bring(item);
        self.rewrite(&text);
    }

    /// Tira da memória o nível que se fechou.
    pub fn folded(&self) {
        let tree = &self.tree;
        let item = tree.folded.replace(NONE);
        if item == NONE || tree.window().is_none() {
            return;
        }
        let is_open = tree.about(item).2.state & TVIS_EXPANDED != 0;
        if !is_open {
            tree.send(WM_SETREDRAW, 0, 0);
            while let Some(child) = tree.next(TVGN_CHILD, item) {
                tree.send(TVM_DELETEITEM, 0, child);
            }
            tree.set_opens(item, true);
            tree.send(WM_SETREDRAW, 1, 0);
        }
    }

    /// # Safety
    /// `l` precisa ser o endereço que veio em um WM_NOTIFY da árvore.
    pub unsafe fn tree_notice(&self, l: LPARAM) -> Option<LRESULT> {
        let tree = &self.tree;
        // SAFETY: o código do aviso diz qual é a estrutura inteira.
        unsafe {
            let change = || &*(l as *const NMTREEVIEWW);
            match (*(l as *const NMHDR)).code {
                NM_CUSTOMDRAW => {
                    return Some(self.draw_branch(&*(l as *const NMTVCUSTOMDRAW)));
                }
                // Com a linha acesa debaixo do mouse o controle também trocaria a seta por uma mãozinha.
                NM_SETCURSOR => {
                    SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_ARROW));
                    return Some(1);
                }
                TVN_ITEMEXPANDINGW => {
                    let (action, item) = (change().action, change().itemNew.hItem);
                    if action & TVE_COLLAPSE != 0 {
                        tree.folded.set(item);
                    } else if tree.next(TVGN_CHILD, item).is_none() {
                        tree.open(self.window, item);
                        return Some(1);
                    }
                }
                TVN_ITEMEXPANDEDW if change().action & TVE_COLLAPSE != 0 => {
                    // Tirar linhas daqui de dentro mexeria no controle no meio do trabalho dele.
                    PostMessageW(self.window, FOLDED, 0, 0);
                }
                TVN_DELETEITEMW => {
                    let gone = change().itemOld.hItem;
                    tree.reading.borrow_mut().retain(|(item, _)| *item != gone);
                }
                TVN_SELCHANGINGW => {
                    let is_rest = change().itemNew.lParam == Part::Rest as isize;
                    return Some((is_rest && change().itemNew.hItem != NONE) as LRESULT);
                }
                TVN_SELCHANGEDW => {
                    let is_hers = [TVC_BYMOUSE, TVC_BYKEYBOARD].contains(&change().action);
                    // Fechar um nível traz a marca de dentro dele para a linha, e isso não é escolher a linha.
                    let item = change().itemNew.hItem;
                    if is_hers && item != NONE && item != tree.folded.get() {
                        self.pick_folder(item);
                    }
                }
                _ => return None,
            }
        }
        Some(0)
    }

    /// Um clique na linha que já estava marcada não muda a marca, mas a busca pode estar presa em outro lugar.
    fn click_branch(&self, l: LPARAM) {
        let tree = &self.tree;
        let mut hit = TVHITTESTINFO {
            pt: unpacked(l),
            ..Default::default()
        };
        tree.send(TVM_HITTEST, 0, (&raw mut hit) as isize);
        let is_row = hit.flags & (TVHT_ONITEM | TVHT_ONITEMRIGHT) != 0;
        if is_row && Some(hit.hItem) == tree.next(TVGN_CARET, NONE) {
            let path = tree.path(hit.hItem);
            if !within::is_same(path.as_deref(), tree.goal.borrow().as_deref()) {
                self.pick_folder(hit.hItem);
            }
        }
    }

    fn draw_branch(&self, draw: &NMTVCUSTOMDRAW) -> LRESULT {
        match draw.nmcd.dwDrawStage {
            CDDS_PREPAINT => return CDRF_NOTIFYITEMDRAW as LRESULT,
            CDDS_ITEMPREPAINT => {}
            _ => return CDRF_DODEFAULT as LRESULT,
        }
        let (tree, p, dc) = (&self.tree, self.palette.get(), draw.nmcd.hdc);
        let (item, row) = (draw.nmcd.dwItemSpec as HTREEITEM, draw.nmcd.rc);
        if row.bottom <= row.top {
            return CDRF_SKIPDEFAULT as LRESULT;
        }
        let (part, name, about) = tree.about(item);
        let is_chosen = tree.next(TVGN_CARET, NONE) == Some(item);
        let is_hot = draw.nmcd.uItemState & CDIS_HOT != 0 && part != Part::Rest;
        let (back, front, muted) = match (is_chosen, is_hot) {
            (true, _) => (p.chosen, p.on_chosen, p.muted_on_chosen),
            (false, true) => (p.hover, p.text, p.muted),
            (false, false) => (p.back, p.text, p.muted),
        };
        paint::fill(dc, &row, p.back);
        let body = RECT {
            left: self.scale(TIGHT),
            bottom: row.bottom - 1,
            ..row
        };
        let window = tree.window.get();
        // SAFETY: a chamada só consulta.
        let has_focus = is_chosen && unsafe { GetFocus() } == window && paint::shows_focus(window);
        self.brush().body(dc, &body, back, has_focus, is_hot);
        if is_chosen {
            self.brush().bar(dc, &body);
        }
        // O nome fica onde o controle acha que ele está, senão a dica dos nomes cortados apareceria na hora errada.
        let Some(place) = tree.name_area(item) else {
            return CDRF_SKIPDEFAULT as LRESULT;
        };
        let symbol_at = place.left - self.scale(SYMBOL + TIGHT);
        let side = |left: i32| RECT {
            left,
            right: left + self.scale(SYMBOL),
            ..body
        };
        if about.cChildren != 0 {
            let is_open = about.state & TVIS_EXPANDED != 0;
            let arrow = if is_open { DOWN } else { NEXT };
            self.with_font(dc, 3, || {
                paint::symbol(
                    dc,
                    &side(symbol_at - self.scale(SYMBOL + TIGHT)),
                    arrow,
                    muted,
                );
            });
        }
        if let Some(symbol) = part.symbol() {
            self.with_font(dc, 2, || {
                paint::symbol(dc, &side(symbol_at), symbol, muted);
            });
        }
        let area = RECT {
            left: place.left + self.scale(TIGHT),
            right: body.right - self.scale(SMALL),
            ..body
        };
        let ink = Ink {
            text: if part == Part::Rest { muted } else { front },
            ..Ink::default()
        };
        self.with_font(dc, 0, || {
            paint::text(dc, &area, &to_utf16(name.as_bytes()), &[], ink);
        });
        CDRF_SKIPDEFAULT as LRESULT
    }

    /// As setas andam pelas pastas, e o controle cuida delas. Os atalhos valem como no resto da janela, menos os que mexem nos arquivos: um Delete aqui apagaria o que está escolhido na lista.
    pub fn tree_key(&self, message: &MSG, pressed: HotKey) -> bool {
        if !pressed.ctrl && !pressed.alt {
            match pressed.key {
                VK_TAB => {
                    self.next_stop(message.hwnd, pressed.shift);
                    return true;
                }
                VK_RETURN | VK_ESCAPE => {
                    let to = if pressed.key == VK_RETURN {
                        self.list
                    } else {
                        self.edit
                    };
                    // SAFETY: as janelas são nossas.
                    unsafe { SetFocus(to) };
                    return true;
                }
                // O controle abriria e fecharia níveis com elas, e o asterisco leria o disco inteiro. Aqui são letras, que vão para o campo.
                VK_ADD | VK_SUBTRACT | VK_MULTIPLY => {
                    // SAFETY: a mensagem é a que acabou de chegar.
                    unsafe { TranslateMessage(message) };
                    return true;
                }
                _ => {}
            }
        }
        match self.command_of(pressed) {
            None => return false,
            Some(Command::Act(_)) => {}
            Some(command) => self.press(command),
        }
        true
    }

    /// Se o ponto está na borda que muda a largura da árvore.
    pub fn is_on_tree_grip(&self, l: LPARAM) -> bool {
        self.tree_area().is_some_and(|area| {
            let grip = RECT {
                left: area.right - self.scale(SMALL),
                ..area
            };
            is_inside(&grip, l)
        })
    }

    pub fn start_tree_pull(&self, l: LPARAM) {
        if let Some(area) = self.tree_area() {
            self.tree.pull.set(Some(area.right - unpacked(l).x));
            // SAFETY: a janela é nossa, e o mouse é solto junto com o botão.
            unsafe { SetCapture(self.window) };
        }
    }

    pub fn pull_tree(&self, l: LPARAM) {
        let Some(from) = self.tree.pull.get() else {
            return;
        };
        let POINT { x, .. } = unpacked(l);
        let [_, pane] = self.flanks();
        let room = client_area(self.window).right - pane;
        let wide = fit(
            x + from,
            room,
            self.scale(TREE_LEAST),
            self.scale(LIST_LEAST),
        );
        let dpi = self.dpi.get() as i32;
        let width = (wide * 96 + dpi / 2) / dpi;
        if self.tree.width.replace(width) != width {
            self.arrange();
        }
    }

    /// O mouse foi solto, pela pessoa ou pelo Windows.
    pub fn tree_pulled(&self) {
        if self.tree.pull.take().is_some() {
            let width = self.tree.width.get();
            let changed = (width != TREE_WIDE).then_some(width as u32);
            super::warn_if(prefs::keep(SETTINGS, WIDTH, changed).is_err());
        }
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
        let result = DefSubclassProc(window, message, w, l);
        let app = &*(app as *const App);
        match message {
            WM_NCPAINT => app.cover_corner(window),
            WM_LBUTTONDOWN => app.click_branch(l),
            _ => {}
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEASTS: [i32; 3] = [TREE_LEAST, PANE_LEAST, LIST_LEAST];

    #[test]
    fn os_tres_dividem_a_janela_e_a_arvore_e_a_primeira_a_sair() {
        let sides = |room, tree, pane| share(room, tree, pane, LEASTS);
        assert_eq!(sides(1100, None, None), [0, 0]);
        assert_eq!(sides(1100, Some(240), None), [240, 0]);
        assert_eq!(sides(1100, Some(240), Some(320)), [240, 320]);
        assert_eq!(sides(1100, None, Some(900)), [0, 780]);
        // Quem foi puxado demais cede, e a lista fica com o mínimo dela.
        assert_eq!(sides(1100, Some(900), None), [780, 0]);
        assert_eq!(sides(1100, Some(900), Some(320)), [460, 320]);
        assert_eq!(sides(1100, Some(240), Some(900)), [160, 620]);
        // Na menor janela a árvore cabe com a lista, mas não com os dois.
        let least = LEAST_SIZE.0;
        assert_eq!(sides(least, Some(240), None), [240, 0]);
        assert_eq!(sides(least, Some(240), Some(200)), [0, 200]);
        for room in least..2000 {
            for (tree, pane) in [(Some(240), None), (Some(700), Some(320)), (None, Some(500))] {
                let [left, right] = sides(room, tree, pane);
                assert!(
                    room - left - right >= LIST_LEAST,
                    "{room}: {left} e {right}"
                );
                assert!(left == 0 || left >= TREE_LEAST);
                assert!(right == 0 || right >= PANE_LEAST);
            }
        }
        const { assert!(TREE_WIDE >= TREE_LEAST && MOST_WIDE as i32 > TREE_WIDE) };
    }

    #[test]
    fn linha_funda_rola_para_o_lado_ate_o_nome_aparecer() {
        assert_eq!(aside(10, 100, 200), 0);
        assert_eq!(aside(150, 260, 200), 60);
        // O nome não cabe inteiro, e o começo dele é que interessa.
        assert_eq!(aside(150, 900, 200), 150);
        // De volta a uma linha rasa, que ficou para trás à esquerda.
        assert_eq!(aside(-90, 40, 200), -90);
        assert_eq!(aside(-90, 900, 200), -90);
    }

    /// A árvore de verdade, numa janela que nunca aparece.
    fn paper(check: impl FnOnce(&Tree)) {
        // SAFETY: a janela é criada e destruída aqui.
        unsafe {
            let controls = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_TREEVIEW_CLASSES,
            };
            InitCommonControlsEx(&controls);
            let none = std::ptr::null_mut();
            let size = [0, 0, 300, 400];
            let window = CreateWindowExW(
                0,
                WC_TREEVIEWW,
                std::ptr::null(),
                STYLE,
                size[0],
                size[1],
                size[2],
                size[3],
                none,
                none,
                none,
                std::ptr::null(),
            );
            assert!(!window.is_null());
            let tree = Tree::default();
            tree.window.set(window);
            check(&tree);
            DestroyWindow(window);
        }
    }

    fn root(path: &str) -> Root {
        Root {
            path: path.to_owned(),
            label: format!("Disco {path}"),
            is_far: path.starts_with(r"\\"),
        }
    }

    fn branch(name: &str, opens: bool) -> Branch {
        Branch {
            name: name.to_owned(),
            opens,
        }
    }

    fn here(tree: &Tree, goal: &str) -> Option<HTREEITEM> {
        match tree.find(goal) {
            Step::Here(item) => Some(item),
            _ => None,
        }
    }

    #[test]
    fn caminho_sobe_pelas_linhas_e_a_busca_desce_por_ele() {
        paper(|tree| {
            let all = tree.insert(TVI_ROOT, TVI_LAST, Part::Everything, "Tudo", false);
            tree.put_roots(vec![root(r"C:\"), root(r"\\nas\fotos\")]);
            assert_eq!(tree.path(all), None);
            let disk = here(tree, r"c:\").unwrap();
            assert_eq!(tree.path(disk).as_deref(), Some(r"C:\"));
            // O nível ainda não foi lido.
            assert!(
                matches!(tree.find(r"C:\Meus arquivos\Fotos\"), Step::Open(item) if item == disk)
            );
            tree.put_level(
                disk,
                &[branch("Meus arquivos", true), branch("Vazia", false)],
                0,
            );
            let mine = here(tree, r"c:\MEUS arquivos\").unwrap();
            assert_eq!(tree.path(mine).as_deref(), Some(r"C:\Meus arquivos\"));
            assert!(
                matches!(tree.find(r"C:\Meus arquivos\Fotos\"), Step::Open(item) if item == mine)
            );
            tree.put_level(mine, &[branch("Fotos", false)], 0);
            let photos = here(tree, r"C:\Meus arquivos\Fotos\").unwrap();
            assert_eq!(
                tree.path(photos).as_deref(),
                Some(r"C:\Meus arquivos\Fotos\")
            );
            let far = here(tree, r"\\NAS\fotos\").unwrap();
            assert_eq!(tree.path(far).as_deref(), Some(r"\\nas\fotos\"));
            for goal in [r"C:\Vazia\a\", r"C:\Outra\", r"D:\", r"\\nas\outra\"] {
                assert!(matches!(tree.find(goal), Step::Nowhere), "{goal}");
            }
        });
    }

    #[test]
    fn disco_que_chega_entra_no_lugar_e_os_abertos_continuam_abertos() {
        paper(|tree| {
            tree.insert(TVI_ROOT, TVI_LAST, Part::Everything, "Tudo", false);
            tree.put_roots(vec![root(r"C:\"), root(r"F:\")]);
            let disk = here(tree, r"C:\").unwrap();
            tree.put_level(disk, &[branch("Fotos", false)], 0);
            tree.put_roots(vec![root(r"C:\"), root(r"D:\"), root(r"\\nas\fotos\")]);
            assert_eq!(here(tree, r"C:\"), Some(disk));
            assert!(here(tree, r"C:\Fotos\").is_some());
            let first = tree.next(TVGN_ROOT, NONE);
            let rows = std::iter::successors(first, |item| tree.next(TVGN_NEXT, *item));
            let rows: Vec<(Part, String)> = rows
                .map(|item| (tree.about(item).0, tree.about(item).1))
                .collect();
            let shown = [
                (Part::Everything, "Tudo".to_owned()),
                (Part::Disk, r"Disco C:\".to_owned()),
                (Part::Disk, r"Disco D:\".to_owned()),
                (Part::Far, r"Disco \\nas\fotos\".to_owned()),
            ];
            assert_eq!(rows, shown);
        });
    }

    #[test]
    fn nivel_grande_demais_diz_quantas_pastas_faltam() {
        paper(|tree| {
            tree.put_roots(vec![root(r"C:\")]);
            let disk = here(tree, r"C:\").unwrap();
            tree.put_level(disk, &[branch("Fotos", true)], 1200);
            let rows: Vec<Part> = tree.children(disk).map(|item| tree.about(item).0).collect();
            assert_eq!(rows, [Part::Folder, Part::Rest]);
            let last = tree.children(disk).last().unwrap();
            let line = tree.about(last).1;
            assert!(line.contains("200") && !line.contains('*'), "{line}");
            // Um nível que se mostrou vazio perde a seta.
            let photos = here(tree, r"C:\Fotos\").unwrap();
            tree.put_level(photos, &[], 0);
            assert_eq!(tree.about(photos).2.cChildren, 0);
        });
    }

    #[test]
    fn simbolos_da_arvore_existem_nas_duas_letras_do_windows() {
        let signs: Vec<u16> = Part::ALL.into_iter().filter_map(Part::symbol).collect();
        for name in SYMBOLS {
            let missing = missing(name, &[&signs[..], &[NEXT, DOWN]].concat());
            assert!(missing.is_empty(), "{name}: {missing:X?}");
        }
    }
}
