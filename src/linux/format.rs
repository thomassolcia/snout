//! Numbers and dates the way of the user's language. On Windows it is the system itself that knows this.

use crate::build::EPOCH;
use crate::calendar::{Clock, Habits, clock_of};
use crate::text::text;
use crate::units::Units;

/// The same as what exists on Windows, for what serves both systems.
#[derive(Clone, Copy, Debug)]
pub struct Local {
    pub habits: Habits,
}

impl Local {
    pub fn current() -> Self {
        Self {
            habits: Habits::current(),
        }
    }

    pub fn count(&self, value: u64) -> String {
        number(value)
    }

    pub fn size(&self, bytes: u64) -> String {
        size(bytes)
    }

    pub fn date(&self, seconds: u32) -> String {
        date(seconds)
    }
}

fn is_portuguese() -> bool {
    text().items == "itens"
}

/// The number with the thousands separator of the language.
pub fn number(value: u64) -> String {
    let raw = value.to_string();
    let separator = if is_portuguese() { '.' } else { ',' };
    let mut out = String::new();
    for (at, digit) in raw.chars().enumerate() {
        if at > 0 && (raw.len() - at).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(digit);
    }
    out
}

/// Three digits, as the Windows list shows.
pub fn size(bytes: u64) -> String {
    const NAMES: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1000.0 && unit + 1 < NAMES.len() {
        value /= 1024.0;
        unit += 1;
    }
    let places = match value {
        _ if unit == 0 => 0,
        v if v < 9.995 => 2,
        v if v < 99.95 => 1,
        _ => 0,
    };
    let mut out = format!("{value:.places$} {}", NAMES[unit]);
    if is_portuguese() {
        out = out.replace('.', ",");
    }
    out
}

/// The same in a single unit. A file that is not empty never shows up as zero, however small it is next to the unit.
pub fn size_in(bytes: u64, units: Units) -> String {
    match units {
        Units::Automatic => size(bytes),
        Units::Bytes => format!("{} bytes", number(bytes)),
        // Rounded up, as in file managers.
        Units::Kilo => format!("{} KB", number(bytes.div_ceil(1024))),
        Units::Mega => {
            let tenths = (bytes as f64 / 1024.0 / 1024.0 * 10.0).round() as u64;
            let tenths = tenths.max(u64::from(bytes > 0));
            let point = if is_portuguese() { ',' } else { '.' };
            format!("{}{point}{} MB", number(tenths / 10), tenths % 10)
        }
    }
}

pub fn date(seconds: u32) -> String {
    if seconds == 0 {
        return String::new();
    }
    // The engine keeps dates as Windows does, in tenths of a microsecond since 1601.
    let ticks = (u64::from(seconds) + EPOCH) * 10_000_000;
    let mut out = clock_of(ticks).map_or_else(String::new, exact);
    // The list does not show the seconds.
    out.truncate(out.rfind(':').unwrap_or(0));
    out
}

/// A date with the seconds, which is how it is written for changing it.
pub fn exact([year, month, day, hour, minute, second]: Clock) -> String {
    let hour = format!("{hour:02}:{minute:02}:{second:02}");
    if is_portuguese() {
        format!("{day:02}/{month:02}/{year} {hour}")
    } else {
        format!("{year}-{month:02}-{day:02} {hour}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_numbers_as_in_the_list() {
        let point = if is_portuguese() { "," } else { "." };
        for (bytes, wanted) in [
            (0, "0 bytes"),
            (999, "999 bytes"),
            (1000, "0.98 KB"),
            (1536, "1.50 KB"),
            (14336, "14.0 KB"),
            (1023 * 1024, "1.00 MB"),
            (655_360_000, "625 MB"),
            (u64::MAX, "16777216 TB"),
        ] {
            assert_eq!(size(bytes), wanted.replace('.', point), "{bytes}");
        }
        let comma = if is_portuguese() { "." } else { "," };
        assert_eq!(number(1_076_091), ["1", "076", "091"].join(comma));
        assert_eq!(number(100), "100");
    }

    /// Without a date the place stays empty. The file system may not store the creation one.
    #[test]
    fn date_that_does_not_exist_stays_empty() {
        assert_eq!(date(0), "");
        assert!(date(1_700_000_000).contains("2023"));
    }

    #[test]
    fn single_unit_size_never_zeroes_what_is_not_empty() {
        let cases = [
            (0, ["0 bytes", "0 KB", "0,0 MB"]),
            (1, ["1 bytes", "1 KB", "0,1 MB"]),
            (1025, ["1.025 bytes", "2 KB", "0,1 MB"]),
            (
                9_663_676_416,
                ["9.663.676.416 bytes", "9.437.184 KB", "9.216,0 MB"],
            ),
        ];
        for (bytes, texts) in cases {
            let got = [Units::Bytes, Units::Kilo, Units::Mega].map(|u| size_in(bytes, u));
            let texts = texts.map(|text| {
                let swapped = |c| match c {
                    '.' => ',',
                    ',' => '.',
                    c => c,
                };
                if is_portuguese() {
                    text.to_owned()
                } else {
                    text.chars().map(swapped).collect()
                }
            });
            assert_eq!(got, texts, "{bytes}");
        }
    }
}
