//! O que a janela sabe e o que cada notícia muda nela. O que ela quer do sistema sai como uma lista de pedidos, e por isso tudo aqui funciona também sem tela nenhuma, que é como os testes a usam.

mod combo;
mod display;
mod drives;
mod export;
mod folders;
mod forms;
mod grid;
mod hints;
mod inside;
mod latest;
mod many;
mod menus;
mod more;
mod mouse;
mod naming;
mod options;
mod organize;
pub mod pane;
mod pull;
mod saved;
mod shortcuts;
mod tabs;
#[cfg(test)]
pub mod tests;
pub mod tree;
mod tuck;
mod typing;
mod web;
mod without;

use super::actions;
use super::canvas::{Area, Canvas};
use super::carry::{Job, Meter};
use super::choice::{self, Choice, Held};
use super::desk::{Desk, Errand, Told};
use super::field::{Field, Typing};
use super::keys::{Keys, Pressed};
use super::letters::Letters;
use super::line::{self, COLUMNS};
use super::menu::{self, Action, Command, ORDER_OF, State, Zoom};
use super::outside::{Outside, Swap};
use super::panel::{Answer, Panel};
use super::pictures::Pictures;
use super::png::Picture;
use super::popup::{Mark, Piece, Popup, Then, shown};
use super::screen::{Button, Clip, Cursor, Deed, Layer, News, Post, Side, Tag, edge};
use super::settings::Settings;
use super::strokes::{self, Stroke, Strokes};
use super::view::{Places, caption};
use super::wait::Called;
use crate::favorites::{self, Change, Favorite, Lost};
use crate::history::{self, Trail};
use crate::shelf::Shelf;
use crate::tastes::{NORMAL, Taste, Tastes, next_size};
use crate::thumbs::Thumbs;
pub use drives::Disks;
use export::Leaving;
pub use export::Parcel;
pub use folders::Arrival;
use folders::Folders;
use forms::Carrying;
use grid::Tip;
use hints::Hints;
use inside::Inside;
use latest::Question;
pub use more::Chooser;
use more::Extras;
use naming::Naming;
pub use organize::Shown;
use pane::Pane;
use pull::Pull;
pub use saved::Listed;
pub use shortcuts::Board;
use snout::calendar::{Calendar, Habits};
use snout::client::{Client, Status, View};
use snout::design::*;
use snout::how::Manner;
use snout::kind::Kind;
use snout::lists;
use snout::local::{Parts, divide};
use snout::palette::Theme;
use snout::protocol::{Alter, PIPE, Row, Search};
use snout::runs;
use snout::search::{Order, Query};
use snout::terms::{self, What};
use snout::text::{plain, text};
use snout::units;
use snout::web::Config;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tuck::Tuck;
pub use web::Site;

/// Quanto esperar pelas linhas que vão aparecer, para a rolagem não piscar em branco.
const PATIENCE: Duration = Duration::from_millis(15);
/// Quanto esperar pelos itens escolhidos.
const WAIT: Duration = Duration::from_secs(5);
/// Mais itens que isto de uma vez só não é trabalho para uma janela de busca, e os nomes deles encheriam a memória.
const MOST: u32 = 50_000;
const BLINK: Duration = Duration::from_millis(530);
/// Depois deste tempo sem ninguém escrever o cursor fica parado, e o programa dorme de verdade.
const BLINKS: Duration = Duration::from_secs(10);
/// Quanto tempo um aviso fica no rodapé.
const SAID_FOR: Duration = Duration::from_secs(6);
/// Quanto o mouse precisa parar numa linha para o submenu dela abrir. Sem isso não daria para ir até ele na diagonal.
const LINGER: Duration = Duration::from_millis(220);
/// O tempo para o ambiente pôr a janela na frente depois de receber a senha.
const RISE: Duration = Duration::from_millis(250);
const DOUBLE: Duration = Duration::from_millis(400);

/// O que a janela pede ao sistema.
#[derive(Debug, PartialEq)]
pub enum Wish {
    Title(String),
    Cursor(Cursor),
    Act(Deed),
    /// Abre um menu, em medidas de uma tela a 100%.
    Open(Area, Side, (i32, i32)),
    Close(usize),
    Copy(Clip),
    /// Leva os arquivos com o mouse, e o desenho que vai junto.
    Drag(Clip, Tag),
    Paste,
    /// Exclui, e o segundo diz se é de vez.
    Away(Vec<Row>, bool),
    /// Copia ou move, contando quanto falta.
    Carry(Job, Arc<Meter>),
    /// Põe a janela na frente das outras, com a senha do ambiente para isso.
    Rise(Option<String>),
    /// Troca o que há fora da janela: o ícone e a tecla.
    Outside(Swap),
    /// Abre quem espera a tecla e mostra o ícone.
    Wake,
    /// Tira a janela da tela sem fechá-la.
    Hide((i32, i32)),
    /// Pergunta ao serviço o que mudou por último.
    Latest(Question),
    /// Pergunta ao serviço como os discos estão, e pede ao administrador que mude isso.
    Drives,
    Alter(Alter),
    /// Passar a atender o navegador desta maneira, com a senha nova se há uma.
    Serve(Config, String),
    /// Abrir esta lista guardada noutra janela.
    List(PathBuf),
}

/// Quem recebe as teclas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Focus {
    /// A tira das abas.
    Tabs,
    Field,
    Filters,
    /// A árvore de pastas.
    Folders,
    List,
    /// O texto do painel de visualização.
    Pane,
}

/// O que há debaixo do mouse.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Spot {
    #[default]
    Nothing,
    Edge(u32),
    /// A moldura, que leva a janela junto quando é arrastada.
    Frame,
    Least,
    Most,
    Close,
    Bar(usize),
    /// Uma aba, o botão que a fecha e o que abre outra.
    Tab(usize),
    TabClose(usize),
    Plus,
    Field,
    Star,
    Past,
    Filter(usize),
    More,
    Column(usize),
    /// A divisa à direita de uma coluna.
    Split(usize),
    Row(u32),
    /// Uma pasta da árvore, a seta que a abre, a borda que muda a largura da árvore, por onde ela rola e o resto.
    Branch(usize),
    Twig(usize),
    TreeGrip,
    TreeTrack,
    Ground,
    /// Uma busca sugerida.
    Hint(usize),
    /// A caixa em que um nome é trocado.
    Name,
    /// A parte da lista sem nenhum item.
    Blank,
    Track,
    Slide,
    /// A borda do painel de visualização, que muda a largura dele, o texto que há nele, por onde esse texto rola e o resto.
    Grip,
    Page,
    Rail,
    Pane,
    Panel(usize),
    /// O painel, fora dos botões dele.
    Sheet,
    /// O que está atrás de um painel.
    Behind,
}

