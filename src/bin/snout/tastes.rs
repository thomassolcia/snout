//! How each user likes the window. Each taste is a value of its own in the preferences, and someone who left everything as it came has none.
//!
//! The open windows all look the same: on Windows whoever changes a taste tells the others, and on Linux each one reads its own again when it comes back to the front.

use snout::prefs;
use snout::units::Units;
use std::io;

/// On Windows whoever waits for the key outside the window also reads this one. On Linux the icon has a file of its own, with the key, and the taste only lends the menu line.
#[cfg(windows)]
const ICON: &str = snout::hotkey::ICON;
#[cfg(not(windows))]
const ICON: &str = "TrayIcon";

/// The sizes of the list text, in hundredths of the size the system font has.
pub const SIZES: [u32; 8] = [80, 90, NORMAL, 115, 130, 150, 175, 200];
pub const NORMAL: u32 = 100;
const TEXT: &str = "TextSize";
const UNITS: &str = "SizeUnit";

/// What can be turned on and off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Taste {
    /// Show the searches from the history that start with what is being typed.
    Suggest,
    /// The tray icon.
    Icon,
    /// Closing only hides the last window, which comes back through the icon as it was.
    CloseToIcon,
    /// The folder tree beside the list.
    Folders,
    /// Every other row, with a slightly different background.
    Stripes,
    /// A single click already opens.
    OneClick,
    /// Clicking the folder column opens the folder, and not the file.
    OpenFolder,
    /// With nothing typed, the list stays empty instead of showing everything.
    HideAll,
    /// Closing to the icon or minimizing also clears the field.
    Clear,
    MenuBar,
    Foot,
    /// Asking GitHub once a day whether there is a new version, and saying so.
    Updates,
}

impl Taste {
    const ALL: [Self; 12] = [
        Self::Suggest,
        Self::Icon,
        Self::CloseToIcon,
        Self::Folders,
        Self::Stripes,
        Self::OneClick,
        Self::OpenFolder,
        Self::HideAll,
        Self::Clear,
        Self::MenuBar,
        Self::Foot,
        Self::Updates,
    ];

    /// The name in the preferences, and how it comes from the factory.
    fn about(self) -> (&'static str, bool) {
        match self {
            Self::Suggest => ("SuggestSearches", true),
            Self::Icon => (ICON, false),
            Self::CloseToIcon => ("CloseToTray", false),
            Self::Folders => ("FolderPane", false),
            Self::Stripes => ("StripedRows", false),
            Self::OneClick => ("SingleClick", false),
            Self::OpenFolder => ("FolderColumnOpens", false),
            Self::HideAll => ("HideWhenEmpty", false),
            Self::Clear => ("ClearOnClose", false),
            Self::MenuBar => ("MenuBar", true),
            Self::Foot => ("StatusBar", true),
            Self::Updates => ("AskForUpdates", true),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tastes {
    /// The size of the list text, always one of the existing ones.
    pub text: u32,
    /// How the size column writes the numbers.
    pub units: Units,
    /// One bit for each `Taste`.
    on: u32,
}

impl Tastes {
    pub fn load(key: &str) -> Self {
        let text = prefs::number(key, TEXT).unwrap_or(NORMAL);
        let on = Taste::ALL.into_iter().filter(|taste| {
            let (name, factory) = taste.about();
            prefs::number(key, name).map_or(factory, |value| value != 0)
        });
        let units = prefs::number(key, UNITS).unwrap_or(0) as usize;
        Self {
            on: on.fold(0, |all, taste| all | 1 << taste as u32),
            units: *Units::ALL.get(units).unwrap_or(&Units::Automatic),
            // The preferences belong to the user, and can hold any number.
            text: *SIZES
                .iter()
                .min_by_key(|size| size.abs_diff(text))
                .unwrap_or(&NORMAL),
        }
    }

    pub fn has(self, taste: Taste) -> bool {
        self.on >> taste as u32 & 1 == 1
    }

    pub fn keep(key: &str, taste: Taste, is_on: bool) -> io::Result<()> {
        let (name, factory) = taste.about();
        prefs::keep(key, name, (is_on != factory).then_some(is_on as u32))
    }

    pub fn keep_text(key: &str, size: u32) -> io::Result<()> {
        prefs::keep(key, TEXT, (size != NORMAL).then_some(size))
    }

    pub fn keep_units(key: &str, units: Units) -> io::Result<()> {
        prefs::keep(
            key,
            UNITS,
            (units != Units::Automatic).then_some(units as u32),
        )
    }
}

/// The neighboring size, or `None` at the end.
pub fn next_size(size: u32, is_larger: bool) -> Option<u32> {
    if is_larger {
        SIZES.into_iter().find(|s| *s > size)
    } else {
        SIZES.into_iter().rfind(|s| *s < size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    #[test]
    fn sizes_move_one_at_a_time_and_stop_at_the_ends() {
        assert_eq!(next_size(NORMAL, true), Some(115));
        assert_eq!(next_size(NORMAL, false), Some(90));
        assert_eq!(next_size(200, true), None);
        assert_eq!(next_size(80, false), None);
        assert!(SIZES.is_sorted_by(|a, b| a < b));
    }

    #[test]
    fn tastes_round_trip_through_the_preferences() {
        let key = &TestKey::new("gostos").0;
        assert_eq!(Tastes::load(key).text, NORMAL);
        Tastes::keep_text(key, 150).unwrap();
        assert_eq!(Tastes::load(key).text, 150);
        // A number that no version saves becomes the closest of the existing ones.
        prefs::keep(key, TEXT, Some(4_000_000_000)).unwrap();
        assert_eq!(Tastes::load(key).text, 200);
        Tastes::keep_text(key, NORMAL).unwrap();
        assert_eq!(prefs::number(key, TEXT), None);
    }

    #[test]
    fn unit_round_trips_and_an_unknown_one_becomes_automatic() {
        let key = &TestKey::new("gostos-unidade").0;
        for units in Units::ALL {
            Tastes::keep_units(key, units).unwrap();
            assert_eq!(Tastes::load(key).units, units);
        }
        Tastes::keep_units(key, Units::Automatic).unwrap();
        assert_eq!(prefs::number(key, UNITS), None);
        // What a newer version might have written.
        prefs::keep(key, UNITS, Some(9)).unwrap();
        assert_eq!(Tastes::load(key).units, Units::Automatic);
    }

    #[test]
    fn each_taste_toggles_alone_and_the_default_is_not_saved() {
        let key = &TestKey::new("gostos-ligados").0;
        for taste in Taste::ALL {
            let factory = Tastes::load(key);
            let (name, is_on) = taste.about();
            assert_eq!(factory.has(taste), is_on);
            Tastes::keep(key, taste, !is_on).unwrap();
            let now = Tastes::load(key);
            for other in Taste::ALL {
                assert_eq!(now.has(other) != factory.has(other), other == taste);
            }
            Tastes::keep(key, taste, is_on).unwrap();
            assert_eq!(prefs::number(key, name), None);
        }
        let names: std::collections::HashSet<_> = Taste::ALL.map(|t| t.about().0).into();
        assert_eq!(names.len(), Taste::ALL.len());
    }
}
