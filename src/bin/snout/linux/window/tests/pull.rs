//! What is dragged in the list: the rectangle and the files.

use super::super::super::canvas::Area;
use super::*;
use crate::cells::Look;

fn flat(stage: &Stage) -> Vec<u32> {
    let ranges = stage.window.choice.now.items.ranges();
    ranges.iter().flat_map(|range| range.clone()).collect()
}

/// A point of the window, in screen pixels.
fn go(stage: &mut Stage, (x, y): (i32, i32)) {
    stage.point(Area::new(x, y, 0, 0));
}

fn press(stage: &mut Stage, place: (i32, i32)) {
    go(stage, place);
    stage.hear(News::Press(Button::Left));
}

fn release(stage: &mut Stage) {
    stage.hear(News::Release(Button::Left));
}

fn hold(stage: &mut Stage, bit: u32) {
    stage.hear(News::Hold([bit, 0, 0, 0]));
}

/// A spot of line `at` that isn't the name: the start of the folder column.
fn aside(stage: &Stage, at: i32) -> (i32, i32) {
    let (_, folder) = stage.window.places.columns[1];
    let row = stage.row(at);
    (folder.x + 40, row.y + row.h / 2)
}

fn on_name(stage: &Stage, at: i32) -> (i32, i32) {
    let row = stage.row(at);
    (row.x + 40, row.y + row.h / 2)
}

#[test]
fn rectangle_selects_the_lines_it_touches() {
    let mut stage = Stage::new("retangulo", 10);
    let (from, to) = (aside(&stage, 6), aside(&stage, 3));
    press(&mut stage, from);
    assert_eq!(flat(&stage), [6]);
    // A shake of the hand is still a click.
    go(&mut stage, (from.0 + 2, from.1 - 2));
    assert!(!stage.window.is_framing());
    go(&mut stage, to);
    assert_eq!(flat(&stage), [3, 4, 5, 6]);
    // The arrows start from the side the mouse is on, and Shift from the other.
    let now = &stage.window.choice.now;
    assert_eq!((now.focus, now.anchor), (Some(3), Some(6)));
    let back = aside(&stage, 5);
    go(&mut stage, back);
    assert_eq!(flat(&stage), [5, 6]);
    release(&mut stage);
    assert!(!stage.window.is_framing());
    assert_eq!(flat(&stage), [5, 6]);
    go(&mut stage, to);
    assert_eq!(flat(&stage), [5, 6], "the button has already come up");
    assert!(stage.wishes().iter().all(|w| !matches!(w, Wish::Drag(..))));
}

#[test]
fn rectangle_starting_on_blank_drops_the_old_selection() {
    let mut stage = Stage::new("retangulo-vazio", 4);
    let name = stage.row(0);
    stage.click(name);
    let (x, y) = aside(&stage, 7);
    press(&mut stage, (x, y));
    assert!(flat(&stage).is_empty());
    let to = aside(&stage, 2);
    go(&mut stage, to);
    assert_eq!(flat(&stage), [2, 3]);
    go(&mut stage, (x, y - 20));
    assert!(flat(&stage).is_empty());
    release(&mut stage);
}

#[test]
fn ctrl_switches_sides_and_shift_adds() {
    let mut stage = Stage::new("retangulo-teclas", 10);
    let (from, to) = (aside(&stage, 1), aside(&stage, 3));
    press(&mut stage, from);
    go(&mut stage, to);
    release(&mut stage);
    assert_eq!(flat(&stage), [1, 2, 3]);
    hold(&mut stage, 4);
    let (from, to) = (aside(&stage, 5), aside(&stage, 3));
    press(&mut stage, from);
    assert_eq!(flat(&stage), [1, 2, 3, 5]);
    go(&mut stage, to);
    assert_eq!(flat(&stage), [1, 2, 4, 5]);
    // Going back returns what was selected.
    let back = aside(&stage, 5);
    go(&mut stage, back);
    assert_eq!(flat(&stage), [1, 2, 3, 5]);
    release(&mut stage);
    // On blank space, with the key held, nothing is lost.
    let (from, to) = (aside(&stage, 12), aside(&stage, 9));
    press(&mut stage, from);
    assert_eq!(flat(&stage), [1, 2, 3, 5]);
    go(&mut stage, to);
    release(&mut stage);
    assert_eq!(flat(&stage), [1, 2, 3, 5, 9]);
    hold(&mut stage, 1);
    press(&mut stage, from);
    let to = aside(&stage, 8);
    go(&mut stage, to);
    release(&mut stage);
    assert_eq!(flat(&stage), [1, 2, 3, 5, 8, 9]);
    hold(&mut stage, 0);
}

#[test]
fn rectangle_in_the_grid_takes_only_its_columns() {
    let mut stage = Stage::new("retangulo-grade", 100);
    stage.with(key::BOTH, key::THREE);
    assert_eq!(stage.window.settings.look, Look::Medium);
    stage.draw();
    let columns = stage.window.places.flow.columns;
    assert!(columns > 3);
    // Between the first and the second item of the top row, down to the middle of the third of the bottom one.
    let (first, second) = (stage.window.item_area(0), stage.window.item_area(1));
    let gap = (first.right() + second.x) / 2;
    let last = stage.window.item_area(columns + 2);
    press(&mut stage, (gap, first.y + 10));
    assert!(flat(&stage).is_empty());
    go(&mut stage, (last.x + last.w / 2, last.y + last.h / 2));
    assert_eq!(flat(&stage), [1, 2, columns + 1, columns + 2]);
    release(&mut stage);
}