/// De onde os menus abertos saíram.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    Bar(usize),
    Past,
    Other,
}

/// Um clique, para saber se o próximo é o segundo ou o terceiro.
struct Click {
    at: Instant,
    spot: Spot,
    count: u32,
}

pub struct Window {
    pub post: Post,
    client: Client,
    /// Por onde quem trabalha fora da janela fala com o serviço.
    pub pipe: String,
    /// A lista guardada que esta janela mostra, se ela não for a da busca no computador.
    saved: Option<Listed>,
    /// Onde ficam as preferências.
    home: String,
    pub letters: RefCell<Letters>,
    keys: Keys,
    pub settings: Settings,
    /// Estes valem para todas as janelas, e não só para a próxima.
    pub tastes: Tastes,
    strokes: Strokes,
    pub extras: Extras,
    pub theme: Theme,
    pub desk: Option<Desk>,
    /// Onde está quem lê a tela para a pessoa, se há alguém.
    pub reader: Option<String>,
    /// O que foi feito e que só um leitor de tela precisa dizer.
    done: Option<(&'static str, Instant)>,
    /// Quanto a tela amplia, em 120 avos.
    pub zoom: u32,
    /// Sem contar a ampliação.
    pub size: (i32, i32),
    /// Se já se sabe o tamanho que o sistema deu à janela.
    pub is_ready: bool,
    pub is_active: bool,
    pub is_wide: bool,
    pub is_full: bool,
    /// Se ela fica na frente das outras, ou nada onde um programa não pode pedir isso.
    pub is_on_top: Option<bool>,
    pub is_framed: bool,
    pub is_over: bool,
    /// Se ela está fora da tela, à espera de quem a chame.
    tuck: Tuck,
    pub is_dirty: bool,
    pub wishes: VecDeque<Wish>,

    pub field: Field,
    typed: Instant,
    /// O que estava escrito na última busca.
    asked: String,
    pub kind: Option<Kind>,
    parts: Parts,
    inside: Inside,
    /// O número da última pergunta sobre o que mudou.
    latest: u64,
    pub query: Query,
    without: Vec<String>,
    trail: Trail,
    lost: Option<Lost>,
    pub is_starred: bool,
    shelf: Shelf,

    pub view: Arc<View>,
    serial: u64,
    /// A última busca que não pediu nada, e que por isso não mostra nada para quem prefere assim.
    unseen: u64,
    /// Quanto a lista já rolou, em pontos, para baixo e para o lado.
    pub top: f64,
    pub left: i32,
    /// A largura de todas as colunas juntas.
    pub whole: i32,
    pub choice: Choice,
    pub naming: Option<Naming>,
    /// De onde vêm as miniaturas, se a pessoa tem uma pasta onde guardá-las.
    pub pictures: Option<Arc<Pictures>>,
    /// As da grade, só enquanto ela está na tela.
    thumbs: Option<Thumbs<Picture>>,
    pub tip: Option<Tip>,
    pub pane: Pane,
    /// A árvore, só enquanto ela está aberta.
    folders: Option<Folders>,
    said: Option<(String, Instant)>,

    pub places: Places,
    focus: Focus,
    pub hover: Spot,
    pub pressed: Spot,
    mouse: (f32, f32),
    over: Option<Layer>,
    cursor: Option<Cursor>,
    /// Onde, dentro do que se arrasta, o mouse o pegou.
    grab: f32,
    click: Option<Click>,
    /// O que se arrasta na lista, desde que o botão desceu.
    pull: Option<Pull>,
    held: Held,
    repeat: Option<(u32, Instant)>,
    /// Até quando esperar que o ambiente ponha a janela na frente.
    rising: Option<Instant>,
    pace: (u32, u32),
    /// O Alt foi apertado e nada mais, o que leva aos menus quando ele é solto.
    is_alt_alone: bool,
    /// O título em que o teclado está, sem nenhum menu aberto.
    title_at: Option<usize>,

    pub menus: Vec<Popup>,
    /// Os menus que precisam ser desenhados.
    pub stale: Vec<bool>,
    /// Quantos já foram abertos.
    opened: u32,
    source: Source,
    has_menu_keys: bool,
    linger: Option<(Instant, Layer)>,
    /// Quando refazer uma lista grande, depois da última letra.
    recheck: Option<Instant>,
    pub panel: Option<Panel>,
    /// As telas que esperam a da frente fechar.
    under: Vec<Panel>,
    hints: Hints,
    carrying: Option<Carrying>,
    /// A última pasta que a pessoa escolheu, de onde a próxima escolha começa. A das listas exportadas não tem a ver com a das cópias.
    last_folder: Option<PathBuf>,
    list_folder: Option<PathBuf>,
    leaving: Option<Arc<Leaving>>,
}

impl State for Window {
    fn state(&self, command: Command) -> (bool, bool) {
        let settings = &self.settings;
        match command {
            _ if !self.suits(command) => (false, false),
            // Da raiz não se muda nada.
            Command::Act(Action::Rename | Action::Cut | Action::Delete | Action::Erase) => {
                let can = self.one().is_none_or(actions::can_change);
                (can && !self.choice.is_empty(), false)
            }
            Command::Act(Action::OpenWith) => (self.one().is_some_and(|row| !row.is_dir), false),
            Command::Act(Action::MoveTo) => {
                let can = self.one().is_none_or(actions::can_change);
                (can && !self.choice.is_empty() && !self.is_carrying(), false)
            }
            Command::Act(Action::CopyTo) => (!self.choice.is_empty() && !self.is_carrying(), false),
            Command::Act(_) => (!self.choice.is_empty(), false),
            Command::Halt => (self.is_carrying(), false),
            Command::SelectAll | Command::Invert => (self.view.total > 0, false),
            Command::Export => (self.view.total > 0 && self.leaving.is_none(), false),
            Command::StopExport => {
                let can = self.leaving.as_ref().is_some_and(|now| now.can_stop());
                (can, false)
            }
            Command::Tab(how) => (self.shelf.can(how), false),
            Command::Only(kind) => (true, self.kind == kind),
            Command::Limit(what, at) => {
                let term = menu::limit(text(), what, at).1;
                (true, terms::says(&self.asked, what, term))
            }
            Command::Repeated => (
                true,
                terms::says(&self.asked, What::Repeated, text().repeated.1),
            ),
            Command::Compare(manner) => (true, settings.manners.has(manner)),
            Command::KeepHistory => (true, settings.keeps_history),
            Command::ClearHistory => (!history::load(&self.home).is_empty(), false),
            Command::KeepRuns => (true, runs::is_on(&self.home)),
            Command::ClearRuns => (!runs::is_empty(&self.home), false),
            Command::AddFavorite => (self.favorite().is_some(), false),
            Command::Organize => {
                let all = favorites::load(&self.home);
                (all.map_or(true, |all| !all.is_empty()), false)
            }
            Command::Favorite(at) => {
                let all = favorites::load(&self.home).unwrap_or_default();
                let now = self.favorite();
                let is_now = |this: &Favorite| now.as_ref().is_some_and(|now| now.is_same(this));
                (true, all.get(at).is_some_and(is_now))
            }
            Command::Sort(order) => {
                let is_this = settings.order == order && self.extras.order.is_none();
                (true, is_this)
            }
            Command::Descending(is_down) => {
                let extra = self.extras.order.as_ref().map(|order| order.1);
                (true, extra.unwrap_or(settings.is_descending) == is_down)
            }
            // A grade não tem colunas.
            Command::Show(column) => (!self.is_grid(), self.is_shown(column)),
            Command::MoreColumns => (!self.is_grid(), false),
            Command::As(look) => (true, settings.look == look),
            Command::Preview => (true, settings.has_pane),
            Command::FilterBar => (true, settings.has_filters),
            Command::OnTop => (true, self.is_on_top == Some(true)),
            Command::FullScreen => (true, self.is_full),
            Command::Type(typing) => match self.read_page() {
                Some(page) => {
                    let can = matches!(typing, Typing::Copy | Typing::All);
                    (can && page.field.suits(typing), false)
                }
                None => (self.pen().0.suits(typing), false),
            },
            Command::Colors(theme) => (true, self.theme == theme),
            Command::Text(Zoom::Larger) => (next_size(self.tastes.text, true).is_some(), false),
            Command::Text(Zoom::Smaller) => (next_size(self.tastes.text, false).is_some(), false),
            Command::Text(Zoom::Normal) => (self.tastes.text != NORMAL, false),
            Command::Taste(Taste::Icon) => (true, Outside::load(&self.home).has_icon),
            Command::Taste(taste @ Taste::CloseToIcon) => {
                let has_icon = Outside::load(&self.home).has_icon;
                (has_icon, self.tastes.has(taste))
            }
            Command::Taste(taste) => (true, self.tastes.has(taste)),
            Command::Units(units) => (true, self.tastes.units == units),
            _ => (true, false),
        }
    }

