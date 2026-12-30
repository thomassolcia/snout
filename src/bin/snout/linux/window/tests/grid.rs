//! The thumbnail grid.

use super::super::super::canvas::Area;
use super::super::super::pictures::Pictures;
use super::super::super::png::tests::plain;
use super::*;
use crate::cells::Look;

/// A grid with `total` items.
fn grid(name: &str, total: u32) -> Stage {
    let mut stage = Stage::new(name, total);
    stage.with(key::BOTH, key::THREE);
    assert_eq!(stage.window.settings.look, Look::Medium);
    stage.draw();
    stage
}

fn columns(stage: &Stage) -> u32 {
    stage.window.places.flow.columns
}

#[test]
fn number_with_ctrl_shift_changes_view_without_shift_filter() {
    let mut stage = Stage::new("teclas-grade", 100);
    stage.with(key::BOTH, key::TWO);
    assert_eq!(
        (stage.window.settings.look, stage.window.kind),
        (Look::Large, None)
    );
    stage.with(key::BOTH, key::SIX);
    assert_eq!(stage.window.settings.look, Look::Details);
    stage.with(key::CTRL, key::TWO);
    assert_eq!(stage.window.settings.look, Look::Details);
    assert_eq!(stage.window.kind, Some(Kind::Folder));
    // On a French keyboard the number only comes out with Shift, and the shortcut is that of the same key.
    let names = ["evdev", "pc105", "fr", "", ""].map(str::to_owned);
    stage.hear(News::Board(Board::Names(names)));
    stage.with(key::CTRL, key::THREE);
    assert_eq!(stage.window.kind, Some(Kind::Document));
    stage.with(key::BOTH, key::THREE);
    assert_eq!(stage.window.settings.look, Look::Medium);
}

#[test]
fn grid_stays_in_its_place() {
    let mut stage = grid("medidas", 1000);
    for zoom in [120, 150, 240] {
        stage.hear(News::Zoom(zoom));
        for size in [LEAST_SIZE, FIRST_SIZE, (1920, 1080)] {
            stage.hear(News::Size(0, size.0, size.1));
            for look in [Look::Medium, Look::Large, Look::Huge] {
                stage.window.run(Command::As(look));
                stage.draw();
                let window = &stage.window;
                let p = &window.places;
                assert!(p.columns.is_empty() && p.head.h == 0 && p.slide.h == 0);
                let across = Area::new(0, i32::MIN / 2, p.track.x, i32::MAX);
                let seen = p.flow.visible(window.top, p.list.h);
                let areas: Vec<_> = seen.map(|at| (at, window.item_area(at))).collect();
                for (at, area) in &areas {
                    assert_eq!(area.meet(&across), *area, "{look:?} {at} a {zoom}");
                    let name = window.name_area(*at);
                    assert_eq!(name.meet(area), name, "the name of {at} leaves the cell");
                    let over = areas.iter().filter(|(_, other)| other.meet(area).h > 0);
                    assert_eq!(over.filter(|(_, other)| other.meet(area).w > 0).count(), 1);
                }
            }
        }
    }
}

#[test]
fn arrows_move_along_the_grid_rows() {
    let mut stage = grid("setas-grade", 1000);
    let columns = columns(&stage);
    assert!(columns > 3);
    let only = |stage: &Stage| stage.window.choice.now.items.only();
    // With the caret in the field, the side arrows belong to the text.
    stage.key(key::DOWN);
    stage.key(key::RIGHT);
    assert_eq!(only(&stage), Some(0));
    stage.window.focus = Focus::List;
    stage.key(key::RIGHT);
    stage.key(key::DOWN);
    assert_eq!(only(&stage), Some(columns + 1));
    stage.key(key::UP);
    stage.key(key::UP);
    assert_eq!(only(&stage), Some(1));
    stage.with(key::SHIFT, key::DOWN);
    assert_eq!(stage.window.choice.now.items.len(), columns + 1);
    stage.key(key::END);
    assert_eq!(only(&stage), Some(999));
    let last = stage.window.item_area(999);
    let list = stage.window.places.list;
    assert_eq!(last.meet(&list), last);
    stage.key(key::HOME);
    stage.key(key::PAGE_DOWN);
    let page = (list.h / stage.window.places.flow.high) as u32;
    assert_eq!(only(&stage), Some(page * columns));
}

#[test]
fn click_between_two_items_selects_neither() {
    let mut stage = grid("clique-grade", 1000);
    let area = stage.window.item_area(columns(&stage) + 2);
    stage.click(area);
    assert_eq!(
        stage.window.choice.now.items.only(),
        Some(columns(&stage) + 2)
    );
    stage.click(Area::new(area.right(), area.y, 2, 40));
    assert!(stage.window.choice.is_empty());
    // On the right side there is room left, but no item there.
    stage.fill(2);
    stage.click(stage.window.item_area(5));
    assert!(stage.window.choice.is_empty());
}

#[test]
fn changing_view_or_size_keeps_the_view_where_it_was() {
    let mut stage = Stage::new("vista", 1000);
    let row = f64::from(stage.window.row());
    stage.window.top = 400.0 * row;
    stage.window.run(Command::As(Look::Large));
    let seen = |stage: &Stage| {
        let p = &stage.window.places;
        p.flow.visible(stage.window.top, p.list.h)
    };
    assert!(seen(&stage).contains(&400));
    stage.hear(News::Size(0, 700, 500));
    assert!(seen(&stage).contains(&400));
    stage.hear(News::Zoom(240));
    assert!(seen(&stage).contains(&400));
    // The item the keyboard is on comes along.
    stage.window.choice.only_at(3);
    stage.window.run(Command::As(Look::Details));
    assert!(seen(&stage).contains(&3));
}

