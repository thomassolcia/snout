//! The keys of each command, in a single table. From it come what the key does and what the menus show beside the line.
//!
//! What is not a menu command is in `App::key`: the arrows, Tab, Esc and the letters, which depend on where the keyboard is.
//!
//! The user can change the key of any command on the `shortcuts` screen. `keymap` is what combines what they changed with what is here.

use super::menu::{
    self,
    Command::{self, *},
};
use super::zoom::Zoom;
use crate::actions::Action;
use crate::cells::Look;
use crate::keymap::{Keyed, Keymap, Refusal};
use crate::shelf::Tabbing;
use crate::tastes::Taste;
use snout::hotkey::HotKey;
use snout::how::Manner;
use snout::kind::Kind;
use snout::text::Text;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

const NONE: u8 = 0;
const CTRL: u8 = 1;
const SHIFT: u8 = 2;
const ALT: u8 = 4;

const fn on(marks: u8, key: VIRTUAL_KEY) -> HotKey {
    HotKey {
        ctrl: marks & CTRL != 0,
        alt: marks & ALT != 0,
        shift: marks & SHIFT != 0,
        key,
    }
}

/// A command can have more than one, and the first is the one the menus show.
const FACTORY: &[(Command, HotKey)] = &[
    (Act(Action::Open), on(NONE, VK_RETURN)),
    (Act(Action::Reveal), on(CTRL, VK_RETURN)),
    (Act(Action::Cut), on(CTRL, VK_X)),
    (Act(Action::Copy), on(CTRL, VK_C)),
    (Act(Action::CopyPath), on(CTRL | SHIFT, VK_C)),
    (Act(Action::Rename), on(NONE, VK_F2)),
    (Act(Action::Delete), on(NONE, VK_DELETE)),
    (Act(Action::Erase), on(SHIFT, VK_DELETE)),
    (Act(Action::Properties), on(ALT, VK_RETURN)),
    (SelectAll, on(CTRL, VK_A)),
    (Only(None), on(CTRL, VK_1)),
    (Only(Some(Kind::Folder)), on(CTRL, VK_2)),
    (Only(Some(Kind::Document)), on(CTRL, VK_3)),
    (Only(Some(Kind::Picture)), on(CTRL, VK_4)),
    (Only(Some(Kind::Video)), on(CTRL, VK_5)),
    (Only(Some(Kind::Audio)), on(CTRL, VK_6)),
    (Only(Some(Kind::Archive)), on(CTRL, VK_7)),
    (Only(Some(Kind::Program)), on(CTRL, VK_8)),
    (Only(Some(Kind::Code)), on(CTRL, VK_9)),
    // Explorer's numbers.
    (As(Look::Details), on(CTRL | SHIFT, VK_6)),
    (As(Look::Medium), on(CTRL | SHIFT, VK_3)),
    (As(Look::Large), on(CTRL | SHIFT, VK_2)),
    (As(Look::Huge), on(CTRL | SHIFT, VK_1)),
    (Preview, on(CTRL | SHIFT, VK_P)),
    (Command::Taste(Taste::Folders), on(CTRL, VK_B)),
    (FullScreen, on(NONE, VK_F11)),
    // With Shift, for those who have the + above the =, and the ones on the numeric keypad.
    (Text(Zoom::Larger), on(CTRL, VK_OEM_PLUS)),
    (Text(Zoom::Larger), on(CTRL | SHIFT, VK_OEM_PLUS)),
    (Text(Zoom::Larger), on(CTRL, VK_ADD)),
    (Text(Zoom::Smaller), on(CTRL, VK_OEM_MINUS)),
    (Text(Zoom::Smaller), on(CTRL, VK_SUBTRACT)),
    (Text(Zoom::Normal), on(CTRL, VK_0)),
    (Text(Zoom::Normal), on(CTRL, VK_NUMPAD0)),
    // Those of Everything, except the whole word one: there it is Ctrl+B, which here belongs to the folder pane.
    (Compare(Manner::Case), on(CTRL, VK_I)),
    (Compare(Manner::Accents), on(CTRL, VK_M)),
    (Compare(Manner::Words), on(CTRL | SHIFT, VK_B)),
    (Compare(Manner::Path), on(CTRL, VK_U)),
    (Compare(Manner::Regex), on(CTRL, VK_R)),
    (Search, on(CTRL, VK_F)),
    (Latest, on(CTRL, VK_J)),
    (AddFavorite, on(CTRL, VK_D)),
    (Organize, on(CTRL | SHIFT, VK_D)),
    (Help, on(NONE, VK_F1)),
    (Options, on(CTRL, VK_P)),
    (Export, on(CTRL, VK_S)),
    (OpenList, on(CTRL, VK_O)),
    (Exit, on(ALT, VK_F4)),
    (NewWindow, on(CTRL, VK_N)),
    (Tab(Tabbing::New), on(CTRL, VK_T)),
    (Tab(Tabbing::Close), on(CTRL, VK_W)),
    (Tab(Tabbing::Close), on(CTRL, VK_F4)),
    (Tab(Tabbing::Reopen), on(CTRL | SHIFT, VK_T)),
    (Tab(Tabbing::Next), on(CTRL, VK_TAB)),
    (Tab(Tabbing::Previous), on(CTRL | SHIFT, VK_TAB)),
];