    fn has(&self, command: Command) -> bool {
        match command {
            Command::OnTop => self.is_on_top.is_some(),
            _ => true,
        }
    }

    fn keys(&self, command: Command) -> String {
        match command {
            Command::Type(typing) => strokes::typing(typing).to_owned(),
            _ => self
                .strokes
                .first(command)
                .map_or_else(String::new, Stroke::short),
        }
    }

    fn history(&self) -> Vec<String> {
        history::load(&self.home)
    }
}

impl Window {
    /// Já sai com a primeira busca pedida, para a resposta chegar enquanto a janela abre.
    pub fn new(client: Client, post: Post, home: String, settings: Settings) -> io::Result<Self> {
        let mut this = Self {
            post,
            client,
            pipe: PIPE.to_owned(),
            saved: None,
            letters: RefCell::new(Letters::open(FONTS)?),
            keys: Keys::new(),
            tastes: Tastes::load(&home),
            strokes: Strokes::load(&home).unwrap_or_default(),
            extras: Extras::load(&home),
            theme: Theme::read(&home),
            desk: None,
            reader: None,
            done: None,
            zoom: 120,
            size: settings.size,
            is_ready: false,
            is_active: true,
            is_wide: false,
            is_full: false,
            is_on_top: None,
            is_framed: false,
            is_over: false,
            tuck: Tuck::default(),
            is_dirty: true,
            wishes: VecDeque::new(),
            field: Field::default(),
            typed: Instant::now(),
            asked: String::new(),
            kind: None,
            parts: Parts::default(),
            inside: Inside::default(),
            latest: 0,
            query: Query::read("", &Calendar::now(Habits::current())),
            without: lists::excluded(&home).unwrap_or_default(),
            trail: Trail::default(),
            lost: None,
            is_starred: false,
            shelf: Shelf::default(),
            view: Arc::default(),
            serial: 0,
            unseen: 0,
            top: 0.0,
            left: 0,
            whole: 0,
            choice: Choice::default(),
            naming: None,
            pictures: Pictures::here().map(Arc::new),
            thumbs: None,
            tip: None,
            pane: Pane::default(),
            folders: None,
            said: None,
            places: Places::default(),
            focus: Focus::Field,
            hover: Spot::Nothing,
            pressed: Spot::Nothing,
            mouse: (0.0, 0.0),
            over: None,
            cursor: None,
            grab: 0.0,
            click: None,
            pull: None,
            held: Held::default(),
            repeat: None,
            rising: None,
            pace: (25, 600),
            is_alt_alone: false,
            title_at: None,
            menus: Vec::new(),
            stale: Vec::new(),
            opened: 0,
            source: Source::Other,
            has_menu_keys: false,
            linger: None,
            recheck: None,
            panel: None,
            under: Vec::new(),
            hints: Hints::default(),
            carrying: None,
            last_folder: None,
            list_folder: None,
            leaving: None,
            settings,
            home,
        };
        units::list_in(this.tastes.units);
        this.search();
        this.show_folders();
        Ok(this)
    }

    // A busca.