#[test]
fn list_scrolls_with_the_mouse_outside_it() {
    let mut stage = Stage::new("retangulo-rola", 200);
    let from = aside(&stage, 2);
    press(&mut stage, from);
    let below = stage.window.places.list.below();
    go(&mut stage, (from.0, below + 40));
    let many = flat(&stage).len();
    assert!(stage.window.rest().unwrap() <= Duration::from_millis(30));
    for _ in 0..500 {
        stage.window.roll_on();
    }
    assert!(stage.window.top > 0.0);
    assert!(flat(&stage).len() > many);
    assert_eq!(flat(&stage).last(), Some(&199));
    assert_eq!(flat(&stage)[0], 2);
    // At the end of the list there is nothing more to scroll, and the window can sleep.
    let due = stage.window.pull.as_ref().and_then(Pull::due);
    assert_eq!(due, None);
    // Back inside it stops.
    let list = stage.window.places.list;
    go(&mut stage, (from.0, list.y - 5));
    assert!(stage.window.pull.as_ref().and_then(Pull::due).is_some());
    go(&mut stage, (from.0, list.y + 50));
    assert_eq!(stage.window.pull.as_ref().and_then(Pull::due), None);
    // The wheel also takes the rectangle along.
    let before = flat(&stage);
    stage.hear(News::Wheel(-6.0));
    assert_ne!(flat(&stage), before);
    release(&mut stage);
}

#[test]
fn rectangle_shows_in_the_selection_color_and_goes_away() {
    let mut stage = Stage::new("retangulo-cor", 3);
    let accent = 0xFF00_0000 | stage.window.palette().accent;
    let (x, y) = aside(&stage, 9);
    press(&mut stage, (x, y));
    go(&mut stage, (x + 60, y - 60));
    let wide = stage.window.dots().0;
    let dot = |dots: &[u32], x: i32, y: i32| dots[(y * wide + x) as usize];
    let dots = stage.draw();
    assert_eq!(dot(&dots, x + 30, y - 60), accent);
    assert_eq!(dot(&dots, x, y - 30), accent);
    let inside = dot(&dots, x + 30, y - 30);
    assert_ne!(inside, accent);
    release(&mut stage);
    let dots = stage.draw();
    assert_ne!(dot(&dots, x + 30, y - 30), inside);
    assert_ne!(dot(&dots, x, y - 30), accent);
}

fn dragged(stage: &mut Stage) -> Vec<Clip> {
    let wishes = stage.wishes().into_iter();
    let all = wishes.filter_map(|wish| match wish {
        Wish::Drag(clip, tag) => {
            assert_eq!(tag.dots.len(), (tag.size.0 * tag.size.1) as usize);
            Some(clip)
        }
        _ => None,
    });
    all.collect()
}

#[test]
fn name_drags_the_file_and_the_rest_of_the_line_does_not() {
    let mut stage = Stage::new("levar", 10);
    let (from, to) = (on_name(&stage, 2), on_name(&stage, 5));
    press(&mut stage, from);
    assert_eq!(flat(&stage), [2]);
    go(&mut stage, (from.0 + 2, from.1));
    assert!(dragged(&mut stage).is_empty());
    go(&mut stage, to);
    let clips = dragged(&mut stage);
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].files, [b"/fotos/praia/foto 2.jpg".to_vec()]);
    assert!(!clips[0].is_cut);
    // The system is the one following the mouse now, and the window doesn't go on thinking the button is down.
    assert_eq!(stage.window.pressed, Spot::Nothing);
    assert_eq!(flat(&stage), [2]);
    go(&mut stage, from);
    assert!(dragged(&mut stage).is_empty());
    // The line is already selected, so anywhere on it counts. The time of a double click has passed.
    stage.window.click = None;
    let from = aside(&stage, 2);
    press(&mut stage, from);
    go(&mut stage, (from.0 + 30, from.1));
    assert_eq!(dragged(&mut stage).len(), 1);
}

#[test]
fn click_on_one_of_several_only_counts_when_released() {
    let mut stage = Stage::new("levar-varios", 10);
    let (from, to) = (aside(&stage, 1), aside(&stage, 3));
    press(&mut stage, from);
    go(&mut stage, to);
    release(&mut stage);
    let name = on_name(&stage, 2);
    press(&mut stage, name);
    assert_eq!(flat(&stage), [1, 2, 3]);
    release(&mut stage);
    assert_eq!(flat(&stage), [2]);
}

/// Changing the search in the middle of the drag can't select items the user never even saw.
#[test]
fn another_search_ends_the_rectangle() {
    let mut stage = Stage::new("retangulo-busca", 10);
    let (from, to) = (aside(&stage, 1), aside(&stage, 3));
    press(&mut stage, from);
    go(&mut stage, to);
    assert!(stage.window.is_framing());
    stage.window.write("outra");
    assert!(!stage.window.is_framing());
    let before = flat(&stage);
    let to = aside(&stage, 5);
    go(&mut stage, to);
    assert_eq!(flat(&stage), before);
}
