//! The list that goes to a file: what is in it, where to save and what the status bar says while it is written.

use super::super::work;
use super::*;
use crate::export::{self, Extra, Format, Kept, List, Trouble};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// What the user asked to export, as it was at the time.
#[derive(Clone, Debug, PartialEq)]
pub struct Parcel {
    pub list: List,
    pub extras: Vec<Extra>,
    pub count: u32,
    /// The type picked in the save dialog. The first is the one it already comes with, and whoever didn't touch it picks by the file name.
    pub format: Format,
}

impl Parcel {
    fn format_for(&self, path: &Path) -> Format {
        match self.format {
            Format::Csv => Format::of(path),
            format => format,
        }
    }

    /// The file name with the extension of the picked type. If there is already another with that name, what the user wrote stays, since it is the only one they agreed to replace.
    fn place(&self, path: PathBuf) -> PathBuf {
        let format = self.format_for(&path);
        if format == Format::of(&path) {
            return path;
        }
        let new = path.with_extension(format.words(text()).0);
        if new.exists() { path } else { new }
    }
}

/// A list on its way to the file.
pub struct Leaving {
    done: AtomicUsize,
    total: u32,
    /// Just opening each file for the extra columns takes long enough to report progress and to be able to stop.
    is_long: bool,
    is_over: AtomicBool,
}

impl Leaving {
    pub fn can_stop(&self) -> bool {
        self.is_long && !self.is_over.load(Ordering::Relaxed)
    }

    fn line(&self) -> String {
        let t = text();
        let done = self.done.load(Ordering::Relaxed);
        if !self.is_long || done == 0 {
            return t.exporting.to_owned();
        }
        let line = t.exporting_columns;
        let line = line.replacen('*', &line::number(done as u64), 1);
        line.replacen('*', &line::number(self.total.into()), 1)
    }
}

/// A folder that exists and a name inside it. A folder in place of the file doesn't do.
pub fn suits(path: &Path) -> bool {
    path.is_absolute() && !path.is_dir() && path.parent().is_some_and(Path::is_dir)
}

impl Window {
    /// The selected items, if there are several, or the whole list.
    pub(super) fn export(&mut self) {
        // With a search on the way, what is on screen is still from the previous one.
        if self.view.serial != self.serial || self.view.total == 0 || self.leaving.is_some() {
            return;
        }
        let (total, many) = (self.view.total, self.choice.now.items.len());
        let (list, count) = if many > 1 && many < total {
            match self.chosen_rows() {
                Some(rows) => {
                    let count = rows.len() as u32;
                    (List::These(rows), count)
                }
                None => return,
            }
        } else if self.view.is_kept {
            // Running the search again would read all the files once more. The lines come from the list on screen.
            let (helper, list) = (self.client.helper(), self.view.list);
            let rows = move |range| helper.rows(list, range);
            (List::Kept(Kept::new(total, rows)), total)
        } else {
            (List::Whole(self.client.asked()), total)
        };
        let parcel = Parcel {
            list,
            extras: self.shown_extras(),
            count,
            format: Format::Csv,
        };
        self.ask_folder(Errand::Save(Box::new(parcel)));
    }

    /// The ones on screen. The grid has no columns.
    fn shown_extras(&self) -> Vec<Extra> {
        if self.is_grid() {
            return Vec::new();
        }
        let all = self.extras.all.iter();
        all.map(|extra| Extra {
            field: extra.field.clone(),
            title: extra.title().to_owned(),
        })
        .collect()
    }

    /// Where to save is already known.
    pub(super) fn save_list(&mut self, parcel: Parcel, path: PathBuf) {
        let (format, path) = (parcel.format_for(&path), parcel.place(path));
        self.list_folder = path.parent().map(Path::to_owned);
        let leaving = Arc::new(Leaving {
            done: AtomicUsize::new(0),
            total: parcel.count,
            is_long: format == Format::Csv && !parcel.extras.is_empty(),
            is_over: AtomicBool::new(false),
        });
        self.leaving = Some(leaving.clone());
        self.said = None;
        self.is_dirty = true;
        let (post, pipe) = (self.post.clone(), self.pipe.clone());
        work::begin(move || {
            let tell = |done| {
                leaving.done.store(done, Ordering::Relaxed);
                post.send(News::Carrying);
                leaving.is_over.load(Ordering::Relaxed)
            };
            let done = export::save(&path, format, &parcel.extras, &parcel.list, &pipe, &tell);
            post.send(News::Exported(done));
        });
    }

    pub(super) fn stop_exporting(&mut self) {
        if let Some(leaving) = &self.leaving {
            leaving.is_over.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn exporting(&self) -> Option<String> {
        self.leaving.as_ref().map(|leaving| leaving.line())
    }

    pub(super) fn exported(&mut self, done: Result<usize, Trouble>) {
        let t = text();
        self.leaving = None;
        self.is_dirty = true;
        let why = match done {
            Ok(count) => {
                self.client.hurry();
                return self.say(match count {
                    1 => t.exported.to_owned(),
                    many => t.exported_many.replace('*', &line::number(many as u64)),
                });
            }
            Err(Trouble::Stopped) => return,
            Err(Trouble::Service) => t.export_lost.to_owned(),
            Err(Trouble::File(error)) => without::trouble(&error).0,
        };
        self.tell(t.export_failed, &why);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parcel(format: Format) -> Parcel {
        Parcel {
            list: List::These(Vec::new()),
            extras: Vec::new(),
            count: 0,
            format,
        }
    }

    #[test]
    fn chosen_type_beats_the_suggested_name() {
        let folder = std::env::temp_dir().join(format!("snout-tipo-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let place = |format, name: &str| {
            let (parcel, path) = (parcel(format), folder.join(name));
            let (format, path) = (parcel.format_for(&path), parcel.place(path));
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            (format, name)
        };
        let is = |format, name: &str| (format, name.to_owned());
        // Whoever didn't touch the type picks by the name.
        assert_eq!(place(Format::Csv, "a.csv"), is(Format::Csv, "a.csv"));
        assert_eq!(place(Format::Csv, "a.txt"), is(Format::Paths, "a.txt"));
        assert_eq!(place(Format::Csv, "a"), is(Format::Csv, "a"));
        // Whoever did gets the right extension.
        assert_eq!(place(Format::Paths, "a.csv"), is(Format::Paths, "a.txt"));
        assert_eq!(place(Format::Efu, "a.efu"), is(Format::Efu, "a.efu"));
        // An existing file isn't replaced without the user knowing.
        std::fs::write(folder.join("b.txt"), "").unwrap();
        assert_eq!(place(Format::Paths, "b.csv"), is(Format::Paths, "b.csv"));
        assert!(suits(&folder.join("b.txt")) && suits(&folder.join("novo.csv")));
        assert!(!suits(&folder) && !suits(&folder.join("x").join("y.csv")));
        assert!(!suits(Path::new("solto.csv")));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