    fn search(&mut self) {
        self.said = None;
        let text = self.field.text.clone();
        if self.asked != text {
            // O resultado que está na tela ainda é o do texto anterior.
            let left = self.trail.typed(&text, self.has_results(), Instant::now());
            self.remember(left);
            self.asked.clone_from(&text);
            self.wishes.push_back(Wish::Title(self.caption()));
        }
        self.check_star();
        // Outra janela pode ter mudado a lista. A que não deu para ler não solta as pastas que já estavam de fora.
        // Uma lista guardada mostra tudo o que há nela.
        if self.saved.is_some() {
            self.without.clear();
        } else if let Ok(without) = lists::excluded(&self.home) {
            self.without = without;
        }
        // Quem estava lendo os arquivos da busca anterior para aqui.
        self.inside = Inside::default();
        let manners = self.settings.manners;
        let habits = Habits::current();
        self.parts = divide(&text, manners, &Calendar::now(habits));
        // Pela propriedade quem ordena é o ajudante, em cima de uma lista que o serviço dá por nome.
        let by_fact = self.extras.order.is_some();
        let (order, descending) = if by_fact {
            (Order::Name, false)
        } else {
            (self.settings.order, self.settings.is_descending)
        };
        let search = Search {
            text: self.parts.rest.clone(),
            kind: self.kind,
            order,
            descending,
            manners,
            habits,
            without: self.without.clone(),
            ..Search::default()
        };
        let is_partial = self.parts.wants.is_some() || self.parts.unclear.is_some() || by_fact;
        self.serial = self.client.search_part(search, is_partial);
        let is_blank = text.trim().is_empty() && self.kind.is_none();
        if is_blank && self.tastes.has(Taste::HideAll) {
            self.unseen = self.serial;
        }
        // A lista que está na tela já não é a resposta, e o que se arrasta nela não vale mais.
        self.pull = None;
        self.is_dirty = true;
        self.follow_folders();
    }

    fn remember(&mut self, search: Option<String>) {
        if let Some(search) = search
            && self.settings.keeps_history
        {
            history::add(&self.home, &search);
        }
    }

    /// Se o que está na tela é o resultado do que está no campo, e não está vazio.
    fn has_results(&self) -> bool {
        let view = &self.view;
        view.status == Status::Ready && view.serial == self.serial && view.total > 0
    }

    /// Troca o texto do campo, com o cursor no fim, e busca.
    fn write(&mut self, text: &str) {
        self.field.write(text);
        self.focus = Focus::Field;
        self.wrote();
    }

    /// O campo mudou, ou o cursor dele andou.
    fn wrote(&mut self) {
        self.typed = Instant::now();
        self.slide_field();
        self.is_dirty = true;
        if self.is_in_form() {
            self.check_form_soon();
        } else if self.naming.is_none() && self.field.text != self.asked {
            self.search();
            self.hint_typed();
        }
    }

    fn favorite(&self) -> Option<Favorite> {
        Favorite::new(&self.asked, self.kind)
    }

    fn check_star(&mut self) {
        let now = self.favorite();
        self.is_starred = now.is_some_and(|now| {
            let all = favorites::load(&self.home).unwrap_or_default();
            all.iter().any(|old| old.is_same(&now))
        });
    }

    fn star(&mut self) {
        let Some(now) = self.favorite() else {
            return;
        };
        let t = text();
        match favorites::toggle(&self.home, &now, &mut self.lost) {
            Ok(Change::Full) => {
                let most = line::number(favorites::MOST as u64);
                let body = t.full_favorites_body.replace('*', &most);
                self.tell(t.full_favorites, &body);
            }
            Ok(Change::Added) => self.done = Some((t.starred, Instant::now())),
            Ok(Change::Removed) => self.done = Some((t.unstarred, Instant::now())),
            Err(_) => self.say(t.failed.to_owned()),
        }
        self.check_star();
        self.is_dirty = true;
    }

    /// Chegou resposta do serviço.
    pub fn arrived(&mut self) {
        self.extras.heard();
        if self.naming.is_some() {
            return;
        }
        let view = self.client.view();
        let old = self.view.clone();
        let is_new = old.serial != view.serial;
        self.look_into(&view);
        // O rodapé anda com a leitura, mesmo quando a lista ainda é a mesma.
        self.is_dirty = true;
        if self.choice.is_early(&old, &view) {
            return;
        }
        // Uma busca que não deu para entender não mostra nada: o rodapé diria um número que não responde ao que se pediu.
        self.view = if self.parts.unclear.is_some() || view.serial <= self.unseen {
            Arc::new(view.emptied())
        } else {
            view
        };
        if is_new {
            if self.view.serial == self.serial {
                let calendar = Calendar::now(Habits::current());
                let manners = self.settings.manners;
                self.query = Query::read_as(&self.parts.rest, manners, &calendar);
            }
            self.choice.forget();
            self.top = 0.0;
            self.restore_tab();
        } else if old.list != self.view.list {
            self.pull.take_if(|pull| pull.has_places());
            let view = self.view.clone();
            if self.choice.follow(&view) {
                self.settle();
            } else if view.status == Status::Ready {
                self.choice.only = self.only();
                self.client.moved(view.list, self.choice.now.clone());
            }
        }
        self.hold();
    }

    /// Segura a rolagem dentro da lista.
    pub fn hold(&mut self) {
        let whole = self.places.flow.whole(self.view.total);
        let most = (whole - f64::from(self.places.list.h)).max(0.0);
        self.top = self.top.clamp(0.0, most);
        self.place_name();
    }

    /// Pede as linhas que vão aparecer, se ainda não estão aqui.
    pub fn need(&mut self) {
        let seen = self.places.flow.visible(self.top, self.places.list.h);
        self.fetch(seen);
        self.want_pictures();
        self.follow_pane();
    }

    fn fetch(&mut self, range: std::ops::Range<u32>) {
        let end = range.end.min(self.view.total);
        let has = |at: u32| self.view.row(at).is_some();
        if range.start >= end || (has(range.start) && has(end - 1)) {
            return;
        }
        let view = self.client.rows(range, PATIENCE);
        // Outra lista entra pela porta de sempre, que cuida da escolha.
        if view.serial == self.view.serial && view.list == self.view.list {
            self.view = view;
        }
    }

    /// Por que a lista está vazia.
    pub fn explanation(&self) -> String {
        let t = text();
        let not_understood = |term: &str| t.unclear.replace('#', "F1").replace('*', term);
        match self.view.status {
            Status::Starting => String::new(),
            Status::Offline => t.offline.to_owned(),
            Status::Busy if self.saved.is_some() => t.list_busy.to_owned(),
            Status::Busy => t.busy.to_owned(),
            Status::Ready if self.view.serial != self.serial => String::new(),
            Status::Ready if self.is_idle() => t.idle.to_owned(),
            Status::Ready if let Some(term) = self.query.unclear() => not_understood(term),
            Status::Ready if let Some(term) = &self.parts.unclear => {
                if self.parts.is_mixed {
                    t.mixed.replace('*', term)
                } else {
                    not_understood(term)
                }
            }
            Status::Ready if let Some(line) = self.reading() => line,
            Status::Ready if let Some(line) = self.left_unread() => {
                format!("{}{line}.", t.nothing_read)
            }
            Status::Ready if self.kind.is_some() => {
                t.nothing_in.replace('*', &menu::filter_name(t, self.kind))
            }
            Status::Ready => t.nothing.to_owned(),
        }
    }

