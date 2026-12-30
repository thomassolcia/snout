//! A janela no Wayland. Os números dos pedidos e dos avisos são os da ordem em que eles aparecem na descrição de cada protocolo.

use super::APP;
use super::arrow;
use super::canvas::Area;
use super::screen::{
    ASIDE, Board, Button, Clip, Cursor, Deed, Layer, News, Post, Screen, Side, Tag, form,
};
use super::sheet::Sheet;
use super::wire::{Arg::*, DISPLAY, Event, Wire};
use snout::design::LEAST_SIZE;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

/// O que o gerenciador de janelas oferece. Zero quer dizer que ele não tem.
#[derive(Default)]
struct Offers {
    compositor: u32,
    shm: u32,
    seat: u32,
    base: u32,
    decorations: u32,
    shapes: u32,
    viewporter: u32,
    fractions: u32,
    clips: u32,
    activation: u32,
}

struct Page {
    id: u32,
    sheet: Sheet,
    is_busy: bool,
    is_clear: bool,
}

/// Uma janela ou um menu.
#[derive(Default)]
struct Surface {
    id: u32,
    shell: u32,
    /// O que faz dela uma janela comum ou um menu.
    role: u32,
    viewport: u32,
    pages: Vec<Page>,
    /// A folha em que se está desenhando, e o tamanho dela.
    page: usize,
    dots: (i32, i32),
    frame: u32,
    size: (i32, i32),
    next: (i32, i32),
    is_ready: bool,
}

/// O que está sendo levado com o mouse para outro programa.
#[derive(Default)]
struct Load {
    source: u32,
    clip: Clip,
    /// O desenho que acompanha a seta, e quem diz o tamanho dele sem contar a ampliação.
    icon: arrow::Pointer,
    viewport: u32,
}

pub struct Wayland {
    wire: Wire,
    post: Post,
    offers: Offers,
    registry: u32,
    /// O pedido que volta quando a lista do que há terminou.
    end: u32,
    layers: Vec<Surface>,
    fraction: u32,
    decoration: u32,
    pointer: u32,
    shape: u32,
    keyboard: u32,
    zoom: u32,
    /// O número da última coisa que a pessoa fez, que o Wayland pede para deixar copiar.
    serial: u32,
    /// O número de quando ela apertou um botão ou uma tecla. O GNOME fecha na hora um menu pedido com o número de quando ela soltou.
    press: u32,
    enter: u32,
    over: Option<Layer>,
    cursor: Option<Cursor>,
    arrow: Option<arrow::Pointer>,
    clips: u32,
    /// As formas de cada oferta que chegou, e a que está na área de transferência.
    offered: HashMap<u32, Vec<String>>,
    holding: u32,
    /// A do que está sendo arrastado por cima da janela.
    passing: u32,
    /// O que nós copiamos.
    source: u32,
    clip: Clip,
    load: Load,
    /// O número de quando o botão do mouse desceu, que é o que vale para levar algo com ele.
    grip: u32,
    /// Se quem leva pode dizer que é só para copiar. Os gerenciadores antigos não sabiam disso.
    has_actions: bool,
    /// A roda manda primeiro quantos passos deu, quando sabe.
    steps: Option<f32>,
    /// Se a janela nasce maximizada.
    is_wide: bool,
    title: String,
    /// A senha que quem abriu o programa deixou, para a janela já nascer na frente das outras.
    token: Option<String>,
}

/// Da primeira resposta até a janela existir passam só alguns avisos. Quem não tem o básico é recusado aqui, para a pessoa poder ser atendida pelo X11.
pub fn open(post: Post, size: (i32, i32), is_wide: bool) -> io::Result<Wayland> {
    let mut this = Wayland::new(Wire::open()?, post, size, is_wide);
    this.registry = this.wire.make(DISPLAY, 1, &[]);
    this.end = this.wire.make(DISPLAY, 0, &[]);
    this.wire.flush()?;
    let mut news = Vec::new();
    while this.end != 0 {
        this.read(&mut news)?;
    }
    Ok(this)
}

impl Wayland {
    fn new(wire: Wire, post: Post, size: (i32, i32), is_wide: bool) -> Self {
        Self {
            wire,
            post,
            offers: Offers::default(),
            registry: 0,
            end: 0,
            layers: vec![Surface {
                next: size,
                ..Surface::default()
            }],
            fraction: 0,
            decoration: 0,
            pointer: 0,
            shape: 0,
            keyboard: 0,
            zoom: 120,
            serial: 0,
            press: 0,
            enter: 0,
            over: None,
            cursor: None,
            arrow: None,
            clips: 0,
            offered: HashMap::new(),
            holding: 0,
            passing: 0,
            source: 0,
            clip: Clip::default(),
            load: Load::default(),
            grip: 0,
            has_actions: false,
            steps: None,
            is_wide,
            title: "Snout".to_owned(),
            token: std::env::var("XDG_ACTIVATION_TOKEN").ok(),
        }
    }

