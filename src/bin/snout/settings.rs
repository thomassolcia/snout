//! What the window remembers from one time to the next: size, columns and order.
//!
//! It is kept in the registry, in the user's part. The filter by kind does not go in: opening Snout with half the files hidden would look like a bug.

use crate::tastes::{NORMAL, Tastes};
use snout::design::{PANE, PANE_LEAST};
use snout::how::Manners;
use snout::pipe::wide;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, RRF_RT_REG_BINARY, RegGetValueW, RegSetKeyValueW,
};

pub const COLUMNS: usize = 9;
/// The ones that existed when the place of the widths was decided. Those of the others go at the end, with the rest of what came later.
const FIRST_COLUMNS: usize = 5;
/// The same ones, which are the ones shown to someone opening it for the first time. The others only on request.
pub const FIRST_SHOWN: u32 = (1 << FIRST_COLUMNS) - 1;
/// Widths for someone opening it for the first time, in pixels of a screen at 100%.
pub const WIDTHS: [i32; COLUMNS] = [340, 300, 130, 96, 150, 150, 150, 150, 90];
/// Changes when the meaning of some field changes, so that one version does not misread what another one saved.
const VERSION: u32 = 1;
const FIELDS: usize = 16 + COLUMNS;
/// Where the widths of the other columns start.
const MORE_WIDTHS: usize = OLD_FIELDS + 5;
/// What the versions from before the grid saved. Since then each new thing has put its own at the end.
const OLD_FIELDS: usize = 11 + FIRST_COLUMNS;
const NAME: &str = "Window";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// One bit for each column that shows.
    pub shown: u32,
    /// Widths in pixels of a screen at 100%.
    pub widths: [i32; COLUMNS],
    pub order: u32,
    pub is_descending: bool,
    pub has_filters: bool,
    pub is_on_top: bool,
    pub is_maximized: bool,
    /// Place of the window outside maximized mode. `None` the first time.
    pub place: Option<[i32; 4]>,
    /// List or grid, in the order of `Look`.
    pub look: u32,
    /// Whether the searches made are saved.
    pub keeps_history: bool,
    /// Whether the preview pane is open, and its width on a screen at 100%.
    pub has_preview: bool,
    pub preview: i32,
    /// What is turned on in the menu for comparing names.
    pub manners: Manners,
}

impl Settings {
    fn encode(&self) -> Vec<u8> {
        let place = self.place.unwrap_or_default();
        let flags = [
            self.is_descending,
            self.has_filters,
            self.is_on_top,
            self.is_maximized,
        ];
        let mut out = vec![VERSION, self.shown, self.order];
        out.extend(flags.map(u32::from));
        out.extend(place.map(|n| n as u32));
        let widths = self.widths.map(|n| n as u32);
        out.extend(&widths[..FIRST_COLUMNS]);
        out.extend([self.look, self.keeps_history as u32]);
        out.extend([self.has_preview as u32, self.preview as u32]);
        out.push(self.manners.bits() as u32);
        out.extend(&widths[FIRST_COLUMNS..]);
        out.into_iter().flat_map(u32::to_le_bytes).collect()
    }

    /// `None` if the content is not from this version. The registry belongs to the user, and any program of theirs may have touched it.
    fn decode(raw: &[u8]) -> Option<Self> {
        let (words, rest) = raw.as_chunks::<4>();
        let words: Vec<u32> = words.iter().map(|w| u32::from_le_bytes(*w)).collect();
        let is_whole = rest.is_empty() && (OLD_FIELDS..=FIELDS).contains(&words.len());
        if !is_whole || words[0] != VERSION {
            return None;
        }
        let place = [7, 8, 9, 10].map(|i| words[i] as i32);
        let mut widths = WIDTHS;
        let first = &words[11..OLD_FIELDS];
        let more = words.get(MORE_WIDTHS..).unwrap_or_default();
        for (width, word) in widths.iter_mut().zip(first.iter().chain(more)) {
            *width = (*word as i32).clamp(40, 4000);
        }
        let is_sane = place[2].checked_sub(place[0]).is_some_and(|w| w > 100)
            && place[3].checked_sub(place[1]).is_some_and(|h| h > 100);
        Some(Self {
            shown: words[1],
            order: words[2],
            is_descending: words[3] != 0,
            has_filters: words[4] != 0,
            is_on_top: words[5] != 0,
            is_maximized: words[6] != 0,
            place: is_sane.then_some(place),
            widths,
            look: words.get(OLD_FIELDS).copied().unwrap_or(0),
            keeps_history: words.get(OLD_FIELDS + 1).is_none_or(|word| *word != 0),
            has_preview: words.get(OLD_FIELDS + 2).is_some_and(|word| *word != 0),
            preview: words
                .get(OLD_FIELDS + 3)
                .map_or(PANE, |word| (*word as i32).clamp(PANE_LEAST, 4000)),
            manners: words
                .get(OLD_FIELDS + 4)
                .and_then(|word| Manners::new(u8::try_from(*word).ok()?))
                .unwrap_or_default(),
        })
    }

    pub fn load(key: &str) -> Option<Self> {
        let mut raw = [0u8; FIELDS * 4];
        let mut size = raw.len() as u32;
        // SAFETY: the texts end in zero and the buffer has the size given. Content larger than it is an error instead of an overflow.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                wide(key).as_ptr(),
                wide(NAME).as_ptr(),
                RRF_RT_REG_BINARY,
                std::ptr::null_mut(),
                raw.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if result != 0 {
            return None;
        }
        let mut settings = Self::decode(&raw[..size as usize])?;
        if (size as usize) < raw.len() {
            // The columns that did not exist yet when this was saved start out sized for the list text, which the user may have already enlarged.
            let text = Tastes::load(key).text as i32;
            for width in &mut settings.widths[FIRST_COLUMNS..] {
                *width = *width * text / NORMAL as i32;
            }
        }
        Some(settings)
    }