    /// O que o rodapé diz.
    pub fn note(&self) -> String {
        if let Some((line, _)) = &self.said {
            return line.clone();
        }
        if let Some(line) = self.progress().or_else(|| self.exporting()) {
            return line;
        }
        let view = &self.view;
        let many = self.choice.now.items.len();
        match view.status {
            Status::Ready if many > 1 && view.revision == self.choice.revision => {
                line::summary_of_chosen(many, view.total, view.chosen_space)
            }
            Status::Ready if self.is_idle() => self.explanation(),
            Status::Ready => {
                let line = line::summary(view.total, view.space);
                self.about_list(match self.reading() {
                    Some(now) => format!("{now} · {line}"),
                    None => line + &self.left_unread().unwrap_or_default(),
                })
            }
            _ => String::new(),
        }
    }

    /// Se a lista está vazia só porque ninguém escreveu nada.
    fn is_idle(&self) -> bool {
        self.view.serial <= self.unseen
    }

    fn say(&mut self, line: String) {
        self.said = Some((line, Instant::now()));
        self.is_dirty = true;
    }

    fn tell(&mut self, title: &str, body: &str) {
        self.nest(Panel::tell(title, body));
    }

    /// Abre uma tela por cima da que estiver aberta, que volta quando ela fechar.
    fn nest(&mut self, panel: Panel) {
        self.under.extend(self.panel.take());
        self.show_panel(panel);
    }

    fn show_panel(&mut self, panel: Panel) {
        self.close_menus();
        self.panel = Some(panel);
        self.hover = Spot::Nothing;
        self.is_dirty = true;
        // Uma tecla ou o leitor de tela podem chegar antes do primeiro desenho.
        self.place();
    }

    // A escolha.

    /// Conta ao serviço o que a pessoa acabou de escolher.
    fn settle(&mut self) {
        if !std::mem::take(&mut self.choice.is_new) {
            return;
        }
        self.said = None;
        self.is_dirty = true;
        if self.choice.is_broken_up() {
            self.choice.forget();
        }
        self.choice.only = self.only();
        if self.choice.is_empty() && self.choice.revision == 0 {
            return;
        }
        let (serial, list) = (self.view.serial, self.view.list);
        self.choice.revision = self.client.choose(serial, list, self.choice.now.clone());
    }

    /// O item escolhido, se for um só, mesmo que esteja longe do pedaço da lista que a tela mostra.
    fn only(&mut self) -> Option<(u32, Row)> {
        let at = self.choice.now.items.only()?;
        self.fetch(at..at + 1);
        Some((at, self.view.row(at)?.clone()))
    }

    /// O item escolhido, se for um só e já se souber qual é.
    fn one(&self) -> Option<&Row> {
        let (at, row) = self.choice.only.as_ref()?;
        (self.choice.now.items.only() == Some(*at)).then_some(row)
    }

    /// Os itens escolhidos, inteiros. Os que sumiram do disco ficam de fora. Sem nenhum, diz por quê.
    fn chosen_rows(&mut self) -> Option<Vec<Row>> {
        let items = &self.choice.now.items;
        if let Some((at, row)) = &self.choice.only
            && items.only() == Some(*at)
        {
            return Some(vec![row.clone()]);
        }
        let t = text();
        if items.is_empty() {
            return None;
        }
        if items.len() > MOST {
            let body = t.too_many_body.replace('*', &line::number(MOST.into()));
            self.tell(t.too_many, &body);
            return None;
        }
        let rows = self.client.take(self.view.list, items, WAIT);
        let rows = rows.filter(|rows| !rows.is_empty());
        if rows.is_none() {
            self.say(t.gone.to_owned());
        }
        rows
    }

    /// Rola o necessário para um item aparecer inteiro.
    fn reveal(&mut self, at: u32) {
        let (flow, high) = (self.places.flow, f64::from(self.places.list.h));
        let row = f64::from(flow.high);
        let y = f64::from(at / flow.columns.max(1)) * row;
        self.top = self.top.clamp((y + row - high).max(0.0), y.max(0.0));
        self.hold();
    }

    fn walk(&mut self, by: i64) {
        let Some(to) = choice::next(self.choice.now.focus, by, self.view.total) else {
            return;
        };
        self.walk_to(to);
    }

    /// Anda `by` fileiras, que nos detalhes são linhas.
    fn climb(&mut self, by: i64) {
        let flow = self.places.flow;
        if let Some(to) = flow.step(self.choice.now.focus, by, self.view.total) {
            self.walk_to(to);
        }
    }

    fn walk_to(&mut self, to: u32) {
        self.choice.walk(to, self.held);
        self.reveal(to);
        self.settle();
    }

    // Os comandos.

    fn act(&mut self, action: Action) {
        // Um só é renomeado na própria lista.
        if action == Action::Rename && self.choice.now.items.len() < 2 {
            return self.start_naming();
        }
        if !self.state(Command::Act(action)).0 {
            return;
        }
        let Some(rows) = self.chosen_rows() else {
            return;
        };
        match actions::doubt(action, &rows) {
            Some(question) => self.show_panel(Panel::ask(question, action, rows)),
            None => self.go(action, rows),
        }
    }

    /// Faz, já sem perguntar.
    fn go(&mut self, action: Action, rows: Vec<Row>) {
        let search = self.trail.used();
        self.remember(search);
        if matches!(action, Action::Open | Action::OpenWith) {
            self.count_runs(&rows);
        }
        self.carry_out(action, rows);
    }

    /// Conta mais uma abertura de cada um. Não conseguir guardar a conta não é motivo para não abrir.
    fn count_runs(&mut self, rows: &[Row]) {
        let paths: Vec<_> = rows.iter().map(Row::path).collect();
        _ = runs::add(&self.home, paths.iter().map(|path| &path[..]));
        self.follow_runs();
    }

