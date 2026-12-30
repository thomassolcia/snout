//! A mesma janela com o GTK 4 e as peças prontas dele: o campo, os botões, a lista com colunas e a barra de rolagem.
//!
//! As funções são chamadas direto, sem o pacote do GTK para Rust. O que se mede é o GTK, e assim nada mais entra na conta.

use janela_linux::{
    COLUMNS, Line, Wanted, Watch, color, connect, filters, foot, open, size, title,
};
use snout::client::{Client, Status};
use snout::search::Query;
use snout::text::text;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_ulong, c_void};
use std::ops::Range;
use std::ptr::{null, null_mut};
use std::time::Duration;

type Ptr = *mut c_void;
type Callback = unsafe extern "C" fn();

const PATIENCE: Duration = Duration::from_millis(15);
/// Antes do desenho do próximo quadro, que é 120.
const SOON: c_int = 100;
const OBJECT: usize = 20 << 2;
const NONE: c_uint = c_uint::MAX;

#[repr(C)]
struct InterfaceInfo {
    init: Option<unsafe extern "C" fn(*mut ListModel, Ptr)>,
    finalize: Option<Callback>,
    data: Ptr,
}

#[repr(C)]
struct ListModel {
    parent: [usize; 2],
    item_type: unsafe extern "C" fn(Ptr) -> usize,
    count: unsafe extern "C" fn(*mut Rows) -> c_uint,
    item: unsafe extern "C" fn(*mut Rows, c_uint) -> Ptr,
}

/// A lista que o GTK percorre. Ela só sabe quantos itens há: as linhas ficam com o serviço.
#[repr(C)]
struct Rows {
    parent: [usize; 3],
    count: c_uint,
}

#[repr(C)]
struct Attribute {
    class: Ptr,
    start: c_uint,
    end: c_uint,
}

#[link(name = "gobject-2.0")]
#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_type_register_static_simple(
        parent: usize,
        name: *const c_char,
        class_size: c_uint,
        class_init: Option<Callback>,
        size: c_uint,
        init: Option<Callback>,
        flags: c_uint,
    ) -> usize;
    fn g_type_add_interface_static(kind: usize, interface: usize, info: *const InterfaceInfo);
    fn g_object_new(kind: usize, first: *const c_char, ...) -> Ptr;
    fn g_object_set(object: Ptr, first: *const c_char, ...);
    fn g_object_unref(object: Ptr);
    fn g_signal_connect_data(
        object: Ptr,
        name: *const c_char,
        callback: Callback,
        data: Ptr,
        destroy: Option<Callback>,
        flags: c_int,
    ) -> c_ulong;
    fn g_idle_add_full(
        priority: c_int,
        call: unsafe extern "C" fn(Ptr) -> c_int,
        data: Ptr,
        destroy: Option<Callback>,
    ) -> c_uint;
    fn g_main_context_iteration(context: Ptr, wait: c_int) -> c_int;
}

#[link(name = "gio-2.0")]
unsafe extern "C" {
    fn g_list_model_get_type() -> usize;
    fn g_list_model_items_changed(list: *mut Rows, at: c_uint, gone: c_uint, new: c_uint);
}

#[link(name = "pango-1.0")]
unsafe extern "C" {
    fn pango_attr_list_new() -> Ptr;
    fn pango_attr_list_insert(list: Ptr, attribute: *mut Attribute);
    fn pango_attr_list_unref(list: Ptr);
    fn pango_attr_background_new(red: u16, green: u16, blue: u16) -> *mut Attribute;
    fn pango_attr_foreground_new(red: u16, green: u16, blue: u16) -> *mut Attribute;
}

