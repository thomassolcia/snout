//! The keys of each command, in a single table. Both what a key does and what the menus show next to the line come from it.
//!
//! What isn't a menu command stays in `window/typing.rs`: the arrows, Tab, Esc and the letters, which depend on where the keyboard is.

use super::field::Typing;
use super::keys::{Pressed, letter};
use super::menu::{
    self, Action,
    Command::{self, *},
    Zoom,
};
use crate::cells::Look;
use crate::keymap::{Keyed, Keymap, Refusal};
use crate::shelf::Tabbing;
use crate::tastes;
use snout::how::Manner;
use snout::kind::Kind;
use snout::text::{Text, text};

/// The numbers of the keys that aren't letters, the same on every keyboard.
pub mod sym {
    pub const BACK: u32 = 0xFF08;
    pub const TAB: u32 = 0xFF09;
    pub const ENTER: u32 = 0xFF0D;
    pub const ESC: u32 = 0xFF1B;
    pub const HOME: u32 = 0xFF50;
    pub const LEFT: u32 = 0xFF51;
    pub const UP: u32 = 0xFF52;
    pub const RIGHT: u32 = 0xFF53;
    pub const DOWN: u32 = 0xFF54;
    pub const PAGE_UP: u32 = 0xFF55;
    pub const PAGE_DOWN: u32 = 0xFF56;
    pub const END: u32 = 0xFF57;
    pub const INSERT: u32 = 0xFF63;
    pub const MENU: u32 = 0xFF67;
    pub const F1: u32 = 0xFFBE;
    pub const F2: u32 = 0xFFBF;
    pub const F4: u32 = 0xFFC1;
    pub const F5: u32 = 0xFFC2;
    pub const F9: u32 = 0xFFC6;
    pub const F10: u32 = 0xFFC7;
    pub const F11: u32 = 0xFFC8;
    pub const F24: u32 = 0xFFD5;
    pub const ALT: [u32; 2] = [0xFFE9, 0xFFEA];
    pub const DEL: u32 = 0xFFFF;
    pub const BACK_TAB: u32 = 0xFE20;
    pub const SPACE: u32 = 0x20;
}

/// The numeric keypad sends numbers of its own, which here count the same as the others.
pub fn common(sym: u32) -> u32 {
    match sym {
        0xFF8D => sym::ENTER,
        0xFF95..=0xFF98 => sym - 0xFF95 + sym::HOME,
        0xFF99 => sym::DOWN,
        0xFF9A => sym::PAGE_UP,
        0xFF9B => sym::PAGE_DOWN,
        0xFF9C => sym::END,
        0xFF9E => sym::INSERT,
        0xFF9F => sym::DEL,
        0xFFAB => u32::from('+'),
        0xFFAD => u32::from('-'),
        0xFFB0..=0xFFB9 => sym - 0xFFB0 + u32::from('0'),
        _ => sym,
    }
}

/// A key with the modifiers that were held down with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The number of what is written on it, as X and Wayland count it. Letters are the uppercase ones.
    pub key: u32,
}

/// Where the signs that aren't in X's first two tables start, as X counts them.
const UNICODE: u32 = 0x0100_0000;

fn number(letter: char) -> u32 {
    match u32::from(letter) {
        code @ 0..=0xFF => code,
        code => UNICODE + code,
    }
}

/// The sign written on the key, if it writes any.
fn sign(key: u32) -> Option<char> {
    match key {
        0x20..=0x7E | 0xA0..=0xFF => char::from_u32(key),
        _ => key.checked_sub(UNICODE).and_then(char::from_u32),
    }
}

impl Stroke {
    /// `None` if there is no way to say which key it is.
    pub fn of(pressed: &Pressed) -> Option<Self> {
        let sym = common(pressed.sym);
        let (key, has_shift) = match sym {
            // Shift with Tab arrives as a separate key.
            sym::BACK_TAB => (sym::TAB, true),
            sym::TAB | sym::ENTER | sym::DEL | sym::BACK | sym::ESC | sym::INSERT => {
                (sym, pressed.shift)
            }
            sym::HOME..=sym::END | sym::F1..=sym::F24 => (sym, pressed.shift),
            _ => {
                let c = letter(sym)?;
                let mut upper = c.to_uppercase();
                let c = upper.next().filter(|_| upper.next().is_none()).unwrap_or(c);
                // In a sign, Shift is already part of it, as in the + that sits above the =.
                (number(c), pressed.shift && c.is_alphanumeric())
            }
        };
        Some(Self {
            ctrl: pressed.ctrl,
            alt: pressed.alt,
            shift: has_shift,
            key,
        })
    }