    /// Diz no rodapé quando uma escolha não ficou guardada.
    fn tried(&mut self, result: io::Result<()>) {
        if result.is_err() {
            self.say(text().failed.to_owned());
        }
    }

    /// O mesmo com um item que não veio da busca, e que por isso não diz nada dela.
    fn carry_out(&mut self, action: Action, rows: Vec<Row>) {
        let more = match action {
            Action::CopyTable => self.known(&rows),
            _ => Vec::new(),
        };
        if let Some(clip) = actions::clip(action, &rows, self.settings.shown, &more) {
            return self.wishes.push_back(Wish::Copy(clip));
        }
        match action {
            Action::Open => {
                for row in &rows {
                    actions::open(row.path(), &self.post);
                }
            }
            Action::Delete | Action::Erase => {
                let rows = actions::outermost(&rows).into_iter().cloned().collect();
                self.wishes
                    .push_back(Wish::Away(rows, action == Action::Erase));
            }
            Action::CopyTo | Action::MoveTo => self.ask_folder(Errand::Carry {
                rows,
                is_move: action == Action::MoveTo,
            }),
            Action::OpenWith => self.ask_program(&rows[0]),
            Action::Dates => self.ask_dates(rows),
            Action::Rename => self.ask_names(rows),
            Action::Link => match actions::link(&rows) {
                Ok(()) => {
                    self.client.hurry();
                    let t = text();
                    self.say(match rows.len() {
                        1 => t.linked.to_owned(),
                        many => t.linked_many.replace('*', &line::number(many as u64)),
                    });
                }
                Err([title, body]) => self.tell(&title, &body),
            },
            Action::Reveal => {
                let left = match &mut self.desk {
                    Some(desk) => desk.reveal(rows),
                    None => Some(Told::Unrevealed(rows)),
                };
                left.into_iter().for_each(|told| self.hear(told));
            }
            Action::Properties => {
                let left = match &mut self.desk {
                    Some(desk) => desk.explain(rows),
                    None => Some(Told::Unexplained(rows)),
                };
                left.into_iter().for_each(|told| self.hear(told));
            }
            Action::Terminal if !actions::terminal(&rows[0], &self.post) => {
                self.say(text().no_terminal.to_owned());
            }
            _ => {}
        }
    }

    /// O que veio do resto da área de trabalho.
    fn hear(&mut self, told: Told) {
        match told {
            Told::Dark(is_dark) => {
                self.is_dirty |= self.settings.is_dark != is_dark;
                self.settings.is_dark = is_dark;
                self.stale.fill(true);
            }
            Told::Reader(address) => self.reader = address,
            Told::Called(Called::Rise(token)) => {
                self.close_menus();
                self.untuck();
                // Há ambiente que recebe a senha e só marca a janela como urgente.
                let may_fail = token.is_some() && !self.is_active;
                self.rising = may_fail.then(|| Instant::now() + RISE);
                self.wishes.push_back(Wish::Rise(token));
            }
            Told::Called(Called::Quit) => {
                self.end_naming(true);
                self.is_over = true;
            }
            Told::Tuck(can) => self.tuck(can),
            Told::Waiter(is_there) => self.waiter_changed(is_there),
            Told::Alone => self.wishes.push_back(Wish::Wake),
            Told::Folder(errand, folder) => self.found_folder(errand, folder),
            Told::Unasked(errand) => self.type_folder(errand),
            // Sem quem mostre o item, abrir a pasta dele é o mais perto disso.
            Told::Unrevealed(rows) => {
                for folder in actions::folders(&rows) {
                    let folder = if folder.is_empty() { b"/" } else { folder };
                    actions::open(folder.to_vec(), &self.post);
                }
            }
            Told::Unexplained(rows) => match &rows[..] {
                [row] => self.tell(&line::shown(&row.name), &actions::about(row)),
                rows => {
                    let space = rows.iter().map(|row| row.size).sum();
                    let line = line::summary(rows.len() as u32, space);
                    self.tell(&plain(text().properties), &line);
                }
            },
        }
    }

    /// Lê o que o resto da área de trabalho mandou.
    pub fn listen(&mut self) {
        let Some(desk) = &mut self.desk else {
            return;
        };
        let all = match desk.read() {
            Ok(all) => all,
            Err(_) => {
                let left = desk.leftovers();
                self.desk = None;
                // Ninguém mais tem como chamá-la.
                self.is_over |= self.is_away();
                left
            }
        };
        all.into_iter().for_each(|told| self.hear(told));
    }

    fn only_kind(&mut self, kind: Option<Kind>) {
        if self.kind != kind {
            self.kind = kind;
            self.search();
        }
    }

    fn sort_by(&mut self, order: Order, is_descending: bool) {
        (self.settings.order, self.settings.is_descending) = (order, is_descending);
        self.extras.order = None;
        self.search();
    }

    /// Troca o que o campo diz sobre o tamanho ou a data, e deixa o cursor pronto para continuar a busca.
    fn limit(&mut self, what: What, term: &str) {
        let mut text = terms::replaced(&self.asked, what, term);
        if !text.is_empty() {
            text.push(' ');
        }
        self.write(&text);
    }

    fn zoom_text(&mut self, how: Zoom) {
        let old = self.tastes.text;
        let new = match how {
            Zoom::Larger => next_size(old, true),
            Zoom::Smaller => next_size(old, false),
            Zoom::Normal => Some(NORMAL),
        };
        if let Some(new) = new.filter(|new| *new != old) {
            self.kept(Tastes::keep_text(&self.home, new));
        }
    }