    fn build(&mut self) -> io::Result<()> {
        let offers = &self.offers;
        if offers.compositor == 0 || offers.shm == 0 || offers.base == 0 {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let main = self.surface();
        self.layers[0] = Surface {
            next: self.layers[0].next,
            ..main
        };
        let (wire, offers, main) = (&mut self.wire, &self.offers, &mut self.layers[0]);
        main.role = wire.make(main.shell, 1, &[]);
        wire.send(main.role, 2, &[S(&self.title)]);
        wire.send(main.role, 3, &[S(APP)]);
        wire.send(main.role, 8, &[I(LEAST_SIZE.0), I(LEAST_SIZE.1)]);
        if self.is_wide {
            wire.send(main.role, 9, &[]);
        }
        if offers.viewporter != 0 && offers.fractions != 0 {
            self.fraction = wire.make(offers.fractions, 1, &[U(main.id)]);
        }
        if offers.decorations != 0 && std::env::var_os("SNOUT_MOLDURA").is_none() {
            self.decoration = wire.make(offers.decorations, 1, &[U(main.role)]);
            wire.send(self.decoration, 1, &[U(2)]);
        }
        wire.send(main.id, 6, &[]);
        Ok(())
    }

    fn surface(&mut self) -> Surface {
        let (wire, offers) = (&mut self.wire, &self.offers);
        let id = wire.make(offers.compositor, 0, &[]);
        let shell = wire.make(offers.base, 2, &[U(id)]);
        let has_fractions = offers.viewporter != 0 && offers.fractions != 0;
        let viewport = if has_fractions {
            wire.make(offers.viewporter, 1, &[U(id)])
        } else {
            0
        };
        Surface {
            id,
            shell,
            viewport,
            ..Surface::default()
        }
    }

    fn drop_surface(&mut self, mut surface: Surface) {
        for page in surface.pages.drain(..) {
            self.wire.send(page.id, 0, &[]);
        }
        // Do menor para o maior: quem faz dela um menu, a moldura e só então ela.
        for (id, code) in [
            (surface.viewport, 0),
            (surface.role, 0),
            (surface.shell, 0),
            (surface.id, 0),
        ] {
            if id != 0 {
                self.wire.send(id, code, &[]);
            }
        }
        if self.over.is_some_and(|over| over >= self.layers.len()) {
            self.over = None;
        }
    }

    fn layer_of(&self, surface: u32) -> Option<Layer> {
        self.layers.iter().position(|layer| layer.id == surface)
    }

    fn offer(&mut self, mut event: Event) {
        let (name, interface, version) = (event.u(), event.text(), event.u());
        let offers = &mut self.offers;
        let (place, most) = match interface.as_str() {
            "wl_compositor" => (&mut offers.compositor, 4),
            "wl_shm" => (&mut offers.shm, 1),
            "wl_seat" => (&mut offers.seat, 5),
            "xdg_wm_base" => (&mut offers.base, 2),
            "zxdg_decoration_manager_v1" => (&mut offers.decorations, 1),
            "wp_cursor_shape_manager_v1" => (&mut offers.shapes, 1),
            "wp_viewporter" => (&mut offers.viewporter, 1),
            "wp_fractional_scale_manager_v1" => (&mut offers.fractions, 1),
            "wl_data_device_manager" => (&mut offers.clips, 3),
            "xdg_activation_v1" => (&mut offers.activation, 1),
            _ => return,
        };
        if *place == 0 {
            self.has_actions |= interface == "wl_data_device_manager" && version >= 3;
            *place = self.wire.new_id();
            let args = [U(name), S(&interface), U(version.min(most)), U(*place)];
            self.wire.send(self.registry, 0, &args);
        }
    }

    fn handle(&mut self, mut event: Event, news: &mut Vec<News>) -> io::Result<()> {
        let object = event.object;
        match (object, event.code) {
            (DISPLAY, 0) => {
                let (object, code, why) = (event.u(), event.u(), event.text());
                return Err(io::Error::other(format!("{object} {code}: {why}")));
            }
            (DISPLAY, 1) => {
                let id = event.u();
                self.wire.give_back(id);
            }
            (id, 0) if id == self.registry => self.offer(event),
            // Tudo o que o gerenciador oferece já veio. O número volta a ser usado depois, e por isso é esquecido.
            (id, 0) if id == self.end => {
                self.end = 0;
                self.build()?;
                let offers = &self.offers;
                if offers.clips != 0 && offers.seat != 0 {
                    self.clips = self.wire.make(offers.clips, 1, &[U(offers.seat)]);
                }
            }
            (id, 0) if id == self.offers.base => {
                let serial = event.u();
                self.wire.send(id, 3, &[U(serial)]);
            }
            (id, 0) if id == self.fraction => {
                self.zoom = event.u().clamp(60, 1200);
                news.push(News::Zoom(self.zoom));
            }
            (id, 0) if id == self.decoration => news.push(News::Framed(event.u() == 2)),
            (id, 0) if id == self.offers.seat => self.meet(event.u(), news),
            (id, code) if id == self.pointer => self.point(code, event, news),
            (id, code) if id == self.keyboard => self.type_in(code, event, news),
            (id, code) if id == self.clips => self.hear_clips(code, event),
            (id, code) if id != 0 && (id == self.source || id == self.load.source) => {
                self.give(id, code, event);
            }
            (id, 0) if self.offered.contains_key(&id) => {
                let form = event.text();
                self.offered.entry(id).or_default().push(form);
            }
            (id, code) => self.hear_surface(id, code, event, news),
        }
        Ok(())
    }

    /// O mouse e o teclado podem chegar, sumir e voltar com a janela aberta.
    fn meet(&mut self, has: u32, news: &mut Vec<News>) {
        let seat = self.offers.seat;
        if has & 1 != 0 && self.pointer == 0 {
            self.pointer = self.wire.make(seat, 0, &[]);
            if self.offers.shapes != 0 {
                self.shape = self.wire.make(self.offers.shapes, 1, &[U(self.pointer)]);
            }
        }
        if has & 2 != 0 && self.keyboard == 0 {
            self.keyboard = self.wire.make(seat, 1, &[]);
        }
        if has & 1 == 0 && self.pointer != 0 {
            if self.shape != 0 {
                self.wire.send(std::mem::take(&mut self.shape), 0, &[]);
            }
            self.wire.send(std::mem::take(&mut self.pointer), 1, &[]);
            self.over = None;
            news.push(News::Leave);
        }
        if has & 2 == 0 && self.keyboard != 0 {
            self.wire.send(std::mem::take(&mut self.keyboard), 0, &[]);
            news.push(News::Unheard);
        }
    }

    fn hear_surface(&mut self, id: u32, code: u16, mut event: Event, news: &mut Vec<News>) {
        let wire = &mut self.wire;
        for (at, layer) in self.layers.iter_mut().enumerate() {
            match code {
                0 if id == layer.frame => layer.frame = 0,
                0 if id == layer.shell => {
                    let serial = event.u();
                    wire.send(id, 4, &[U(serial)]);
                    (layer.size, layer.is_ready) = (layer.next, true);
                    // Quem ainda espera por um quadro com o tamanho de antes não o receberia.
                    layer.frame = 0;
                    news.push(News::Size(at, layer.size.0, layer.size.1));
                }
                0 if id == layer.role && at == 0 => {
                    let (w, h, states) = (event.i(), event.i(), event.bytes());
                    if w > 0 && h > 0 {
                        layer.next = (w, h);
                    }
                    let states = states.as_chunks::<4>().0.iter().map(|s| s[0]);
                    let has = |wanted: u8| states.clone().any(|state| state == wanted);
                    self.is_wide = has(1);
                    news.push(News::State {
                        is_active: has(4),
                        is_wide: has(1),
                        is_full: has(2),
                    });
                }
                1 if id == layer.role && at == 0 => news.push(News::Close),
                0 if id == layer.role => {
                    event.i();
                    event.i();
                    layer.next = (event.i(), event.i());
                }
                1 if id == layer.role => news.push(News::Dismissed),
                0 => {
                    let Some(page) = layer.pages.iter_mut().find(|page| page.id == id) else {
                        continue;
                    };
                    page.is_busy = false;
                }
                _ => continue,
            }
            return;
        }
    }

    fn push_down(&mut self, is_down: bool) {
        if is_down {
            self.press = self.serial;
        }
    }

    fn point(&mut self, code: u16, mut event: Event, news: &mut Vec<News>) {
        match code {
            0 => {
                self.enter = event.u();
                let surface = event.u();
                (self.over, self.cursor) = (self.layer_of(surface), None);
                if let Some(layer) = self.over {
                    news.push(News::Point(layer, event.fixed(), event.fixed()));
                }
            }
            1 => {
                event.u();
                // Ao passar de uma janela nossa para outra, o aviso da nova pode já ter chegado.
                if self.over == self.layer_of(event.u()) {
                    self.over = None;
                    news.push(News::Leave);
                }
            }
            2 => {
                event.u();
                if let Some(layer) = self.over {
                    news.push(News::Point(layer, event.fixed(), event.fixed()));
                }
            }
            3 => {
                self.serial = event.u();
                event.u();
                let button = match event.u() {
                    0x110 => Button::Left,
                    0x111 => Button::Right,
                    0x112 => Button::Middle,
                    _ => return,
                };
                let is_down = event.u() == 1;
                self.push_down(is_down);
                if is_down {
                    self.grip = self.serial;
                }
                news.push(if is_down {
                    News::Press(button)
                } else {
                    News::Release(button)
                });
            }
            4 => {
                event.u();
                let is_side = event.u() == 1;
                // Um passo da roda vale 10 ou 15 pontos, conforme o gerenciador. O número de passos, quando vem, é o que diz a verdade.
                let far = event.fixed();
                let lines = self.steps.take().unwrap_or(far / 5.0);
                news.push(if is_side {
                    News::Slide(lines)
                } else {
                    News::Wheel(lines)
                });
            }
            8 => {
                event.u();
                self.steps = Some(event.i() as f32 * 3.0);
            }
            _ => {}
        }
    }

    fn type_in(&mut self, code: u16, mut event: Event, news: &mut Vec<News>) {
        match code {
            0 => {
                event.u();
                if let Some(file) = self.wire.files.pop_front() {
                    news.push(News::Board(Board::File(file, event.u())));
                }
            }
            1 => self.serial = event.u(),
            2 => news.push(News::Unheard),
            3 => {
                self.serial = event.u();
                event.u();
                let (key, is_down) = (event.u(), event.u() == 1);
                self.push_down(is_down);
                news.push(News::Key { key, is_down });
            }
            4 => {
                event.u();
                let held = [event.u(), event.u(), event.u(), event.u()];
                news.push(News::Hold(held));
            }
            5 => news.push(News::Pace(event.u(), event.u())),
            _ => {}
        }
    }

    fn hear_clips(&mut self, code: u16, mut event: Event) {
        match code {
            0 => _ = self.offered.insert(event.u(), Vec::new()),
            // Algo arrastado por cima da janela, que pode ser nosso. Não aceitamos nada, mas jogar a oferta fora antes de ela sair desmancharia o arraste.
            1 => {
                for _ in 0..4 {
                    event.u();
                }
                self.passing = event.u();
            }
            2 | 4 => {
                let id = std::mem::take(&mut self.passing);
                self.forget(id);
            }
            5 => {
                let old = std::mem::replace(&mut self.holding, event.u());
                self.forget(old);
            }
            _ => {}
        }
    }

    fn forget(&mut self, offer: u32) {
        if self.offered.remove(&offer).is_some() {
            self.wire.send(offer, 2, &[]);
        }
    }

    /// Oferece um conteúdo em todas as formas dele.
    fn present(&mut self, clip: &Clip) -> u32 {
        let source = self.wire.make(self.offers.clips, 0, &[]);
        for form in clip.forms() {
            self.wire.send(source, 0, &[S(form)]);
        }
        source
    }

    /// Alguém está colando o que copiamos ou recebendo o que levamos, ou isso acabou.
    fn give(&mut self, id: u32, code: u16, mut event: Event) {
        let is_load = id == self.load.source;
        match code {
            1 => {
                let form = event.text();
                let Some(file) = self.wire.files.pop_front() else {
                    return;
                };
                let clip = if is_load { &self.load.clip } else { &self.clip };
                let data = clip.data(&form).unwrap_or_default();
                // Quem cola pode demorar a ler, e a janela não espera por ele.
                std::thread::spawn(move || _ = File::from(file).write_all(&data));
            }
            // Ninguém quis, ou quem recebeu já terminou de ler.
            2 | 4 if is_load => self.unload(),
            2 => {
                self.wire.send(std::mem::take(&mut self.source), 1, &[]);
                self.clip = Clip::default();
            }
            _ => {}
        }
    }

    fn unload(&mut self) {
        let mut load = std::mem::take(&mut self.load);
        if load.source != 0 {
            self.wire.send(load.source, 1, &[]);
        }
        if load.viewport != 0 {
            self.wire.send(load.viewport, 0, &[]);
        }
        load.icon.leave(&mut self.wire);
    }

    fn pages(&mut self, layer: Layer, is_clear: bool) -> io::Result<Option<usize>> {
        let surface = &mut self.layers[layer];
        let (w, h) = surface.dots;
        let len = (w * h) as usize;
        let is_same = |page: &Page| page.sheet.len() == len && page.is_clear == is_clear;
        if !surface.pages.iter().all(is_same) {
            for page in std::mem::take(&mut surface.pages) {
                self.wire.send(page.id, 0, &[]);
            }
        }
        if let Some(at) = surface.pages.iter().position(|page| !page.is_busy) {
            return Ok(Some(at));
        }
        // A segunda folha só existe com quem demora a soltar a primeira.
        if surface.pages.len() == 2 {
            return Ok(None);
        }
        let sheet = Sheet::new(len)?;
        let args = [Fd(sheet.file.as_raw_fd()), I(len as i32 * 4)];
        let pool = self.wire.make(self.offers.shm, 0, &args);
        let kind = u32::from(!is_clear);
        let args = [I(0), I(w), I(h), I(w * 4), U(kind)];
        let id = self.wire.make(pool, 0, &args);
        self.wire.send(pool, 1, &[]);
        self.wire.flush()?;
        surface.pages.push(Page {
            id,
            sheet,
            is_busy: false,
            is_clear,
        });
        Ok(Some(surface.pages.len() - 1))
    }
}

impl Screen for Wayland {
    fn fd(&self) -> RawFd {
        self.wire.fd()
    }

