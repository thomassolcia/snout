//! O que cada tecla faz, conforme o lugar em que o teclado está.

use super::*;

pub(super) use super::super::strokes::sym;
use super::super::strokes::{Stroke, common};

/// A combinação escrita como nos menus.
pub(super) fn spelled(key: &Pressed) -> String {
    Stroke::of(key).map_or_else(String::new, Stroke::short)
}

impl Window {
    pub(super) fn key(&mut self, key: u32) {
        let Some(mut pressed) = self.keys.press(key) else {
            return;
        };
        pressed.sym = common(pressed.sym);
        self.is_alt_alone = sym::ALT.contains(&pressed.sym) && !pressed.ctrl && !pressed.shift;
        self.held = Held {
            ctrl: pressed.ctrl,
            shift: pressed.shift,
        };
        self.is_dirty = true;
        self.tip = None;
        // Um menu pode ter saído de uma tela, e fica por cima dela.
        if !self.menus.is_empty() {
            self.key_in_menu(&pressed);
        } else if self.panel.is_some() {
            self.key_in_panel(&pressed);
        } else if self.naming.is_some() {
            self.key_in_name(&pressed);
        } else if self.title_at.is_some() {
            self.key_in_bar(&pressed);
        } else {
            self.key_in_window(&pressed);
        }
        self.hints.is_typing = false;
        self.check_hints();
    }

    pub(super) fn key_in_panel(&mut self, key: &Pressed) {
        if self.panel.as_ref().is_some_and(Panel::is_key) && self.key_in_combo(key) {
            return;
        }
        if self.key_in_form(key) {
            return;
        }
        let Some(panel) = &mut self.panel else { return };
        match key.sym {
            sym::ESC => self.leave_panel(),
            sym::TAB if !key.shift => panel.step(true),
            sym::DOWN | sym::RIGHT => panel.step(true),
            sym::TAB | sym::BACK_TAB | sym::UP | sym::LEFT => panel.step(false),
            sym::PAGE_DOWN => panel.roll(self.places.list.h / 2),
            sym::PAGE_UP => panel.roll(-self.places.list.h / 2),
            sym::ENTER | sym::SPACE => {
                if let Some(answer) = panel.chosen() {
                    self.answer(answer);
                }
            }
            _ => {}
        }
        if self.is_in_form() {
            self.typed = Instant::now();
            self.slide_field();
        }
    }

    /// O próximo título da barra, dando a volta.
    pub(super) fn beside(at: usize, is_right: bool) -> usize {
        let count = menu::BAR.len();
        if is_right {
            (at + 1) % count
        } else {
            (at + count - 1) % count
        }
    }

    pub(super) fn key_in_menu(&mut self, key: &Pressed) {
        let layer = self.menus.len();
        let zoom = self.zoom;
        self.has_menu_keys = true;
        self.stale[layer - 1] = true;
        self.linger = None;
        let popup = &mut self.menus[layer - 1];
        match key.sym {
            sym::ESC if layer > 1 => self.leave_menus(layer - 1),
            sym::ESC => self.close_menus(),
            sym::DOWN | sym::TAB => {
                popup.step(true);
                popup.follow(zoom);
            }
            sym::UP | sym::BACK_TAB => {
                popup.step(false);
                popup.follow(zoom);
            }
            sym::HOME | sym::END => {
                popup.at = None;
                popup.step(key.sym == sym::HOME);
                popup.follow(zoom);
            }
            sym::LEFT if layer > 1 => self.leave_menus(layer - 1),
            sym::LEFT | sym::RIGHT => {
                if key.sym == sym::RIGHT && self.open_inside() {
                    return;
                }
                if let Source::Bar(at) = self.source {
                    self.open_bar(Self::beside(at, key.sym == sym::RIGHT));
                }
            }
            sym::ENTER | sym::SPACE => self.take_piece(),
            sym if sym::ALT.contains(&sym) || sym == sym::F10 => {
                self.is_alt_alone = false;
                self.close_menus();
            }
            sym => {
                let letter = char::from_u32(sym).filter(|_| sym < 0x100);
                let letter = key.text.chars().next().or(letter);
                let letter = letter.and_then(|c| c.to_lowercase().next());
                if let Some((at, is_only)) = letter.and_then(|letter| popup.find(letter)) {
                    popup.at = Some(at);
                    popup.follow(zoom);
                    if is_only {
                        self.take_piece();
                    }
                }
            }
        }
    }

