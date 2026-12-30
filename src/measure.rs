//! The value written after a property in the search, such as the `>10min` of `duração:>10min`, and its comparison with the file's value.

use crate::calendar::Calendar;
use crate::fold::folded;
use crate::how::How;
use crate::needle::Needle;
use crate::property::{Fact, Value, area};
use crate::terms::{Limits, Point, dates, limits, number};

/// In which measure a property is written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Measure {
    Text,
    Number,
    /// In hours, minutes and seconds. Windows stores it in units of 100 ns.
    Duration,
    /// In kbps when the user does not say. Windows stores it in bits.
    Bitrate,
    /// Frames per second. Windows stores it in thousandths.
    Frames,
    /// `1920x1080`.
    Dimensions,
    Date,
    /// A property the user called by its Windows name, and which can be anything.
    Any,
}

/// What the value has to be. With more than one filled in, the one that fits the type of the incoming value applies.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Test {
    text: Option<Needle>,
    number: Option<Limits>,
    date: Option<Limits>,
    /// Any value will do, as long as there is one.
    is_any: bool,
}

/// Numbers are compared in millionths, because an exposure time is much less than a second.
const SCALE: f64 = 1e6;

const SECOND: u64 = 10_000_000;

impl Measure {
    /// Whether a comparison sign may come after it, as in `largura:>1920`.
    pub fn compares(self) -> bool {
        self != Self::Text
    }

    /// The first `None` means it could not be understood, and the inner one that the value still has to be written. The way of comparing only changes texts.
    pub fn read(self, raw: &str, how: &How, calendar: &Calendar) -> Option<Option<Test>> {
        let raw = raw.trim();
        let value = String::from_utf8_lossy(&folded(raw.as_bytes())).into_owned();
        if value == "*" && !how.regex {
            return Some(Some(Test {
                is_any: true,
                ..Default::default()
            }));
        }
        let number = |point: fn(&str) -> Option<Point>| {
            let range = limits(&value, 0, point)?;
            Some(range.map(|number| Test {
                number: Some(number),
                ..Default::default()
            }))
        };
        match self {
            Self::Text => words(raw, how),
            Self::Number => number(plain),
            Self::Duration => number(duration),
            Self::Bitrate => number(bitrate),
            Self::Frames => number(|text| scaled(text, 1000)),
            Self::Dimensions => number(dimensions),
            Self::Date => {
                let range = dates(&value, calendar)?;
                Some(range.map(|date| Test {
                    date: Some(date),
                    ..Default::default()
                }))
            }
            Self::Any => {
                let mut test = words(raw, how)?;
                if let Some(test) = test.as_mut().filter(|_| !how.regex) {
                    test.number = limits(&value, 0, plain).flatten();
                    test.date = dates(&value, calendar).flatten();
                }
                Some(test)
            }
        }
    }
}

fn words(value: &str, how: &How) -> Option<Option<Test>> {
    let text = if how.regex {
        value
    } else {
        value.trim_start_matches('=')
    };
    let needle = Needle::new(text, how)?;
    Some(needle.map(|needle| Test {
        text: Some(if text.len() < value.len() {
            needle.whole()
        } else {
            needle
        }),
        ..Default::default()
    }))
}

/// The value around which what was written applies. `half` is half a unit of the last decimal place the user wrote: the lens Windows stores as 2.799999 is the one searched for with `2,8`.
fn around(value: u128, half: u128) -> Point {
    let short = |n: u128| u64::try_from(n).unwrap_or(u64::MAX);
    Point {
        exact: short(value)..short(value + 1),
        shown: short(value.saturating_sub(half))..short(value + half.max(1)),
    }
}

/// A number with this many Windows units in each of the user's.
fn scaled(text: &str, unit: u64) -> Option<Point> {
    let (digits, decimals) = number(text)?;
    let unit = unit as u128 * SCALE as u128;
    let scale = 10u128.checked_pow(decimals)?;
    Some(around(
        (digits as u128).checked_mul(unit)? / scale,
        unit / scale / 2,
    ))
}

fn plain(text: &str) -> Option<Point> {
    // Such as `f/2,8`, `35mm` or `1/125`.
    let text = text.strip_prefix("f/").unwrap_or(text);
    let units = ["px", "mm", "hz", "dpi", "s"];
    let bare = units.iter().find_map(|unit| text.strip_suffix(unit));
    let text = bare.unwrap_or(text);
    if let Some((over, under)) = text.split_once('/') {
        let (over, under): (u32, u32) = (over.parse().ok()?, under.parse().ok()?);
        let value = (over as u128 * SCALE as u128).checked_div(under as u128)?;
        return Some(around(value, (value / 20).max(1)));
    }
    scaled(text, 1)
}