    fn flush(&mut self) -> io::Result<()> {
        self.wire.flush()
    }

    fn read(&mut self, news: &mut Vec<News>) -> io::Result<()> {
        for event in self.wire.read()? {
            self.handle(event, news)?;
        }
        self.wire.flush()
    }

    fn sheet(
        &mut self,
        layer: Layer,
        size: (i32, i32),
        is_clear: &mut bool,
    ) -> io::Result<Option<&mut [u32]>> {
        let surface = &mut self.layers[layer];
        if !surface.is_ready || surface.frame != 0 {
            return Ok(None);
        }
        surface.dots = size;
        let Some(at) = self.pages(layer, *is_clear)? else {
            return Ok(None);
        };
        let surface = &mut self.layers[layer];
        surface.page = at;
        Ok(Some(surface.pages[at].sheet.dots()))
    }

    fn show(&mut self, layer: Layer) -> io::Result<()> {
        let (wire, surface) = (&mut self.wire, &mut self.layers[layer]);
        let page = &mut surface.pages[surface.page];
        page.is_busy = true;
        if surface.viewport != 0 {
            let (w, h) = surface.size;
            wire.send(surface.viewport, 2, &[I(w), I(h)]);
        }
        let (w, h) = surface.dots;
        wire.send(surface.id, 1, &[U(page.id), I(0), I(0)]);
        wire.send(surface.id, 9, &[I(0), I(0), I(w), I(h)]);
        surface.frame = wire.make(surface.id, 3, &[]);
        wire.send(surface.id, 6, &[]);
        // Antes de a janela aparecer não haveria o que pôr na frente.
        if let Some(token) = self
            .token
            .take_if(|_| layer == 0 && self.offers.activation != 0)
        {
            wire.send(self.offers.activation, 2, &[S(&token), U(surface.id)]);
        }
        wire.flush()
    }

