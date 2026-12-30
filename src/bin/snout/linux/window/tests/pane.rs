//! The preview pane.

use super::super::super::canvas::Area;
use super::super::super::glance::{Body, Found};
use super::super::super::png::Picture;
use super::super::tree::{self, Role};
use super::*;

/// A folder with real files, with their names in the list.
struct Desk {
    stage: Stage,
    folder: std::path::PathBuf,
}

impl Desk {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let mut stage = Stage::new(name, 0);
        let folder = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for (name, inside) in files {
            std::fs::write(folder.join(name), inside).unwrap();
        }
        let mut view = View::default();
        (view.status, view.serial, view.list) = (Status::Ready, stage.window.serial, 2);
        view.total = files.len() as u32;
        let row = |file: &(&str, &str)| Row {
            folder: folder.to_str().unwrap().into(),
            name: file.0.into(),
            size: file.1.len() as u64,
            ..Row::default()
        };
        view.rows = files.iter().map(row).collect();
        stage.window.view = Arc::new(view);
        stage.with(key::BOTH, key::P);
        assert!(stage.window.settings.has_pane);
        stage.draw();
        Self { stage, folder }
    }

    /// Selects an item and waits for its file to reach the pane.
    fn see(&mut self, at: u32) {
        let window = &mut self.stage.window;
        window.choice.only_at(at);
        window.settle();
        window.need();
        let limit = Instant::now() + Duration::from_secs(20);
        let wanted = window.view.row(at).unwrap().name.clone();
        loop {
            self.stage.hear(News::Pictured);
            let shown = &self.stage.window.pane.shown;
            if matches!(shown, Some((row, Some(_))) if row.name == wanted) {
                break;
            }
            assert!(Instant::now() < limit, "the file did not reach the pane");
            std::thread::sleep(Duration::from_millis(5));
        }
        self.stage.draw();
    }

    fn details(&self) -> [String; 3] {
        self.stage.window.pane_details().unwrap().1
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn pane_shows_selected_item_and_drops_it_without_a_single() {
    let files = [
        ("a.txt", "olá"),
        ("b.txt", "mundo"),
        ("c.bin", "\u{1}\u{2}"),
    ];
    let mut desk = Desk::new("escolhido", &files);
    assert!(desk.stage.window.pane.shown.is_none());
    desk.see(0);
    let text = |desk: &Desk| {
        let page = desk.stage.window.pane.page.as_ref();
        page.map(|page| page.field.text.clone())
    };
    assert_eq!(text(&desk).as_deref(), Some("olá"));
    desk.see(1);
    assert_eq!(text(&desk).as_deref(), Some("mundo"));
    desk.see(2);
    assert_eq!(text(&desk), None);
    assert_eq!(desk.details()[2], snout::text::text().preview_none);
    let window = &mut desk.stage.window;
    window.choice.all(3);
    window.settle();
    window.need();
    assert!(window.pane.shown.is_none());
}

#[test]
fn slow_file_leaves_the_previous_one_only_for_an_instant() {
    let mut desk = Desk::new("demora", &[("a.txt", "olá"), ("b.txt", "mundo")]);
    desk.see(0);
    let window = &mut desk.stage.window;
    window.choice.only_at(1);
    window.settle();
    window.need();
    // Nobody went to fetch the answer, which is as if it hadn't arrived.
    assert!(window.pane.page.is_some());
    assert!(window.rest().unwrap() <= Duration::from_millis(250));
    std::thread::sleep(Duration::from_millis(260));
    window.tick(false);
    let (row, found) = window.pane.shown.as_ref().unwrap();
    assert_eq!(
        (row.name.as_slice(), found.is_none()),
        (&b"b.txt"[..], true)
    );
    assert!(window.pane.page.is_none());
}

#[test]
fn pane_and_list_share_the_window() {
    let mut desk = Desk::new("divide", &[("a.txt", "olá")]);
    desk.see(0);
    for zoom in [120, 180, 240] {
        desk.stage.hear(News::Zoom(zoom));
        for size in [LEAST_SIZE, FIRST_SIZE, (1920, 1080)] {
            desk.stage.hear(News::Size(0, size.0, size.1));
            desk.stage.draw();
            let window = &desk.stage.window;
            let p = &window.places;
            assert_eq!(
                (p.pane.x, p.pane.right()),
                (p.list.right(), window.dots().0)
            );
            assert!(p.list.w >= window.px(LIST_LEAST) && p.pane.w >= window.px(PANE_LEAST));
            for part in [p.body, p.about, window.page_track()] {
                assert_eq!(part.meet(&p.pane), part, "{size:?} a {zoom}");
            }
            assert_eq!(p.body.meet(&p.about).h, 0);
            assert_eq!(p.foot.meet(&p.pane).h, 0);
        }
    }
}

#[test]
fn dragged_edge_changes_the_width_up_to_the_limit() {
    let mut desk = Desk::new("borda", &[("a.txt", "olá")]);
    let pane = desk.stage.window.places.pane;
    let edge = Area::new(pane.x + 2, pane.y + 50, 0, 0);
    desk.stage.point(edge);
    assert_eq!(desk.stage.window.hover, Spot::Grip);
    desk.stage.hear(News::Press(Button::Left));
    desk.stage.point(Area::new(pane.x - 78, pane.y + 50, 0, 0));
    assert_eq!(desk.stage.window.places.pane.w, pane.w + 80);
    desk.stage.point(Area::new(5, pane.y + 50, 0, 0));
    let list = desk.stage.window.places.list.w;
    assert_eq!(list, LIST_LEAST);
    desk.stage
        .point(Area::new(desk.stage.window.dots().0 - 2, pane.y + 50, 0, 0));
    assert_eq!(desk.stage.window.places.pane.w, PANE_LEAST);
    desk.stage.hear(News::Release(Button::Left));
    assert_eq!(desk.stage.window.settings.pane, PANE_LEAST);
}

/// A hundred numbered lines.
fn long() -> String {
    (0..100).map(|at| format!("linha {at}\n")).collect()
}

#[test]
fn pane_text_scrolls_selects_and_copies() {
    let text = long();
    let mut desk = Desk::new("texto-painel", &[("a.txt", &text)]);
    desk.see(0);
    let stage = &mut desk.stage;
    let body = stage.window.places.body;
    stage.point(body);
    assert_eq!(stage.window.hover, Spot::Page);
    let top = stage.window.top;
    stage.hear(News::Wheel(5.0));
    let page = |stage: &Stage| stage.window.pane.page.as_ref().unwrap().top;
    assert_eq!((page(stage), stage.window.top), (5.0, top));
    stage.hear(News::Wheel(-99.0));
    assert_eq!(page(stage), 0.0);
    // From the start of the first line to the middle of the second.
    let line = body.h / 40;
    stage.point(Area::new(body.x, body.y + 3, 0, 0));
    stage.hear(News::Press(Button::Left));
    stage.point(Area::new(body.x + body.w - 1, body.y + 3, 0, 0));
    stage.hear(News::Release(Button::Left));
    assert!(line > 0 && stage.window.focus == Focus::Pane);
    stage.wishes();
    stage.with(key::CTRL, key::C);
    let copied = |stage: &mut Stage| match &stage.wishes()[..] {
        [Wish::Copy(clip)] => (clip.text.clone(), clip.files.len()),
        other => panic!("{other:?}"),
    };
    assert_eq!(copied(stage), ("linha 0".to_owned(), 0));
    stage.with(key::CTRL, key::A);
    stage.with(key::CTRL, key::C);
    assert_eq!(copied(stage), (text, 0));
    // Typing still goes to the search, and the pane's text doesn't change.
    stage.key(key::E);
    assert_eq!(
        (stage.window.field.text.as_str(), stage.window.focus),
        ("e", Focus::Field)
    );
}

#[test]
fn keyboard_moves_through_the_pane_text() {
    let mut desk = Desk::new("teclado-painel", &[("a.txt", &long())]);
    desk.see(0);
    let stage = &mut desk.stage;
    for _ in 0..3 {
        stage.key(key::TAB);
    }
    assert_eq!(stage.window.focus, Focus::Pane);
    let caret = |stage: &Stage| {
        let page = stage.window.pane.page.as_ref().unwrap();
        page.field.caret
    };
    stage.key(key::DOWN);
    stage.key(key::END);
    assert_eq!(caret(stage), "linha 0\nlinha 1".len());
    stage.key(key::RIGHT);
    assert_eq!(caret(stage), "linha 0\nlinha 1\n".len());
    stage.with(key::CTRL, key::END);
    let page = stage.window.pane.page.as_ref().unwrap();
    assert_eq!(page.field.caret, page.field.text.len());
    assert!(page.top > 0.0);
    // The caret never goes out of view.
    let area = stage.window.page_area(caret(stage)..caret(stage));
    let body = stage.window.places.body;
    assert!(area.y >= body.y && area.below() <= body.below());
    let chosen = stage.window.choice.now.items.only();
    stage.key(key::UP);
    assert_eq!(stage.window.choice.now.items.only(), chosen);
    stage.key(key::TAB);
    assert_eq!(stage.window.focus, Focus::Field);
}

#[test]
fn end_of_a_wrapped_line_does_not_jump_to_the_next() {
    let text = format!("{}\n{}", "ação ".repeat(60), "ã".repeat(300));
    let mut desk = Desk::new("quebra-painel", &[("a.txt", &text)]);
    desk.see(0);
    let stage = &mut desk.stage;
    stage.window.focus = Focus::Pane;
    let caret = |stage: &Stage| stage.window.pane.page.as_ref().unwrap().field.caret;
    let mut last = None;
    // However many lines there are, each End stops before the start of the next one, and the arrow moves one at a time.
    for _ in 0..200 {
        stage.key(key::HOME);
        let start = caret(stage);
        if last == Some(start) {
            break;
        }
        let y = stage.window.page_area(start..start).y;
        stage.key(key::END);
        let end = caret(stage);
        assert!(end > start);
        assert_eq!(stage.window.page_area(end..end).y, y);
        last = Some(start);
        stage.key(key::DOWN);
    }
    assert!(last.unwrap() > "ação ".repeat(60).len());
}

#[test]
fn closed_pane_does_not_leave_the_keyboard_lost() {
    let mut desk = Desk::new("fecha-painel", &[("a.txt", "olá"), ("b.bin", "\u{1}")]);
    desk.see(0);
    desk.stage.window.focus = Focus::Pane;
    desk.see(1);
    assert_eq!(desk.stage.window.focus, Focus::List);
    desk.see(0);
    desk.stage.window.focus = Focus::Pane;
    desk.stage.with(key::BOTH, key::P);
    assert_eq!(desk.stage.window.focus, Focus::List);
    assert_eq!(desk.stage.window.places.pane.w, 0);
}

#[test]
fn text_menu_only_has_what_can_be_done_in_it() {
    let mut desk = Desk::new("menu-painel", &[("a.txt", "olá mundo")]);
    desk.see(0);
    let stage = &mut desk.stage;
    stage.point(stage.window.places.body);
    stage.hear(News::Press(Button::Right));
    let lines: Vec<_> = stage.window.menus[0]
        .pieces
        .iter()
        .filter(|piece| !piece.is_rule())
        .map(|piece| piece.is_off)
        .collect();
    // With nothing selected there is nothing to copy.
    assert_eq!(lines, [true, false]);
    stage.key(key::ESC);
    stage.window.run(Command::Type(Typing::All));
    assert!(stage.window.state(Command::Type(Typing::Copy)).0);
    assert!(!stage.window.state(Command::Type(Typing::Paste)).0);
}

#[test]
fn image_sits_in_the_middle_and_says_its_dimensions() {
    let mut desk = Desk::new("imagem-painel", &[("a.bin", "\u{1}")]);
    desk.see(0);
    let row = desk.stage.window.view.row(0).unwrap().clone();
    let picture = Picture {
        dots: vec![0xFF01_C803; 50 * 20],
        wide: 50,
        high: 20,
    };
    let found = Found {
        body: Body::Image(picture),
        sides: Some((4000, 1600)),
    };
    desk.stage.window.pane.shown = Some((row, Some(found)));
    let dots = desk.stage.draw();
    let wide = desk.stage.window.dots().0;
    let spots = dots.iter().enumerate().filter(|dot| *dot.1 == 0xFF01_C803);
    let spots: Vec<_> = spots
        .map(|(at, _)| (at as i32 % wide, at as i32 / wide))
        .collect();
    assert_eq!(spots.len(), 1000);
    let body = desk.stage.window.places.body;
    let corner = (body.x + (body.w - 50) / 2, body.y + (body.h - 20) / 2);
    assert_eq!(spots[0], corner);
    assert_eq!(desk.details()[2], "4000 × 1600");
}

#[test]
fn screen_reader_hears_the_pane_and_reads_the_text() {
    let mut desk = Desk::new("ouve-painel", &[("a.txt", "olá\nmundo")]);
    let empty = desk.stage.window.tree();
    let pane = empty.find("pane").unwrap();
    assert_eq!(empty.nodes[pane].about, snout::text::text().preview_empty);
    desk.see(0);
    let tree = desk.stage.window.tree();
    assert!(tree.nodes[pane].about.starts_with("a.txt, "));
    let page = tree.find(tree::PAGE).unwrap();
    assert_eq!(
        (tree.nodes[page].role, tree.nodes[page].parent),
        (Role::Text, pane)
    );
    // While the keyboard is in the field, the text being read is that of the search.
    assert_eq!(tree.text, "");
    let touch = tree.nodes[page].touch.unwrap();
    desk.stage.window.point_at(touch);
    let tree = desk.stage.window.tree();
    assert_eq!((tree.typed, tree.focus), (page, Some(page)));
    assert_eq!(tree.text, "olá\nmundo");
    desk.stage.window.mark_text(5..10);
    assert_eq!(desk.stage.window.tree().marked, 5..10);
    desk.stage.window.put_text(0..3, "x");
    assert_eq!(desk.stage.window.tree().text, "olá\nmundo");
    let area = desk.stage.window.text_area(5..10);
    assert!(area.y > tree.nodes[page].area.y && area.w > 10);
}