    /// O teclado está num título da barra, ainda sem menu aberto.
    pub(super) fn key_in_bar(&mut self, key: &Pressed) {
        let Some(at) = self.title_at else { return };
        self.has_menu_keys = true;
        match key.sym {
            sym::LEFT | sym::RIGHT => {
                self.title_at = Some(Self::beside(at, key.sym == sym::RIGHT));
            }
            sym::DOWN | sym::UP | sym::ENTER | sym::SPACE => self.open_bar(at),
            sym::ESC | sym::F10 | sym::TAB => self.title_at = None,
            sym if sym::ALT.contains(&sym) => {
                (self.title_at, self.is_alt_alone) = (None, false);
            }
            sym => {
                self.title_at = None;
                if !self.open_by_letter(sym) {
                    self.title_at = Some(at);
                }
            }
        }
    }

    /// Abre o menu da barra que tem esta letra.
    pub(super) fn open_by_letter(&mut self, sym: u32) -> bool {
        let letter = char::from_u32(sym).and_then(|c| c.to_lowercase().next());
        let has = |title: &str| {
            let (title, at) = shown(title);
            let own = at.and_then(|at| title[at..].chars().next());
            own.and_then(|c| c.to_lowercase().next()) == letter
        };
        let found = text().bar.iter().position(|title| has(title));
        if let Some(at) = found.filter(|_| letter.is_some()) {
            self.has_menu_keys = true;
            self.open_bar(at);
        }
        found.is_some()
    }

    pub(super) fn key_in_window(&mut self, key: &Pressed) {
        let rows = self.places.list.h / self.places.flow.high.max(1);
        // Nos detalhes uma linha da página anterior continua à vista. Na grade, com poucas fileiras, isso seria metade do caminho.
        let page = i64::from(if self.is_grid() { rows } else { rows - 1 }.max(1));
        let is_in_list = self.focus == Focus::List;
        if self.key_in_hints(key) {
            return;
        }
        // Uma tecla que a pessoa deu a um comando vem antes do que ela faria sozinha. As que são da janela e as de escrever nunca são de um.
        if let Some(command) = self.command_in_window(key) {
            return self.run(command);
        }
        if self.read_page().is_some() && self.key_in_page(key) {
            return;
        }
        if self.key_in_folders(key) {
            return;
        }
        match key.sym {
            sym::F10 if key.shift => return self.key_menu(),
            sym::MENU => return self.key_menu(),
            sym::F10 => return self.title_at = Some(0),
            sym::DOWN if key.alt => {
                self.has_menu_keys = true;
                return self.open_past();
            }
            sym::UP => return self.climb(-1),
            sym::DOWN => return self.climb(1),
            sym::PAGE_UP => return self.climb(-page),
            sym::PAGE_DOWN => return self.climb(page),
            sym::LEFT if is_in_list && self.is_grid() => return self.walk(-1),
            sym::RIGHT if is_in_list && self.is_grid() => return self.walk(1),
            sym::HOME if is_in_list || key.ctrl => return self.walk(i64::MIN / 2),
            sym::END if is_in_list || key.ctrl => return self.walk(i64::MAX / 2),
            sym::TAB | sym::BACK_TAB => {
                return self.pass(key.shift || key.sym == sym::BACK_TAB);
            }
            sym::ESC => return self.escape(),
            sym::LEFT | sym::RIGHT if self.focus == Focus::Tabs => {
                return self.step_tab(key.sym == sym::RIGHT);
            }
            sym::LEFT | sym::RIGHT if self.focus == Focus::Filters => {
                return self.next_filter(key.sym == sym::RIGHT);
            }
            _ => {}
        }
        if self.key_in_field(key) {
            return;
        }
        // Nos filtros não há o que marcar, e quem aperta isto quer o que está escrito.
        if spelled(key) == "Ctrl+A" && !is_in_list {
            return self.edit(Typing::All);
        }
        if key.sym == sym::SPACE && is_in_list {
            if let Some(at) = self.choice.now.focus {
                self.choice.flip(at);
                self.settle();
            }
            return;
        }
        if key.alt && !key.ctrl {
            self.open_by_letter(key.sym);
        }
    }

    /// O comando desta tecla, se ela não for do texto que está em foco.
    fn command_in_window(&self, key: &Pressed) -> Option<Command> {
        let stroke = Stroke::of(key)?;
        let command = self.strokes.command_of(stroke)?;
        let is_in_list = self.focus == Focus::List;
        let has_mark = match self.read_page() {
            Some(page) => !page.field.marked().is_empty(),
            None => self.focus == Focus::Field && !self.field.marked().is_empty(),
        };
        if !is_in_list && stroke.is_text(has_mark, false) {
            return None;
        }
        // Excluir só vale com o teclado na lista. Nos filtros, uma tecla distraída apagaria um arquivo.
        let is_risky = matches!(command, Command::Act(Action::Delete | Action::Erase));
        // Na árvore elas falariam do que está escolhido na lista, e não da pasta marcada ali.
        if self.focus == Focus::Folders && matches!(command, Command::Act(_)) {
            return None;
        }
        // As ações dizem sozinhas por que não dá, e o resto apagado no menu também fica apagado aqui.
        let can = matches!(command, Command::Act(_)) || self.state(command).0;
        (can && self.has(command) && (is_in_list || !is_risky)).then_some(command)
    }

