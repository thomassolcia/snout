//! A lista que vai para um arquivo: o que há nela, onde salvar e o que o rodapé diz enquanto ela sai.

use super::super::work;
use super::*;
use crate::export::{self, Extra, Format, Kept, List, Trouble};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// O que a pessoa mandou exportar, como estava na hora.
#[derive(Clone, Debug, PartialEq)]
pub struct Parcel {
    pub list: List,
    pub extras: Vec<Extra>,
    pub count: u32,
    /// O tipo escolhido na tela de salvar. O primeiro é o que já vem nela, e quem não mexeu nele escolhe pelo nome do arquivo.
    pub format: Format,
}

impl Parcel {
    fn format_for(&self, path: &Path) -> Format {
        match self.format {
            Format::Csv => Format::of(path),
            format => format,
        }
    }

    /// O nome do arquivo com a extensão do tipo escolhido. Se já houver outro com esse nome fica o que a pessoa escreveu, que é o único que ela concordou em trocar.
    fn place(&self, path: PathBuf) -> PathBuf {
        let format = self.format_for(&path);
        if format == Format::of(&path) {
            return path;
        }
        let new = path.with_extension(format.words(text()).0);
        if new.exists() { path } else { new }
    }
}

/// Uma lista a caminho do arquivo.
pub struct Leaving {
    done: AtomicUsize,
    total: u32,
    /// Só abrir cada arquivo atrás das colunas a mais demora o bastante para dar notícias e para se poder parar.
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

/// Uma pasta que existe e um nome dentro dela. Uma pasta no lugar do arquivo não serve.
pub fn suits(path: &Path) -> bool {
    path.is_absolute() && !path.is_dir() && path.parent().is_some_and(Path::is_dir)
}

impl Window {
    /// Os itens escolhidos, se forem vários, ou a lista inteira.
    pub(super) fn export(&mut self) {
        // Com uma busca a caminho, o que está na tela ainda é da anterior.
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
            // Fazer a busca de novo leria todos os arquivos outra vez. As linhas saem da lista que está na tela.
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

    /// As que estão na tela. A grade não tem colunas.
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

    /// Já se sabe onde salvar.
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
    fn tipo_escolhido_vale_mais_que_o_nome_sugerido() {
        let folder = std::env::temp_dir().join(format!("snout-tipo-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let place = |format, name: &str| {
            let (parcel, path) = (parcel(format), folder.join(name));
            let (format, path) = (parcel.format_for(&path), parcel.place(path));
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            (format, name)
        };
        let is = |format, name: &str| (format, name.to_owned());
        // Quem não mexeu no tipo escolhe pelo nome.
        assert_eq!(place(Format::Csv, "a.csv"), is(Format::Csv, "a.csv"));
        assert_eq!(place(Format::Csv, "a.txt"), is(Format::Paths, "a.txt"));
        assert_eq!(place(Format::Csv, "a"), is(Format::Csv, "a"));
        // Quem mexeu fica com a extensão certa.
        assert_eq!(place(Format::Paths, "a.csv"), is(Format::Paths, "a.txt"));
        assert_eq!(place(Format::Efu, "a.efu"), is(Format::Efu, "a.efu"));
        // Um arquivo que já existe não é trocado sem a pessoa saber.
        std::fs::write(folder.join("b.txt"), "").unwrap();
        assert_eq!(place(Format::Paths, "b.csv"), is(Format::Paths, "b.csv"));
        assert!(suits(&folder.join("b.txt")) && suits(&folder.join("novo.csv")));
        assert!(!suits(&folder) && !suits(&folder.join("x").join("y.csv")));
        assert!(!suits(Path::new("solto.csv")));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
