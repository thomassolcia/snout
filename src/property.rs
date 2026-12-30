//! What a file says about itself: the width of a photo, the artist of a song, the pages of a document. And the checksums, which say whether two files are the same inside.
//!
//! On Windows the reading is done by its property system, the same one behind Explorer's columns. It calls the readers each program installed, so this only runs in a caged process, which may crash. On Linux the reading is done by [`crate::media`], in the same separate process. A property is requested by the name it has on Windows, such as `System.Image.HorizontalSize`, and the ones that are our own start with `Snout.`.

#[cfg(any(unix, test))]
pub(crate) mod hash;
#[cfg(unix)]
#[path = "linux/labels.rs"]
pub mod labels;
mod sums;
#[cfg(windows)]
mod system;
#[cfg(unix)]
#[path = "linux/property.rs"]
mod system;

pub use self::system::read;
#[cfg(windows)]
pub use self::system::{all, label};
use crate::fold::{cmp_names, folded};
use crate::kind::{Kind, extension};
use crate::protocol::{Reader, put_text};
use crate::runs::Run;
use crate::search::Order;
use crate::text::Text;
use std::cmp::Ordering;

pub const WIDTH: &str = "Snout.Width";
pub const HEIGHT: &str = "Snout.Height";
pub const DIMENSIONS: &str = "Snout.Dimensions";
pub const BITRATE: &str = "Snout.Bitrate";
pub const CRC32: &str = "Snout.CRC32";
pub const MD5: &str = "Snout.MD5";
pub const SHA1: &str = "Snout.SHA1";
pub const SHA256: &str = "Snout.SHA256";

/// How many times the item was opened through Snout and when the last time was. [`crate::runs`] is what knows, not the file.
pub const RUNS: &str = "Snout.Runs";
pub const LAST_RUN: &str = "Snout.LastRun";

/// The ones that are our own, in the order of their names in [`Text::own_fields`].
pub const OWN: [&str; 10] = [
    RUNS, LAST_RUN, WIDTH, HEIGHT, DIMENSIONS, BITRATE, CRC32, MD5, SHA1, SHA256,
];

/// The ones the index already answers, with the order of each. Reading again from each file would give the same value, much more slowly, and two identical columns.
const IN_INDEX: [(&str, Order); 9] = [
    ("System.ItemNameDisplay", Order::Name),
    ("System.FileName", Order::Name),
    ("System.ItemFolderPathDisplay", Order::Path),
    ("System.ItemTypeText", Order::Kind),
    ("System.Size", Order::Size),
    ("System.DateModified", Order::Modified),
    ("System.DateCreated", Order::Created),
    ("System.DateAccessed", Order::Accessed),
    ("System.FileAttributes", Order::Attributes),
];

/// The index order that stands for this property, if there is one.
pub fn in_index(field: &str) -> Option<Order> {
    let mut all = IN_INDEX.iter();
    all.find(|known| known.0.eq_ignore_ascii_case(field))
        .map(|known| known.1)
}

/// The longest property name anyone may ask for, and how many at once.
pub const LONGEST: usize = 200;
pub const MOST: usize = 40;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    /// The file does not have this property.
    #[default]
    None,
    Number(f64),
    /// In seconds since 1970, like the index's dates.
    Date(u64),
    Text(String),
}

impl Value {
    /// The order of a column. Whatever lacks the property goes to the end in both directions, otherwise sorting photos by date would hide them all below the rest.
    pub fn compare(&self, other: &Self, is_descending: bool) -> Ordering {
        let rank = |value: &Self| match value {
            Self::Number(_) => 0,
            Self::Date(_) => 1,
            Self::Text(_) => 2,
            Self::None => 3,
        };
        let order = match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Date(a), Self::Date(b)) => a.cmp(b),
            (Self::Text(a), Self::Text(b)) => cmp_names(a.as_bytes(), b.as_bytes()),
            _ => return rank(self).cmp(&rank(other)),
        };
        if is_descending {
            order.reverse()
        } else {
            order
        }
    }
}

/// A value and how it shows up in the list, which Windows is the one to format.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fact {
    pub value: Value,
    pub shown: String,
}

impl Fact {
    fn text(text: String) -> Self {
        Self {
            value: Value::Text(text.clone()),
            shown: text,
        }
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        match &self.value {
            Value::None => out.push(0),
            Value::Number(number) => {
                out.push(1);
                out.extend(number.to_bits().to_le_bytes());
            }
            Value::Date(seconds) => {
                out.push(2);
                out.extend(seconds.to_le_bytes());
            }
            Value::Text(text) => {
                out.push(3);
                put_text(out, text.as_bytes());
            }
        }
        put_text(out, self.shown.as_bytes());
    }

    pub(crate) fn decode(from: &mut Reader) -> Option<Self> {
        let text = |from: &mut Reader| String::from_utf8(from.text()?).ok();
        let value = match from.u8()? {
            0 => Value::None,
            1 => Value::Number(f64::from_bits(from.u64()?)),
            2 => Value::Date(from.u64()?),
            3 => Value::Text(text(from)?),
            _ => return None,
        };
        Some(Self {
            value,
            shown: text(from)?,
        })
    }
}