    pub fn run(&mut self, command: Command) {
        self.is_dirty = true;
        let t = text();
        match command {
            Command::Act(action) => self.act(action),
            Command::Halt => self.halt(),
            Command::Export => self.export(),
            Command::StopExport => self.stop_exporting(),
            Command::OpenList => self.ask_folder(Errand::List),
            Command::SelectAll | Command::Invert => {
                // Com uma busca a caminho, o que está na tela ainda é da anterior.
                if self.view.total > 0 && self.view.serial == self.serial {
                    match command {
                        Command::SelectAll => self.choice.all(self.view.total),
                        _ => self.choice.invert(self.view.total),
                    }
                    self.focus = Focus::List;
                    self.settle();
                }
            }
            Command::Only(kind) => self.only_kind(kind),
            Command::Limit(what, at) => self.limit(what, menu::limit(t, what, at).1),
            Command::Repeated => {
                let (what, term) = (What::Repeated, t.repeated.1);
                let is_on = terms::says(&self.asked, what, term);
                self.limit(what, if is_on { "" } else { term });
            }
            Command::Compare(manner) => {
                self.settings.manners = self.settings.manners.toggled(manner);
                self.search();
                let word = t.manners_on[manner as usize];
                if self.settings.manners.has(manner) {
                    self.say(word.to_owned());
                }
            }
            Command::Again(at) => {
                if let Some(search) = history::load(&self.home).get(at) {
                    self.write(search);
                }
            }
            Command::KeepHistory => self.settings.keeps_history = !self.settings.keeps_history,
            Command::ClearHistory => history::clear(&self.home),
            Command::KeepRuns => {
                let is_on = runs::is_on(&self.home);
                self.tried(runs::turn(&self.home, !is_on));
            }
            Command::ClearRuns => {
                self.tried(runs::clear(&self.home));
                self.follow_runs();
            }
            Command::AddFavorite | Command::RemoveFavorite => self.star(),
            Command::Organize => self.organize(),
            Command::File(at) => self.file_favorite(at),
            Command::Favorite(at) => {
                let all = favorites::load(&self.home).unwrap_or_default();
                if let Some(this) = all.into_iter().nth(at) {
                    self.kind = this.kind;
                    self.field.write(&this.search);
                    self.focus = Focus::Field;
                    self.slide_field();
                    self.search();
                }
            }
            Command::Sort(order) => self.sort_by(order, order.starts_descending()),
            Command::Descending(is_down) => self.sort_down(is_down),
            Command::Show(column) => self.settings.shown ^= 1 << column,
            Command::MoreColumns => self.show_columns(),
            Command::As(look) => self.set_look(look),
            Command::Preview => self.toggle_pane(),
            Command::FilterBar => self.settings.has_filters = !self.settings.has_filters,
            Command::FullScreen => {
                let deed = if self.is_full {
                    Deed::Unfill
                } else {
                    Deed::Fill
                };
                self.wishes.push_back(Wish::Act(deed));
            }
            Command::Search => self.go_to_field(),
            Command::Inside => self.look_inside(),
            Command::Insert(at) => self.put_piece(at),
            Command::OnTop => {
                let is_on = self.is_on_top == Some(true);
                self.wishes.push_back(Wish::Act(Deed::Top(!is_on)));
            }
            Command::Help => {
                let star = self.strokes.first(Command::AddFavorite);
                self.show_panel(Panel::help(star.map(Stroke::short)));
            }
            Command::Shortcuts => self.show_shortcuts(),
            Command::Options => self.show_options(),
            Command::Drives => self.show_drives(),
            Command::Web => self.show_web(),
            Command::About => self.show_panel(Panel::about()),
            Command::NewWindow => actions::another(&self.post),
            Command::Tab(how) => self.tab(how),
            Command::Exit => self.is_over = true,
            Command::Type(typing) => self.edit(typing),
            Command::Colors(theme) => {
                self.theme = theme;
                if theme.write(&self.home).is_err() {
                    self.say(t.failed.to_owned());
                }
            }
            Command::Text(how) => self.zoom_text(how),
            Command::Taste(Taste::Icon) => {
                let has_icon = Outside::load(&self.home).has_icon;
                self.wishes.push_back(Wish::Outside(Swap::Icon(!has_icon)));
            }
            Command::Taste(taste) => {
                let is_on = self.tastes.has(taste);
                self.kept(Tastes::keep(&self.home, taste, !is_on));
            }
            Command::Units(units) => self.kept(Tastes::keep_units(&self.home, units)),
            Command::HotKey => self.open_combo(),
            Command::Without => self.show_without(None, None),
            Command::Latest => self.show_latest(),
        }
    }

    fn go_to_field(&mut self) {
        self.focus = Focus::Field;
        self.field.mark_all();
        self.wrote();
    }

    fn edit(&mut self, typing: Typing) {
        let is_in_form = self.is_in_form();
        if self.read_page().is_some() && !is_in_form {
            return match (typing, &mut self.pane.page) {
                (Typing::Copy, _) => self.copy_page(),
                (Typing::All, Some(page)) => page.field.mark_all(),
                _ => {}
            };
        }
        if self.naming.is_none() && !is_in_form {
            self.focus = Focus::Field;
        }
        let pen = self.pen_mut();
        if pen.is_secret && matches!(typing, Typing::Cut | Typing::Copy) {
            return;
        }
        let copied = pen.chosen().to_owned();
        match typing {
            Typing::Undo => pen.undo(),
            Typing::Cut | Typing::Copy if copied.is_empty() => return,
            Typing::Cut | Typing::Copy => {
                if typing == Typing::Cut {
                    pen.put("");
                }
                self.wishes.push_back(Wish::Copy(Clip {
                    text: copied,
                    ..Clip::default()
                }));
            }
            Typing::Paste => return self.wishes.push_back(Wish::Paste),
            Typing::Clear => pen.put(""),
            Typing::All => pen.mark_all(),
        }
        self.wrote();
    }

    // O laço.

    pub fn is_lit(&self) -> bool {
        let quiet = self.typed.elapsed();
        quiet > BLINKS || (quiet.as_millis() / BLINK.as_millis()).is_multiple_of(2)
    }