    fn title(&mut self, title: &str) {
        title.clone_into(&mut self.title);
        // Guardada no ícone, a janela não existe para o sistema, e o título vai com ela quando voltar.
        if self.layers[0].role != 0 {
            self.wire.send(self.layers[0].role, 2, &[S(title)]);
        }
    }

    fn cursor(&mut self, cursor: Cursor) {
        if self.pointer == 0 || self.cursor == Some(cursor) {
            return;
        }
        self.cursor = Some(cursor);
        if self.shape != 0 {
            let number = match cursor {
                Cursor::Arrow => 1,
                Cursor::Text => 9,
                Cursor::Hand => 4,
                Cursor::Column => 30,
                Cursor::Edge(edges) => match edges {
                    1 => 19,
                    2 => 22,
                    4 => 25,
                    8 => 18,
                    5 => 21,
                    9 => 20,
                    6 => 24,
                    _ => 23,
                },
            };
            self.wire.send(self.shape, 1, &[U(self.enter), U(number)]);
            return;
        }
        // Um gerenciador mais antigo não desenha o cursor, e quem não manda um fica sem.
        let zoom = self.zoom.div_ceil(120).max(1) as i32;
        let Some(image) = arrow::load(cursor, zoom) else {
            return;
        };
        let offers = &self.offers;
        let pointer = self.arrow.get_or_insert_default();
        pointer.show(&mut self.wire, offers.compositor, offers.shm, &image, zoom);
        let (x, y) = (image.spot.0 / zoom, image.spot.1 / zoom);
        let args = [U(self.enter), U(pointer.surface), I(x), I(y)];
        self.wire.send(self.pointer, 0, &args);
    }