    fn key_name(self) -> String {
        let name = match self.key {
            sym::SPACE => text().space_bar,
            sym::ENTER => "Enter",
            sym::DEL => "Del",
            sym::INSERT => "Ins",
            sym::BACK => "Backspace",
            sym::TAB => "Tab",
            sym::ESC => "Esc",
            sym::HOME => "Home",
            sym::END => "End",
            sym::PAGE_UP => "Page Up",
            sym::PAGE_DOWN => "Page Down",
            sym::UP => "↑",
            sym::DOWN => "↓",
            sym::LEFT => "←",
            sym::RIGHT => "→",
            sym::F1..=sym::F24 => return format!("F{}", self.key - sym::F1 + 1),
            key => return sign(key).map_or_else(String::new, String::from),
        };
        name.to_owned()
    }

    fn joined(self, between: &str) -> String {
        let marks = [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
        ];
        let marks = marks.iter().filter(|m| m.0).map(|m| m.1.to_owned());
        let all: Vec<_> = marks.chain([self.key_name()]).collect();
        all.join(between)
    }

    /// How it appears in a sentence.
    pub fn name(self) -> String {
        self.joined(" + ")
    }

    /// How it appears in a menu, where space is short.
    pub fn short(self) -> String {
        self.joined("+")
    }

    fn code(self) -> u64 {
        let marks = [self.alt, self.ctrl, self.shift];
        let marks = (0..).zip(marks).map(|(i, is_on)| u64::from(is_on) << i);
        marks.sum::<u64>() << 32 | u64::from(self.key)
    }

    fn unpack(code: u64) -> Option<Self> {
        let has = |bit: u32| code >> (32 + bit) & 1 == 1;
        let this = Self {
            alt: has(0),
            ctrl: has(1),
            shift: has(2),
            key: code as u32,
        };
        (this.code() == code).then_some(this)
    }

    /// Whether the window doesn't use it for something else. It is also what decides whether a saved one still works.
    fn is_free(self) -> bool {
        let has_main = self.ctrl || self.alt;
        match self.key {
            sym::ENTER | sym::DEL | sym::F1..=sym::F9 | sym::F11..=sym::F24 => true,
            // On its own it goes to the menu bar, and with Shift it opens the item's menu.
            sym::F10 => has_main,
            sym::TAB => self.ctrl && !self.alt,
            // Alt with the down arrow shows the latest searches. Without Alt, they all move through the list or the text.
            sym::DOWN => self.alt && self.ctrl,
            sym::HOME..=sym::END => self.alt,
            // In the list, space marks the item.
            sym::SPACE => false,
            key => sign(key).is_some() && has_main && !self.is_text(false, true),
        }
    }

    /// Whether in a text field it belongs to the text itself: there Del erases letters, never files, and Ctrl+C copies whatever is selected.
    pub fn is_text(self, has_marked: bool, is_empty: bool) -> bool {
        if self.alt {
            return false;
        }
        let is_ctrl = self.ctrl && !self.shift;
        match (self.key, sign(self.key)) {
            (sym::DEL | sym::BACK | sym::INSERT, _) => true,
            (sym::HOME | sym::END | sym::LEFT | sym::RIGHT, _) => true,
            (_, Some('X' | 'C')) if is_ctrl => has_marked,
            // With the field empty there is no letter to select.
            (_, Some('A')) if is_ctrl => !is_empty,
            (_, Some('V' | 'Z')) => is_ctrl,
            _ => false,
        }
    }

    /// Whether it can belong to a command, with these menus.
    pub fn check(self, t: &Text) -> Result<(), Refusal> {
        let is_alt = self.alt && !self.ctrl && !self.shift;
        // Alt with a letter of the bar opens that menu.
        let mut bar = t.bar.iter().filter_map(|title| {
            let (_, rest) = title.split_once('&')?;
            rest.chars().next().map(|c| c.to_ascii_uppercase())
        });
        let own = sign(self.key);
        if !self.ctrl && !self.alt && own.is_some() {
            return Err(Refusal::Plain);
        }
        if !self.is_free() || is_alt && bar.any(|letter| Some(letter) == own) {
            return Err(Refusal::Fixed);
        }
        Ok(())
    }
}

