//! The rules of the look: spaces, heights, corners, strokes and symbols. The colors are in `theme`, and the reason for each rule in `docs/design.md`.
//!
//! Everything is in pixels of a screen at 100%, and whoever draws multiplies by the monitor scale.

#[cfg(windows)]
pub use crate::fonts::{SYMBOLS, dpi_of, letter, missing, symbols};

/// Between neighbors of the same group.
pub const TIGHT: i32 = 4;
/// Inside a component, and between one component and another.
pub const SMALL: i32 = 8;
/// From the edge of the window to the content.
pub const MARGIN: i32 = 12;
/// Between blocks.
pub const LARGE: i32 = 16;
/// From the edge of a screen that opens over the window, or of the installer, to the content.
pub const EDGE: i32 = 24;

/// The height of a list row, of a filter and of the status bar.
pub const ROW: i32 = 28;
/// The height of the search field, and the side of a button inside it.
pub const FIELD: i32 = 38;
pub const FIELD_BUTTON: i32 = FIELD - TIGHT * 2;
/// A button with text. The field of a screen has the same height, because it usually sits next to one.
pub const BUTTON: i32 = 34;
pub const BUTTON_WIDTH: i32 = 112;
/// The side of a checkbox.
pub const BOX: i32 = 20;

/// What each line of text of a screen takes: the title of a message, that of a part of the screen and an ordinary line.
pub const HEAD: i32 = 36;
pub const TITLE: i32 = 28;
pub const LINE: i32 = 24;

/// The corner of what is clicked or selected, and that of what is too small for it.
pub const ROUND: i32 = 6;
pub const ROUND_SMALL: i32 = 4;

/// The ordinary outline, the stroke of the field being typed in and the mark of what is selected.
pub const HAIR: i32 = 1;
pub const THICK: i32 = 2;
pub const BAR: i32 = 3;

/// The side of a symbol, and that of an arrow.
pub const SYMBOL: i32 = 16;
pub const SYMBOL_SMALL: i32 = 10;
/// The muzzle of an empty list, and the icon of a message.
pub const EMPTY: i32 = 64;
pub const BADGE: i32 = 80;
/// What covers the window behind a message drawn on it, from 0 to 255.
pub const VEIL: u32 = 150;
/// The fill of the rectangle dragged over the list, from 0 to 255, and how far the mouse moves before a click becomes a drag.
pub const GLASS: u32 = 48;
pub const SLACK: i32 = 5;
/// When the window frame is ours: its height, the width of each button and the edge that is dragged.
pub const TITLE_BAR: i32 = 36;
pub const TITLE_BUTTON: i32 = 46;
pub const GRIP: i32 = 5;
/// The scroll bar we draw, and how far off one can be when grabbing the divider between two columns.
pub const SCROLL: i32 = 6;
pub const SPLIT: i32 = 4;

/// The window the first time, and the smallest size at which it is still usable.
pub const FIRST_SIZE: (i32, i32) = (1100, 660);
pub const LEAST_SIZE: (i32, i32) = (560, 380);
/// The pane next to the list the first time, the narrowest it and the list can get, and the icon of whatever cannot be shown inside.
pub const PANE: i32 = 320;
pub const PANE_LEAST: i32 = 200;
pub const LIST_LEAST: i32 = 320;
pub const PANE_ICON: i32 = 96;
/// The folder tree on the other side of the list: the width the first time, the smallest, the largest that is saved and the step from one level to the next.
pub const TREE_WIDE: i32 = 240;
pub const TREE_LEAST: i32 = 160;
pub const MOST_WIDE: u32 = 4000;
pub const INDENT: i32 = 18;
/// A message, which only grows if the text needs it, and the width of the other screens, which are as tall as what is in them.
pub const PANEL_SIZE: (i32, i32) = (500, 264);
pub const OPTIONS_WIDE: i32 = 560;
/// The list of parts, to the left of what there is in each one.
pub const PARTS_WIDE: i32 = 168;
pub const ORGANIZE_WIDE: i32 = 620;
pub const MORE_WIDE: i32 = 620;
pub const RENAME_WIDE: i32 = 720;
pub const DATES_WIDE: i32 = 460;
/// On Linux the two dates sit side by side, and the name of the second needs more room.
pub const DATES_PAIR: i32 = 560;
pub const WEB_WIDE: i32 = 560;
pub const HELP_WIDE: i32 = 880;
pub const LATEST_WIDE: i32 = 880;
/// The room of an example in the help, with its outline. What it finds comes after.
pub const EXAMPLE_WIDE: i32 = 148;
/// The room of what happened and that of when it was, in the list of what changed last.
pub const EVENT_WIDE: i32 = 108;
pub const WHEN_WIDE: i32 = 132;
/// The file system of a disk and how it is doing, in the list of disks.
pub const SYSTEM_WIDE: i32 = 72;
pub const STANDING_WIDE: i32 = 128;