    fn act(&mut self, deed: Deed) {
        let (seat, serial, window) = (self.offers.seat, self.press, self.layers[0].role);
        match deed {
            Deed::Move => self.wire.send(window, 5, &[U(seat), U(serial)]),
            Deed::Edge(edges) => {
                self.wire.send(window, 6, &[U(seat), U(serial), U(edges)]);
            }
            Deed::Least => self.wire.send(window, 13, &[]),
            // Só ele sabe se a janela já está grande, e o pedido certo sai do que ele disse por último.
            Deed::Most => self.wire.send(window, 9, &[]),
            Deed::Back => self.wire.send(window, 10, &[]),
            Deed::Fill => self.wire.send(window, 11, &[U(0)]),
            Deed::Unfill => self.wire.send(window, 12, &[]),
            // Aqui só a pessoa pode pedir isso, no menu que o sistema abre na barra de título.
            Deed::Top(_) => {}
            Deed::Menu(x, y) => {
                let args = [U(seat), U(serial), I(x), I(y)];
                self.wire.send(window, 4, &args);
            }
        }
    }

    fn open(&mut self, from: Area, side: Side, size: (i32, i32)) {
        let place = self.wire.make(self.offers.base, 1, &[]);
        let (w, h) = (size.0.max(1), size.1.max(1));
        self.wire.send(place, 1, &[I(w), I(h)]);
        let area = [I(from.x), I(from.y), I(from.w.max(1)), I(from.h.max(1))];
        self.wire.send(place, 2, &area);
        // Um menu que não cabe passa para o outro lado e, em último caso, encolhe e rola.
        const SLIDE_X: u32 = 1;
        const SLIDE_Y: u32 = 2;
        const FLIP_X: u32 = 4;
        const FLIP_Y: u32 = 8;
        const SHRINK: u32 = 32;
        let (anchor, gravity, fix) = match side {
            Side::Below => (6, 8, SLIDE_X | FLIP_Y | SLIDE_Y | SHRINK),
            Side::BelowRight => (8, 6, SLIDE_X | FLIP_Y | SLIDE_Y | SHRINK),
            Side::Beside => (7, 8, FLIP_X | SLIDE_Y | SHRINK),
        };
        self.wire.send(place, 3, &[U(anchor)]);
        self.wire.send(place, 4, &[U(gravity)]);
        self.wire.send(place, 5, &[U(fix)]);
        let mut surface = self.surface();
        let parent = self.layers.last().map_or(0, |layer| layer.shell);
        surface.role = self.wire.make(surface.shell, 2, &[U(parent), U(place)]);
        self.wire.send(place, 0, &[]);
        surface.next = (w, h);
        let args = [U(self.offers.seat), U(self.press)];
        self.wire.send(surface.role, 1, &args);
        self.wire.send(surface.id, 6, &[]);
        self.layers.push(surface);
    }

