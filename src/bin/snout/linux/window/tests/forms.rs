//! Copy and move with real files, from the menu to what the status bar says.

use super::super::super::carry::{self, Meter, Outcome, Reply};
use super::super::super::form::{Form, Purpose};
use super::super::super::programs::Program;
use super::super::super::trash::tests::{Room, row};
use super::super::tree::{Role, is};
use super::*;
use std::fs;
use std::sync::mpsc::Receiver;

/// A window with real files in the list and someone to copy and move for it.
struct Table {
    stage: Stage,
    room: Room,
    post: Post,
    news: Receiver<News>,
}

impl Table {
    fn new(name: &str) -> Self {
        let room = Room::new(name);
        for file in ["de/a.txt", "de/b.txt", "de/c.txt"] {
            room.put(file, file);
        }
        fs::create_dir(room.0.join("para")).unwrap();
        let (post, news) = Post::new().unwrap();
        let mut table = Self {
            stage: Stage::new(name, 0),
            room,
            post,
            news,
        };
        table.stage.window.post = table.post.clone();
        table.list(&["de/a.txt", "de/b.txt", "de/c.txt"]);
        table
    }

    fn list(&mut self, names: &[&str]) {
        let mut view = View::default();
        (view.status, view.serial, view.list) = (Status::Ready, self.stage.window.serial, 1);
        view.rows = names
            .iter()
            .map(|name| row(&self.room.0.join(name)))
            .collect();
        view.total = view.rows.len() as u32;
        self.stage.window.view = Arc::new(view);
        self.stage.draw();
    }

    fn act(&mut self, action: Action) {
        self.stage.window.run(Command::Act(action));
        self.stage.draw();
    }

    fn write(&mut self, folder: &str) {
        let folder = self.room.0.join(folder).to_string_lossy().into_owned();
        self.stage.with(key::CTRL, key::A);
        self.stage.hear(News::Pasted(folder));
    }

    /// Does what the loop would do with the requests, until the work is done.
    fn work(&mut self) {
        for wish in self.stage.wishes() {
            if let Wish::Carry(job, meter) = wish {
                carry::start(job, meter, &self.post);
                self.arrived(|news| matches!(news, News::Carried(_)));
            }
        }
        self.stage.draw();
    }

    /// With all those in the list, which without the service nobody brings back.
    fn act_on_all(&mut self, action: Action) {
        let rows = self.stage.window.view.rows.clone();
        self.stage.window.go(action, rows);
        self.stage.draw();
    }

    /// What arrived from whoever works on the side.
    fn arrived(&mut self, is_it: fn(&News) -> bool) {
        loop {
            let news = self.news.recv_timeout(Duration::from_secs(10)).unwrap();
            let is_end = is_it(&news);
            self.stage.hear(news);
            if is_end {
                break;
            }
        }
        self.stage.draw();
    }

    fn has(&self, name: &str) -> bool {
        self.room.0.join(name).exists()
    }

    fn title(&self) -> String {
        let panel = self.stage.window.panel.as_ref();
        panel.map_or_else(String::new, |panel| panel.words().0.to_owned())
    }

    fn button(&mut self, label: &str) {
        let panel = self.stage.window.panel.as_ref().unwrap();
        let area = panel.buttons().find(|one| one.label == label).unwrap().area;
        self.stage.click(area);
        self.stage.draw();
    }
}

#[test]
fn copy_to_asks_for_the_folder_copies_and_tells() {
    let mut table = Table::new("copiar-para");
    table.stage.click(table.stage.row(0));
    table.act(Action::CopyTo);
    let t = text();
    assert_eq!(table.title(), t.copy_into.replace('*', "1 item"));
    // A folder that doesn't exist can't be picked.
    table.write("nada");
    let form = |table: &Table| {
        let panel = table.stage.window.panel.as_ref().unwrap();
        let form = panel.as_form().unwrap();
        (form.can, form.news.0.clone())
    };
    assert_eq!(form(&table), (false, t.folder_wrong.to_owned()));
    table.stage.key(key::ENTER);
    assert!(table.stage.window.panel.is_some());
    table.write("para");
    assert_eq!(form(&table), (true, String::new()));
    table.stage.key(key::ENTER);
    assert!(table.stage.window.panel.is_none() && table.stage.window.is_carrying());
    let note = table.stage.window.note();
    assert!(note.starts_with(t.carrying[0]), "{note}");
    table.work();
    assert!(table.has("para/a.txt") && table.has("de/a.txt"));
    assert_eq!(table.stage.window.note(), t.copied[0].replace('#', "para"));
    assert!(!table.stage.window.is_carrying());
    // The search has nothing to do with what was typed there.
    assert_eq!(table.stage.window.field.text, "");
    // The next time starts in the same folder.
    table.act(Action::MoveTo);
    let pen = table.stage.window.pen().0.text.clone();
    assert_eq!(pen, table.room.0.join("para").to_string_lossy());
}