#[test]
fn ctrl_wheel_goes_from_largest_text_to_grid_and_back() {
    let mut stage = Stage::new("roda-grade", 1000);
    stage.hear(News::Hold([4, 0, 0, 0]));
    let mut all = Vec::new();
    for _ in 0..12 {
        stage.hear(News::Wheel(-3.0));
        all.push((stage.window.tastes.text, stage.window.settings.look));
    }
    assert_eq!(all[4], (200, Look::Details));
    assert_eq!(
        [all[5].1, all[6].1, all[7].1],
        [Look::Medium, Look::Large, Look::Huge]
    );
    assert_eq!(all[11], (200, Look::Huge));
    for _ in 0..4 {
        stage.hear(News::Wheel(3.0));
    }
    assert_eq!(stage.window.settings.look, Look::Details);
    assert!(stage.window.tastes.text < 200);
}

#[test]
fn tooltip_shows_when_mouse_rests_and_hides_when_it_leaves() {
    let mut stage = grid("dica", 1000);
    let item = stage.window.item_area(1);
    stage.point(item);
    let without = stage.draw();
    let tip = stage.window.tip.unwrap();
    assert!(!tip.is_on && stage.window.rest().unwrap() <= Duration::from_millis(500));
    std::thread::sleep(Duration::from_millis(520));
    stage.window.tick(false);
    assert!(stage.window.tip.unwrap().is_on && stage.window.is_dirty);
    assert!(stage.draw() != without);
    // Moving a little on the same item doesn't remove it.
    stage.point(Area::new(item.x + 9, item.y + 9, 0, 0));
    assert!(stage.window.tip.unwrap().is_on);
    stage.point(Area::new(item.x, stage.window.places.foot.y + 4, 2, 2));
    assert!(stage.window.tip.is_none());
    // In the details view the folder is already in the list.
    stage.window.run(Command::As(Look::Details));
    stage.draw();
    stage.point(stage.row(2));
    assert!(stage.window.tip.is_none());
}

#[test]
fn tooltip_brings_what_the_grid_does_not_show() {
    let row = Row {
        name: "praia.jpg".into(),
        folder: "/home/ana/fotos".into(),
        size: 2048,
        ..Row::default()
    };
    let [name, folder, about] = Window::tip_lines(&row);
    assert_eq!(
        (name.as_str(), folder.as_str()),
        ("praia.jpg", "/home/ana/fotos")
    );
    assert!(about.starts_with('2') && !about.ends_with(" · "));
    let root = Window::tip_lines(&Row::default());
    assert_eq!((root[0].as_str(), root[1].as_str()), ("/", ""));
}

#[test]
fn renaming_in_the_grid_stays_below_the_thumbnail() {
    let mut stage = grid("nome-grade", 100);
    let row = stage.window.view.row(2).unwrap().clone();
    stage.window.choice.only_at(2);
    stage.window.choice.only = Some((2, row));
    stage.window.focus = Focus::List;
    stage.key(key::F2);
    assert!(stage.window.naming.is_some());
    let (name, body) = (stage.window.places.name, stage.window.item_area(2));
    assert_eq!(name.meet(&body), name);
    assert!(name.y > body.y + stage.window.places.cells.picture);
}

#[test]
fn columns_do_not_change_with_the_grid_on_screen() {
    let mut stage = grid("colunas-grade", 10);
    assert!(!stage.window.state(Command::Show(2)).0);
    stage.window.run(Command::As(Look::Details));
    assert!(stage.window.state(Command::Show(2)).0);
}

/// From the folder all programs share to the pixels on screen.
#[test]
fn ready_thumbnail_appears_in_place_of_the_symbol() {
    let mut stage = Stage::new("miniatura", 0);
    let folder = std::env::temp_dir().join(format!("snout-grade-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    // A thumbnail is the thumbnail of itself, and needs nobody to make it.
    std::fs::write(folder.join("a.png"), plain(300, 300, [1, 200, 3, 255])).unwrap();
    std::fs::write(folder.join("b.png"), "nada").unwrap();
    stage.window.pictures = Some(Arc::new(Pictures::at(folder.clone())));
    let mut view = View::default();
    (view.status, view.serial, view.list) = (Status::Ready, stage.window.serial, 2);
    view.total = 2;
    let row = |name: &str| Row {
        folder: folder.to_str().unwrap().into(),
        name: name.into(),
        ..Row::default()
    };
    view.rows = vec![row("a.png"), row("b.png")];
    stage.window.view = Arc::new(view);
    stage.window.run(Command::As(Look::Medium));
    let has_green = |dots: &[u32]| dots.iter().filter(|dot| **dot == 0xFF01_C803).count();
    assert_eq!(has_green(&stage.draw()), 0);
    stage.window.need();
    let limit = Instant::now() + Duration::from_secs(20);
    while stage.window.thumbs.as_ref().unwrap().known() < 2 && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(5));
        stage.hear(News::Pictured);
    }
    assert_eq!(has_green(&stage.draw()), 96 * 96);
    // Outside the grid nobody uses them, and at another scaling they have another size.
    stage.window.run(Command::As(Look::Details));
    assert!(stage.window.thumbs.is_none());
    std::fs::remove_dir_all(folder).unwrap();
}