    fn close(&mut self, left: usize) {
        while self.layers.len() > left + 1 {
            let surface = self.layers.pop().unwrap();
            self.drop_surface(surface);
        }
    }

    fn copy(&mut self, clip: Clip) {
        if self.clips == 0 {
            return;
        }
        let source = self.present(&clip);
        self.wire.send(self.clips, 1, &[U(source), U(self.serial)]);
        // O de antes recebe o aviso de que perdeu o lugar quando já não é o nosso, e por isso sai aqui.
        let old = std::mem::replace(&mut self.source, source);
        if old != 0 {
            self.wire.send(old, 1, &[]);
        }
        self.clip = clip;
    }

    fn drag(&mut self, clip: Clip, tag: Tag) {
        self.unload();
        if self.clips == 0 {
            return;
        }
        let source = self.present(&clip);
        if self.has_actions {
            const COPY: u32 = 1;
            self.wire.send(source, 2, &[U(COPY)]);
        }
        let mut icon = arrow::Pointer::default();
        icon.surface = self.wire.make(self.offers.compositor, 0, &[]);
        let args = [source, self.layers[0].id, icon.surface, self.grip];
        self.wire.send(self.clips, 0, &args.map(U));
        // O canto da figura fica na ponta da seta, e a folga transparente é o que a põe ao lado.
        let aside = ASIDE * self.zoom as i32 / 120;
        let size = (tag.size.0 + aside, tag.size.1 + aside);
        let mut dots = vec![0; (size.0 * size.1) as usize];
        let rows = dots.chunks_mut(size.0 as usize).skip(aside as usize);
        for (row, own) in rows.zip(tag.dots.chunks(tag.size.0 as usize)) {
            row[aside as usize..].copy_from_slice(own);
        }
        let mut viewport = 0;
        if self.offers.viewporter != 0 {
            let args = [U(icon.surface)];
            viewport = self.wire.make(self.offers.viewporter, 1, &args);
            let real = |dots: i32| I((dots * 120 / self.zoom as i32).max(1));
            self.wire.send(viewport, 2, &[real(size.0), real(size.1)]);
        }
        let image = arrow::Image {
            size,
            spot: (0, 0),
            dots,
        };
        let offers = &self.offers;
        icon.show(&mut self.wire, offers.compositor, offers.shm, &image, 1);
        self.load = Load {
            source,
            clip,
            icon,
            viewport,
        };
    }