fn bitrate(text: &str) -> Option<Point> {
    let units = [
        ("mbps", 1_000_000),
        ("kbps", 1000),
        ("bps", 1),
        ("m", 1_000_000),
        ("k", 1000),
        ("", 1000),
    ];
    let (bare, unit) = units
        .iter()
        .find_map(|(name, unit)| Some((text.strip_suffix(name)?, *unit)))?;
    scaled(bare, unit)
}

/// `1:30`, `1:02:03`, `90`, `10min`, `1h30` or `1h30min`.
fn duration(text: &str) -> Option<Point> {
    let whole = |text: &str| text.parse::<u32>().ok().map(u128::from);
    let ticks = SECOND as u128 * SCALE as u128;
    if text.contains(':') {
        let parts: Vec<u128> = text.split(':').map(whole).collect::<Option<_>>()?;
        if parts.len() > 3 {
            return None;
        }
        let seconds = parts.into_iter().fold(0, |sum, part| sum * 60 + part);
        return Some(around(seconds * ticks, ticks / 2));
    }
    const UNITS: [(&str, u64); 12] = [
        ("h", 3600),
        ("hora", 3600),
        ("horas", 3600),
        ("hour", 3600),
        ("hours", 3600),
        ("m", 60),
        ("min", 60),
        ("mins", 60),
        ("s", 1),
        ("seg", 1),
        ("sec", 1),
        ("", 1),
    ];
    let (mut sum, mut half, mut last) = (0u128, 0, u64::MAX);
    let mut rest = text;
    while !rest.is_empty() {
        let letters = rest.find(|c: char| c.is_alphabetic()).unwrap_or(rest.len());
        let (digits, after) = rest.split_at(letters);
        let end = after.find(|c: char| !c.is_alphabetic());
        let (name, next) = after.split_at(end.unwrap_or(after.len()));
        let mut unit = UNITS.iter().find(|unit| unit.0 == name)?.1;
        if name.is_empty() && last == 3600 {
            // In `1h30` they are minutes.
            unit = 60;
        }
        if unit >= last {
            return None;
        }
        let point = scaled(digits, unit * SECOND)?;
        sum += point.exact.start as u128;
        half = (point.exact.start - point.shown.start) as u128;
        (last, rest) = (unit, next);
    }
    (last != u64::MAX).then(|| around(sum, half))
}

fn dimensions(text: &str) -> Option<Point> {
    let (wide, tall) = text.split_once(['x', '*', '×'])?;
    let side = |text: &str| text.trim().parse::<u32>().ok().map(f64::from);
    let value = (area(side(wide)?, side(tall)?) * SCALE).round();
    Some(around(value as u128, 0))
}