/// A tab, while there is room for all of them.
pub const TAB_WIDE: i32 = 200;
/// The list of suggested searches. Narrower than the field, so as not to cover the whole list.
pub const HINTS_WIDE: i32 = 440;
/// The shortcuts screen, and in it the column of the name of each command. The path through the menus comes after.
pub const SHORTCUTS_WIDE: i32 = 720;
pub const COMMAND_WIDE: i32 = 260;

/// The narrowest column that can still be read, the widest tooltip that can still be read without losing the line, and the smallest field for renaming.
pub const COLUMN_LEAST: i32 = 160;
pub const TIP: i32 = 420;
pub const NAME_LEAST: i32 = 60;

/// The symbols we use, with the same number in both Windows fonts that have them.
pub const SEARCH: u16 = 0xE721;
pub const STAR: u16 = 0xE734;
pub const STAR_FULL: u16 = 0xE735;
pub const DOWN: u16 = 0xE70D;
pub const UP: u16 = 0xE70E;
pub const CHECK: u16 = 0xE73E;
pub const DOT: u16 = 0xE915;
/// The arrow of a line that opens another menu.
pub const NEXT: u16 = 0xE76C;

/// The symbols of the commands. In a menu, either every line has one or none does.
pub mod sign {
    pub const OPEN: u16 = 0xE8E5;
    pub const OPEN_WITH: u16 = 0xE7AC;
    pub const REVEAL: u16 = 0xE838;
    pub const LINK: u16 = 0xE71B;
    pub const RENAME: u16 = 0xE8AC;
    /// A calendar with a clock.
    pub const DATES: u16 = 0xEC92;
    pub const DELETE: u16 = 0xE74D;
    /// From what deletes for good.
    pub const ERASE: u16 = 0xE75C;
    pub const PROPERTIES: u16 = 0xE90F;
    pub const CUT: u16 = 0xE8C6;
    pub const COPY: u16 = 0xE8C8;
    pub const PASTE: u16 = 0xE77F;
    pub const UNDO: u16 = 0xE7A7;
    pub const COPY_TO: u16 = 0xF413;
    pub const MOVE_TO: u16 = 0xE8DE;
    /// A tag for the name, and a `C:\` for the path.
    pub const COPY_NAME: u16 = 0xE8EC;
    pub const COPY_PATH: u16 = 0xE756;
    /// A clipboard with lines.
    pub const COPY_MORE: u16 = 0xF0E3;
    /// A window with tools.
    pub const TERMINAL: u16 = 0xEC7A;
    pub const EXPORT: u16 = 0xEDE1;
    pub const STOP: u16 = 0xE71A;
    /// Books on a shelf, for a saved list.
    pub const SAVED: u16 = 0xE8F1;
    pub const SELECT_ALL: u16 = 0xE8B3;
    pub const INVERT: u16 = 0xE746;
    pub const OPTIONS: u16 = 0xE713;
    pub const EXIT: u16 = 0xF3B1;
    pub const HELP: u16 = 0xE897;
    pub const ABOUT: u16 = 0xE946;
    pub const UPDATE: u16 = 0xE896;
    pub const MORE: u16 = 0xE712;