    fn paste(&mut self) {
        if self.source != 0 {
            self.post.send(News::Pasted(self.clip.text.clone()));
            return;
        }
        let Some(forms) = self.offered.get(&self.holding) else {
            return;
        };
        let Some(form) = form::TEXTS
            .iter()
            .find(|form| forms.iter().any(|f| f == *form))
        else {
            return;
        };
        let mut ends = [0; 2];
        // SAFETY: a chamada só preenche os dois números, e cada ponta passa a ter um dono só.
        let (from, to) = unsafe {
            if libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
                return;
            }
            (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1]))
        };
        self.wire
            .send(self.holding, 1, &[S(form), Fd(to.as_raw_fd())]);
        if self.wire.flush().is_err() {
            return;
        }
        drop(to);
        let post = self.post.clone();
        std::thread::spawn(move || {
            const MOST: u64 = 1 << 20;
            let mut raw = Vec::new();
            if File::from(from).take(MOST).read_to_end(&mut raw).is_ok() {
                let text = String::from_utf8_lossy(&raw).into_owned();
                post.send(News::Pasted(text));
            }
        });
    }

    fn is_owner(&self) -> bool {
        self.source != 0
    }

    fn vanish(&mut self, size: (i32, i32)) {
        self.close(0);
        let surface = std::mem::take(&mut self.layers[0]);
        self.layers[0].next = size;
        (self.over, self.cursor) = (None, None);
        for id in [&mut self.fraction, &mut self.decoration] {
            if *id != 0 {
                self.wire.send(std::mem::take(id), 0, &[]);
            }
        }
        self.drop_surface(surface);
    }

    /// Sem a senha, o Wayland não deixa um programa se pôr na frente. Uma janela nova, sim, então a nossa sai e entra de novo, no espaço de trabalho em que a pessoa está.
    fn rise(&mut self, token: Option<String>) -> io::Result<()> {
        let id = self.layers[0].id;
        if id == 0 {
            self.token = token;
            return self.build();
        }
        if let Some(token) = token.filter(|_| self.offers.activation != 0) {
            self.wire
                .send(self.offers.activation, 2, &[S(&token), U(id)]);
            return Ok(());
        }
        self.vanish(self.layers[0].size);
        self.build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(object: u32, code: u16, args: &[u32]) -> Event {
        let size = 8 + 4 * args.len() as u32;
        let words = [object, size << 16 | u32::from(code)];
        let words = words.iter().chain(args);
        let mut raw: Vec<u8> = words.flat_map(|word| word.to_ne_bytes()).collect();
        super::super::wire::split(&mut raw).remove(0)
    }

    /// O botão desce, uma tecla é apertada no meio, e o que vale para levar os arquivos ainda é o número do botão.
    #[test]
    fn arquivos_vao_com_o_mouse_ate_quem_os_recebe() {
        let (wire, mut other) = Wire::pair();
        let (post, _news) = Post::new().unwrap();
        let mut screen = Wayland::new(wire, post, (800, 600), false);
        (screen.offers.clips, screen.clips, screen.has_actions) = (70, 71, true);
        (screen.offers.compositor, screen.offers.shm) = (72, 73);
        let mut news = Vec::new();
        screen.point(3, event(9, 3, &[5, 0, 0x110, 1]), &mut news);
        screen.type_in(3, event(9, 3, &[6, 0, 29, 1]), &mut news);
        let clip = Clip {
            text: "/a b".to_owned(),
            files: vec![b"/a b".to_vec()],
            is_cut: false,
        };
        let tag = Tag {
            dots: vec![0xFF00_00FF; 6],
            size: (3, 2),
        };
        screen.drag(clip.clone(), tag.clone());
        screen.wire.flush().unwrap();
        // A figura vai num pedido à parte, e o resto pode chegar antes dela.
        let (icon, mut asked) = (screen.load.icon.surface, Vec::new());
        while !asked
            .iter()
            .any(|e: &Event| (e.object, e.code) == (icon, 6))
        {
            asked.extend(other.read().unwrap());
        }
        let find = |object: u32, code: u16| {
            let is_it = |event: &&Event| event.object == object && event.code == code;
            asked.iter().find(is_it).unwrap().clone()
        };
        let mut start = find(71, 0);
        let (source, _, icon, serial) = (start.u(), start.u(), start.u(), start.u());
        assert_eq!(serial, 5);
        assert_eq!(
            (source, icon),
            (screen.load.source, screen.load.icon.surface)
        );
        let forms = asked.iter().filter(|e| e.object == source && e.code == 0);
        let forms: Vec<_> = forms.map(|event| event.clone().text()).collect();
        assert_eq!(forms, clip.forms());
        assert_eq!(find(source, 2).u(), 1, "só para copiar");
        // A figura tem a folga que a põe ao lado da seta.
        let mut damage = find(icon, 9);
        damage.u();
        damage.u();
        assert_eq!((damage.i(), damage.i()), (3 + ASIDE, 2 + ASIDE));
        // O que foi copiado antes não tem nada a ver com isto.
        assert!(!screen.is_owner());
        screen.give(source, 4, event(source, 4, &[]));
        assert_eq!((screen.load.source, screen.load.icon.surface), (0, 0));
        screen.wire.flush().unwrap();
        let left = other.read().unwrap();
        assert!(left.iter().any(|e| (e.object, e.code) == (source, 1)));
        assert!(left.iter().any(|e| (e.object, e.code) == (icon, 0)));
        // Um gerenciador antigo derrubaria quem dissesse o que ele não conhece.
        screen.has_actions = false;
        screen.drag(clip, tag);
        let source = screen.load.source;
        screen.wire.flush().unwrap();
        let asked = other.read().unwrap();
        assert!(!asked.iter().any(|e| (e.object, e.code) == (source, 2)));
    }

    /// Guardada no ícone, a janela deixa de existir para o sistema. Um pedido feito em nome dela derrubaria o programa.
    #[test]
    fn janela_guardada_nao_pede_nada_e_volta_do_mesmo_tamanho() {
        let (wire, mut other) = Wire::pair();
        let (post, _news) = Post::new().unwrap();
        let mut screen = Wayland::new(wire, post, (800, 600), false);
        let offers = &mut screen.offers;
        (offers.compositor, offers.shm, offers.base) = (72, 73, 74);
        offers.activation = 75;
        screen.build().unwrap();
        // Maximizada, ela volta sabendo o tamanho que tinha antes disso.
        screen.layers[0].size = (1280, 777);
        screen.wire.flush().unwrap();
        other.read().unwrap();
        screen.vanish((640, 480));
        screen.title("praia - Snout");
        screen.wire.flush().unwrap();
        let asked = other.read().unwrap();
        assert!(asked.iter().all(|event| event.object != 0));
        assert_eq!(screen.layers[0].id, 0);
        screen.rise(Some("abc".to_owned())).unwrap();
        assert_eq!(screen.layers[0].next, (640, 480));
        screen.wire.flush().unwrap();
        let role = screen.layers[0].role;
        let mut asked = other.read().unwrap().into_iter();
        let title = asked.find(|event| (event.object, event.code) == (role, 2));
        assert_eq!(title.unwrap().text(), "praia - Snout");
        // A senha só vale depois do primeiro desenho.
        assert_eq!(screen.token.as_deref(), Some("abc"));
    }

    /// O que levamos passa primeiro por cima da nossa janela. Jogar a oferta fora ali seria desistir dela em nome de todos.
    #[test]
    fn oferta_que_passa_por_cima_so_sai_quando_o_mouse_sai() {
        let (wire, mut other) = Wire::pair();
        let (post, _news) = Post::new().unwrap();
        let mut screen = Wayland::new(wire, post, (800, 600), false);
        const OFFER: u32 = 0xFF00_0000;
        let mut gone = |screen: &mut Wayland| {
            // Um pedido qualquer no fim, para a leitura não ficar esperando.
            screen.wire.send(1, 0, &[U(2)]);
            screen.wire.flush().unwrap();
            let asked = other.read().unwrap();
            asked.iter().any(|e| (e.object, e.code) == (OFFER, 2))
        };
        for left in [2, 4] {
            screen.hear_clips(0, event(9, 0, &[OFFER]));
            screen.hear_clips(1, event(9, 1, &[5, 1, 0, 0, OFFER]));
            screen.hear_clips(3, event(9, 3, &[0, 0, 0]));
            assert!(!gone(&mut screen));
            screen.hear_clips(left, event(9, left, &[]));
            assert!(gone(&mut screen));
            assert!(screen.offered.is_empty());
        }
    }

    #[test]
    fn menu_e_pedido_com_o_numero_de_quando_a_pessoa_apertou() {
        let (wire, mut other) = Wire::pair();
        let (post, _news) = Post::new().unwrap();
        let mut screen = Wayland::new(wire, post, (800, 600), false);
        screen.offers.seat = 90;
        let mut news = Vec::new();
        let press = |serial, is_down| event(9, 3, &[serial, 0, 0x110, is_down]);
        screen.point(3, press(5, 1), &mut news);
        screen.point(3, press(6, 0), &mut news);
        // O teclado entra no menu que já está aberto, e o submenu é aberto só passando o mouse.
        screen.type_in(1, event(9, 1, &[7, 0, 0]), &mut news);
        screen.open(Area::new(0, 0, 10, 10), Side::Beside, (50, 50));
        screen.act(Deed::Move);
        screen.wire.flush().unwrap();
        let popup = screen.layers[1].role;
        let asked: Vec<_> = other.read().unwrap();
        let serial = |object: u32, code: u16| {
            let is_it = |event: &&Event| event.object == object && event.code == code;
            let mut event = asked.iter().rev().find(is_it).unwrap().clone();
            (event.u(), event.u())
        };
        assert_eq!(serial(popup, 1), (90, 5));
        assert_eq!(serial(screen.layers[0].role, 5), (90, 5));
        assert_eq!(screen.serial, 7);
    }
}
