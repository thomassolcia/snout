//! The window of a saved list, and the way to it.

use super::super::super::form::Purpose;
use super::super::saved::Listed;
use super::super::tree::Role;
use super::*;
use crate::lists::TestKey;
use crate::tastes::Tastes;
use snout::command::{Sort, Wish as Asked};
use std::fs;
use std::path::Path;

const LIST: &str = "Filename,Size\n/fotos/praia/foto 0.jpg,1000\n";

/// A real list, in a folder of this test's own.
struct Place {
    folder: PathBuf,
    list: PathBuf,
}

impl Place {
    fn new(name: &str) -> Self {
        let folder = format!("snout-janela-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        fs::create_dir_all(&folder).unwrap();
        let list = folder.join("HD antigo.efu");
        fs::write(&list, LIST).unwrap();
        Self { folder, list }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.folder);
    }
}

fn told(stage: &Stage) -> (&str, &str) {
    stage.window.panel.as_ref().unwrap().words()
}

#[test]
fn window_of_a_list_only_talks_about_it() {
    let t = text();
    let place = Place::new("dela");
    let home = TestKey::new("lista-dela");
    snout::lists::save(&home.0, "excluded", &["/tmp".to_owned()]).unwrap();
    Tastes::keep(&home.0, Taste::Folders, true).unwrap();
    let mut stage = Stage::at(home, "lista-dela", 3);
    assert!(stage.window.folders.is_some());
    assert_eq!(stage.window.without, ["/tmp"]);

    let window = stage.window;
    stage.window = window.of_list(Listed::at(&place.list, "/nada".into()));
    // The folders belong to the computer, and a list shows everything in it.
    assert!(stage.window.folders.is_none());
    assert!(stage.window.without.is_empty());
    assert_eq!(stage.window.pipe, "/nada");
    stage.fill(3);
    let foot = stage.window.note();
    let about = t.list_of.split('*').next().unwrap();
    assert!(foot.starts_with(about) && foot.contains(" · 3 "), "{foot}");
    let hint = t.list_hint.replace('*', "HD antigo.efu");
    let tree = stage.window.tree();
    let field = tree.nodes.iter().find(|node| node.role == Role::Field);
    assert_eq!(field.unwrap().name, hint);
    assert_eq!(stage.window.caption(), "HD antigo.efu - Snout");
    stage.window.write("praia");
    assert_eq!(stage.window.caption(), "praia - HD antigo.efu - Snout");
    let title = |wish: &Wish| *wish == Wish::Title("praia - HD antigo.efu - Snout".into());
    assert!(stage.wishes().iter().any(title));

    for command in [
        Command::Options,
        Command::Drives,
        Command::Latest,
        Command::Without,
        Command::Taste(Taste::Folders),
    ] {
        assert_eq!(stage.window.state(command), (false, false), "{command:?}");
    }
    for command in [Command::OpenList, Command::Export, Command::NewWindow] {
        assert!(stage.window.state(command).0, "{command:?}");
    }
    // The key of a grayed-out command does nothing either.
    stage.with(key::CTRL, key::P);
    assert!(stage.window.panel.is_none());
    // Coming back to this window doesn't make the list lose what is left out of the search on the computer either.
    stage.hear(News::State {
        is_active: true,
        is_wide: false,
        is_full: false,
    });
    assert!(stage.window.folders.is_none() && stage.window.without.is_empty());

    let mut view = View::default();
    (view.status, view.serial) = (Status::Busy, stage.window.serial);
    stage.window.view = Arc::new(view);
    assert_eq!(stage.window.explanation(), t.list_busy);
}

#[test]
fn chosen_list_opens_in_another_window() {
    let t = text();
    let place = Place::new("abre");
    let mut stage = Stage::new("lista-abre", 3);
    stage.window.run(Command::OpenList);
    stage.draw();
    let form = stage.window.panel.as_ref().unwrap().as_form().unwrap();
    assert!(matches!(form.purpose, Purpose::Into(Errand::List)));
    assert_eq!(form.title, t.open_list_title);
    // A folder isn't a list, and the button only lights up with a file. But whoever has just opened the dialog hasn't done anything wrong yet.
    assert_eq!((form.can, &*form.news.0), (false, ""));
    let type_in = |stage: &mut Stage, path: &Path| {
        let form = stage.window.panel.as_mut().unwrap();
        let form = form.as_form_mut().unwrap();
        form.inputs[0].field.write(path.to_str().unwrap());
        stage.window.check_form();
    };
    type_in(&mut stage, Path::new("/nada.efu"));
    let form = stage.window.panel.as_ref().unwrap().as_form().unwrap();
    assert_eq!((form.can, &*form.news.0), (false, t.list_missing));
    type_in(&mut stage, &place.list);
    stage.key(key::ENTER);
    assert!(stage.window.panel.is_none());
    let wanted = Wish::List(place.list.clone());
    assert!(stage.wishes().contains(&wanted));

    // The next choice starts in the same folder.
    let other = place.folder.join("notas.txt");
    fs::write(&other, "leite, pão").unwrap();
    stage.window.run(Command::OpenList);
    let form = stage.window.panel.as_ref().unwrap().as_form().unwrap();
    assert_eq!(form.text(0), place.folder.to_str().unwrap());
    type_in(&mut stage, &other);
    stage.key(key::ENTER);
    assert!(
        !stage
            .wishes()
            .iter()
            .any(|wish| matches!(wish, Wish::List(_)))
    );
    let wrong = t.list_wrong.replace('*', "notas.txt");
    assert_eq!(told(&stage), (t.list_failed, &*wrong));
    stage.key(key::ESC);
    let error = std::io::Error::from_raw_os_error(libc::EACCES);
    stage.window.tell_unlisted(&other, &error);
    assert_eq!(told(&stage), (t.list_failed, t.denied));
}

#[test]
fn command_line_search_arrives_ready() {
    let mut stage = Stage::new("lista-comeca", 3);
    let before = stage.window.serial;
    stage.window.begin(Asked::default());
    assert_eq!(stage.window.serial, before);
    let words = ["-sort", "size", "-filter", "imagens", "-i", "Praia"];
    let asked = snout::command::read_args(words.map(String::from)).unwrap();
    stage.window.begin(asked);
    let window = &stage.window;
    assert_eq!(window.asked, "case:<Praia>");
    assert_eq!(window.kind, Some(Kind::Picture));
    assert_eq!(window.settings.order, Order::Size);
    let sort = Some((Sort::Field("System.Title".into()), true));
    stage.window.begin(Asked {
        sort,
        ..Asked::default()
    });
    let order = stage.window.extras.order.clone();
    assert_eq!(order, Some(("System.Title".to_owned(), true)));
}
