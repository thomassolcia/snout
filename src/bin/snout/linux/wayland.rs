//! The window on Wayland. The numbers of the requests and events are those of the order in which they appear in each protocol's description.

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

/// What the window manager offers. Zero means it doesn't have it.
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

/// A window or a menu.
#[derive(Default)]
struct Surface {
    id: u32,
    shell: u32,
    /// What makes it an ordinary window or a menu.
    role: u32,
    viewport: u32,
    pages: Vec<Page>,
    /// The sheet being drawn on, and its size.
    page: usize,
    dots: (i32, i32),
    frame: u32,
    size: (i32, i32),
    next: (i32, i32),
    is_ready: bool,
}

/// What is being dragged with the mouse to another program.
#[derive(Default)]
struct Load {
    source: u32,
    clip: Clip,
    /// The drawing that follows the arrow, and what tells its size without counting the scaling.
    icon: arrow::Pointer,
    viewport: u32,
}

pub struct Wayland {
    wire: Wire,
    post: Post,
    offers: Offers,
    registry: u32,
    /// The request that comes back when the list of what there is has ended.
    end: u32,
    layers: Vec<Surface>,
    fraction: u32,
    decoration: u32,
    pointer: u32,
    shape: u32,
    keyboard: u32,
    zoom: u32,
    /// The number of the last thing the user did, which Wayland asks for to allow copying.
    serial: u32,
    /// The number of when they pressed a button or a key. GNOME closes at once a menu asked for with the number of when they released it.
    press: u32,
    enter: u32,
    over: Option<Layer>,
    cursor: Option<Cursor>,
    arrow: Option<arrow::Pointer>,
    clips: u32,
    /// The forms of each offer that arrived, and the one in the clipboard.
    offered: HashMap<u32, Vec<String>>,
    holding: u32,
    /// That of what is being dragged over the window.
    passing: u32,
    /// What we copied.
    source: u32,
    clip: Clip,
    load: Load,
    /// The number of when the mouse button went down, which is the one that counts for dragging something with it.
    grip: u32,
    /// Whether whoever drags can say it is only for copying. Old managers didn't know about that.
    has_actions: bool,
    /// The wheel first sends how many steps it took, when it knows.
    steps: Option<f32>,
    /// Whether the window starts maximized.
    is_wide: bool,
    title: String,
    /// The pass left by whoever launched the program, so the window already starts in front of the others.
    token: Option<String>,
}