#[link(name = "gtk-4")]
unsafe extern "C" {
    fn gtk_init();
    fn gtk_window_new() -> Ptr;
    fn gtk_window_set_title(window: Ptr, title: *const c_char);
    fn gtk_window_set_default_size(window: Ptr, wide: c_int, high: c_int);
    fn gtk_window_set_titlebar(window: Ptr, bar: Ptr);
    fn gtk_window_set_child(window: Ptr, child: Ptr);
    fn gtk_window_present(window: Ptr);
    fn gtk_window_close(window: Ptr);
    fn gtk_header_bar_new() -> Ptr;
    fn gtk_header_bar_set_decoration_layout(bar: Ptr, layout: *const c_char);
    fn gtk_box_new(orientation: c_int, spacing: c_int) -> Ptr;
    fn gtk_box_append(parent: Ptr, child: Ptr);
    fn gtk_widget_add_css_class(widget: Ptr, class: *const c_char);
    fn gtk_widget_set_vexpand(widget: Ptr, expand: c_int);
    fn gtk_widget_set_hexpand(widget: Ptr, expand: c_int);
    fn gtk_widget_set_size_request(widget: Ptr, wide: c_int, high: c_int);
    fn gtk_widget_add_controller(widget: Ptr, controller: Ptr);
    fn gtk_widget_grab_focus(widget: Ptr) -> c_int;
    fn gtk_widget_get_frame_clock(widget: Ptr) -> Ptr;
    fn gtk_widget_get_next_sibling(widget: Ptr) -> Ptr;
    fn gtk_widget_get_first_child(widget: Ptr) -> Ptr;
    fn gtk_entry_new() -> Ptr;
    fn gtk_entry_set_placeholder_text(entry: Ptr, text: *const c_char);
    fn gtk_entry_set_icon_from_icon_name(entry: Ptr, place: c_int, name: *const c_char);
    fn gtk_editable_get_text(entry: Ptr) -> *const c_char;
    fn gtk_editable_set_text(entry: Ptr, text: *const c_char);
    fn gtk_toggle_button_new_with_label(label: *const c_char) -> Ptr;
    fn gtk_toggle_button_set_group(button: Ptr, group: Ptr);
    fn gtk_toggle_button_set_active(button: Ptr, active: c_int);
    fn gtk_toggle_button_get_active(button: Ptr) -> c_int;
    fn gtk_label_new(text: *const c_char) -> Ptr;
    fn gtk_label_set_text(label: Ptr, text: *const c_char);
    fn gtk_label_set_xalign(label: Ptr, align: f32);
    fn gtk_label_set_ellipsize(label: Ptr, mode: c_int);
    fn gtk_label_set_attributes(label: Ptr, attributes: Ptr);
    fn gtk_image_new() -> Ptr;
    fn gtk_image_set_from_icon_name(image: Ptr, name: *const c_char);
    fn gtk_scrolled_window_new() -> Ptr;
    fn gtk_scrolled_window_set_child(window: Ptr, child: Ptr);
    fn gtk_single_selection_new(model: *mut Rows) -> Ptr;
    fn gtk_single_selection_set_autoselect(selection: Ptr, automatic: c_int);
    fn gtk_single_selection_set_can_unselect(selection: Ptr, can: c_int);
    fn gtk_single_selection_get_selected(selection: Ptr) -> c_uint;
    fn gtk_single_selection_set_selected(selection: Ptr, at: c_uint);
    fn gtk_signal_list_item_factory_new() -> Ptr;
    fn gtk_list_item_set_child(item: Ptr, child: Ptr);
    fn gtk_list_item_get_child(item: Ptr) -> Ptr;
    fn gtk_list_item_get_position(item: Ptr) -> c_uint;
    fn gtk_column_view_new(model: Ptr) -> Ptr;
    fn gtk_column_view_append_column(view: Ptr, column: Ptr);
    fn gtk_column_view_get_sorter(view: Ptr) -> Ptr;
    fn gtk_column_view_scroll_to(view: Ptr, at: c_uint, column: Ptr, flags: c_uint, how: Ptr);
    fn gtk_column_view_column_new(title: *const c_char, factory: Ptr) -> Ptr;
    fn gtk_column_view_column_set_fixed_width(column: Ptr, wide: c_int);
    fn gtk_column_view_column_set_expand(column: Ptr, expand: c_int);
    fn gtk_column_view_column_set_sorter(column: Ptr, sorter: Ptr);
    fn gtk_column_view_sorter_get_primary_sort_column(sorter: Ptr) -> Ptr;
    fn gtk_column_view_sorter_get_primary_sort_order(sorter: Ptr) -> c_int;
    fn gtk_column_view_sort_by_column(view: Ptr, column: Ptr, order: c_int);
    fn gtk_custom_sorter_new(compare: Option<Callback>, data: Ptr, free: Option<Callback>) -> Ptr;
    fn gtk_event_controller_key_new() -> Ptr;
    fn gtk_event_controller_set_propagation_phase(controller: Ptr, phase: c_int);
    fn gtk_css_provider_new() -> Ptr;
    fn gtk_css_provider_load_from_string(provider: Ptr, text: *const c_char);
    fn gtk_style_context_add_provider_for_display(display: Ptr, provider: Ptr, priority: c_uint);
    fn gtk_settings_get_default() -> Ptr;
    fn gdk_display_get_default() -> Ptr;
}

