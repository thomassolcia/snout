//! A lista guardada: a janela que só mostra o que há nela, e como se abre uma a partir de outra.

use super::*;
use snout::command::{Sort, Wish as Asked};
use snout::process::myself;
use snout::saved::{self, Lent};
use snout::{efu, format};
use std::path::Path;
use std::time::UNIX_EPOCH;

/// A lista que esta janela mostra no lugar do computador.
pub struct Listed {
    name: String,
    /// De quando ela é, para o rodapé.
    about: String,
    pub pipe: String,
    /// Quem a atende vai embora com a janela.
    _lent: Option<Lent>,
}

impl Listed {
    pub fn open(path: &Path) -> io::Result<Self> {
        let program = myself().ok_or(io::ErrorKind::NotFound)?;
        let lent = Lent::open(&program.with_file_name("snout-cli"), path)?;
        let pipe = lent.pipe().to_owned();
        Ok(Self {
            _lent: Some(lent),
            ..Self::at(path, pipe)
        })
    }

    pub(super) fn at(path: &Path, pipe: String) -> Self {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let changed = path.metadata().and_then(|data| data.modified()).ok();
        let at = changed.and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        let at = u32::try_from(at.map_or(0, |at| at.as_secs())).unwrap_or(0);
        Self {
            name: name.into_owned(),
            about: text().list_of.replace('*', &format::date(at)),
            pipe,
            _lent: None,
        }
    }
}

/// O que fala da busca no computador inteiro. A janela de uma lista guardada só tem a lista, e lá isto fica apagado.
fn is_of_computer(command: Command) -> bool {
    matches!(
        command,
        Command::Options
            | Command::Latest
            | Command::Drives
            | Command::Web
            | Command::Without
            | Command::Taste(Taste::Folders)
    )
}

/// Por que a lista não abriu.
fn reason(path: &Path, error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(number) => actions::reason(number, ""),
        None => saved::explain(path, error),
    }
}

impl Window {
    /// A mesma janela, com o que há numa lista no lugar do que há no computador.
    pub fn of_list(mut self, list: Listed) -> Self {
        self.pipe.clone_from(&list.pipe);
        self.saved = Some(list);
        self.show_folders();
        self.search();
        self
    }

    /// Faz a busca que veio na linha de comando.
    pub fn begin(&mut self, asked: Asked) {
        match asked.sort {
            Some((Sort::By(order), is_down)) => {
                (self.settings.order, self.settings.is_descending) = (order, is_down);
                self.extras.order = None;
            }
            Some((Sort::Field(field), is_down)) => self.extras.order = Some((field, is_down)),
            None if asked.text.is_empty() && asked.kind.is_none() => return,
            None => {}
        }
        self.kind = asked.kind;
        self.field.write(&asked.manners.spelled(&asked.text));
        self.search();
    }

    /// Diz por que a lista pedida não está aqui.
    pub fn tell_unlisted(&mut self, path: &Path, error: &io::Error) {
        self.tell(text().list_failed, &reason(path, error));
    }

    /// Se este comando quer dizer alguma coisa nesta janela.
    pub(super) fn suits(&self, command: Command) -> bool {
        self.saved.is_none() || !is_of_computer(command)
    }

    /// O que o campo diz quando não há nada escrito nele.
    pub fn hint(&self) -> String {
        match &self.saved {
            Some(list) => text().list_hint.replace('*', &list.name),
            None => text().hint.to_owned(),
        }
    }

    /// O nome da janela na barra de tarefas. A de uma lista diz também de que lista ela é.
    pub fn caption(&self) -> String {
        let search = self.asked.trim();
        match &self.saved {
            Some(list) if search.is_empty() => caption(&list.name),
            Some(list) => caption(&format!("{search} - {}", list.name)),
            None => caption(search),
        }
    }

    /// O que o rodapé diz da lista, antes do resto.
    pub(super) fn about_list(&self, line: String) -> String {
        match &self.saved {
            Some(list) => format!("{} · {line}", list.about),
            None => line,
        }
    }

    /// Mostra a lista noutra janela, que é de um processo só dela.
    pub(super) fn open_list(&mut self, path: PathBuf) {
        self.list_folder = path.parent().map(Path::to_owned);
        match efu::check(&path) {
            Ok(()) => self.wishes.push_back(Wish::List(path)),
            Err(error) => self.tell_unlisted(&path, &error),
        }
    }
}