const NONE: u8 = 0;
const CTRL: u8 = 1;
const SHIFT: u8 = 2;
const ALT: u8 = 4;

const fn on(marks: u8, key: u32) -> Stroke {
    Stroke {
        ctrl: marks & CTRL != 0,
        alt: marks & ALT != 0,
        shift: marks & SHIFT != 0,
        key,
    }
}

const fn at(marks: u8, letter: char) -> Stroke {
    on(marks, letter as u32)
}

/// The keys that are in effect now in the Linux window.
pub type Strokes = Keymap<Command>;

impl Keyed for Command {
    type Key = Stroke;

    /// The same as on Windows.
    const FACTORY: &'static [(Command, Stroke)] = &[
        (Act(Action::Open), on(NONE, sym::ENTER)),
        (Act(Action::Reveal), on(CTRL, sym::ENTER)),
        (Act(Action::Cut), at(CTRL, 'X')),
        (Act(Action::Copy), at(CTRL, 'C')),
        (Act(Action::CopyPath), at(CTRL | SHIFT, 'C')),
        (Act(Action::Rename), on(NONE, sym::F2)),
        (Act(Action::Delete), on(NONE, sym::DEL)),
        (Act(Action::Erase), on(SHIFT, sym::DEL)),
        (Act(Action::Properties), on(ALT, sym::ENTER)),
        (SelectAll, at(CTRL, 'A')),
        (Only(None), at(CTRL, '1')),
        (Only(Some(Kind::Folder)), at(CTRL, '2')),
        (Only(Some(Kind::Document)), at(CTRL, '3')),
        (Only(Some(Kind::Picture)), at(CTRL, '4')),
        (Only(Some(Kind::Video)), at(CTRL, '5')),
        (Only(Some(Kind::Audio)), at(CTRL, '6')),
        (Only(Some(Kind::Archive)), at(CTRL, '7')),
        (Only(Some(Kind::Program)), at(CTRL, '8')),
        (Only(Some(Kind::Code)), at(CTRL, '9')),
        (As(Look::Details), at(CTRL | SHIFT, '6')),
        (As(Look::Medium), at(CTRL | SHIFT, '3')),
        (As(Look::Large), at(CTRL | SHIFT, '2')),
        (As(Look::Huge), at(CTRL | SHIFT, '1')),
        (Preview, at(CTRL | SHIFT, 'P')),
        (Taste(tastes::Taste::Folders), at(CTRL, 'B')),
        (FullScreen, on(NONE, sym::F11)),
        // The second one is for those who have the + above the =.
        (Text(Zoom::Larger), at(CTRL, '+')),
        (Text(Zoom::Larger), at(CTRL, '=')),
        (Text(Zoom::Smaller), at(CTRL, '-')),
        (Text(Zoom::Normal), at(CTRL, '0')),
        (Compare(Manner::Case), at(CTRL, 'I')),
        (Compare(Manner::Accents), at(CTRL, 'M')),
        (Compare(Manner::Words), at(CTRL | SHIFT, 'B')),
        (Compare(Manner::Path), at(CTRL, 'U')),
        (Compare(Manner::Regex), at(CTRL, 'R')),
        (Search, at(CTRL, 'F')),
        (Latest, at(CTRL, 'J')),
        (AddFavorite, at(CTRL, 'D')),
        (Organize, at(CTRL | SHIFT, 'D')),
        (Options, at(CTRL, 'P')),
        (Help, on(NONE, sym::F1)),
        (Exit, on(ALT, sym::F4)),
        (NewWindow, at(CTRL, 'N')),
        (Tab(Tabbing::New), at(CTRL, 'T')),
        (Tab(Tabbing::Close), at(CTRL, 'W')),
        (Tab(Tabbing::Close), on(CTRL, sym::F4)),
        (Tab(Tabbing::Reopen), at(CTRL | SHIFT, 'T')),
        (Tab(Tabbing::Next), on(CTRL, sym::TAB)),
        (Tab(Tabbing::Previous), on(CTRL | SHIFT, sym::TAB)),
        (Export, at(CTRL, 'S')),
        (OpenList, at(CTRL, 'O')),
    ];

    /// Adding to and removing from favorites is the same gesture, and so the same key.
    fn main(self) -> Self {
        match self {
            RemoveFavorite => AddFavorite,
            other => other,
        }
    }

    fn named(name: &str) -> Option<Self> {
        let mut all = menu::places(text()).into_iter();
        let place = all.find(|place| format!("{:?}", place.command) == name);
        place.map(|place| place.command)
    }

    fn write(key: Stroke) -> String {
        key.code().to_string()
    }

    /// The file belongs to the user, and may have anything in it.
    fn read(text: &str) -> Option<Stroke> {
        let key = text.parse().ok().and_then(Stroke::unpack);
        key.filter(|key| key.is_free())
    }
}