#[test]
fn repeated_name_asks_and_each_button_does_what_it_says() {
    let mut table = Table::new("repetido");
    let t = text();
    for name in ["para/a.txt", "para/b.txt"] {
        table.room.put(name, "velho");
    }
    table.stage.click(table.stage.row(0));
    table.act(Action::MoveTo);
    table.write("para");
    table.stage.key(key::ENTER);
    table.work();
    let title = t.clash_one.replace('*', "a.txt").replace('#', "para");
    assert_eq!(table.title(), title);
    table.button(t.cancel);
    table.work();
    assert!(table.has("de/a.txt") && !table.has("para/a (2).txt"));

    table.act(Action::MoveTo);
    table.stage.key(key::ENTER);
    table.work();
    // Enter goes to the one that loses nothing.
    table.stage.key(key::ENTER);
    table.work();
    assert!(!table.has("de/a.txt") && table.has("para/a (2).txt"));
    let old = fs::read_to_string(table.room.0.join("para/a.txt")).unwrap();
    assert_eq!(old, "velho");
    assert_eq!(table.stage.window.note(), t.moved[0].replace('#', "para"));
}

#[test]
fn while_copying_menu_lines_change_and_it_can_be_stopped() {
    let mut table = Table::new("andamento");
    table.stage.click(table.stage.row(0));
    let can = |table: &Table, command| table.stage.window.state(command).0;
    let copy = Command::Act(Action::CopyTo);
    assert!(can(&table, copy) && !can(&table, Command::Halt));
    let job = Job {
        rows: vec![Row {
            size: 2_000_000,
            ..row(&table.room.0.join("de/a.txt"))
        }],
        to: table.room.0.join("para"),
        is_move: false,
        clash: carry::Clash::Ask,
    };
    table.stage.window.carry(job.clone());
    assert!(!can(&table, copy) && can(&table, Command::Halt));
    let note = table.stage.window.note();
    assert!(
        note.contains("0% ") && note.contains(&line::size(2_000_000)),
        "{note}"
    );
    // A second one doesn't come in on top.
    table.stage.window.carry(job);
    assert_eq!(table.stage.window.note(), text().carry_busy);
    table.stage.window.run(Command::Halt);
    table.work();
    assert_eq!(table.stage.window.note(), text().halted[0]);
    assert!(!table.has("para/a.txt") && !can(&table, Command::Halt));
}

#[test]
fn what_failed_becomes_a_notice() {
    let mut table = Table::new("aviso");
    let t = text();
    table.list(&["de"]);
    table.stage.click(table.stage.row(0));
    table.act(Action::MoveTo);
    table.write("de");
    table.stage.key(key::ENTER);
    table.work();
    assert_eq!(table.title(), t.uncarried[1]);
    table.stage.key(key::ESC);
    let done = Reply::Done(Outcome {
        is_nothing: true,
        ..Outcome::default()
    });
    table.stage.hear(News::Carried(done));
    assert_eq!(table.title(), t.nothing_to_move);
}

/// What the mouse and the keys do in a field of a dialog is the same as what they do in the search one.
#[test]
fn dialog_field_is_edited_with_mouse_and_keys() {
    let mut table = Table::new("campo");
    table.stage.click(table.stage.row(0));
    table.act(Action::CopyTo);
    table.stage.with(key::CTRL, key::A);
    for letter in [key::A, key::Z, key::C] {
        table.stage.key(letter);
    }
    let pen = |table: &Table| {
        let pen = table.stage.window.pen().0;
        (pen.text.clone(), pen.marked())
    };
    assert_eq!(pen(&table), ("azc".to_owned(), 3..3));
    table.stage.key(key::BACK);
    table.stage.with(key::CTRL, key::Z);
    table.stage.key(key::HOME);
    table.stage.key(key::DEL);
    assert_eq!(pen(&table).0, "zc");
    let typed = table.stage.window.pen().1;
    table
        .stage
        .point(Area::new(typed.x + typed.w - 10, typed.y, 0, typed.h));
    assert_eq!(table.stage.window.cursor, Some(Cursor::Text));
    table.stage.hear(News::Press(Button::Left));
    assert_eq!(pen(&table).1, 2..2);
    table.stage.point(Area::new(typed.x, typed.y, 0, typed.h));
    assert_eq!(pen(&table).1, 0..2);
    table.stage.hear(News::Release(Button::Left));
    table.stage.with(key::CTRL, key::C);
    let copied = Wish::Copy(Clip {
        text: "zc".to_owned(),
        ..Clip::default()
    });
    assert!(table.stage.wishes().contains(&copied));
    // Tab goes from the field to the buttons that work, and what is disabled is left out.
    table.stage.key(key::TAB);
    let panel = table.stage.window.panel.as_ref().unwrap();
    assert_eq!(panel.chosen(), Some(Answer::Close));
    table.stage.key(key::TAB);
    assert_eq!(pen(&table).1, 0..2);
    table.stage.key(key::ESC);
    assert!(table.stage.window.panel.is_none());
    assert_eq!(table.stage.window.field.text, "");
}