/// The keys in effect now in the Windows window.
pub type Keys = Keymap<Command>;

impl Keyed for Command {
    type Key = HotKey;

    const FACTORY: &'static [(Command, HotKey)] = FACTORY;

    /// Adding to and removing from the favorites is the same gesture, hence the same key.
    fn main(self) -> Self {
        match self {
            RemoveFavorite => AddFavorite,
            other => other,
        }
    }

    fn named(name: &str) -> Option<Self> {
        menu::choosable().find(|command| format!("{command:?}") == name)
    }

    fn write(key: HotKey) -> String {
        key.code().to_string()
    }

    /// The registry belongs to the user, and can hold anything.
    fn read(text: &str) -> Option<HotKey> {
        let key = text.parse().ok().and_then(HotKey::unpack);
        key.filter(|key| is_free(*key))
    }
}

/// Whether the key can belong to a command, on this keyboard and with these menus.
pub fn check(key: HotKey, t: &Text) -> Result<(), Refusal> {
    let is_alt = key.alt && !key.ctrl && !key.shift;
    // Alt with a letter of the bar opens that menu.
    let mut bar = t.bar.iter().filter_map(|title| {
        let (_, rest) = title.split_once('&')?;
        rest.chars()
            .next()
            .map(|c| c.to_ascii_uppercase() as VIRTUAL_KEY)
    });
    if !key.ctrl && !key.alt && is_typed(key.key) {
        return Err(Refusal::Plain);
    }
    if !is_free(key) || is_alt && bar.any(|letter| letter == key.key) {
        return Err(Refusal::Fixed);
    }
    key.types()
        .map_or(Ok(()), |typed| Err(Refusal::Types(typed)))
}

/// Whether the key types something on any keyboard: letters, numbers and punctuation.
fn is_typed(key: VIRTUAL_KEY) -> bool {
    matches!(key, VK_SPACE | VK_0..=VK_9 | VK_A..=VK_Z | VK_NUMPAD0..=VK_DIVIDE)
        || matches!(key, VK_OEM_1..=VK_OEM_3 | VK_OEM_4..=VK_OEM_8 | VK_OEM_102)
        || matches!(key, VK_ABNT_C1 | VK_ABNT_C2)
}

/// Whether the window does not use the key for something else. It applies to any keyboard and language, because it is also what decides whether a saved one is still usable.
fn is_free(key: HotKey) -> bool {
    let has_main = key.ctrl || key.alt;
    match key.key {
        VK_RETURN | VK_DELETE => true,
        VK_F1..=VK_F9 | VK_F11..=VK_F24 => true,
        // On its own it goes to the menu bar, and with Shift it opens the item's menu.
        VK_F10 => has_main,
        VK_TAB => key.ctrl && !key.alt,
        // Alt with the down arrow shows the last searches. Without Alt, all of them move through the list or the text.
        VK_DOWN => key.alt && key.ctrl,
        VK_UP | VK_LEFT | VK_RIGHT | VK_HOME | VK_END | VK_PRIOR | VK_NEXT => key.alt,
        // In the list space with Ctrl marks the item, and with Alt it opens the window menu.
        VK_SPACE => false,
        other => is_typed(other) && has_main && !is_text(key, false, true),
    }
}