    pub const VIEW: u16 = 0xE890;
    pub const DETAILS: u16 = 0xE8FD;
    pub const MEDIUM: u16 = 0xE80A;
    pub const LARGE: u16 = 0xF0E2;
    pub const HUGE: u16 = 0xE91B;
    pub const FILTER: u16 = 0xE71C;
    pub const SORT: u16 = 0xE8CB;
    pub const COLUMNS: u16 = 0xE8C0;
    pub const PANE: u16 = 0xE90D;
    pub const PIN: u16 = 0xE718;
    pub const THEME: u16 = 0xE790;
    pub const TEXT_SIZE: u16 = 0xE8E9;
    pub const TEXT_UP: u16 = 0xE8E8;
    pub const TEXT_DOWN: u16 = 0xE8E7;
    pub const TEXT_BACK: u16 = 0xE8D2;
    pub const NEW_WINDOW: u16 = 0xE78B;
    pub const TABS: u16 = 0xE7C4;
    pub const NEW_TAB: u16 = 0xE710;
    pub const CLOSE: u16 = 0xE711;
    pub const REOPEN: u16 = 0xE7A7;
    pub const FORTH: u16 = 0xE72A;
    pub const BACK: u16 = 0xE72B;
    pub const FRAME: u16 = 0xE737;
    pub const LIST: u16 = 0xEA37;
    pub const FULL_SCREEN: u16 = 0xE740;
    pub const KEYBOARD: u16 = 0xE765;
    pub const TREE: u16 = 0xE90C;
    pub const DISK: u16 = 0xEDA2;
    pub const SERVER: u16 = 0xE968;

    pub const EVERYTHING: u16 = 0xE71D;
    pub const FOLDER: u16 = 0xE8B7;
    pub const DOCUMENT: u16 = 0xE8A5;
    pub const PICTURE: u16 = 0xE8B9;
    pub const VIDEO: u16 = 0xE714;
    pub const AUDIO: u16 = 0xE8D6;
    pub const ARCHIVE: u16 = 0xF012;
    pub const PROGRAM: u16 = 0xECAA;
    pub const CODE: u16 = 0xE943;

    pub const SIZE: u16 = 0xED5E;
    pub const DATE: u16 = 0xE787;
    pub const REPEATED: u16 = 0xE81E;
    /// A sheet with a magnifying glass.
    pub const INSIDE: u16 = 0xE8BC;
    pub const WARNING: u16 = 0xE7BA;
    /// A window going outward.
    pub const OUTSIDE: u16 = 0xE8A7;
    pub const HISTORY: u16 = 0xE81C;
    pub const COMPARING: u16 = 0xE8D2;
    pub const STAR_OFF: u16 = 0xE8D9;
    pub const ORGANIZE: u16 = 0xE70F;
    pub const LATEST: u16 = 0xE823;
    pub const DRIVES: u16 = 0xEDA2;
}

/// How much larger each text is than the Windows font, as a fraction: that of the list, that of the screens, that of the search field and the title of a message.
pub const LIST_TEXT: (i32, i32) = (1, 1);
pub const SCREEN_TEXT: (i32, i32) = (7, 6);
pub const FIELD_TEXT: (i32, i32) = (5, 4);
pub const HEAD_TEXT: (i32, i32) = (7, 4);
#[cfg(test)]
mod tests {
    use super::*;