struct Window {
    window: Ptr,
    entry: Ptr,
    list: Ptr,
    chosen: Ptr,
    foot: Ptr,
    rows: *mut Rows,
    columns: [Ptr; 5],
    /// As células que estão ligadas a uma linha agora.
    cells: HashMap<usize, usize>,
    is_filling: bool,
    client: Client,
    wanted: Wanted,
    query: Query,
    asked: u64,
    shown: u64,
    watch: Watch,
    is_over: bool,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

/// O GTK chama de volta no meio de uma chamada nossa. Nesses casos o que ele avisa já está sendo tratado.
fn with<T: Default>(call: impl FnOnce(&mut Window) -> T) -> T {
    WINDOW.with(|window| match window.try_borrow_mut() {
        Ok(mut window) => window.as_mut().map(call).unwrap_or_default(),
        Err(_) => T::default(),
    })
}

fn c(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap()
}

fn on(object: Ptr, name: &CStr, callback: *const c_void, data: usize) {
    // SAFETY: cada chamada combina com o que o aviso promete, e o dado é só um número.
    unsafe {
        let callback = std::mem::transmute::<*const c_void, Callback>(callback);
        g_signal_connect_data(object, name.as_ptr(), callback, data as Ptr, None, 0);
    }
}

unsafe extern "C" fn item_type(_: Ptr) -> usize {
    OBJECT
}

unsafe extern "C" fn count(rows: *mut Rows) -> c_uint {
    // SAFETY: o GTK passa a lista que criamos.
    unsafe { (*rows).count }
}

unsafe extern "C" fn item(rows: *mut Rows, at: c_uint) -> Ptr {
    // SAFETY: o objeto é novo e vazio, e passa a ser de quem pediu.
    unsafe {
        if at < (*rows).count {
            g_object_new(OBJECT, null())
        } else {
            null_mut()
        }
    }
}

unsafe extern "C" fn fill_model(model: *mut ListModel, _: Ptr) {
    // SAFETY: o GTK passa a tabela de funções para ser preenchida.
    unsafe { ((*model).item_type, (*model).count, (*model).item) = (item_type, count, item) };
}

fn new_rows() -> *mut Rows {
    let info = InterfaceInfo {
        init: Some(fill_model),
        finalize: None,
        data: null_mut(),
    };
    // SAFETY: os tamanhos são os da classe comum do GObject, com o nosso contador no fim da instância.
    unsafe {
        let size = size_of::<Rows>() as c_uint;
        let name = c"SnoutRows".as_ptr();
        let kind = g_type_register_static_simple(OBJECT, name, 136, None, size, None, 0);
        g_type_add_interface_static(kind, g_list_model_get_type(), &info);
        g_object_new(kind, null()).cast()
    }
}

/// O que há para mostrar na célula, que na primeira coluna divide o lugar com o ícone.
unsafe extern "C" fn setup(_: Ptr, item: Ptr, column: usize) {
    // SAFETY: a célula é nova, e passa a ser dona do que recebe.
    unsafe {
        let label = gtk_label_new(null());
        gtk_label_set_xalign(label, if column == 3 { 1.0 } else { 0.0 });
        gtk_label_set_ellipsize(label, 3);
        if column > 0 {
            gtk_widget_add_css_class(label, c"apagado".as_ptr());
            gtk_list_item_set_child(item, label);
            return;
        }
        let both = gtk_box_new(0, size::SMALL);
        gtk_box_append(both, gtk_image_new());
        gtk_widget_set_hexpand(label, 1);
        gtk_box_append(both, label);
        gtk_list_item_set_child(item, both);
    }
}

unsafe extern "C" fn bind(_: Ptr, item: Ptr, column: usize) {
    with(|w| {
        w.cells.insert(item as usize, column);
        w.fill_soon();
    });
}

unsafe extern "C" fn unbind(_: Ptr, item: Ptr, _: usize) {
    with(|w| w.cells.remove(&(item as usize)));
}

unsafe extern "C" fn fill(_: Ptr) -> c_int {
    with(|w| {
        w.is_filling = false;
        w.fill();
    });
    0
}

unsafe extern "C" fn arrived(_: Ptr) -> c_int {
    // Mudar a lista faz o GTK ligar e desligar células na hora, então ela muda sem ninguém segurando a janela.
    let change = with(Window::arrived);
    if let Some((rows, old, new, is_new)) = change {
        // SAFETY: a lista e a tela existem enquanto a janela existir. Só o fim muda, para o GTK aproveitar as linhas que já fez.
        unsafe {
            (*rows).count = new;
            let same = old.min(new);
            if old != new {
                g_list_model_items_changed(rows, same, old - same, new - same);
            }
            if is_new {
                let (list, chosen) = with(|w| Some((w.list, w.chosen))).unwrap();
                gtk_single_selection_set_selected(chosen, NONE);
                if new > 0 {
                    gtk_column_view_scroll_to(list, 0, null_mut(), 0, null_mut());
                }
            }
        }
        with(Window::fill_soon);
    }
    0
}

/// A maior sequência de linhas seguidas, que são as que estão na tela. O GTK guarda também a primeira da lista e a escolhida, mesmo longe dali, e pedir tudo o que há no meio passaria do que o serviço manda de uma vez.
fn together(mut places: Vec<u32>) -> Range<u32> {
    places.sort_unstable();
    places.dedup();
    let runs = places.chunk_by(|a, b| a + 1 == *b);
    let longest = runs.max_by_key(|run| run.len());
    longest.map_or(0..0, |run| run[0]..run[0] + run.len() as u32)
}

impl Window {
    fn fill_soon(&mut self) {
        if !std::mem::replace(&mut self.is_filling, true) {
            // SAFETY: a chamada não leva nada.
            unsafe { g_idle_add_full(SOON, fill, null_mut(), None) };
        }
    }