/// What is done with the text of a field always has the same keys.
pub fn typing(typing: Typing) -> &'static str {
    match typing {
        Typing::Undo => "Ctrl+Z",
        Typing::Cut => "Ctrl+X",
        Typing::Copy => "Ctrl+C",
        Typing::Paste => "Ctrl+V",
        Typing::Clear => "Del",
        Typing::All => "Ctrl+A",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::read;
    use crate::lists::{self, TestKey};
    use snout::text::BOTH;

    /// The names are saved in the file of whoever changed a shortcut. Changing one of them in the code would make the user lose what they chose, so one that is here is never removed or changed.
    const SAVED: &str = "Act(Open); Act(OpenWith); Act(Reveal); Act(Terminal); Act(Link); Act(Rename); \
        Act(Dates); Act(Delete); Act(Erase); Act(Properties); Halt; NewWindow; Tab(New); Tab(Close); Tab(Reopen); Tab(Next); Tab(Previous); Export; StopExport; OpenList; Exit; Act(Cut); Act(Copy); \
        Act(CopyTo); Act(MoveTo); Act(CopyName); Act(CopyPath); Act(CopyFolder); Act(CopyStem); \
        Act(CopyTable); SelectAll; Invert; As(Details); As(Medium); As(Large); As(Huge); Preview; FilterBar; \
        Show(1); Show(2); Show(3); Show(4); Show(5); Show(6); Show(7); Show(8); Units(Automatic); \
        Units(Bytes); Units(Kilo); Units(Mega); MoreColumns; Sort(Name); Sort(Path); Sort(Kind); Sort(Extension); \
        Sort(Size); Sort(Modified); Sort(Created); Sort(Accessed); Sort(Seen); Sort(Attributes); \
        Descending(false); Descending(true); OnTop; FullScreen; Colors(Windows); Colors(Light); Colors(Dark); \
        Text(Larger); Text(Smaller); Text(Normal); Taste(Folders); Taste(Stripes); Taste(HideAll); Taste(OneClick); \
        Taste(OpenFolder); Taste(MenuBar); Taste(Foot); Taste(Icon); Taste(CloseToIcon); Taste(Clear); HotKey; Search; Only(None); \
        Only(Some(Folder)); Only(Some(Document)); Only(Some(Picture)); Only(Some(Video)); Only(Some(Audio)); \
        Only(Some(Archive)); Only(Some(Program)); Only(Some(Code)); Limit(Size, 0); Limit(Size, 6); \
        Limit(Modified, 0); Limit(Modified, 6); Limit(Created, 0); Limit(Created, 6); Limit(Accessed, 0); \
        Limit(Accessed, 6); Limit(Seen, 0); Limit(Seen, 6); Limit(Attributes, 0); Limit(Attributes, 6); \
        Repeated; Inside; Compare(Case); Compare(Accents); Compare(Words); Compare(Path); Compare(Regex); \
        KeepHistory; Taste(Suggest); ClearHistory; KeepRuns; ClearRuns; Latest; Drives; Web; Without; AddFavorite; Organize; Options; Help; Shortcuts; About; \
        Update; Taste(Updates)";

    #[test]
    fn names_already_saved_still_work() {
        for name in SAVED.split("; ") {
            assert!(read::<Command>(&format!("{name}\t")).is_some(), "{name}");
        }
    }

    #[test]
    fn each_key_has_one_command_and_all_are_in_the_menus() {
        let (keys, all) = (Strokes::default(), menu::places(text()));
        for (at, (command, key)) in Command::FACTORY.iter().enumerate() {
            assert!(all.iter().any(|p| p.command == *command), "{command:?}");
            let same = Command::FACTORY.iter().position(|row| row.1 == *key);
            assert_eq!(same, Some(at), "{command:?}");
            assert_eq!(keys.command_of(*key), Some(*command));
            assert_eq!(Stroke::unpack(key.code()), Some(*key));
            // Otherwise there would be no way to put them back by hand.
            for t in BOTH {
                assert_eq!(key.check(t), Ok(()), "{command:?}");
            }
        }
        assert_eq!(keys.first(RemoveFavorite), keys.first(AddFavorite));
        assert_eq!(keys.first(Invert), None);
    }

    #[test]
    fn keys_are_written_as_in_the_menus() {
        for (key, short) in [
            (at(CTRL | SHIFT, 'B'), "Ctrl+Shift+B"),
            (at(CTRL, '+'), "Ctrl++"),
            (on(ALT, sym::ENTER), "Alt+Enter"),
            (on(SHIFT, sym::DEL), "Shift+Del"),
            (on(CTRL | ALT, sym::DOWN), "Ctrl+Alt+↓"),
            (on(NONE, sym::F24), "F24"),
            (on(CTRL, UNICODE + 0x416), "Ctrl+Ж"),
        ] {
            assert_eq!(key.short(), short);
            assert_eq!(
                key.name(),
                short.replace('+', " + ").replace(" +  + ", " + +")
            );
        }
    }

    #[test]
    fn only_keys_that_do_not_type_and_are_unused_can_be_chosen() {
        let t = BOTH[0];
        for key in [
            on(NONE, sym::F5),
            on(SHIFT, sym::F2),
            at(CTRL, 'Q'),
            at(CTRL, '.'),
            at(CTRL, 'Ç'),
            on(ALT, sym::LEFT),
            on(CTRL | ALT, sym::DOWN),
            on(CTRL, sym::F10),
            on(CTRL, sym::TAB),
            at(ALT, '1'),
        ] {
            assert_eq!(key.check(t), Ok(()), "{key:?}");
        }
        for key in [at(NONE, 'A'), at(SHIFT, '7'), at(NONE, ',')] {
            assert_eq!(key.check(t), Err(Refusal::Plain), "{key:?}");
        }
        for key in [
            at(CTRL, 'V'),
            at(CTRL, 'Z'),
            at(CTRL, ' '),
            on(NONE, sym::LEFT),
            on(CTRL, sym::LEFT),
            on(SHIFT, sym::DOWN),
            on(ALT, sym::DOWN),
            on(NONE, sym::TAB),
            on(NONE, sym::ESC),
            on(SHIFT, sym::F10),
            // Alt+A opens the File menu, called Arquivo in Portuguese.
            at(ALT, 'A'),
        ] {
            assert_eq!(key.check(t), Err(Refusal::Fixed), "{key:?}");
        }
    }

    #[test]
    fn file_with_a_typing_key_does_not_take_over_the_field() {
        let key = &TestKey::new("atalhos-escrever").0;
        let lines = [
            format!("Exit\t{}", at(NONE, 'A').code()),
            format!("Invert\t{}", at(CTRL, 'W').code()),
            "DoFuturo\t5".to_owned(),
        ];
        lists::save(key, "Shortcuts", &lines).unwrap();
        let keys = Strokes::load(key).unwrap();
        assert_eq!(keys.command_of(at(NONE, 'A')), None);
        assert_eq!(keys.first(Exit), Some(on(ALT, sym::F4)));
        assert_eq!(keys.command_of(at(CTRL, 'W')), Some(Invert));
        // What this version doesn't understand stays in the file.
        keys.save(key).unwrap();
        let left = lists::load(key, "Shortcuts").unwrap();
        assert!(lines.iter().all(|line| left.contains(line)));
    }

    #[test]
    fn text_field_keeps_its_own_keys() {
        for (key, has_marked, is_empty, expected) in [
            (on(NONE, sym::DEL), false, false, true),
            (on(SHIFT, sym::DEL), false, true, true),
            (at(CTRL, 'C'), true, false, true),
            (at(CTRL, 'C'), false, false, false),
            (at(CTRL | SHIFT, 'C'), true, false, false),
            (at(CTRL, 'A'), false, false, true),
            (at(CTRL, 'A'), false, true, false),
            (at(CTRL, 'V'), false, true, true),
            (on(NONE, sym::ENTER), true, false, false),
            (at(CTRL, 'D'), true, false, false),
            (on(ALT, sym::LEFT), false, false, false),
        ] {
            assert_eq!(key.is_text(has_marked, is_empty), expected, "{key:?}");
        }
    }
}
