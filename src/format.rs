//! Numbers and dates in the format the user chose in Windows.

use crate::calendar::{Habits, local_time};
use crate::pipe::wide;
use crate::units;
pub use crate::units::{Units, list_in};
use std::sync::OnceLock;
use windows_sys::Win32::Globalization::{
    DATE_SHORTDATE, GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, LOCALE_IFIRSTDAYOFWEEK,
    LOCALE_SDECIMAL, LOCALE_SLIST, LOCALE_SSHORTDATE, LOCALE_STHOUSAND, TIME_NOSECONDS,
};

pub struct Local {
    /// Null means the configured region, with whatever adjustments the user made to it.
    region: Option<Vec<u16>>,
    thousand: String,
    decimal: String,
    /// What separates one item from another in a list, and one column from another in a spreadsheet.
    pub list: String,
    pub habits: Habits,
}

fn read(call: impl FnOnce(*mut u16, i32) -> i32) -> String {
    let mut out = [0u16; 80];
    let len = call(out.as_mut_ptr(), out.len() as i32);
    // The returned size counts the final zero.
    String::from_utf16_lossy(&out[..(len.max(1) as usize - 1).min(out.len())])
}

impl Local {
    fn new(region: Option<&str>) -> Self {
        let mut local = Self {
            region: region.map(wide),
            thousand: String::new(),
            decimal: String::new(),
            list: String::new(),
            habits: Habits::default(),
        };
        // SAFETY: the region is null or ends in zero, and `read` gives the size of the buffer.
        let ask =
            |what| read(|out, len| unsafe { GetLocaleInfoEx(local.region(), what, out, len) });
        // The format the date appears in in the list, such as `dd/MM/yyyy`.
        let date = ask(LOCALE_SSHORTDATE);
        let habits = Habits {
            month_first: date.find('M') < date.find('d'),
            week_start: ask(LOCALE_IFIRSTDAYOFWEEK).parse().unwrap_or_default(),
        };
        let between = Some(ask(LOCALE_SLIST)).filter(|between| !between.is_empty());
        let between = between.unwrap_or_else(|| ";".to_owned());
        (local.thousand, local.decimal) = (ask(LOCALE_STHOUSAND), ask(LOCALE_SDECIMAL));
        local.list = between;
        local.habits = habits;
        local
    }