    /// As teclas de quem está escrevendo. Escrever leva para o campo, de onde quer que se esteja.
    pub(super) fn key_in_field(&mut self, key: &Pressed) -> bool {
        if !key.text.is_empty() && !(key.sym == sym::SPACE && self.focus == Focus::List) {
            self.focus = Focus::Field;
            self.field.put(&key.text);
            self.hints.is_typing = true;
            self.wrote();
            return true;
        }
        // Apagar também é digitar, e o que ficou pode ser o começo de outra busca.
        self.hints.is_typing = key.sym == sym::BACK;
        self.focus == Focus::Field && self.key_in_text(key)
    }

    /// As teclas que andam, apagam e copiam, no campo em que se escreve.
    pub(super) fn key_in_text(&mut self, key: &Pressed) -> bool {
        let field = self.pen_mut();
        let has_mark = !field.marked().is_empty();
        match key.sym {
            sym::HOME => field.go(0, key.shift),
            sym::END => field.go(field.text.len(), key.shift),
            sym::LEFT | sym::RIGHT => field.walk(key.sym == sym::RIGHT, key.shift, key.ctrl),
            sym::BACK if key.ctrl => field.erase(field.word()),
            sym::BACK => field.erase(field.before()),
            sym::DEL => field.erase(field.after()),
            // Com um trecho marcado, copiar é dele. Sem nenhum, é do item escolhido na lista.
            _ => {
                let typing = match spelled(key).as_str() {
                    "Ctrl+Z" => Typing::Undo,
                    "Ctrl+V" => Typing::Paste,
                    "Ctrl+X" if has_mark => Typing::Cut,
                    "Ctrl+C" if has_mark => Typing::Copy,
                    _ => return false,
                };
                self.edit(typing);
                return true;
            }
        }
        self.wrote();
        true
    }

    /// O menu do botão direito, pedido pelo teclado.
    pub(super) fn key_menu(&mut self) {
        self.has_menu_keys = true;
        match self.focus {
            Focus::List if !self.choice.is_empty() => {
                let from = self.row_area();
                self.open_beside(menu::ITEM, Some(from));
            }
            Focus::List => self.open_beside(menu::BACKGROUND, Some(self.row_area())),
            Focus::Tabs => {
                let from = self.places.tabs.get(self.shelf.at).copied();
                self.open_beside(menu::WINDOWS, from);
            }
            Focus::Filters | Focus::Folders => {}
            Focus::Pane => {
                let from = self.page_menu_area();
                self.open_beside(menu::READING, Some(from));
            }
            Focus::Field => {
                let x = self.caret(self.field.caret) as i32;
                let from = Area {
                    x,
                    w: 1,
                    ..self.places.typed
                };
                self.open_beside(menu::WRITING, Some(from));
            }
        }
    }

    pub(super) fn pass(&mut self, is_back: bool) {
        let mut all = vec![Focus::Field, Focus::List];
        if self.settings.has_filters {
            all.insert(1, Focus::Filters);
        }
        if self.places.tree.w > 0 {
            all.insert(all.len() - 1, Focus::Folders);
        }
        if self.shelf.count() > 1 {
            all.insert(0, Focus::Tabs);
        }
        if self.pane.page.is_some() {
            all.push(Focus::Pane);
        }
        let at = all
            .iter()
            .position(|focus| *focus == self.focus)
            .unwrap_or(0);
        let step = if is_back { all.len() - 1 } else { 1 };
        self.focus = all[(at + step) % all.len()];
        if self.focus == Focus::List && self.choice.now.focus.is_none() && self.view.total > 0 {
            self.choice.now.focus = Some(0);
        }
        self.typed = Instant::now();
    }

    pub(super) fn next_filter(&mut self, is_right: bool) {
        let last = text().filters.len() - 1;
        let at = menu::filter_place(self.kind);
        let to = if is_right {
            (at + 1).min(last)
        } else {
            at.saturating_sub(1)
        };
        self.only_kind(to.checked_sub(1).map(|at| Kind::ALL[at]));
    }

    /// Limpa a busca, depois o filtro, e por fim fecha a aba, que pode ser a última.
    pub(super) fn escape(&mut self) {
        if !self.field.text.is_empty() {
            self.write("");
        } else if self.kind.is_some() {
            self.only_kind(None);
        } else {
            self.close_tab(self.shelf.at);
        }
    }
}