    /// Everything that draws something. A new file that draws goes in here.
    const FOLLOWERS: [&str; 37] = [
        "paint.rs",
        "panel.rs",
        "bin/snout-setup.rs",
        "bin/snout/window.rs",
        "bin/snout/window/bar.rs",
        "bin/snout/window/choice.rs",
        "bin/snout/window/columns.rs",
        "bin/snout/window/dates.rs",
        "bin/snout/window/extras.rs",
        "bin/snout/window/field.rs",
        "bin/snout/window/filters.rs",
        "bin/snout/window/drives.rs",
        "bin/snout/window/form.rs",
        "bin/snout/window/grid.rs",
        "bin/snout/tray.rs",
        "bin/snout/window/help.rs",
        "bin/snout/window/latest.rs",
        "bin/snout/window/hints.rs",
        "bin/snout/window/more.rs",
        "bin/snout/window/options.rs",
        "bin/snout/window/organize.rs",
        "bin/snout/window/popup.rs",
        "bin/snout/window/press.rs",
        "bin/snout/window/preview.rs",
        "bin/snout/window/rename.rs",
        "bin/snout/window/rename_many.rs",
        "bin/snout/window/shortcuts.rs",
        "bin/snout/window/strip.rs",
        "bin/snout/window/tree.rs",
        "bin/snout/window/web.rs",
        "bin/snout/window/zoom.rs",
        "bin/snout/linux/brush.rs",
        "bin/snout/linux/panel.rs",
        "bin/snout/linux/popup.rs",
        "bin/snout/linux/view.rs",
        "bin/snout/linux/window/grid.rs",
        "bin/snout/linux/window/pane.rs",
    ];
    /// The lines of code with a size or a color written right there, instead of coming from here or from the theme.
    fn loose(code: &str) -> Vec<&str> {
        let has_number = |line: &str| {
            ["scale(", " s(", ".px("].iter().any(|call| {
                line.match_indices(call).any(|(at, _)| {
                    let inside = line[at + call.len()..].split(')').next().unwrap_or("");
                    let mut words =
                        inside.split(|c: char| !c.is_ascii_alphanumeric() && !"_.".contains(c));
                    words.any(|word| word.starts_with(|c: char| c.is_ascii_digit()))
                })
            })
        };
        // A gap added when setting the place of something, as in `TOP + 6`.
        let has_extra = |line: &str| {
            line.contains("const ")
                && line.contains(": i32 =")
                && ["+ ", "- "].iter().any(|sign| {
                    line.match_indices(sign)
                        .any(|(at, _)| line[at + 2..].starts_with(|c: char| c.is_ascii_digit()))
                })
        };
        let code = code.split("#[cfg(test)]").next().unwrap();
        code.lines()
            .map(str::trim)
            .filter(|line| !line.starts_with("//"))
            .filter(|line| {
                has_number(line)
                    || has_extra(line)
                    || line.contains("rgb(")
                    || line.contains("0x00")
            })
            .collect()
    }

    #[test]
    fn no_screen_invents_sizes_or_colors() {
        let mut wrong = Vec::new();
        for name in FOLLOWERS {
            let path = format!("{}/src/{name}", env!("CARGO_MANIFEST_DIR"));
            let code = std::fs::read_to_string(&path).expect(&path);
            wrong.extend(loose(&code).iter().map(|line| format!("{name}: {line}")));
        }
        assert!(
            wrong.is_empty(),
            "use design or theme:\n{}",
            wrong.join("\n")
        );
    }

    #[test]
    fn each_screen_has_one_primary_button() {
        for name in ["help", "options", "organize", "shortcuts"] {
            let path = format!(
                "{}/src/bin/snout/window/{name}.rs",
                env!("CARGO_MANIFEST_DIR")
            );
            let code = std::fs::read_to_string(&path).expect(&path);
            assert_eq!(code.matches(".main_button(").count(), 1, "{name}");
        }
    }

    #[test]
    fn loose_size_is_recognized() {
        let bad = [
            "let side = self.scale(64);",
            "let top = s(FIELD + 8);",
            "let back = rgb(0x1B1A18);",
            "const TOP: i32 = EDGE + LINE + 6;",
        ];
        for line in bad {
            assert_eq!(loose(line), [line]);
        }
        for line in [
            "let side = self.scale(EMPTY);",
            "x: self.scale(FIRST_SIZE.0),",
            "// scale(8)",
            "let s = |n| self.scale(n);",
            "const TALL: i32 = ROW * 8 + TIGHT * 2;",
        ] {
            assert!(loose(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn spaces_go_in_steps_of_four() {
        for space in [TIGHT, SMALL, MARGIN, LARGE, EDGE, ROW, HEAD, TITLE, LINE] {
            assert_eq!(space % 4, 0);
        }
        const { assert!(ROUND_SMALL < ROUND && ROUND * 2 < ROW) };
    }
}