/// Only a few events go by between the first answer and the window existing. Whoever lacks the basics is refused here, so the user can be served by X11.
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
        if offers.decorations != 0 && std::env::var_os("SNOUT_FRAME").is_none() {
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
        // From the smallest to the largest: what makes it a menu, the frame and only then the window itself.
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
            // Everything the manager offers has arrived. The number gets used again later, and so it is forgotten.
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

    /// The mouse and the keyboard may arrive, vanish and come back with the window open.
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
                    // Whoever is still waiting for a frame with the previous size would not get it.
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
                // When going from one of our windows to another, the event for the new one may have arrived already.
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
                // A wheel step is worth 10 or 15 pixels, depending on the manager. The number of steps, when it comes, is what tells the truth.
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
            // Something dragged over the window, which may be ours. We accept nothing, but throwing the offer away before it leaves would undo the drag.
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

    /// Offers a content in all its forms.
    fn present(&mut self, clip: &Clip) -> u32 {
        let source = self.wire.make(self.offers.clips, 0, &[]);
        for form in clip.forms() {
            self.wire.send(source, 0, &[S(form)]);
        }
        source
    }

    /// Someone is pasting what we copied or receiving what we dragged, or that is over.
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
                // Whoever pastes may take long to read, and the window doesn't wait for them.
                std::thread::spawn(move || _ = File::from(file).write_all(&data));
            }
            // Nobody wanted it, or whoever received it has finished reading.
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
        // The second sheet only exists with whoever takes long to release the first.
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
        // Before the window shows up there would be nothing to put in front.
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
        // Hidden in the tray, the window doesn't exist for the system, and the title goes with it when it comes back.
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
        // An older manager doesn't draw the cursor, and whoever doesn't send one goes without.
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
            // Only it knows whether the window is already maximized, and the right request comes from what it said last.
            Deed::Most => self.wire.send(window, 9, &[]),
            Deed::Back => self.wire.send(window, 10, &[]),
            Deed::Fill => self.wire.send(window, 11, &[U(0)]),
            Deed::Unfill => self.wire.send(window, 12, &[]),
            // Here only the user can ask for this, in the menu the system opens on the title bar.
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
        // A menu that doesn't fit moves to the other side and, as a last resort, shrinks and scrolls.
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
        // The previous one gets the notice that it lost its place when it is no longer ours, and so it goes away here.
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
        // The corner of the picture stays at the tip of the arrow, and the transparent gap is what puts it to the side.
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
        // SAFETY: the call only fills in the two numbers, and each end then has a single owner.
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

    /// Without the pass, Wayland doesn't let a program put itself in front. A new window can, so ours leaves and enters again, on the workspace the user is on.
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

    /// The button goes down, a key is pressed in the middle, and what counts for dragging the files is still the button's number.
    #[test]
    fn files_go_with_the_mouse_to_whoever_receives_them() {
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
        // The picture goes in a separate request, and the rest may arrive before it.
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
        assert_eq!(find(source, 2).u(), 1, "only to copy");
        // The picture has the gap that puts it beside the arrow.
        let mut damage = find(icon, 9);
        damage.u();
        damage.u();
        assert_eq!((damage.i(), damage.i()), (3 + ASIDE, 2 + ASIDE));
        // What was copied before has nothing to do with this.
        assert!(!screen.is_owner());
        screen.give(source, 4, event(source, 4, &[]));
        assert_eq!((screen.load.source, screen.load.icon.surface), (0, 0));
        screen.wire.flush().unwrap();
        let left = other.read().unwrap();
        assert!(left.iter().any(|e| (e.object, e.code) == (source, 1)));
        assert!(left.iter().any(|e| (e.object, e.code) == (icon, 0)));
        // An old manager would kill whoever said something it doesn't know.
        screen.has_actions = false;
        screen.drag(clip, tag);
        let source = screen.load.source;
        screen.wire.flush().unwrap();
        let asked = other.read().unwrap();
        assert!(!asked.iter().any(|e| (e.object, e.code) == (source, 2)));
    }

    /// Hidden in the tray, the window stops existing for the system. A request made on its behalf would bring the program down.
    #[test]
    fn hidden_window_asks_nothing_and_returns_at_the_same_size() {
        let (wire, mut other) = Wire::pair();
        let (post, _news) = Post::new().unwrap();
        let mut screen = Wayland::new(wire, post, (800, 600), false);
        let offers = &mut screen.offers;
        (offers.compositor, offers.shm, offers.base) = (72, 73, 74);
        offers.activation = 75;
        screen.build().unwrap();
        // Maximized, it comes back knowing the size it had before that.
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
        // The pass only counts after the first drawing.
        assert_eq!(screen.token.as_deref(), Some("abc"));
    }

    /// What we drag passes over our own window first. Throwing the offer away there would give it up on everyone's behalf.
    #[test]
    fn offer_passing_over_is_dropped_only_when_the_mouse_leaves() {
        let (wire, mut other) = Wire::pair();
        let (post, _news) = Post::new().unwrap();
        let mut screen = Wayland::new(wire, post, (800, 600), false);
        const OFFER: u32 = 0xFF00_0000;
        let mut gone = |screen: &mut Wayland| {
            // Any request at the end, so the reading doesn't keep waiting.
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
    fn menu_is_asked_with_the_number_of_when_the_user_pressed() {
        let (wire, mut other) = Wire::pair();
        let (post, _news) = Post::new().unwrap();
        let mut screen = Wayland::new(wire, post, (800, 600), false);
        screen.offers.seat = 90;
        let mut news = Vec::new();
        let press = |serial, is_down| event(9, 3, &[serial, 0, 0x110, is_down]);
        screen.point(3, press(5, 1), &mut news);
        screen.point(3, press(6, 0), &mut news);
        // The keyboard enters the menu that is already open, and the submenu is opened just by hovering.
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
