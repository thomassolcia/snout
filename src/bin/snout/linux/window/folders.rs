//! A árvore de discos e pastas à esquerda da lista. Escolher uma pasta escreve o caminho dela no campo de busca, e mexer no campo leva a árvore até a pasta que está escrita lá.
//!
//! Só existe enquanto o painel está aberto. As linhas que aparecem ficam numa lista só, cada uma com a profundidade dela, e o caminho se monta subindo por elas. Um nível é lido quando se abre e esquecido quando se fecha, então abrir de novo sempre mostra o que há no disco.

use super::super::branches::{self, Root};
use super::super::brush::{Brush, Ink};
use super::super::letters::letter;
use super::super::signs;
use super::typing::sym;
use super::*;
use crate::branches::{Branch, aside};
use crate::reader::fit;
use crate::within;
use snout::memory::give_back;
use std::ops::Range;

/// O que cada linha é.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// A primeira linha, que solta a busca.
    Everything,
    Home,
    Disk,
    Folder,
    /// A que diz quantas pastas não couberam no nível.
    Rest,
}

impl Part {
    fn symbol(self) -> Option<u16> {
        match self {
            Self::Everything => Some(sign::EVERYTHING),
            Self::Home => Some(signs::HOME),
            Self::Disk => Some(sign::DISK),
            Self::Folder => Some(sign::FOLDER),
            Self::Rest => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Line {
    /// Continua o mesmo enquanto ela existir, mesmo que outras entrem antes dela.
    pub id: u32,
    pub part: Part,
    pub name: String,
    pub depth: u16,
    /// Se há o que abrir, e se já está aberto.
    pub opens: bool,
    pub is_open: bool,
}

/// O que uma leitura trouxe.
#[derive(Debug)]
pub enum Arrival {
    Roots(Vec<Root>),
    /// A linha que se abriu, as pastas do nível e quantas ficaram de fora.
    Level(u32, Vec<Branch>, usize),
}

/// Onde está a pasta que se procura na árvore.
#[derive(Debug, PartialEq)]
enum Step {
    Here(usize),
    /// A última que já existe, e que precisa ser aberta para continuar.
    Open(usize),
    Nowhere,
}

#[derive(Debug, Default)]
pub struct Folders {
    pub lines: Vec<Line>,
    /// O caminho de cada linha por onde a árvore começa.
    roots: Vec<(u32, String)>,
    born: u32,
    chosen: Option<u32>,
    /// Quanto ela já rolou, em pontos, para baixo e para o lado.
    top: f64,
    left: i32,
    /// A pasta escrita no campo, e se a árvore ainda está abrindo os níveis até ela.
    goal: Option<String>,
    is_going: bool,
    /// As linhas cujas pastas estão sendo lidas.
    reading: Vec<u32>,
}

impl Folders {
    fn new() -> Self {
        let mut this = Self {
            is_going: true,
            ..Self::default()
        };
        let first = this.line(Part::Everything, text().all_folders.to_owned(), 0, false);
        this.lines.push(first);
        this
    }

    fn line(&mut self, part: Part, name: String, depth: u16, opens: bool) -> Line {
        self.born += 1;
        Line {
            id: self.born,
            part,
            name,
            depth,
            opens,
            is_open: false,
        }
    }

    fn at(&self, id: u32) -> Option<usize> {
        self.lines.iter().position(|line| line.id == id)
    }

    pub fn chosen(&self) -> Option<usize> {
        self.at(self.chosen?)
    }

    /// As linhas que estão dentro desta, em qualquer profundidade.
    fn inside(&self, at: usize) -> Range<usize> {
        let (start, depth) = (at + 1, self.lines[at].depth);
        let len = self.lines[start..].iter().position(|l| l.depth <= depth);
        start..len.map_or(self.lines.len(), |len| start + len)
    }

    fn parent(&self, at: usize) -> Option<usize> {
        let depth = self.lines[at].depth;
        self.lines[..at].iter().rposition(|line| line.depth < depth)
    }

    /// O caminho da pasta de uma linha. `None` na primeira, que é de todas.
    pub fn path(&self, at: usize) -> Option<String> {
        let (mut names, mut at) = (Vec::new(), at);
        loop {
            let line = &self.lines[at];
            if let Some((_, root)) = self.roots.iter().find(|(id, _)| *id == line.id) {
                let names = names.iter().rev().map(|name| format!("{name}/"));
                return Some(format!("{root}{}", names.collect::<String>()));
            }
            names.push(&line.name);
            at = self.parent(at)?;
        }
    }

    /// Tira as linhas de dentro desta. A marca que estava em alguma delas passa para esta.
    fn close(&mut self, at: usize) {
        let id = self.lines[at].id;
        let gone: Vec<Line> = self.lines.drain(self.inside(at)).collect();
        let is_gone = |id: &u32| gone.iter().any(|line| line.id == *id);
        self.reading.retain(|id| !is_gone(id));
        if self.chosen.as_ref().is_some_and(is_gone) {
            self.chosen = Some(id);
        }
        self.lines[at].is_open = false;
    }

    fn put_level(&mut self, id: u32, all: Vec<Branch>, left: usize) {
        // Uma linha que saiu da árvore durante a leitura já não está na espera.
        let Some(place) = self.reading.iter().position(|now| *now == id) else {
            return;
        };
        self.reading.swap_remove(place);
        let Some(at) = self.at(id) else { return };
        let has_any = !all.is_empty();
        (self.lines[at].opens, self.lines[at].is_open) = (has_any, has_any);
        let depth = self.lines[at].depth + 1;
        let mut new = Vec::with_capacity(all.len() + 1);
        for Branch { name, opens } in all {
            new.push(self.line(Part::Folder, name, depth, opens));
        }
        if left > 0 {
            let line = text().more_folders.replace('*', &line::number(left as u64));
            new.push(self.line(Part::Rest, line, depth, false));
        }
        self.lines.splice(at + 1..at + 1, new);
    }

    /// Acerta os começos sem fechar os que continuam ali.
    fn put_roots(&mut self, new: Vec<Root>) {
        let old = std::mem::take(&mut self.roots);
        let mut now = vec![self.lines[0].clone()];
        for root in new {
            let same = old.iter().find(|(_, path)| *path == root.path);
            if let Some(at) = same.and_then(|(id, _)| self.at(*id)) {
                now.extend(self.lines[at..self.inside(at).end].iter().cloned());
                self.roots.push((self.lines[at].id, root.path));
                continue;
            }
            let part = if root.is_home { Part::Home } else { Part::Disk };
            let line = self.line(part, root.label, 0, true);
            self.roots.push((line.id, root.path));
            now.push(line);
        }
        self.lines = now;
        let lines = &self.lines;
        self.reading
            .retain(|id| lines.iter().any(|line| line.id == *id));
        self.chosen = self.chosen().and(self.chosen);
    }

    fn find(&self, goal: &str) -> Step {
        // A pasta da pessoa está dentro da raiz, e o começo mais comprido é o mais perto.
        let roots = self.roots.iter().filter(|(_, path)| goal.starts_with(path));
        let root = roots.max_by_key(|(_, path)| path.len());
        let Some((Some(mut at), path)) = root.map(|(id, path)| (self.at(*id), path)) else {
            return Step::Nowhere;
        };
        for name in goal[path.len()..].split('/').filter(|n| !n.is_empty()) {
            if !self.lines[at].is_open {
                return if self.lines[at].opens {
                    Step::Open(at)
                } else {
                    Step::Nowhere
                };
            }
            let depth = self.lines[at].depth + 1;
            let is_this =
                |line: &Line| line.depth == depth && line.part == Part::Folder && line.name == name;
            let inside = self.inside(at);
            let next = self.lines[inside.clone()].iter().position(is_this);
            match next {
                Some(next) => at = inside.start + next,
                None => return Step::Nowhere,
            }
        }
        Step::Here(at)
    }

    /// A linha a `by` desta, pulando a que só diz quantas faltam.
    fn walk(&self, by: i64) -> Option<usize> {
        let last = self.lines.len() as i64 - 1;
        let Some(now) = self.chosen() else {
            return Some(0);
        };
        let mut to = (now as i64).saturating_add(by).clamp(0, last);
        while self.lines[to as usize].part == Part::Rest {
            to += if by < 0 { -1 } else { 1 };
            if to > last {
                return None;
            }
        }
        (to as usize != now).then_some(to as usize)
    }
}

impl Window {
    /// Abre ou fecha o painel, conforme o que a pessoa escolheu.
    pub(super) fn show_folders(&mut self) {
        let is_on = self.tastes.has(Taste::Folders) && self.suits(Command::Taste(Taste::Folders));
        if is_on == self.folders.is_some() {
            return;
        }
        self.folders = is_on.then(Folders::new);
        self.is_dirty = true;
        self.place();
        if is_on {
            self.reread_roots();
            self.follow_folders();
        } else {
            give_back();
        }
    }

    fn read_folders(&self, job: impl FnOnce() -> Arrival + Send + 'static) {
        let post = self.post.clone();
        std::thread::spawn(move || post.send(News::Folders(job())));
    }

    /// Procura de novo por onde a árvore começa, porque um pendrive pode ter chegado ou saído.
    pub(super) fn reread_roots(&self) {
        if self.folders.is_some() {
            self.read_folders(|| Arrival::Roots(branches::roots()));
        }
    }

    /// Põe na árvore o que uma leitura trouxe.
    pub(super) fn grown(&mut self, arrival: Arrival) {
        let Some(tree) = &mut self.folders else {
            return;
        };
        match arrival {
            Arrival::Roots(all) => tree.put_roots(all),
            Arrival::Level(id, all, left) => tree.put_level(id, all, left),
        }
        let is_going = tree.is_going;
        self.is_dirty = true;
        self.hold_folders();
        if is_going {
            self.reveal_folder();
        }
        if self.over == Some(0) {
            self.look();
        }
    }

    /// Leva a árvore até a pasta que o campo diz agora.
    pub(super) fn follow_folders(&mut self) {
        // Com o campo inteiro sendo uma expressão, um caminho ali é só um pedaço dela.
        let is_regex = self.settings.manners.has(Manner::Regex);
        let Some(tree) = &mut self.folders else {
            return;
        };
        let goal = within::folder(&self.asked).filter(|_| !is_regex);
        if tree.is_going || !within::is_same(goal.as_deref(), tree.goal.as_deref()) {
            tree.goal = goal;
            self.reveal_folder();
        }
    }

    fn reveal_folder(&mut self) {
        let Some(tree) = &mut self.folders else {
            return;
        };
        let step = match &tree.goal {
            None => Step::Here(0),
            // Os discos ainda não chegaram.
            Some(_) if tree.roots.is_empty() => return tree.is_going = true,
            Some(goal) => tree.find(goal),
        };
        tree.is_going = matches!(step, Step::Open(_));
        self.is_dirty = true;
        match step {
            Step::Here(at) => {
                tree.chosen = Some(tree.lines[at].id);
                self.bring_folder(at);
            }
            // Marcar outra pasta diria que a busca está presa nela.
            Step::Nowhere => tree.chosen = None,
            Step::Open(at) => self.open_folder(at),
        }
    }

    /// Pede as pastas de dentro de uma linha, se elas já não estiverem a caminho.
    fn open_folder(&mut self, at: usize) {
        let Some(tree) = &mut self.folders else {
            return;
        };
        let Line {
            id, opens, is_open, ..
        } = tree.lines[at];
        if !opens || is_open || tree.reading.contains(&id) {
            return;
        }
        if let Some(path) = tree.path(at) {
            tree.reading.push(id);
            self.read_folders(move || {
                let (all, left) = branches::read(&path);
                Arrival::Level(id, all, left)
            });
        }
    }

    pub(super) fn toggle_folder(&mut self, at: usize) {
        let Some(tree) = &mut self.folders else {
            return;
        };
        if tree.lines[at].is_open {
            tree.close(at);
            // Fechada no meio do caminho, ela não pode se abrir de novo sozinha.
            tree.is_going = false;
            self.is_dirty = true;
            self.hold_folders();
        } else {
            self.open_folder(at);
        }
    }

    /// A pessoa escolheu uma pasta: o limite antigo sai do campo e o novo entra.
    pub(super) fn pick_folder(&mut self, at: usize) {
        let Some(tree) = &mut self.folders else {
            return;
        };
        if tree.lines[at].part == Part::Rest {
            return;
        }
        let folder = tree.path(at);
        let (search, manners) = within::held(&self.asked, self.settings.manners, folder.as_deref());
        tree.chosen = Some(tree.lines[at].id);
        (tree.goal, tree.is_going) = (folder, false);
        self.settings.manners = manners;
        self.bring_folder(at);
        self.field.write(&search);
        self.slide_field();
        self.search();
    }

    /// Um clique na linha que já estava marcada só busca de novo se a busca estiver presa em outro lugar.
    pub(super) fn click_folder(&mut self, at: usize) {
        self.focus = Focus::Folders;
        let Some(tree) = &self.folders else { return };
        let is_same = within::is_same(tree.path(at).as_deref(), tree.goal.as_deref());
        if tree.chosen() != Some(at) || !is_same {
            self.pick_folder(at);
        }
    }

    /// Uma tecla com o teclado na árvore. Devolve se ela era daqui.
    pub(super) fn key_in_folders(&mut self, key: &Pressed) -> bool {
        let Some(tree) = &self.folders else {
            return false;
        };
        if self.focus != Focus::Folders || key.ctrl || key.alt {
            return false;
        }
        let page = i64::from((self.places.tree.h / self.px(ROW) - 1).max(1));
        let now = tree.chosen();
        let to = match key.sym {
            sym::UP => tree.walk(-1),
            sym::DOWN => tree.walk(1),
            sym::PAGE_UP => tree.walk(-page),
            sym::PAGE_DOWN => tree.walk(page),
            sym::HOME => tree.walk(i64::MIN / 2),
            sym::END => tree.walk(i64::MAX / 2),
            sym::LEFT => match now {
                Some(at) if tree.lines[at].is_open => {
                    self.toggle_folder(at);
                    return true;
                }
                Some(at) => tree.parent(at),
                None => Some(0),
            },
            sym::RIGHT => match now {
                Some(at) if tree.lines[at].is_open => tree.walk(1),
                Some(at) => {
                    self.open_folder(at);
                    return true;
                }
                None => Some(0),
            },
            sym::ENTER => {
                self.focus = Focus::List;
                return true;
            }
            sym::ESC => {
                self.focus = Focus::Field;
                return true;
            }
            _ => return false,
        };
        if let Some(to) = to {
            self.pick_folder(to);
        }
        true
    }

    // O lugar e o desenho.

    pub fn has_folders(&self) -> bool {
        self.folders.is_some()
    }

    /// Segura a rolagem dentro da árvore. Sem lugar para ela na janela, o teclado volta ao campo.
    pub fn hold_folders(&mut self) {
        if self.places.tree.w == 0 && self.focus == Focus::Folders {
            self.focus = Focus::Field;
        }
        let (high, row) = (f64::from(self.places.tree.h), f64::from(self.px(ROW)));
        if let Some(tree) = &mut self.folders {
            let whole = tree.lines.len() as f64 * row;
            tree.top = tree.top.clamp(0.0, (whole - high).max(0.0));
        }
    }

    /// Rola até a linha aparecer, também para o lado: uma pasta funda ficaria marcada sem ninguém ver qual é.
    fn bring_folder(&mut self, at: usize) {
        let row = f64::from(self.px(ROW));
        let (start, end) = self.folder_ends(at);
        let room = self.folder_room();
        let high = f64::from(self.places.tree.h);
        let Some(tree) = &mut self.folders else {
            return;
        };
        let y = at as f64 * row;
        tree.top = tree.top.clamp((y + row - high).max(0.0), y);
        tree.left += aside(start, end, room);
        self.hold_folders();
    }

    /// De onde até onde vai uma linha, contando a seta e o símbolo, a partir da borda da árvore.
    fn folder_ends(&self, at: usize) -> (i32, i32) {
        let Some(tree) = &self.folders else {
            return (0, 0);
        };
        let line = &tree.lines[at];
        let size = letter(self.zoom, LIST_TEXT);
        let wide = self.letters.borrow_mut().measure(&line.name, size).wide();
        let start = self.px(TIGHT) + i32::from(line.depth) * self.px(INDENT) - tree.left;
        let lead = self.px(SYMBOL + TIGHT) * 2;
        (start, start + lead + wide.ceil() as i32)
    }

    /// A largura em que os nomes aparecem.
    fn folder_room(&self) -> i32 {
        self.folder_area(0).w - self.px(SMALL)
    }

    /// O corpo de uma linha.
    fn folder_area(&self, at: usize) -> Area {
        let (all, row) = (self.places.tree, self.px(ROW));
        let top = self.folders.as_ref().map_or(0.0, |tree| tree.top);
        let y = f64::from(all.y) + at as f64 * f64::from(row) - top;
        let tracks = if self.folders_thumb().is_some() { 2 } else { 1 };
        let tight = self.px(TIGHT);
        let wide = all.w - tight - self.px(SMALL) * tracks;
        Area::new(all.x + tight, y as i32, wide, row - self.px(HAIR))
    }

    /// Por onde a árvore rola, ao lado da borda que se puxa.
    pub(super) fn folders_track(&self) -> Area {
        let (all, wide) = (self.places.tree, self.px(SMALL));
        Area::new(all.right() - wide * 2, all.y, wide, all.h)
    }

    pub(super) fn folders_thumb(&self) -> Option<Area> {
        let (tree, track) = (self.folders.as_ref()?, self.folders_track());
        let whole = tree.lines.len() as f64 * f64::from(self.px(ROW));
        let page = f64::from(track.h);
        if whole <= page || track.h == 0 {
            return None;
        }
        let high = (page * page / whole).max(f64::from(self.px(ROW))).min(page);
        let y = (page - high) * tree.top / (whole - page);
        let wide = self.px(SCROLL);
        let x = track.x + (track.w - wide) / 2;
        Some(Area::new(x, track.y + y as i32, wide, high as i32))
    }

    pub(super) fn drag_folders(&mut self) {
        let (Some(thumb), track) = (self.folders_thumb(), self.folders_track()) else {
            return;
        };
        let room = f64::from(track.h - thumb.h).max(1.0);
        let at = f64::from(self.mouse.1 - self.grab) - f64::from(track.y);
        let row = f64::from(self.px(ROW));
        if let Some(tree) = &mut self.folders {
            let whole = tree.lines.len() as f64 * row - f64::from(track.h);
            tree.top = (at / room).clamp(0.0, 1.0) * whole;
        }
        self.is_dirty = true;
    }

    /// A borda da direita, que muda a largura da árvore.
    pub(super) fn drag_folders_grip(&mut self) {
        let room = self.dots().0 - self.places.pane.w;
        let wanted = (self.mouse.0 + self.grab) as i32;
        let wide = fit(wanted, room, self.px(TREE_LEAST), self.px(LIST_LEAST));
        let zoom = self.zoom as i32;
        self.settings.tree = (wide * 120 + zoom / 2) / zoom;
        self.is_dirty = true;
    }

    /// Se o mouse está em cima da árvore, que rola separada da lista.
    pub(super) fn is_on_folders(&self) -> bool {
        self.places.tree.has(self.mouse.0, self.mouse.1)
    }

    pub(super) fn roll_folders(&mut self, lines: f32) {
        let by = f64::from(lines) * f64::from(self.px(ROW));
        if let Some(tree) = &mut self.folders {
            tree.top += by;
        }
        self.hold_folders();
        self.is_dirty = true;
        self.look();
    }

    pub(super) fn slide_folders(&mut self, lines: f32) {
        let count = self.folders.as_ref().map_or(0, |tree| tree.lines.len());
        let widest = (0..count).map(|at| self.folder_ends(at).1).max();
        let (by, room) = ((lines * self.px(ROW) as f32) as i32, self.folder_room());
        if let Some(tree) = &mut self.folders {
            let most = widest.unwrap_or(0) + tree.left - room;
            tree.left = (tree.left + by).clamp(0, most.max(0));
        }
        self.is_dirty = true;
    }

    pub(super) fn folders_spot(&self, x: f32, y: f32) -> Option<Spot> {
        let (tree, all) = (self.folders.as_ref()?, self.places.tree);
        if !all.has(x, y) {
            return None;
        }
        if x >= (all.right() - self.px(SMALL)) as f32 {
            return Some(Spot::TreeGrip);
        }
        if self.folders_thumb().is_some() && self.folders_track().has(x, y) {
            return Some(Spot::TreeTrack);
        }
        let row = f64::from(self.px(ROW));
        let at = ((f64::from(y) - f64::from(all.y) + tree.top) / row) as usize;
        let Some(line) = tree.lines.get(at).filter(|line| line.part != Part::Rest) else {
            return Some(Spot::Ground);
        };
        let start = (all.x + self.folder_ends(at).0) as f32;
        let is_arrow = line.opens && (start..start + self.px(SYMBOL) as f32).contains(&x);
        Some(if is_arrow {
            Spot::Twig(at)
        } else {
            Spot::Branch(at)
        })
    }

    /// Se o nome desta linha não aparece inteiro, e por isso precisa de uma dica.
    pub(super) fn is_folder_cut(&self, at: usize) -> bool {
        let (start, end) = self.folder_ends(at);
        start < 0 || end > self.folder_room()
    }

    pub(super) fn folder_tip(&self, at: usize) -> Vec<String> {
        let tree = self.folders.as_ref();
        let Some((tree, line)) = tree.and_then(|tree| Some((tree, tree.lines.get(at)?))) else {
            return Vec::new();
        };
        let path = tree.path(at);
        [line.name.clone()].into_iter().chain(path).collect()
    }

    /// As linhas que aparecem agora.
    pub(super) fn seen_folders(&self) -> Range<usize> {
        let Some(tree) = &self.folders else {
            return 0..0;
        };
        let row = f64::from(self.px(ROW));
        let first = (tree.top / row) as usize;
        let last = (tree.top + f64::from(self.places.tree.h)) / row;
        first..(last.ceil() as usize).min(tree.lines.len())
    }

    /// Onde está na tela o que se diz a um leitor de tela sobre uma linha.
    pub(super) fn folder_place(&self, at: usize) -> Area {
        self.real(self.folder_area(at))
    }

    pub fn draw_folders(&self, b: &mut Brush) {
        let (p, all) = (b.p, self.places.tree);
        let Some(tree) = self.folders.as_ref().filter(|_| all.w > 0) else {
            return;
        };
        let clip = std::mem::replace(&mut b.canvas.clip, all);
        b.canvas.fill(all, p.back);
        let chosen = tree.chosen();
        for at in self.seen_folders() {
            let line = &tree.lines[at];
            let body = self.folder_area(at);
            let is_chosen = chosen == Some(at);
            let is_hot = [Spot::Branch(at), Spot::Twig(at)].contains(&self.hover);
            let (front, muted) = match (is_chosen, line.part) {
                (true, _) => (p.on_chosen, p.muted_on_chosen),
                (false, Part::Rest) => (p.muted, p.muted),
                (false, _) => (p.text, p.muted),
            };
            if is_chosen || is_hot {
                b.round(body, ROUND, if is_chosen { p.chosen } else { p.hover });
            }
            if is_chosen {
                let inset = b.px(SMALL);
                let bar = Area::new(body.x, body.y + inset, b.px(BAR), body.h - inset * 2);
                b.round(bar, THICK, p.accent);
                if self.has_focus(Focus::Folders) {
                    b.outline(body, ROUND, HAIR, p.accent);
                }
            }
            b.canvas.clip = Area {
                y: all.y,
                h: all.h,
                ..body
            };
            let (side, step) = (b.px(SYMBOL), b.px(SYMBOL + TIGHT));
            let arrow = Area {
                x: all.x + b.px(TIGHT) + i32::from(line.depth) * b.px(INDENT) - tree.left,
                w: side,
                ..body
            };
            if line.opens {
                let symbol = if line.is_open { DOWN } else { NEXT };
                b.sign(arrow, SYMBOL_SMALL, symbol, muted);
            }
            let place = Area {
                x: arrow.x + step,
                ..arrow
            };
            if let Some(symbol) = line.part.symbol() {
                b.sign(place, SYMBOL, symbol, muted);
            }
            let x = place.x + step + b.px(TIGHT);
            let words = Area {
                x,
                w: body.right() - b.px(TIGHT) - x,
                ..body
            };
            if words.w > 0 {
                b.line(&line.name, words, Ink::new(LIST_TEXT, front));
            }
            b.canvas.clip = all;
        }
        let edge = [self.hover, self.pressed].contains(&Spot::TreeGrip);
        let edge = if edge { p.muted } else { p.line };
        let hair = b.hair();
        let line = Area::new(all.right() - hair, all.y, hair, all.h);
        b.canvas.fill(line, edge);
        if let Some(thumb) = self.folders_thumb() {
            let is_on = [self.hover, self.pressed].contains(&Spot::TreeTrack);
            b.round(thumb, SCROLL / 2, if is_on { p.muted } else { p.line });
        }
        b.canvas.clip = clip;
    }
}