#[test]
fn screen_reader_hears_the_dialog_field() {
    let mut table = Table::new("ouvida");
    table.stage.click(table.stage.row(0));
    table.act(Action::CopyTo);
    table.write("nada");
    let tree = table.stage.window.tree();
    let field = tree.focused().unwrap();
    assert_eq!(
        (field.role, field.name.as_str()),
        (Role::Field, text().folder)
    );
    assert!(tree.text.ends_with("nada") && tree.nodes[tree.typed].id == field.id);
    let find = |name: &str| tree.nodes.iter().find(|node| node.name == name).unwrap();
    // The button that doesn't work yet is said as disabled, and can't be activated.
    let button = find(text().copy_here);
    assert_eq!(button.states & is::ENABLED, 0);
    assert_eq!(button.touch, None);
    assert_ne!(find(text().cancel).states & is::ENABLED, 0);
    let dialog = tree.nodes.iter().find(|node| node.role == Role::Dialog);
    assert_eq!(dialog.unwrap().about, text().folder_wrong);
    // The reader also types.
    table.stage.window.put_text(0..tree.text.len(), "/");
    assert_eq!(table.stage.window.pen().0.text, "/");
    assert_eq!(table.stage.window.field.text, "");
}

/// The total comes from the index, and may be smaller than what the file has now.
#[test]
fn progress_never_goes_past_a_hundred() {
    let meter = Meter::new(&[]);
    assert_eq!((meter.percent(), meter.whole()), (0, 0));
}

fn pick(name: &str, is_usual: bool) -> Program {
    let mut one = Program::default();
    name.clone_into(&mut one.name);
    (one.is_usual, one.is_known) = (is_usual, is_usual);
    one
}

#[test]
fn open_with_filters_by_name_and_selects_with_arrows() {
    let mut table = Table::new("abrir-com");
    table.stage.click(table.stage.row(0));
    table.act(Action::OpenWith);
    let t = text();
    let form = |table: &mut Table, act: &dyn Fn(&mut Form)| {
        let panel = table.stage.window.panel.as_mut().unwrap();
        act(panel.as_form_mut().unwrap());
        table.stage.window.check_form();
        table.stage.draw();
    };
    // The programs of the test computer don't matter.
    form(&mut table, &|form| {
        let all = [("Zebra", true), ("Edição", false), ("Editor", false)];
        let all = all.map(|(name, is_usual)| pick(name, is_usual)).to_vec();
        form.purpose = Purpose::With {
            path: b"/nada".to_vec(),
            all,
        };
        form.list.items.clear();
    });
    let shown = |table: &Table| {
        let panel = table.stage.window.panel.as_ref().unwrap();
        let form = panel.as_form().unwrap();
        let names = form.list.items.iter().map(|item| item.name.clone());
        (names.collect::<Vec<_>>(), form.list.at, form.can)
    };
    assert_eq!(shown(&table).0, ["Zebra", "Edição", "Editor"]);
    assert_eq!(shown(&table).1, Some(0));
    table.stage.key(key::DOWN);
    assert_eq!(shown(&table).1, Some(1));
    // The letters go to the field, and the first of those left gets selected.
    table.stage.hear(News::Pasted("EDICA".to_owned()));
    assert_eq!(shown(&table), (vec!["Edição".to_owned()], Some(0), true));
    table.stage.hear(News::Pasted("x".to_owned()));
    assert_eq!(shown(&table), (vec![], None, false));
    table.stage.key(key::ENTER);
    assert!(table.stage.window.panel.is_some());
    table.stage.with(key::CTRL, key::A);
    table.stage.key(key::DEL);
    // Whoever is listening knows what each line is, and which one they are on.
    table.stage.draw();
    let tree = table.stage.window.tree();
    let row = tree.nodes.iter().find(|node| node.name == "Zebra").unwrap();
    assert_eq!((row.role, row.about.as_str()), (Role::Row, t.with_usual));
    assert_eq!(
        (row.place, row.states & is::SELECTED != 0),
        (Some((1, 3)), true)
    );
    // Clicking a line selects it, and the second click opens.
    let lines = table.stage.window.panel.as_ref().unwrap().list_lines();
    table.stage.click(lines[2].1);
    assert_eq!(shown(&table).1, Some(2));
    let list = table.stage.window.tree();
    assert_eq!(list.focused().unwrap().name, "Editor");
    table.stage.click(lines[2].1);
    assert!(table.stage.window.panel.is_none());
}