impl Test {
    /// `None` if the expression took too much work to find out.
    pub fn accepts(&self, fact: &Fact) -> Option<bool> {
        let in_words = |text: &str| match &self.text {
            Some(wanted) => wanted.is_in(text),
            None => Some(false),
        };
        let is_in = match &fact.value {
            Value::None => return Some(false),
            _ if self.is_any => return Some(true),
            Value::Text(text) => return in_words(text),
            Value::Number(value) => {
                let value = (value * SCALE).round() as u64;
                self.number.as_ref().is_some_and(|number| number.has(value))
            }
            Value::Date(at) => self.date.as_ref().is_some_and(|date| date.has(*at)),
        };
        if is_in {
            Some(true)
        } else {
            in_words(&fact.shown)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::{Habits, day};

    fn calendar() -> Calendar {
        let today = day(2024, 12, 28).unwrap();
        Calendar::fixed(today, Habits::default())
    }

    fn accepts(measure: Measure, text: &str, value: Value) -> bool {
        let test = measure.read(text, &How::default(), &calendar());
        let test = test.flatten().unwrap_or_else(|| panic!("{text}"));
        let shown = String::new();
        test.accepts(&Fact { value, shown }).unwrap()
    }

    #[test]
    fn numbers_follow_each_property_s_measure() {
        use Measure::*;
        let minutes = |n: f64| n * 60.0 * SECOND as f64;
        for (measure, text, value, wanted) in [
            (Number, "1920", 1920.0, true),
            (Number, "1920", 1921.0, false),
            (Number, ">1920", 1920.0, false),
            (Number, ">1920", 1921.0, true),
            (Number, ">=1920", 1920.0, true),
            (Number, "<1920", 1919.0, true),
            (Number, "1000..2000", 2000.0, true),
            (Number, "1000..2000", 2001.0, false),
            (Number, "2,8", 2.799_999, true),
            (Number, "f/2.8", 2.8, true),
            (Number, "35mm", 35.0, true),
            (Number, "1/125", 0.008, true),
            (Number, "1/125", 0.016, false),
            (Number, "2020", 2021.0, false),
            (Number, "1280;1920", 1920.0, true),
            (Number, "1280;1920", 1600.0, false),
            (Number, "!1920", 1600.0, true),
            (Number, "0", 0.0, true),
            (Number, "0", 1.0, false),
            (Duration, ">10min", minutes(10.0), false),
            (Duration, ">10min", minutes(10.1), true),
            (Duration, "3min", minutes(3.2), true),
            (Duration, "3min", minutes(3.6), false),
            (Duration, "3:12", minutes(3.2), true),
            (Duration, "3:13", minutes(3.2), false),
            (Duration, "1:00:00", minutes(60.0), true),
            (Duration, "1h30", minutes(90.0), true),
            (Duration, "1h30min..2h", minutes(100.0), true),
            (Duration, "90", minutes(1.5), true),
            (Duration, "<30s", minutes(0.4), true),
            (Bitrate, "320", 320_000.0, true),
            (Bitrate, ">=1mbps", 1_000_000.0, true),
            (Bitrate, "128kbps", 192_000.0, false),
            (Frames, "30", 29_970.0, true),
            (Frames, "60", 29_970.0, false),
            (Dimensions, "1920x1080", area(1920.0, 1080.0), true),
            (Dimensions, "1920x1080", area(1080.0, 1920.0), false),
            (Dimensions, ">1920x1080", area(3840.0, 2160.0), true),
            (Dimensions, "*", 1.0, true),
        ] {
            let found = accepts(measure, text, Value::Number(value));
            assert_eq!(found, wanted, "{measure:?} {text} {value}");
        }
    }

    #[test]
    fn texts_and_dates_are_compared_ignoring_accents() {
        let text = |t: &str| Value::Text(t.to_owned());
        assert!(accepts(Measure::Text, "JOAO", text("Quarteto de João")));
        assert!(!accepts(Measure::Text, "=joão", text("Quarteto de João")));
        assert!(accepts(Measure::Text, "=joão", text("João")));
        assert!(!accepts(Measure::Text, "maria", Value::None));
        assert!(!accepts(Measure::Text, "*", Value::None));
        let june = day(2024, 6, 15).unwrap() as u64 * 86_400 + 7;
        for (value, wanted) in [("2024", true), ("15/06/2024", true), (">2024", false)] {
            assert_eq!(accepts(Measure::Date, value, Value::Date(june)), wanted);
            assert_eq!(accepts(Measure::Any, value, Value::Date(june)), wanted);
        }
        // Without knowing what the property is, the type of the incoming value applies.
        assert!(accepts(Measure::Any, ">5", Value::Number(6.0)));
        assert!(!accepts(Measure::Any, ">5", Value::Number(4.0)));
        assert!(accepts(Measure::Any, "5", text("faixa 5")));
        let fact = Fact {
            value: Value::Number(6.0),
            shown: "Girar 90 graus".into(),
        };
        let how = How::default();
        let test = Measure::Text.read("girar", &how, &calendar());
        let test = test.flatten().unwrap();
        let why = "o número tem um nome na lista";
        assert_eq!(test.accepts(&fact), Some(true), "{why}");
    }

    #[test]
    fn way_of_comparing_applies_to_texts() {
        let how = How::default();
        for (how, text, wanted) in [
            (How { case: true, ..how }, "João", true),
            (How { case: true, ..how }, "joão", false),
            (
                How {
                    accents: true,
                    ..how
                },
                "joao",
                false,
            ),
            (How { case: true, ..how }, "=Quarteto de João", true),
            (How { regex: true, ..how }, "^quarteto .* joao$", true),
            (How { regex: true, ..how }, "^joao", false),
        ] {
            for measure in [Measure::Text, Measure::Any] {
                let test = measure.read(text, &how, &calendar()).flatten().unwrap();
                let fact = Fact {
                    value: Value::Text("Quarteto de João".into()),
                    shown: String::new(),
                };
                assert_eq!(test.accepts(&fact), Some(wanted), "{text}");
            }
        }
        let how = How { regex: true, ..how };
        assert_eq!(Measure::Text.read("(joão", &how, &calendar()), None);
    }

    #[test]
    fn half_written_value_waits_and_nonsense_is_refused() {
        for (measure, text) in [
            (Measure::Number, ""),
            (Measure::Number, ">"),
            (Measure::Duration, "<="),
            (Measure::Text, ""),
            (Measure::Text, "="),
            (Measure::Date, ">"),
            (Measure::Any, ""),
        ] {
            let test = measure.read(text, &How::default(), &calendar());
            assert_eq!(test, Some(None), "{text}");
        }
        for (measure, text) in [
            (Measure::Number, "azul"),
            (Measure::Number, "1/0"),
            (Measure::Duration, "10min5h"),
            (Measure::Duration, "1:2:3:4"),
            (Measure::Duration, "10xx"),
            (Measure::Dimensions, "1920"),
            (Measure::Bitrate, "muito"),
            (Measure::Date, "azul"),
        ] {
            let test = measure.read(text, &How::default(), &calendar());
            assert_eq!(test, None, "{text}");
        }
    }
}
