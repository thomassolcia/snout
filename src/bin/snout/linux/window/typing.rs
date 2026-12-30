//! O que cada tecla faz, conforme o lugar em que o teclado está.

use super::*;

/// Os números das teclas que não são letras, os mesmos em todo teclado.
pub(in super::super) mod sym {
    pub const BACK: u32 = 0xFF08;
    pub const TAB: u32 = 0xFF09;
    pub const ENTER: u32 = 0xFF0D;
    pub const ESC: u32 = 0xFF1B;
    pub const HOME: u32 = 0xFF50;
    pub const LEFT: u32 = 0xFF51;
    pub const UP: u32 = 0xFF52;
    pub const RIGHT: u32 = 0xFF53;
    pub const DOWN: u32 = 0xFF54;
    pub const PAGE_UP: u32 = 0xFF55;
    pub const PAGE_DOWN: u32 = 0xFF56;
    pub const END: u32 = 0xFF57;
    pub const MENU: u32 = 0xFF67;
    pub const F1: u32 = 0xFFBE;
    pub const F5: u32 = 0xFFC2;
    pub const F10: u32 = 0xFFC7;
    pub const F12: u32 = 0xFFC9;
    pub const ALT: [u32; 2] = [0xFFE9, 0xFFEA];
    pub const DEL: u32 = 0xFFFF;
    pub const BACK_TAB: u32 = 0xFE20;
    pub const SPACE: u32 = 0x20;
}

/// O teclado numérico manda números próprios, que aqui valem o mesmo que os outros.
fn common(sym: u32) -> u32 {
    match sym {
        0xFF8D => sym::ENTER,
        0xFF95..=0xFF98 => sym - 0xFF95 + sym::HOME,
        0xFF99 => sym::DOWN,
        0xFF9A => sym::PAGE_UP,
        0xFF9B => sym::PAGE_DOWN,
        0xFF9C => sym::END,
        0xFF9F => sym::DEL,
        0xFFAB => u32::from('+'),
        0xFFAD => u32::from('-'),
        0xFFB0..=0xFFB9 => sym - 0xFFB0 + u32::from('0'),
        _ => sym,
    }
}

/// A combinação escrita como nos menus.
pub(super) fn spelled(key: &Pressed) -> String {
    let sym = common(key.sym);
    let name = match sym {
        sym::ENTER => "Enter".to_owned(),
        sym::DEL => "Del".to_owned(),
        sym::F1..=sym::F12 => format!("F{}", sym - sym::F1 + 1),
        0x21..=0x7E => char::from(sym as u8).to_ascii_uppercase().to_string(),
        _ => return String::new(),
    };
    // Num sinal o Shift já faz parte dele, como no + que está em cima do =.
    let has_shift = key.shift && (sym > 0x7E || char::from(sym as u8).is_ascii_alphanumeric());
    let mut out = String::new();
    for (is_on, word) in [
        (key.ctrl, "Ctrl+"),
        (key.alt, "Alt+"),
        (has_shift, "Shift+"),
    ] {
        if is_on {
            out.push_str(word);
        }
    }
    out + &name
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
        let can = !self.places.bar.is_empty();
        if let Some(at) = found.filter(|_| can && letter.is_some()) {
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
        if self.read_page().is_some() && self.key_in_page(key) {
            return;
        }
        match key.sym {
            sym::F10 if key.shift => return self.key_menu(),
            sym::MENU => return self.key_menu(),
            sym::F10 => return self.title_at = (!self.places.bar.is_empty()).then_some(0),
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
            sym::LEFT | sym::RIGHT if self.focus == Focus::Filters => {
                return self.next_filter(key.sym == sym::RIGHT);
            }
            _ => {}
        }
        if self.key_in_field(key) {
            return;
        }
        let name = spelled(key);
        // Estes dois mudam com quem tem as teclas.
        if name == "Ctrl+A" {
            return if is_in_list {
                self.run(Command::SelectAll)
            } else {
                self.edit(Typing::All)
            };
        }
        if key.sym == sym::SPACE && is_in_list {
            if let Some(at) = self.choice.now.focus {
                self.choice.flip(at);
                self.settle();
            }
            return;
        }
        if let Some(command) = menu::command_of(&name) {
            // Excluir só vale com o teclado na lista. Nos filtros, um Del distraído apagaria um arquivo.
            let is_risky = matches!(command, Command::Act(Action::Delete | Action::Erase));
            if is_risky && !is_in_list {
                return;
            }
            return self.run(command);
        }
        if key.alt && !key.ctrl {
            self.open_by_letter(key.sym);
        }
    }

    /// As teclas de quem está escrevendo. Escrever leva para o campo, de onde quer que se esteja.
    pub(super) fn key_in_field(&mut self, key: &Pressed) -> bool {
        if !key.text.is_empty() && !(key.sym == sym::SPACE && self.focus == Focus::List) {
            self.focus = Focus::Field;
            self.field.put(&key.text);
            self.wrote();
            return true;
        }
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
            Focus::Filters => {}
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

    /// Limpa a busca, depois o filtro, e por fim fecha a janela.
    pub(super) fn escape(&mut self) {
        if !self.field.text.is_empty() {
            self.write("");
        } else if self.kind.is_some() {
            self.only_kind(None);
        } else {
            self.is_over = true;
        }
    }
}