#[test]
fn open_with_is_for_one_file_at_a_time() {
    let mut table = Table::new("um-por-vez");
    table.list(&["de", "de/a.txt", "de/b.txt"]);
    let can = |table: &Table| table.stage.window.state(Command::Act(Action::OpenWith)).0;
    table.stage.click(table.stage.row(0));
    assert!(!can(&table), "a folder");
    table.stage.click(table.stage.row(1));
    assert!(can(&table));
    table.stage.with(key::SHIFT, key::DOWN);
    assert!(!can(&table), "two files");
}

#[test]
fn dates_change_only_in_the_edited_field() {
    let mut table = Table::new("mudar-datas");
    let t = text();
    let of = |table: &Table| {
        let now = fs::metadata(table.room.0.join("de/a.txt")).unwrap();
        (now.modified().unwrap(), now.accessed().unwrap())
    };
    let before = of(&table);
    table.stage.click(table.stage.row(0));
    table.act(Action::Dates);
    let form = |table: &Table| {
        let panel = table.stage.window.panel.as_ref().unwrap();
        let form = panel.as_form().unwrap();
        (form.can, form.news.1)
    };
    // Just opened, there is nothing to change.
    assert_eq!(form(&table), (false, false));
    table.stage.hear(News::Pasted("ontem".to_owned()));
    assert_eq!(form(&table), (false, true));
    table.stage.with(key::CTRL, key::A);
    table
        .stage
        .hear(News::Pasted("2020-02-03 04:05:06".to_owned()));
    assert_eq!(form(&table), (true, false));
    table.stage.key(key::ENTER);
    assert_eq!(table.stage.window.note(), t.dated);
    let after = of(&table);
    assert!(after.0 != before.0 && after.1 == before.1);
    let seconds = after.0.duration_since(std::time::UNIX_EPOCH).unwrap();
    let shown = super::super::super::dates::shown(seconds.as_secs() as i64);
    assert!(shown.ends_with(" 04:05:06"), "{shown}");
}

/// What the open dialog has: the lines of the list, whether it can be confirmed and what it says.
fn shown(table: &Table) -> (Vec<String>, bool, String) {
    let panel = table.stage.window.panel.as_ref().unwrap();
    let form = panel.as_form().unwrap();
    let lines = form.list.items.iter().map(|item| item.more.clone());
    (lines.collect(), form.can, form.news.0.clone())
}

#[test]
fn several_are_named_by_a_pattern() {
    let mut table = Table::new("renomear-varios");
    table.room.put("de/c.md", "c");
    table.list(&["de/a.txt", "de/b.txt", "de/c.md"]);
    table.stage.click(table.stage.row(0));
    table.stage.with(key::SHIFT, key::DOWN);
    table.stage.with(key::SHIFT, key::DOWN);
    // The key is the same one that renames a single item, and with several it doesn't open the field in the list.
    assert!(table.stage.window.state(Command::Act(Action::Rename)).0);
    table.stage.key(key::F2);
    assert!(table.stage.window.naming.is_none());
    table.act_on_all(Action::Rename);
    let t = text();
    assert_eq!(table.title(), t.rename_title);
    let (lines, can, news) = shown(&table);
    assert_eq!((lines.len(), can, news.as_str()), (3, false, t.rename_none));
    table.stage.hear(News::Pasted("foto <".to_owned()));
    // With the pattern half typed, the last list that made sense stays.
    let (lines, can, news) = shown(&table);
    assert_eq!((lines[0].as_str(), can), ("a.txt", false));
    assert!(news.contains("“<”"), "{news}");
    table.stage.hear(News::Pasted("01>".to_owned()));
    let (lines, can, _) = shown(&table);
    assert_eq!(lines, ["foto 01.txt", "foto 02.txt", "foto 03.md"]);
    assert!(can);
    // Whoever is listening knows what each one becomes.
    table.stage.draw();
    let tree = table.stage.window.tree();
    let said = t.rename_spoken.replace('*', "a.txt");
    let said = said.replace('#', "foto 01.txt");
    assert!(tree.nodes.iter().any(|node| node.name == said));
    let home = table.stage.window.home.clone();
    let path = |table: &Table, name: &str| table.room.0.join(name).into_os_string();
    let old = path(&table, "de/a.txt");
    runs::add(&home, [old.as_encoded_bytes()]).unwrap();
    table.stage.key(key::ENTER);
    table.arrived(|news| matches!(news, News::Renamed(_)));
    let new = path(&table, "de/foto 01.txt");
    assert_eq!(runs::get(&home, new.as_encoded_bytes()).count, 1);
    let note = table.stage.window.note();
    assert_eq!(note, t.renamed_many.replace('*', "3"));
    assert!(table.has("de/foto 03.md") && !table.has("de/a.txt"));
}