    pub fn current() -> &'static Self {
        static CURRENT: OnceLock<Local> = OnceLock::new();
        CURRENT.get_or_init(|| {
            #[cfg(debug_assertions)]
            if crate::text::is_forced() {
                return Self::new(Some("en-US"));
            }
            Self::new(None)
        })
    }

    fn region(&self) -> *const u16 {
        self.region
            .as_ref()
            .map_or(std::ptr::null(), |r| r.as_ptr())
    }

    /// `1234567` becomes `1.234.567` in Brazil.
    pub fn count(&self, n: u64) -> String {
        let digits = n.to_string();
        let mut out = String::with_capacity(digits.len() + digits.len() / 3);
        for (i, digit) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push_str(&self.thousand);
            }
            out.push(digit);
        }
        out
    }

    /// Size with three digits or fewer, in the same 1,024 count as Explorer.
    pub fn size(&self, bytes: u64) -> String {
        if bytes < 1024 {
            return format!("{bytes} B");
        }
        let mut value = bytes as f64 / 1024.0;
        let mut units = ["KB", "MB", "GB", "TB", "PB", "EB"].into_iter();
        let mut unit = units.next().unwrap_or_default();
        // 999.5 and up would be shown as 1000, with one digit too many.
        while value >= 999.5 {
            let Some(next) = units.next() else { break };
            value /= 1024.0;
            unit = next;
        }
        if value < 99.95 {
            format!("{value:.1} {unit}").replace('.', &self.decimal)
        } else {
            format!("{value:.0} {unit}")
        }
    }

    /// The size as the list column shows it.
    pub fn listed(&self, bytes: u64) -> String {
        self.size_in(bytes, units::listed())
    }

    /// A file that is not empty never shows up as zero, however small it is next to the unit.
    pub fn size_in(&self, bytes: u64, units: Units) -> String {
        match units {
            Units::Automatic => self.size(bytes),
            Units::Bytes => format!("{} B", self.count(bytes)),
            // Rounded up, as in Explorer.
            Units::Kilo => format!("{} KB", self.count(bytes.div_ceil(1024))),
            Units::Mega => {
                let tenths = (bytes as f64 / 1024.0 / 1024.0 * 10.0).round() as u64;
                let tenths = tenths.max(u64::from(bytes > 0));
                let (whole, rest) = (self.count(tenths / 10), tenths % 10);
                format!("{whole}{}{rest} MB", self.decimal)
            }
        }
    }

    /// Date and time of this computer. Zero means the disk does not have that date.
    pub fn date(&self, seconds: u32) -> String {
        self.written(seconds, TIME_NOSECONDS)
    }

    /// The same, with the seconds.
    pub fn exact(&self, seconds: u32) -> String {
        self.written(seconds, 0)
    }

    fn written(&self, seconds: u32, how: u32) -> String {
        if seconds == 0 {
            return String::new();
        }
        let Some(at) = local_time(seconds as u64) else {
            return String::new();
        };
        let (region, none) = (self.region(), std::ptr::null());
        // SAFETY: the region is null or ends in zero, the date is valid and `read` gives the size of the buffer.
        unsafe {
            let day =
                read(|out, len| GetDateFormatEx(region, DATE_SHORTDATE, &at, none, out, len, none));
            let hour = read(|out, len| GetTimeFormatEx(region, how, &at, none, out, len));
            format!("{day} {hour}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::{Calendar, read_clock, ticks_of};
    use crate::terms::dates;

    #[test]
    fn separates_thousands() {
        let cases = [0, 7, 999, 1000, 709_942, 12_345_678];
        let brazil = Local::new(Some("pt-BR"));
        assert_eq!(
            cases.map(|n| brazil.count(n)),
            ["0", "7", "999", "1.000", "709.942", "12.345.678"]
        );
        let us = Local::new(Some("en-US"));
        assert_eq!(us.count(12_345_678), "12,345,678");
    }

    #[test]
    fn size_never_exceeds_three_digits() {
        let brazil = Local::new(Some("pt-BR"));
        let cases = [
            (0, "0 B"),
            (1023, "1023 B"),
            (1024, "1,0 KB"),
            (1536, "1,5 KB"),
            (102_349, "100 KB"),
            (1_023_000, "999 KB"),
            (1_023_999, "1,0 MB"),
            (9_000_000_000, "8,4 GB"),
            (u64::MAX, "16,0 EB"),
        ];
        for (bytes, text) in cases {
            assert_eq!(brazil.size(bytes), text, "{bytes}");
        }
        assert_eq!(Local::new(Some("en-US")).size(1536), "1.5 KB");
    }

    #[test]
    fn date_written_in_the_region_is_read_back() {
        let ticks = |s: u32| (s as u64 + crate::build::EPOCH) * 10_000_000;
        for name in ["pt-BR", "en-US", "de-DE", "sv-SE", "es-MX", "en-GB"] {
            let local = Local::new(Some(name));
            for seconds in [1_718_452_805, 1_700_000_000, 951_825_600, 4_000_000_000] {
                let text = local.exact(seconds);
                let clock = read_clock(&text, local.habits);
                assert_eq!(
                    clock.and_then(ticks_of),
                    Some(ticks(seconds)),
                    "{name}: {text}"
                );
            }
        }
    }

    #[test]
    fn single_unit_size_never_zeroes_what_is_not_empty() {
        let brazil = Local::new(Some("pt-BR"));
        let cases = [
            (0, ["0 B", "0 B", "0 KB", "0,0 MB"]),
            (1, ["1 B", "1 B", "1 KB", "0,1 MB"]),
            (1024, ["1,0 KB", "1.024 B", "1 KB", "0,1 MB"]),
            (1025, ["1,0 KB", "1.025 B", "2 KB", "0,1 MB"]),
            (
                9_663_676_416,
                ["9,0 GB", "9.663.676.416 B", "9.437.184 KB", "9.216,0 MB"],
            ),
        ];
        for (bytes, texts) in cases {
            let got = Units::ALL.map(|units| brazil.size_in(bytes, units));
            assert_eq!(got, texts, "{bytes}");
        }
        let us = Local::new(Some("en-US"));
        assert_eq!(us.size_in(1_572_864, Units::Mega), "1.5 MB");
    }

    #[test]
    fn date_follows_the_region_and_the_time_zone() {
        let brazil = Local::new(Some("pt-BR"));
        assert_eq!(brazil.date(0), "");
        // Noon of 06/15/2024 in Greenwich falls on the same day in almost every time zone.
        let text = brazil.date(1_718_452_800);
        assert!(text.contains("/06/2024 "), "{text}");
        let text = Local::new(Some("en-US")).date(1_718_452_800);
        assert!(text.starts_with("6/1") && text.contains("/2024 "), "{text}");
        assert!(!brazil.date(u32::MAX).is_empty());
    }

    #[test]
    fn habits_follow_the_region() {
        let habits = |region| {
            let habits = Local::new(Some(region)).habits;
            (habits.month_first, habits.week_start)
        };
        assert_eq!(habits("pt-BR"), (false, 6));
        assert_eq!(habits("en-US"), (true, 6));
        assert_eq!(habits("de-DE"), (false, 0));
    }

    /// The date the list shows, copied into the search field, must find the file itself.
    #[test]
    fn shown_date_is_understood_by_the_search() {
        for region in ["pt-BR", "en-US", "de-DE", "en-GB", "sv-SE"] {
            let local = Local::new(Some(region));
            for seconds in [1_718_452_800, 1_704_164_400, 951_782_400] {
                let shown = local.date(seconds);
                let day = shown.split(' ').next().unwrap();
                let limits = dates(day, &Calendar::now(local.habits)).flatten().unwrap();
                assert!(limits.has(seconds as u64), "{region}: {shown}");
            }
        }
    }

    #[test]
    fn computer_region_has_separators() {
        let here = Local::current();
        assert!(!here.decimal.is_empty());
        assert!(here.count(1_000_000).len() >= 7);
        assert!(!here.list.is_empty());
        assert_eq!(Local::new(Some("pt-BR")).list, ";");
        assert_eq!(Local::new(Some("en-US")).list, ",");
    }
}
