//! The columns of the list: which ones show, what they show and how wide they are.

use super::{App, client_area, send};
use crate::format::Local;
use crate::settings;
use snout::attributes::letters;
use snout::design::COLUMN_LEAST;
use snout::fold::folded;
use snout::kind::{Kind, extension};
use snout::pipe::wide;
use snout::property;
use snout::protocol::Row;
use snout::search::Order;
use snout::text::{plain, text};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetWindowLongW, SM_CXVSCROLL, WS_VSCROLL,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Column {
    Name,
    Folder,
    Kind,
    Size,
    Modified,
    Created,
    Accessed,
    Seen,
    Attributes,
}

impl Column {
    pub const ALL: [Self; settings::COLUMNS] = [
        Self::Name,
        Self::Folder,
        Self::Kind,
        Self::Size,
        Self::Modified,
        Self::Created,
        Self::Accessed,
        Self::Seen,
        Self::Attributes,
    ];

    pub fn order(self) -> Order {
        match self {
            Self::Name => Order::Name,
            Self::Folder => Order::Path,
            Self::Kind => Order::Kind,
            Self::Size => Order::Size,
            Self::Modified => Order::Modified,
            Self::Created => Order::Created,
            Self::Accessed => Order::Accessed,
            Self::Seen => Order::Seen,
            Self::Attributes => Order::Attributes,
        }
    }

    /// Whether this is the column that shows the order in use. The extension shows up inside the type.
    pub fn shows(self, order: Order) -> bool {
        self.order() == order || (self == Self::Kind && order == Order::Extension)
    }

    /// The column that shows the same as this Windows property.
    pub fn of_field(field: &str) -> Option<Self> {
        let order = property::in_index(field)?;
        Self::ALL.into_iter().find(|column| column.order() == order)
    }

    pub fn title(self) -> String {
        plain(text().columns[self as usize])
    }

    /// What the cell says. Name and folder do not go through here, because they may have characters Rust does not accept in a `String`.
    pub fn text(self, row: &Row) -> String {
        let local = Local::current();
        match self {
            Self::Name | Self::Folder => String::new(),
            Self::Kind => kind_name(row),
            Self::Size => local.listed(row.size),
            Self::Modified => local.date(row.modified),
            Self::Created => local.date(row.created),
            Self::Accessed => local.date(row.accessed),
            Self::Seen => local.date(row.seen),
            Self::Attributes => letters(row.attributes, row.is_dir),
        }
    }
}

/// Like `JPG Image`, with the extension in the place each language puts it.
pub fn kind_name(row: &Row) -> String {
    let extension = if row.is_dir {
        &[]
    } else {
        extension(&row.name)
    };
    let kind = Kind::of(row.is_dir, &folded(extension));
    let shown = String::from_utf8_lossy(extension).to_uppercase();
    let name = text().kinds[kind as usize].replace('*', &shown);
    let mut name = name.trim().to_owned();
    if shown.is_empty()
        && let Some(first) = name.get(..1)
    {
        // "* file" without an extension becomes "file", and needs the capital back.
        name = first.to_uppercase() + &name[1..];
    }
    name
}

/// The columns marked in `shown`, in the usual order. The name stays even if the registry says it should not.
pub fn chosen_columns(shown: u32) -> Vec<Column> {
    let is_on = |c: &Column| *c == Column::Name || shown >> *c as u32 & 1 == 1;
    Column::ALL.into_iter().filter(is_on).collect()
}

pub fn bits(columns: &[Column]) -> u32 {
    columns.iter().map(|c| 1 << *c as u32).sum()
}