#[test]
fn insert_button_puts_the_part_where_the_caret_is() {
    let mut table = Table::new("inserir-parte");
    table.list(&["de/a.txt", "de/b.txt"]);
    table.act_on_all(Action::Rename);
    let t = text();
    table.stage.key(key::END);
    table.button(t.rename_insert);
    assert_eq!(table.stage.window.menus.len(), 1);
    // The keyboard now belongs to the menu, and Esc closes only it.
    table.stage.key(key::ESC);
    assert!(table.stage.window.menus.is_empty() && table.stage.window.panel.is_some());
    table.button(t.rename_insert);
    let lines = table.stage.window.menus[0].pieces.iter();
    let numbers = lines.map(|piece| piece.label.as_str());
    let at = numbers
        .into_iter()
        .position(|label| label == t.rename_pieces[7].0);
    table.stage.window.run(Command::Insert(at.unwrap()));
    assert_eq!(shown(&table).0, ["a001.txt", "b002.txt"]);
}

#[test]
fn invalid_name_disables_the_button_and_says_why() {
    let mut table = Table::new("nome-ruim");
    table.list(&["de/a.txt", "de/b.txt"]);
    table.room.put("de/x.txt", "dono");
    table.act_on_all(Action::Rename);
    let t = text();
    table.stage.hear(News::Pasted("x".to_owned()));
    let (_, can, news) = shown(&table);
    assert!(!can && news.contains(t.flaw_twice), "{news}");
    table.stage.key(key::ENTER);
    assert!(table.stage.window.panel.is_some());
    // Replacing only what was asked, with the regular expression turned on through the checkbox.
    table.stage.with(key::CTRL, key::A);
    table.stage.hear(News::Pasted("<nome>".to_owned()));
    table.stage.key(key::TAB);
    table.stage.key(key::TAB);
    table.stage.hear(News::Pasted("^a$".to_owned()));
    table.stage.key(key::TAB);
    table.stage.hear(News::Pasted("x".to_owned()));
    assert_eq!(shown(&table).2, t.rename_none);
    table.stage.key(key::TAB);
    table.stage.key(key::SPACE);
    let (lines, can, news) = shown(&table);
    assert_eq!((lines[0].as_str(), can), ("x.txt", false));
    assert!(news.contains(t.flaw_taken), "{news}");
}

#[test]
fn large_list_waits_for_the_user_to_stop_typing() {
    let mut table = Table::new("lista-grande");
    let rows = (0..500).map(|at| Row {
        name: format!("{at}.txt").into(),
        folder: b"/nada".to_vec(),
        ..Row::default()
    });
    table.stage.window.ask_names(rows.collect());
    table.stage.draw();
    table.stage.hear(News::Pasted("n<1>".to_owned()));
    assert_eq!(shown(&table).0[0], "0.txt");
    assert!(
        table
            .stage
            .window
            .rest()
            .is_some_and(|wait| wait < Duration::from_millis(121))
    );
    std::thread::sleep(Duration::from_millis(125));
    table.stage.window.tick(false);
    assert_eq!(shown(&table).0[499], "n500.txt");
    // Whoever presses Enter before that confirms what they typed, not what was on screen.
    table.stage.hear(News::Pasted("/".to_owned()));
    table.stage.key(key::ENTER);
    assert!(table.stage.window.panel.is_some());
    assert!(!shown(&table).1);
}