/// Whether in a text field the key belongs to the text itself: there Delete erases letters, never files, and Ctrl+C copies whatever is marked.
pub fn is_text(key: HotKey, has_marked: bool, is_empty: bool) -> bool {
    if key.alt {
        return false;
    }
    let is_ctrl = key.ctrl && !key.shift;
    match key.key {
        VK_DELETE | VK_BACK | VK_INSERT | VK_HOME | VK_END | VK_LEFT | VK_RIGHT => true,
        VK_X | VK_C if is_ctrl => has_marked,
        // With the field empty there is no letter to mark.
        VK_A if is_ctrl => !is_empty,
        VK_V | VK_Z => is_ctrl,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::menu::is_listed;
    use super::*;
    use crate::keymap::{factory, read};
    use crate::lists::{self, TestKey};

    const NAME: &str = "Shortcuts";

    const SAVED: &str = "Act(Open); Act(OpenWith); Act(Reveal); Act(Link); Act(Rename); Act(Delete); Act(Erase); \
        Act(Properties); Export; Options; Exit; Act(Cut); Act(Copy); Act(CopyTo); Act(MoveTo); \
        Act(CopyName); Act(CopyPath); SelectAll; Invert; As(Details); As(Medium); As(Large); As(Huge); \
        Preview; FilterBar; OnTop; Search; Only(None); Only(Some(Folder)); Only(Some(Document)); \
        Only(Some(Picture)); Only(Some(Video)); Only(Some(Audio)); Only(Some(Archive)); Only(Some(Program)); \
        Only(Some(Code)); Repeated; Help; Shortcuts; About; Sort(Name); Sort(Path); Sort(Kind); \
        Sort(Extension); Sort(Size); Sort(Modified); Descending(false); Descending(true); Show(Folder); \
        Show(Kind); Show(Size); Show(Modified); Limit(Size, 0); Limit(Size, 1); Limit(Size, 2); \
        Limit(Size, 3); Limit(Size, 4); Limit(Size, 5); Limit(Size, 6); Limit(Modified, 0); \
        Limit(Modified, 1); Limit(Modified, 2); Limit(Modified, 3); Limit(Modified, 4); Limit(Modified, 5); \
        Limit(Modified, 6); KeepHistory; Taste(Suggest); ClearHistory; AddFavorite; Organize; \
        Colors(Windows); Colors(Light); Colors(Dark); Text(Larger); Text(Smaller); Text(Normal); NewWindow; \
        Tab(New); Tab(Close); Tab(Reopen); Tab(Next); Tab(Previous); Taste(Icon); Taste(CloseToIcon); \
        Taste(Folders); FullScreen; Taste(MenuBar); Taste(Foot); Taste(Clear); Taste(Stripes); \
        Taste(HideAll); Taste(OneClick); Taste(OpenFolder); Units(Automatic); Units(Bytes); Units(Kilo); \
        Units(Mega); Latest; Drives; Compare(Case); Compare(Accents); Compare(Words); Compare(Path); \
        Compare(Regex); Sort(Created); Sort(Accessed); Sort(Seen); Sort(Attributes); Show(Created); \
        Show(Accessed); Show(Seen); Show(Attributes); Limit(Created, 0); Limit(Created, 1); \
        Limit(Created, 2); Limit(Created, 3); Limit(Created, 4); Limit(Created, 5); Limit(Created, 6); \
        Limit(Accessed, 0); Limit(Accessed, 1); Limit(Accessed, 2); Limit(Accessed, 3); Limit(Accessed, 4); \
        Limit(Accessed, 5); Limit(Accessed, 6); Limit(Seen, 0); Limit(Seen, 1); Limit(Seen, 2); \
        Limit(Seen, 3); Limit(Seen, 4); Limit(Seen, 5); Limit(Seen, 6); Limit(Attributes, 0); \
        Limit(Attributes, 1); Limit(Attributes, 2); Limit(Attributes, 3); Limit(Attributes, 4); \
        Limit(Attributes, 5); Limit(Attributes, 6); Act(Terminal); Act(Dates); Act(CopyFolder); Act(CopyStem); Act(CopyTable); Inside; \
        KeepRuns; ClearRuns; MoreColumns; InExplorer; InTerminal; OpenList; Web; StopExport; Update; \
        Taste(Updates)";

    #[test]
    fn each_key_has_one_command_and_all_are_in_the_menus() {
        let keys = Keys::default();
        let command_of = |key| keys.command_of(key);
        let key_of = |command| keys.first(command);
        for (at, (command, key)) in FACTORY.iter().enumerate() {
            assert!(is_listed(*command), "{command:?}");
            let same = FACTORY.iter().position(|row| row.1 == *key);
            assert_eq!(same, Some(at), "{command:?}");
            assert_eq!(command_of(*key), Some(*command));
        }
        assert_eq!(command_of(on(CTRL | ALT, VK_C)), None);
        assert_eq!(key_of(RemoveFavorite), key_of(AddFavorite));
        assert_eq!(key_of(Invert), None);
    }

    const FREE: HotKey = on(CTRL | SHIFT, VK_N);
    const NEW: Command = Tab(Tabbing::New);
    const CLOSE: Command = Tab(Tabbing::Close);

    #[test]
    fn new_key_replaces_the_default_one() {
        let mut keys = Keys::default();
        keys.give(CLOSE, FREE);
        assert_eq!(keys.of(CLOSE), [FREE]);
        assert_eq!(keys.command_of(FREE), Some(CLOSE));
        // Both default ones stop working, and not just the one that showed in the menu.
        assert_eq!(keys.command_of(on(CTRL, VK_W)), None);
        assert_eq!(keys.command_of(on(CTRL, VK_F4)), None);
        assert!(keys.is_changed(CLOSE) && !keys.is_changed(NEW));
        // Choosing the default one again is not a change.
        keys.set(CLOSE, factory(CLOSE));
        assert_eq!(keys, Keys::default());
    }

    #[test]
    fn key_moves_from_one_command_to_another_and_back() {
        let (mut keys, taken) = (Keys::default(), on(CTRL, VK_W));
        keys.give(Invert, taken);
        assert_eq!(keys.command_of(taken), Some(Invert));
        // The one that lost one keeps the other.
        assert_eq!(keys.of(CLOSE), [on(CTRL, VK_F4)]);
        assert_eq!(keys.restore(CLOSE), [Invert]);
        assert_eq!(keys.of(CLOSE), factory(CLOSE));
        assert_eq!(keys.of(Invert), []);
        assert_eq!(keys, Keys::default());

        // Removing a command's key leaves it free.
        keys.set(NEW, Vec::new());
        assert_eq!(keys.first(NEW), None);
        assert_eq!(keys.command_of(on(CTRL, VK_T)), None);
        assert!(keys.has_changed());
    }

    #[test]
    fn adding_and_removing_favorites_are_the_same_shortcut() {
        let mut keys = Keys::default();
        keys.give(RemoveFavorite, FREE);
        assert_eq!(keys.first(AddFavorite), Some(FREE));
        assert_eq!(keys.command_of(FREE), Some(AddFavorite));
    }

    /// A new version may give by default a key the user had already put on another command. The user's choice counts for more.
    #[test]
    fn user_choice_beats_the_default() {
        let mut keys = Keys::default();
        keys.set(Invert, vec![on(CTRL, VK_T)]);
        assert_eq!(keys.command_of(on(CTRL, VK_T)), Some(Invert));
        assert_eq!(keys.first(NEW), None);
    }

    #[test]
    fn shortcuts_round_trip_and_unknown_entries_are_kept() {
        let key = &TestKey::new("atalhos").0;
        assert_eq!(Keys::load(key).unwrap(), Keys::default());
        let mut keys = Keys::default();
        keys.give(Invert, on(CTRL, VK_W));
        keys.set(NEW, Vec::new());
        keys.save(key).unwrap();
        assert_eq!(Keys::load(key).unwrap(), keys);

        let mut lines = lists::load(key, NAME).unwrap();
        let odd = [
            "DoFuturo\t597",
            "Invert",
            "Exit\tum",
            // A letter alone would get in the way of whoever is typing.
            "Exit\t65",
            "Exit\t4000000000",
        ];
        lines.extend(odd.map(String::from));
        lists::save(key, NAME, &lines).unwrap();
        let mut now = Keys::load(key).unwrap();
        assert_eq!(now.command_of(on(CTRL, VK_W)), Some(Invert));
        assert_eq!(now.command_of(on(NONE, VK_A)), None);
        assert_eq!(now.first(Exit), Some(on(ALT, VK_F4)));
        now.set(NEW, factory(NEW));
        now.save(key).unwrap();
        let left = lists::load(key, NAME).unwrap();
        assert!(odd.iter().all(|line| left.contains(&line.to_string())));

        Keys::default().save(key).unwrap();
        assert_eq!(lists::load(key, NAME).unwrap(), [""; 0]);
    }

    /// The names are stored in the registry of whoever changed a shortcut. Changing one of them in the code would make the user lose what they chose, so one that is here is neither removed nor changed.
    #[test]
    fn names_already_saved_still_work() {
        for name in SAVED.split("; ") {
            assert!(read::<Command>(&format!("{name}\t")).is_some(), "{name}");
        }
    }

    #[test]
    fn only_keys_that_do_not_type_and_are_unused_can_be_chosen() {
        let t = &snout::text::BOTH[0];
        for key in [
            on(NONE, VK_F5),
            on(SHIFT, VK_F2),
            on(CTRL, VK_Q),
            on(CTRL | SHIFT, VK_OEM_PERIOD),
            on(CTRL, VK_NUMPAD5),
            on(ALT, VK_LEFT),
            on(CTRL | ALT, VK_DOWN),
            on(CTRL, VK_F10),
            on(ALT, VK_1),
        ] {
            assert_eq!(check(key, t), Ok(()), "{key:?}");
        }
        for key in [on(NONE, VK_A), on(SHIFT, VK_7), on(NONE, VK_OEM_COMMA)] {
            assert_eq!(check(key, t), Err(Refusal::Plain), "{key:?}");
        }
        for key in [
            on(CTRL, VK_V),
            on(CTRL, VK_Z),
            on(CTRL, VK_SPACE),
            on(NONE, VK_LEFT),
            on(CTRL, VK_LEFT),
            on(SHIFT, VK_DOWN),
            on(ALT, VK_DOWN),
            on(NONE, VK_TAB),
            on(NONE, VK_ESCAPE),
            on(SHIFT, VK_F10),
            on(NONE, VK_VOLUME_UP),
            // Alt+A opens the File menu, called Arquivo in Portuguese.
            on(ALT, VK_A),
        ] {
            assert_eq!(check(key, t), Err(Refusal::Fixed), "{key:?}");
        }
        // The default ones would all pass, otherwise there would be no way to put them back by hand.
        for (command, key) in FACTORY {
            assert_eq!(check(*key, t), Ok(()), "{command:?}");
        }
    }

    #[test]
    fn text_field_keeps_its_own_keys() {
        for (key, has_marked, is_empty, expected) in [
            (on(NONE, VK_DELETE), false, false, true),
            (on(SHIFT, VK_DELETE), false, true, true),
            (on(CTRL, VK_C), true, false, true),
            (on(CTRL, VK_C), false, false, false),
            (on(CTRL | SHIFT, VK_C), true, false, false),
            (on(CTRL, VK_A), false, false, true),
            (on(CTRL, VK_A), false, true, false),
            (on(CTRL, VK_V), false, true, true),
            (on(NONE, VK_RETURN), true, false, false),
            (on(CTRL, VK_D), true, false, false),
            (on(ALT, VK_LEFT), false, false, false),
        ] {
            assert_eq!(is_text(key, has_marked, is_empty), expected, "{key:?}");
        }
    }
}