/// One of our own properties joins the system ones that mean the same thing: the width of a photo has one name, and that of a video another. The ones that are not ours go straight to `one`.
fn joined(field: &str, one: &dyn Fn(&str) -> Fact) -> Fact {
    let first = |fields: [&str; 2]| {
        let mut all = fields.into_iter().map(one);
        all.find(|fact| fact.value != Value::None)
            .unwrap_or_default()
    };
    match field {
        WIDTH => first(["System.Image.HorizontalSize", "System.Video.FrameWidth"]),
        HEIGHT => first(["System.Image.VerticalSize", "System.Video.FrameHeight"]),
        BITRATE => first(["System.Video.TotalBitrate", "System.Audio.EncodingBitrate"]),
        DIMENSIONS => {
            let side = |field| match joined(field, one).value {
                Value::Number(side) => Some(side),
                _ => None,
            };
            let sides = side(WIDTH).zip(side(HEIGHT));
            sides.map_or_else(Fact::default, |(wide, tall)| Fact {
                value: Value::Number(area(wide, tall)),
                shown: format!("{wide} x {tall}"),
            })
        }
        field => one(field),
    }
}

pub fn is_sum(field: &str) -> bool {
    [CRC32, MD5, SHA1, SHA256].contains(&field)
}

pub fn is_run(field: &str) -> bool {
    [RUNS, LAST_RUN].contains(&field)
}

/// What there is to show about the openings. The date goes without text, because the window is what writes it, as with its other dates.
pub fn run_fact(field: &str, run: Run) -> Fact {
    if run == Run::default() {
        // Zero is an answer: `aberturas:0` finds what has never been opened.
        let is_count = field == RUNS;
        return Fact {
            value: if is_count {
                Value::Number(0.0)
            } else {
                Value::None
            },
            shown: String::new(),
        };
    }
    if field == RUNS {
        Fact {
            value: Value::Number(run.count.into()),
            shown: run.count.to_string(),
        }
    } else {
        Fact {
            value: Value::Date(run.last),
            shown: String::new(),
        }
    }
}

/// The name for the column title. `None` if it is a Windows one, which only Windows can tell.
pub fn own_name(t: &Text, field: &str) -> Option<&'static str> {
    let at = OWN.iter().position(|own| *own == field)?;
    Some(t.own_fields[at])
}

/// Whether it is worth opening a file of this type for this property. Without this, sorting the disk by width would open every program and every text file on it.
pub fn may_have(field: &str, name: &[u8], is_dir: bool) -> bool {
    if is_dir && (is_sum(field) || OWN.contains(&field)) {
        return false;
    }
    let is_media = [WIDTH, HEIGHT, DIMENSIONS, BITRATE].contains(&field)
        || ["Image.", "Photo.", "Media.", "Music.", "Audio.", "Video."]
            .iter()
            .any(|group| {
                field
                    .strip_prefix("System.")
                    .is_some_and(|f| f.starts_with(group))
            });
    let kind = Kind::of(is_dir, &folded(extension(name)));
    !is_media || matches!(kind, Kind::Picture | Kind::Video | Kind::Audio)
}

/// The dimensions in a single number, to compare and sort by image size. The fraction breaks ties: 1920 by 1080 and 1080 by 1920 have the same area and are not equal.
pub fn area(wide: f64, tall: f64) -> f64 {
    wide * tall + wide / f64::from(1 << 20)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_pass_whole_from_one_process_to_the_other() {
        let facts = [
            Fact::default(),
            Fact::text("ação 🎉".into()),
            Fact {
                value: Value::Number(-1.5),
                shown: "-1,5".into(),
            },
            Fact {
                value: Value::Date(13_000_000_000),
                shown: String::new(),
            },
        ];
        let mut raw = Vec::new();
        facts.iter().for_each(|fact| fact.encode(&mut raw));
        let mut from = Reader(&raw);
        for fact in facts {
            assert_eq!(Fact::decode(&mut from), Some(fact));
        }
        assert_eq!(Fact::decode(&mut from), None);
        assert_eq!(Fact::decode(&mut Reader(&[9, 0, 0, 0, 0])), None);
    }

    #[test]
    fn items_without_the_property_go_to_the_end() {
        let text = |t: &str| Value::Text(t.into());
        let mut values = vec![Value::None, text("b"), text("Á"), Value::None, text("c")];
        values.sort_by(|a, b| a.compare(b, false));
        assert_eq!(
            values,
            [text("Á"), text("b"), text("c"), Value::None, Value::None]
        );
        values.sort_by(|a, b| a.compare(b, true));
        assert_eq!(
            values,
            [text("c"), text("b"), text("Á"), Value::None, Value::None]
        );
        let (a, b) = (Value::Number(2.0), Value::Number(10.0));
        assert_eq!(a.compare(&b, false), Ordering::Less);
        assert_eq!(a.compare(&b, true), Ordering::Greater);
    }

    #[test]
    fn only_opens_what_may_have_the_property() {
        assert!(may_have(WIDTH, b"a.jpg", false) && may_have(WIDTH, b"a.MKV", false));
        assert!(!may_have(WIDTH, b"a.rs", false) && !may_have(WIDTH, b"a.jpg", true));
        assert!(!may_have("System.Music.Artist", b"a.exe", false));
        assert!(may_have("System.Author", b"a.docx", false));
        assert!(may_have(MD5, b"a.exe", false) && !may_have(MD5, b"a", true));
    }
}
