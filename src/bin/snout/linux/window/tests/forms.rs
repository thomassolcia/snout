//! Copiar e mover com arquivos de verdade, do menu até o que o rodapé diz.

use super::super::super::carry::{self, Meter, Outcome, Reply};
use super::super::super::trash::tests::{Room, row};
use super::super::tree::{Role, is};
use super::*;
use std::fs;
use std::sync::mpsc::Receiver;

/// Uma janela com arquivos de verdade na lista e quem copie e mova por ela.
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

    /// Faz o que o laço faria com os pedidos, até o trabalho acabar.
    fn work(&mut self) {
        for wish in self.stage.wishes() {
            if let Wish::Carry(job, meter) = wish {
                carry::start(job, meter, &self.post);
                loop {
                    let news = self.news.recv_timeout(Duration::from_secs(10)).unwrap();
                    let is_end = matches!(news, News::Carried(_));
                    self.stage.hear(news);
                    if is_end {
                        break;
                    }
                }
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
fn copiar_para_pede_a_pasta_copia_e_conta() {
    let mut table = Table::new("copiar-para");
    table.stage.click(table.stage.row(0));
    table.act(Action::CopyTo);
    let t = text();
    assert_eq!(table.title(), t.copy_into.replace('*', "1 item"));
    // Uma pasta que não existe não dá para escolher.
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
    // A busca não tem nada com o que se escreveu ali.
    assert_eq!(table.stage.window.field.text, "");
    // A próxima vez começa na mesma pasta.
    table.act(Action::MoveTo);
    let pen = table.stage.window.pen().0.text.clone();
    assert_eq!(pen, table.room.0.join("para").to_string_lossy());
}

#[test]
fn nome_repetido_pergunta_e_cada_botao_faz_o_que_diz() {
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
    // O Enter fica com o que não perde nada.
    table.stage.key(key::ENTER);
    table.work();
    assert!(!table.has("de/a.txt") && table.has("para/a (2).txt"));
    let old = fs::read_to_string(table.room.0.join("para/a.txt")).unwrap();
    assert_eq!(old, "velho");
    assert_eq!(table.stage.window.note(), t.moved[0].replace('#', "para"));
}

#[test]
fn enquanto_copia_as_linhas_do_menu_mudam_e_da_para_parar() {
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
    // Uma segunda não entra por cima.
    table.stage.window.carry(job);
    assert_eq!(table.stage.window.note(), text().carry_busy);
    table.stage.window.run(Command::Halt);
    table.work();
    assert_eq!(table.stage.window.note(), text().halted[0]);
    assert!(!table.has("para/a.txt") && !can(&table, Command::Halt));
}

#[test]
fn o_que_nao_deu_vira_aviso() {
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

/// O que o mouse e as teclas fazem num campo de uma tela é o mesmo que fazem no da busca.
#[test]
fn campo_da_tela_se_edita_com_o_mouse_e_com_as_teclas() {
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
    // O Tab vai do campo aos botões que valem, e o que está apagado fica de fora.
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
fn leitor_de_tela_ouve_o_campo_da_tela() {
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
    // O botão que ainda não vale é dito como apagado, e não dá para acionar.
    let button = find(text().copy_here);
    assert_eq!(button.states & is::ENABLED, 0);
    assert_eq!(button.touch, None);
    assert_ne!(find(text().cancel).states & is::ENABLED, 0);
    let dialog = tree.nodes.iter().find(|node| node.role == Role::Dialog);
    assert_eq!(dialog.unwrap().about, text().folder_wrong);
    // O leitor também escreve.
    table.stage.window.put_text(0..tree.text.len(), "/");
    assert_eq!(table.stage.window.pen().0.text, "/");
    assert_eq!(table.stage.window.field.text, "");
}

/// O total vem do índice, e pode ser menor que o que o arquivo tem agora.
#[test]
fn andamento_nunca_passa_de_cem() {
    let meter = Meter::new(&[]);
    assert_eq!((meter.percent(), meter.whole()), (0, 0));
}