    fn fill(&mut self) {
        // SAFETY: as células estão ligadas, porque saem daqui quando o GTK avisa.
        let place = |item: &usize| unsafe { gtk_list_item_get_position(*item as Ptr) };
        let places = self.cells.keys().map(place).filter(|at| *at != NONE);
        let view = self.client.rows(together(places.collect()), PATIENCE);
        let mut lines: HashMap<u32, Option<Line>> = HashMap::new();
        for (item, column) in &self.cells {
            let at = place(item);
            let line = lines
                .entry(at)
                .or_insert_with(|| view.row(at).map(|row| Line::of(row, &self.query)));
            self.fill_cell(*item as Ptr, *column, line.as_ref());
        }
    }

    fn fill_cell(&self, item: Ptr, column: usize, line: Option<&Line>) {
        // SAFETY: a célula tem o que `setup` pôs nela. O texto e os grifos são copiados.
        unsafe {
            let mut label = gtk_list_item_get_child(item);
            if column == 0 {
                let image = gtk_widget_get_first_child(label);
                label = gtk_widget_get_next_sibling(image);
                let name = match line {
                    Some(line) if line.is_dir => c"folder-symbolic",
                    _ => c"text-x-generic-symbolic",
                };
                gtk_image_set_from_icon_name(image, name.as_ptr());
            }
            let Some(line) = line else {
                gtk_label_set_text(label, c"".as_ptr());
                return;
            };
            gtk_label_set_text(label, c(line.cell(column)).as_ptr());
            if column > 1 {
                return;
            }
            let marks = pango_attr_list_new();
            for mark in line.marks(column) {
                let part = |color: u32, shift: u32| (color >> shift & 0xFF) as u16 * 257;
                let [back, ink] =
                    [color::MARK, color::ON_MARK].map(|c| [16, 8, 0].map(|s| part(c, s)));
                for attribute in [
                    pango_attr_background_new(back[0], back[1], back[2]),
                    pango_attr_foreground_new(ink[0], ink[1], ink[2]),
                ] {
                    (*attribute).start = mark.start as c_uint;
                    (*attribute).end = mark.end as c_uint;
                    pango_attr_list_insert(marks, attribute);
                }
            }
            gtk_label_set_attributes(label, marks);
            pango_attr_list_unref(marks);
        }
    }