    pub fn take(&mut self, news: News) {
        match news {
            News::Size(0, w, h) => {
                self.size = (w.max(1), h.max(1));
                (self.is_ready, self.is_dirty) = (true, true);
                if !self.is_wide && !self.is_full {
                    self.settings.size = self.size;
                }
            }
            News::Size(layer, w, h) => {
                let room = (self.px(w), self.px(h));
                if let Some(popup) = self.menus.get_mut(layer - 1) {
                    popup.room = room;
                    popup.follow(self.zoom);
                    self.stale[layer - 1] = true;
                }
            }
            News::Zoom(zoom) => {
                self.zoom = zoom;
                self.close_menus();
                self.is_dirty = true;
            }
            News::Framed(is_framed) => {
                self.is_framed = is_framed;
                self.is_dirty = true;
            }
            News::State {
                is_active,
                is_wide,
                is_full,
            } => {
                (self.is_active, self.is_wide, self.is_full) = (is_active, is_wide, is_full);
                self.settings.is_wide = is_wide;
                self.rising = self.rising.filter(|_| !is_active);
                if is_active {
                    // Outra janela pode ter mudado alguma coisa enquanto esta estava atrás.
                    self.follow();
                }
                self.typed = Instant::now();
                self.is_dirty = true;
                self.check_hints();
                if !is_active && self.menus.is_empty() {
                    self.end_naming(true);
                }
            }
            News::Top(is_on) => {
                self.is_on_top = Some(is_on);
                self.settings.is_on_top = is_on;
                self.fill_options();
            }
            News::Close => self.shut(),
            News::Least => self.minimized(),
            News::Outside(swap, report) => self.swapped(swap, report),
            News::Lost(0) => self.is_dirty = true,
            News::Lost(layer) => {
                if let Some(stale) = self.stale.get_mut(layer - 1) {
                    *stale = true;
                }
            }
            News::Point(layer, x, y) => self.moved(layer, x, y),
            News::Leave => self.left(),
            News::Press(button) => self.press(button),
            News::Release(button) => self.release(button),
            News::Wheel(lines) => self.wheel(lines),
            News::Slide(lines) => self.slide(lines),
            News::Board(board) => self.keys.learn(board),
            News::Hold(held) => {
                self.keys.hold(held);
                let (ctrl, shift) = self.keys.held();
                self.held = Held { ctrl, shift };
            }
            News::Pace(rate, delay) => self.pace = (rate, delay),
            News::Key { key, is_down: true } => {
                self.repeat = None;
                if self.pace.0 > 0 && self.keys.repeats(key) {
                    let wait = Duration::from_millis(self.pace.1.into());
                    self.repeat = Some((key, Instant::now() + wait));
                }
                self.key(key);
            }
            News::Key { key, .. } => {
                if self.repeat.is_some_and(|(held, _)| held == key) {
                    self.repeat = None;
                }
                if std::mem::take(&mut self.is_alt_alone)
                    && self.menus.is_empty()
                    && self.panel.is_none()
                    && self.naming.is_none()
                {
                    self.title_at = Some(0);
                    self.is_dirty = true;
                }
            }
            News::Unheard => (self.repeat, self.is_alt_alone) = (None, false),
            News::Dismissed => self.close_menus(),
            News::Pasted(text) => self.pasted(&text),
            News::Pictured => self.pictured(),
            News::Folders(arrival) => self.grown(arrival),
            News::Away(done) => self.went(done),
            News::Carrying => self.is_dirty = true,
            News::Carried(reply) => self.carried(reply),
            News::Renamed(reply) => self.renamed(reply),
            News::Exported(done) => self.exported(done),
            News::Latest(serial, told) => self.told_latest(serial, told),
            News::Drives(told) => self.told_drives(told),
            News::Served(port, done) => self.served(port, done),
            News::Altered(ended) => self.altered(ended),
            News::Unopened(name) => self.unopened(&text().unopened.replace('*', &name)),
        }
    }

    /// Quanto dá para dormir até a próxima coisa que acontece sozinha.
    pub fn rest(&self) -> Option<Duration> {
        let now = Instant::now();
        if self.is_away() {
            return self.tuck_due().map(|at| at.saturating_duration_since(now));
        }
        let quiet = now - self.typed;
        let has_caret = self.has_focus(Focus::Field) || self.has_focus(Focus::Pane);
        let is_writing = has_caret || self.naming.is_some() || self.is_in_form();
        let blinks = is_writing && self.menus.is_empty() && quiet < BLINKS;
        let blink = blinks.then(|| {
            let passed = quiet.as_millis() % BLINK.as_millis();
            BLINK - Duration::from_millis(passed as u64)
        });
        let until = |at: Instant| at.saturating_duration_since(now);
        [
            blink,
            self.repeat.map(|(_, at)| until(at)),
            self.rising.map(until),
            self.tuck_due().map(until),
            self.linger.map(|(at, _)| until(at)),
            self.recheck.map(until),
            self.hints.due.map(until),
            self.said.as_ref().map(|(_, at)| until(*at + SAID_FOR)),
            self.tip.and_then(|tip| tip.due()).map(until),
            self.pane.due().map(until),
            self.inside.due.map(until),
            self.pull.as_ref().and_then(Pull::due).map(until),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// O que já passou da hora. `is_idle` diz que nada mais acordou a janela, e então foi o cursor piscando.
    pub fn tick(&mut self, is_idle: bool) {
        let now = Instant::now();
        self.is_over |= self.tuck_due().is_some_and(|at| at <= now);
        if self.is_away() {
            return;
        }
        self.is_dirty |= is_idle;
        if let Some((key, at)) = self.repeat
            && at <= now
        {
            let pace = Duration::from_millis(u64::from(1000 / self.pace.0.max(1)));
            self.repeat = Some((key, now + pace));
            self.key(key);
        }
        if self.recheck.is_some_and(|at| at <= now) {
            self.check_form();
        }
        if self.hints.due.is_some_and(|at| at <= now) {
            self.show_hints();
        }
        if self.rising.is_some_and(|at| at <= now) {
            self.rising = None;
            self.wishes.push_back(Wish::Rise(None));
        }
        if let Some((at, layer)) = self.linger
            && at <= now
        {
            self.lingered(layer);
        }
        if let Some(tip) = &mut self.tip
            && tip.due().is_some_and(|at| at <= now)
        {
            (tip.is_on, self.is_dirty) = (true, true);
        }
        if self.pane.due().is_some_and(|at| at <= now) {
            self.pane_is_late();
        }
        if self.inside.due.is_some_and(|at| at <= now) {
            self.read_news();
        }
        let roll = self.pull.as_ref().and_then(Pull::due);
        if roll.is_some_and(|at| at <= now) {
            self.roll_on();
        }
        if self
            .said
            .as_ref()
            .is_some_and(|(_, at)| *at + SAID_FOR <= now)
        {
            self.said = None;
            self.is_dirty = true;
        }
    }

    /// Guarda o que vale para a próxima vez.
    pub fn finish(&mut self) {
        let has_results = self.has_results();
        let left = self.trail.closed(has_results, Instant::now());
        self.remember(left);
        self.settings.save(&self.home);
        self.save_extras();
    }

    /// Se o que está na tela já é a resposta da última busca.
    pub fn is_answered(&self) -> bool {
        self.view.status == Status::Ready && self.view.serial == self.serial
    }
}

/// A letra de quem não escolheu outra é a do sistema, e o Fontconfig sabe qual é.
const FONTS: &str = "system-ui";