    /// Failing to save only makes the window open as it did the first time, and is not worth a message.
    pub fn save(&self, key: &str) {
        Self::write(key, &self.encode());
    }

    fn write(key: &str, raw: &[u8]) {
        // SAFETY: the texts end in zero and the data has the size given.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide(key).as_ptr(),
                wide(NAME).as_ptr(),
                REG_BINARY,
                raw.as_ptr().cast(),
                raw.len() as u32,
            );
        }
    }

    pub fn area(place: [i32; 4]) -> RECT {
        let [left, top, right, bottom] = place;
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;
    use windows_sys::Win32::System::Registry::RegDeleteTreeW;

    fn some() -> Settings {
        Settings {
            shown: 0b10111,
            widths: [300, 200, 130, 96, 150, 151, 152, 153, 91],
            order: 3,
            is_descending: true,
            has_filters: false,
            is_on_top: true,
            is_maximized: false,
            place: Some([-1200, 40, -100, 700]),
            look: 2,
            keeps_history: false,
            has_preview: true,
            preview: 412,
            manners: Manners::new(0b10010).unwrap(),
        }
    }

    /// The ones that were already saved when there were fewer columns.
    fn first_widths() -> [i32; COLUMNS] {
        let mut widths = WIDTHS;
        widths[..FIRST_COLUMNS].copy_from_slice(&some().widths[..FIRST_COLUMNS]);
        widths
    }

    #[test]
    fn preferences_round_trip_through_the_registry() {
        let key = format!(r"Software\snout-teste-janela-{}", std::process::id());
        assert_eq!(Settings::load(&key), None);
        some().save(&key);
        assert_eq!(Settings::load(&key), Some(some()));
        let first = Settings {
            place: None,
            ..some()
        };
        first.save(&key);
        assert_eq!(Settings::load(&key), Some(first));
        // SAFETY: the name ends in zero and the key belongs only to this test.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
        assert_eq!(Settings::load(&key), None);
    }

    /// Updating Snout cannot make the window forget its size and columns.
    #[test]
    fn preferences_from_before_the_grid_still_apply() {
        let mut old = some().encode();
        old.truncate(OLD_FIELDS * 4);
        let expected = Settings {
            look: 0,
            keeps_history: true,
            has_preview: false,
            preview: PANE,
            manners: Manners::default(),
            widths: first_widths(),
            ..some()
        };
        assert_eq!(Settings::decode(&old), Some(expected));
        old.truncate(OLD_FIELDS * 4 - 4);
        assert_eq!(Settings::decode(&old), None);
    }

    #[test]
    fn preferences_from_before_history_still_apply() {
        let mut old = some().encode();
        old.truncate((OLD_FIELDS + 1) * 4);
        let expected = Settings {
            keeps_history: true,
            has_preview: false,
            preview: PANE,
            manners: Manners::default(),
            widths: first_widths(),
            ..some()
        };
        assert_eq!(Settings::decode(&old), Some(expected));
    }

    #[test]
    fn preferences_from_before_the_pane_still_apply() {
        let mut old = some().encode();
        old.truncate((OLD_FIELDS + 2) * 4);
        let expected = Settings {
            has_preview: false,
            preview: PANE,
            manners: Manners::default(),
            widths: first_widths(),
            ..some()
        };
        assert_eq!(Settings::decode(&old), Some(expected));
    }

    #[test]
    fn preferences_from_before_comparison_manners_still_apply() {
        let mut old = some().encode();
        old.truncate((OLD_FIELDS + 4) * 4);
        let expected = Settings {
            manners: Manners::default(),
            widths: first_widths(),
            ..some()
        };
        assert_eq!(Settings::decode(&old), Some(expected));
    }

    #[test]
    fn preferences_from_before_the_other_dates_still_apply() {
        let mut old = some().encode();
        old.truncate(MORE_WIDTHS * 4);
        let expected = Settings {
            widths: first_widths(),
            ..some()
        };
        assert_eq!(Settings::decode(&old), Some(expected));
    }

    /// With larger text, a cut off date would be the first thing the user would see in the new column.
    #[test]
    fn new_column_starts_sized_for_the_list_text() {
        let key = &TestKey::new("colunas-novas").0;
        Tastes::keep_text(key, 150).unwrap();
        let whole = some().encode();
        Settings::write(key, &whole[..MORE_WIDTHS * 4]);
        let read = Settings::load(key).unwrap();
        assert_eq!(read.widths[..FIRST_COLUMNS], some().widths[..FIRST_COLUMNS]);
        assert_eq!(read.widths[FIRST_COLUMNS..], [225, 225, 225, 135]);
        // Once saved, they are already the right size.
        read.save(key);
        assert_eq!(Settings::load(key), Some(read));
    }

    #[test]
    fn strange_content_is_ignored_or_fixed() {
        let good = some().encode();
        assert_eq!(Settings::decode(&[]), None);
        assert_eq!(Settings::decode(&good[..good.len() - 1]), None);
        let mut other = good.clone();
        other[0] += 1;
        assert_eq!(Settings::decode(&other), None, "another version");
        // Everything 0xFF after the version: negative widths and a place with no size at all.
        let mut wild = vec![0xFF; good.len()];
        wild[..4].copy_from_slice(&VERSION.to_le_bytes());
        let read = Settings::decode(&wild).unwrap();
        assert_eq!(read.place, None);
        assert_eq!(read.widths, [40; COLUMNS]);
        assert_eq!(read.preview, PANE_LEAST);
        assert_eq!(read.manners, Manners::default());
    }
}