impl App {
    /// Puts the chosen columns in the list, removing first the ones that were there.
    pub fn insert_columns(&self) {
        while send(self.list, LVM_DELETECOLUMN, 0, 0) != 0 {}
        for (at, column) in self.columns.borrow().iter().enumerate() {
            let mut title = wide(&column.title());
            let new = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH | LVCF_FMT,
                fmt: if *column == Column::Size {
                    LVCFMT_RIGHT
                } else {
                    LVCFMT_LEFT
                },
                cx: self.scale(self.widths.get()[*column as usize]),
                pszText: title.as_mut_ptr(),
                ..Default::default()
            };
            send(self.list, LVM_INSERTCOLUMNW, at, (&raw const new) as isize);
        }
        self.insert_extras();
        self.mark_order();
    }

    pub fn toggle_column(&self, column: Column) {
        self.keep_widths();
        let shown = bits(&self.columns.borrow()) ^ (1 << column as u32);
        self.columns.replace(chosen_columns(shown));
        self.insert_columns();
        self.fit_columns();
        super::repaint(self.list);
    }

    pub fn width_at(&self, at: usize) -> i32 {
        send(self.list, LVM_GETCOLUMNWIDTH, at, 0) as i32
    }

    /// Saves the widths the user adjusted, as measured on a screen at 100%.
    pub fn keep_widths(&self) {
        // In the grid no one touches them.
        if self.look.get().is_grid() {
            return;
        }
        let (mut widths, dpi) = (self.widths.get(), self.dpi.get() as i32);
        for (at, column) in self.columns.borrow().iter().enumerate() {
            widths[*column as usize] = (self.width_at(at) * 96 + dpi / 2) / dpi;
        }
        self.widths.set(widths);
        self.keep_extra_widths();
    }

    /// One column grows and shrinks with the window: the folder or, without it, the name.
    pub fn fit_columns(&self) {
        if self.look.get().is_grid() {
            return;
        }
        // SAFETY: the calls only query the window and the system.
        let bar = unsafe {
            if GetWindowLongW(self.list, GWL_STYLE) as u32 & WS_VSCROLL != 0 {
                0
            } else {
                GetSystemMetricsForDpi(SM_CXVSCROLL, self.dpi.get())
            }
        };
        let columns = self.columns.borrow();
        let flexible = columns.iter().position(|c| *c == Column::Folder);
        let flexible = flexible.unwrap_or(0);
        let others: i32 = (0..columns.len() + self.extras.borrow().len())
            .filter(|at| *at != flexible)
            .map(|at| self.width_at(at))
            .sum();
        let room = client_area(self.list).right - bar - others;
        let width = room.max(self.scale(COLUMN_LEAST));
        if self.width_at(flexible) != width {
            send(self.list, LVM_SETCOLUMNWIDTH, flexible, width as isize);
        }
    }

    /// Marks in the title the column that sorts the list. The drawing of the arrow is ours, but this is how a screen reader knows.
    pub fn mark_order(&self) {
        let header = send(self.list, LVM_GETHEADER, 0, 0) as HWND;
        let (current, is_descending) = self.order.get();
        let extra_order = self.extra_order.borrow();
        let is_extra = extra_order.is_some();
        let columns = self.columns.borrow();
        let sorted = columns.iter().map(|column| {
            let is_this = column.shows(current) && !is_extra;
            is_this.then_some(is_descending)
        });
        let extras = self.extras.borrow();
        let more = extras.iter().map(|extra| {
            let order = extra_order.as_ref();
            order.filter(|o| o.0 == extra.field).map(|order| order.1)
        });
        for (at, sorted) in sorted.chain(more).enumerate() {
            let mut item = HDITEMW {
                mask: HDI_FORMAT,
                ..Default::default()
            };
            send(header, HDM_GETITEMW, at, (&raw mut item) as isize);
            item.fmt &= !(HDF_SORTUP | HDF_SORTDOWN);
            if let Some(is_descending) = sorted {
                item.fmt |= if is_descending {
                    HDF_SORTDOWN
                } else {
                    HDF_SORTUP
                };
            }
            send(header, HDM_SETITEMW, at, (&raw const item) as isize);
        }
        super::repaint(header);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, is_dir: bool) -> Row {
        Row {
            is_dir,
            size: 1536,
            name: name.as_bytes().to_vec(),
            folder: b"C:".to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn type_includes_the_extension_and_skips_it_when_none() {
        let name = |name, is_dir| kind_name(&row(name, is_dir));
        assert!(name("praia.jpg", false).contains("JPG"));
        assert!(name("coisa.dll", false).contains("DLL"));
        let (folder, bare) = (name("fotos.zip", true), name("LEIAME", false));
        assert!(!folder.contains("ZIP"), "{folder}");
        for name in [folder, bare] {
            assert!(!name.contains('*') && !name.ends_with(' '), "{name:?}");
            assert!(name.starts_with(char::is_uppercase), "{name:?}");
        }
    }

    #[test]
    fn folder_shows_the_size_of_what_is_inside() {
        let same = Column::Size.text(&row("a", false));
        assert!(!same.is_empty());
        assert_eq!(Column::Size.text(&row("a", true)), same);
    }

    #[test]
    fn each_date_comes_from_its_own_place() {
        let row = Row {
            modified: 86_400 * 400,
            created: 86_400 * 800,
            accessed: 86_400 * 1200,
            seen: 86_400 * 1600,
            attributes: 0x22,
            ..row("a", false)
        };
        let dates = [
            (Column::Modified, 400),
            (Column::Created, 800),
            (Column::Accessed, 1200),
            (Column::Seen, 1600),
        ];
        for (column, day) in dates {
            assert_eq!(column.text(&row), Local::current().date(86_400 * day));
        }
        assert_eq!(Column::Attributes.text(&row), "HA");
        assert_eq!(Column::Seen.text(&Row::default()), "");
    }

    #[test]
    fn name_never_leaves_the_list() {
        assert_eq!(chosen_columns(0), [Column::Name]);
        assert_eq!(chosen_columns(u32::MAX), Column::ALL);
        let some = [Column::Name, Column::Size];
        assert_eq!(chosen_columns(bits(&some)), some);
    }

    #[test]
    fn arrow_shows_on_the_type_column_when_sorting_by_extension() {
        for column in Column::ALL {
            assert!(column.shows(column.order()));
            let shows = column.shows(Order::Extension);
            assert_eq!(shows, column == Column::Kind);
        }
    }
}