    fn arrived(&mut self) -> Option<(*mut Rows, u32, u32, bool)> {
        let view = self.client.view();
        let line = match view.status {
            Status::Ready => foot(view.total, view.space),
            Status::Offline => text().offline.to_owned(),
            _ => String::new(),
        };
        let is_new = std::mem::replace(&mut self.shown, view.serial) != view.serial;
        // SAFETY: os dois objetos existem enquanto a janela existir.
        unsafe {
            gtk_label_set_text(self.foot, c(&line).as_ptr());
            Some((self.rows, (*self.rows).count, view.total, is_new))
        }
    }

    fn search(&mut self) {
        self.query = self.wanted.query();
        self.asked = self.client.search(self.wanted.search());
        self.watch.typed();
        let name = if self.wanted.text.is_empty() {
            c("Snout")
        } else {
            c(&format!("{} - Snout", self.wanted.text))
        };
        // SAFETY: o título é copiado.
        unsafe { gtk_window_set_title(self.window, name.as_ptr()) };
    }

    fn open_row(&self, at: u32) {
        if let Some(row) = self.client.view().row(at) {
            open(row.path());
        }
    }
}

unsafe extern "C" fn typed(entry: Ptr, _: Ptr) {
    with(|w| {
        // SAFETY: o texto do campo é copiado antes de mudar.
        let text = unsafe { CStr::from_ptr(gtk_editable_get_text(entry)) };
        w.wanted.text = text.to_string_lossy().into_owned();
        w.search();
    });
}

unsafe extern "C" fn filtered(button: Ptr, at: usize) {
    // SAFETY: o botão é o que foi apertado.
    if unsafe { gtk_toggle_button_get_active(button) } != 0 {
        with(|w| {
            w.wanted.kind = filters()[at].1;
            w.search();
        });
    }
}

unsafe extern "C" fn sorted(sorter: Ptr, _: c_int, _: Ptr) {
    // SAFETY: quem avisa é a ordem da lista.
    let (column, order) = unsafe {
        let column = gtk_column_view_sorter_get_primary_sort_column(sorter);
        (
            column,
            gtk_column_view_sorter_get_primary_sort_order(sorter),
        )
    };
    with(|w| {
        if let Some(at) = w.columns.iter().position(|c| *c == column) {
            (w.wanted.order, w.wanted.descending) = (COLUMNS[at].0, order == 1);
            w.search();
        }
    });
}

unsafe extern "C" fn pressed(_: Ptr, key: c_uint, _: c_uint, _: c_uint, _: Ptr) -> c_int {
    let Some((list, chosen, entry, window)) = with(|w| Some((w.list, w.chosen, w.entry, w.window)))
    else {
        return 0;
    };
    // SAFETY: as peças existem enquanto a janela existir.
    unsafe {
        let from = gtk_single_selection_get_selected(chosen);
        let to = match key {
            0xFF52 => from.min(NONE - 1).saturating_sub(1),
            0xFF54 => from.wrapping_add(1),
            0xFF0D => {
                with(|w| w.open_row(from));
                return 1;
            }
            0xFF1B => {
                if *gtk_editable_get_text(entry) == 0 {
                    gtk_window_close(window);
                }
                gtk_editable_set_text(entry, c"".as_ptr());
                return 1;
            }
            _ => return 0,
        };
        let total = with(|w| (*w.rows).count);
        if total > 0 {
            let to = to.min(total - 1);
            gtk_single_selection_set_selected(chosen, to);
            gtk_column_view_scroll_to(list, to, null_mut(), 0, null_mut());
        }
    }
    1
}

unsafe extern "C" fn activated(_: Ptr, at: c_uint, _: Ptr) {
    with(|w| w.open_row(at));
}

unsafe extern "C" fn closed(_: Ptr, _: Ptr) {
    with(|w| w.is_over = true);
}

unsafe extern "C" fn painted(_: Ptr, _: Ptr) {
    with(|w| {
        let view = w.client.view();
        let is_full = view.status == Status::Ready && view.serial == w.asked;
        w.watch
            .drawn(is_full && w.shown == w.asked && !w.is_filling);
    });
}

unsafe extern "C" fn mapped(window: Ptr, _: Ptr) {
    // SAFETY: a janela acabou de aparecer e já tem o relógio dos quadros.
    let clock = unsafe { gtk_widget_get_frame_clock(window) };
    on(clock, c"after-paint", painted as *const c_void, 0);
}

fn style() -> String {
    let hex = |c: u32| format!("#{c:06X}");
    let [back, field, ink, muted, line, accent, hover, chosen, select] = [
        color::BACK,
        color::FIELD,
        color::TEXT,
        color::MUTED,
        color::LINE,
        color::ACCENT,
        color::HOVER,
        color::CHOSEN,
        color::SELECT,
    ]
    .map(hex);
    let (font, letter, big, row, round) = (
        size::FONT,
        size::LETTER,
        size::FIELD_LETTER,
        size::ROW,
        size::ROUND,
    );
    let (margin, tight, small) = (size::MARGIN, size::TIGHT, size::SMALL);
    let field_high = size::FIELD - 4;
    format!(
        "* {{ font-family: \"{font}\"; font-size: {letter}px; }}
        window {{ background: {back}; color: {ink}; }}
        headerbar {{ background: {back}; border: none; box-shadow: none; min-height: 36px; padding: 0 {tight}px; }}
        headerbar .title {{ font-weight: normal; }}
        entry {{ background: {field}; color: {ink}; border: 1px solid {line}; border-bottom: 2px solid {accent}; border-radius: {round}px; outline: none; box-shadow: none; min-height: {field_high}px; margin: 0 {margin}px {small}px; padding: 0 {small}px; }}
        entry text {{ font-size: {big}px; }}
        entry image {{ color: {muted}; margin-right: {small}px; }}
        entry selection {{ background: {select}; }}
        .filtros {{ margin: 0 {margin}px {tight}px; }}
        .filtros button {{ background: none; border: none; box-shadow: none; color: {muted}; border-radius: {round}px; min-height: {row}px; padding: 0 {margin}px; font-weight: normal; }}
        .filtros button:hover {{ background: {hover}; }}
        .filtros button:checked {{ background: {chosen}; color: {ink}; }}
        columnview, columnview listview {{ background: {back}; color: {ink}; }}
        columnview header {{ background: {back}; }}
        columnview header button {{ background: {back}; border: none; border-bottom: 1px solid {line}; box-shadow: none; color: {muted}; font-weight: normal; min-height: {row}px; padding: 0 0 0 {margin}px; }}
        columnview row {{ min-height: {row}px; border: none; outline: none; border-radius: {round}px; }}
        columnview row:hover {{ background: {hover}; }}
        columnview row:selected {{ background: {chosen}; color: {ink}; }}
        columnview cell {{ padding: 0 0 0 {margin}px; border: none; }}
        columnview row image {{ color: {muted}; }}
        .apagado {{ color: {muted}; }}
        .rodape {{ color: {muted}; border-top: 1px solid {line}; min-height: {row}px; padding: 0 {margin}px; }}"
    )
}

fn main() {
    let is_empty = std::env::var_os("SNOUT_VAZIA").is_some();
    // SAFETY: tudo acontece na mesma linha de execução, na ordem que o GTK pede, e as peças passam a ser da janela.
    unsafe {
        gtk_init();
        let dark = c"gtk-application-prefer-dark-theme".as_ptr();
        g_object_set(
            gtk_settings_get_default(),
            dark,
            1 as c_int,
            null::<c_char>(),
        );
        let window = gtk_window_new();
        gtk_window_set_title(window, c"Snout".as_ptr());
        gtk_window_set_default_size(window, size::FIRST.0, size::FIRST.1);
        let css = gtk_css_provider_new();
        gtk_css_provider_load_from_string(css, c(&style()).as_ptr());
        gtk_style_context_add_provider_for_display(gdk_display_get_default(), css, 600);
        g_object_unref(css);
        let bar = gtk_header_bar_new();
        gtk_header_bar_set_decoration_layout(bar, c":minimize,maximize,close".as_ptr());
        gtk_window_set_titlebar(window, bar);

        let entry = gtk_entry_new();
        let whole = gtk_box_new(1, 0);
        let rows = new_rows();
        let chosen = gtk_single_selection_new(rows);
        gtk_single_selection_set_autoselect(chosen, 0);
        gtk_single_selection_set_can_unselect(chosen, 1);
        let list = gtk_column_view_new(chosen);
        let below = gtk_label_new(null());
        let mut columns = [null_mut(); 5];
        if !is_empty {
            gtk_entry_set_placeholder_text(entry, c(text().hint).as_ptr());
            gtk_entry_set_icon_from_icon_name(entry, 0, c"system-search-symbolic".as_ptr());
            gtk_box_append(whole, entry);
            let line = gtk_box_new(0, size::TIGHT);
            gtk_widget_add_css_class(line, c"filtros".as_ptr());
            let mut first = null_mut();
            for (at, (name, _)) in filters().iter().enumerate() {
                let button = gtk_toggle_button_new_with_label(c(name).as_ptr());
                if at == 0 {
                    first = button;
                    gtk_toggle_button_set_active(button, 1);
                } else {
                    gtk_toggle_button_set_group(button, first);
                }
                on(button, c"toggled", filtered as *const c_void, at);
                gtk_box_append(line, button);
            }
            gtk_box_append(whole, line);
            for (at, (_, wide)) in COLUMNS.iter().enumerate() {
                let factory = gtk_signal_list_item_factory_new();
                on(factory, c"setup", setup as *const c_void, at);
                on(factory, c"bind", bind as *const c_void, at);
                on(factory, c"unbind", unbind as *const c_void, at);
                let column = gtk_column_view_column_new(c(&title(at)).as_ptr(), factory);
                if *wide > 0 {
                    gtk_column_view_column_set_fixed_width(column, *wide);
                } else {
                    gtk_column_view_column_set_expand(column, 1);
                }
                let sorter = gtk_custom_sorter_new(None, null_mut(), None);
                gtk_column_view_column_set_sorter(column, sorter);
                gtk_column_view_append_column(list, column);
                columns[at] = column;
            }
            gtk_column_view_sort_by_column(list, columns[0], 0);
            let scroll = gtk_scrolled_window_new();
            gtk_scrolled_window_set_child(scroll, list);
            gtk_widget_set_vexpand(scroll, 1);
            gtk_box_append(whole, scroll);
            gtk_label_set_xalign(below, 0.0);
            gtk_widget_add_css_class(below, c"rodape".as_ptr());
            gtk_box_append(whole, below);
        }
        gtk_widget_set_size_request(whole, size::LEAST.0, size::LEAST.1);
        gtk_window_set_child(window, whole);

        let wanted = Wanted::default();
        let client = connect(|| {
            g_idle_add_full(SOON, arrived, null_mut(), None);
        });
        WINDOW.set(Some(Window {
            window,
            entry,
            list,
            chosen,
            foot: below,
            rows,
            columns,
            cells: HashMap::new(),
            is_filling: false,
            client,
            query: wanted.query(),
            wanted,
            asked: 0,
            shown: 0,
            watch: Watch::default(),
            is_over: false,
        }));
        let sorter = gtk_column_view_get_sorter(list);
        on(sorter, c"changed", sorted as *const c_void, 0);
        on(entry, c"changed", typed as *const c_void, 0);
        on(list, c"activate", activated as *const c_void, 0);
        on(window, c"destroy", closed as *const c_void, 0);
        on(window, c"map", mapped as *const c_void, 0);
        let keys = gtk_event_controller_key_new();
        gtk_event_controller_set_propagation_phase(keys, 1);
        on(keys, c"key-pressed", pressed as *const c_void, 0);
        gtk_widget_add_controller(window, keys);
        with(Window::search);
        gtk_window_present(window);
        gtk_widget_grab_focus(entry);
        while !with(|w| w.is_over) {
            g_main_context_iteration(null_mut(), 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linha_guardada_longe_da_tela_nao_entra_no_pedido() {
        let mut places: Vec<u32> = (540_000..540_204).rev().collect();
        places.extend([0, 540_010, 900_000]);
        assert_eq!(together(places), 540_000..540_204);
        assert_eq!(together(vec![7]), 7..8);
        assert_eq!(together(Vec::new()), 0..0);
    }
}
