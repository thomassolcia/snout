//! As datas que valem depois de `data:`, `criação:` e das outras: um dia, um mês, uma hora ou um tempo contado a partir de agora.
//!
//! Tudo vale nos dois idiomas. O que o Everything entende continua com o mesmo sentido, e por isso `last7days` conta sete vezes vinte e quatro horas, enquanto `7dias`, que é daqui, conta os dias do calendário e inclui o de hoje.

use crate::calendar::{self, Calendar, Day};
use crate::terms::{Limits, Point, limits, number};
use std::ops::Range;

/// Os limites de data, em segundos desde 1970. Zero fica sempre de fora, porque quer dizer que não há data, a não ser que se peça exatamente isso.
pub fn dates(value: &str, calendar: &Calendar) -> Option<Option<Limits>> {
    limits(value, 1, |text| {
        let exact = match text {
            "desconhecida" | "desconhecido" | "unknown" => 0..1,
            text => moment(text, calendar)?,
        };
        Some(Point {
            shown: exact.clone(),
            exact,
        })
    })
}

fn moment(text: &str, calendar: &Calendar) -> Option<Range<u64>> {
    if let Some(days) = days(text, calendar) {
        return Some(calendar.seconds(days));
    }
    if let Some(range) = around_now(text, calendar) {
        return Some(range);
    }
    let (day, time) = match text.rfind('t') {
        Some(at) => {
            let day = days(&text[..at], calendar)?;
            (
                (day.end - day.start == 1).then_some(day.start)?,
                &text[at + 1..],
            )
        }
        None => (calendar.today, text.contains(':').then_some(text)?),
    };
    let (start, len) = time_of_day(time)?;
    let start = calendar.instant(day, start);
    Some(start..start + len)
}

/// Os segundos desde o começo do dia, e quantos deles o que foi escrito cobre: `14` é a hora inteira, e `14:30`, um minuto.
fn time_of_day(text: &str) -> Option<(u64, u64)> {
    let parts: Vec<&str> = text.trim_end_matches(':').split(':').collect();
    let (mut start, mut len) = (0, 86_400);
    for (at, part) in parts.iter().enumerate() {
        let (limit, unit) = *[(24, 3600), (60, 60), (60, 1)].get(at)?;
        let is_plain = matches!(part.len(), 1 | 2) && part.bytes().all(|b| b.is_ascii_digit());
        let count: u64 = part.parse().ok().filter(|n| is_plain && *n < limit)?;
        (start, len) = (start + count * unit, unit);
    }
    Some((start, len))
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Unit {
    Second,
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
}

impl Unit {
    const NAMES: [(Self, &str); 7] = [
        (
            Self::Second,
            "s seg segundo segundos sec secs second seconds",
        ),
        (Self::Minute, "min mins minuto minutos minute minutes"),
        (Self::Hour, "h hora horas hour hours"),
        (Self::Day, "d dia dias day days"),
        (Self::Week, "semana semanas week weeks"),
        (Self::Month, "mes meses month months"),
        (Self::Year, "ano anos year years"),
    ];

    fn named(text: &str) -> Option<Self> {
        let mut names = Self::NAMES.iter();
        names.find(|n| is_one(text, n.1)).map(|n| n.0)
    }

    /// Quantos segundos separam agora de `count` destas unidades antes ou depois.
    fn seconds(self, count: i64, calendar: &Calendar) -> Option<u64> {
        let each = match self {
            Self::Second => 1,
            Self::Minute => 60,
            Self::Hour => 3600,
            Self::Day => 86_400,
            Self::Week => 7 * 86_400,
            Self::Month | Self::Year => {
                let months = if self == Self::Year {
                    count * 12
                } else {
                    count
                };
                return Some(calendar.since(calendar::moved(calendar.today, months)?));
            }
        };
        Some(count.unsigned_abs() * each)
    }

    /// O período do calendário em que hoje está, ou o que fica a `distance` dele.
    fn period(self, distance: i64, calendar: &Calendar) -> Option<Range<Day>> {
        let today = calendar.today;
        Some(match self {
            Self::Second | Self::Minute | Self::Hour => return None,
            Self::Day => today + distance..today + distance + 1,
            Self::Week => calendar.week(today + distance * 7),
            Self::Month => {
                let (year, month, _) = calendar::date(calendar::moved(today, distance)?);
                calendar::month(year, month)?
            }
            Self::Year => calendar::year(calendar::date(today).0 + distance)?,
        })
    }
}

/// Se `text` é uma das palavras de `names`.
fn is_one(text: &str, names: &str) -> bool {
    names.split(' ').any(|name| name == text)
}

/// Um número e a unidade, como em `30min`.
fn amount(text: &str) -> Option<(i64, Unit)> {
    let at = text.find(|c: char| !c.is_ascii_digit())?;
    let count = text[..at].parse::<u16>().ok().filter(|n| *n > 0)?;
    Some((count.into(), Unit::named(&text[at..])?))
}

/// O mesmo, em que só a unidade quer dizer uma.
fn counted(text: &str) -> Option<(i64, Unit)> {
    amount(text).or_else(|| Some((1, Unit::named(text)?)))
}

/// Lê o que vem depois de uma destas palavras. Uma pode ser o começo da outra: `últimasemana` é `última` e `semana`, e não `últimas` e `emana`.
fn after<T>(text: &str, words: &str, read: impl Fn(&str) -> Option<T>) -> Option<T> {
    let mut rests = words.split(' ').filter_map(|word| text.strip_prefix(word));
    rests.find_map(read)
}

/// `2horas`, `last7days`, `últimasemana`.
fn around_now(text: &str, calendar: &Calendar) -> Option<Range<u64>> {
    if let Some((count, unit)) = after(text, "ultimos ultimas ultimo ultima last past", counted) {
        return Some(calendar.last(unit.seconds(-count, calendar)?));
    }
    if let Some((count, unit)) = after(
        text,
        "proximos proximas proximo proxima next coming",
        counted,
    ) {
        return Some(calendar.next(unit.seconds(count, calendar)?));
    }
    // Os dias, as semanas e os meses soltos já foram lidos como os do calendário.
    let (count, unit) = amount(text)?;
    Some(calendar.last(unit.seconds(-count, calendar)?))
}

const MONTHS: [&str; 12] = [
    "janeiro january jan",
    "fevereiro february fev feb",
    "marco march mar",
    "abril april abr apr",
    "maio may mai",
    "junho june jun",
    "julho july jul",
    "agosto august ago aug",
    "setembro september set sep",
    "outubro october out oct",
    "novembro november nov",
    "dezembro december dez dec",
];

const WEEKDAYS: [&str; 7] = [
    "segunda monday seg mon",
    "terca tuesday ter tue",
    "quarta wednesday qua wed",
    "quinta thursday qui thu",
    "sexta friday sex fri",
    "sabado saturday sab sat",
    "domingo sunday dom sun",
];

/// Tudo o que cobre dias inteiros.
fn days(text: &str, calendar: &Calendar) -> Option<Range<Day>> {
    let today = calendar.today;
    let (this_year, this_month, _) = calendar::date(today);
    match text {
        "hoje" | "today" => return Some(today..today + 1),
        "ontem" | "yesterday" => return Some(today - 1..today),
        "mtd" => return Some(calendar::month(this_year, this_month)?.start..today + 1),
        "ytd" => return Some(calendar::year(this_year)?.start..today + 1),
        _ => {}
    }
    if let Some(at) = text.find(|c: char| c.is_ascii_alphabetic()) {
        return if at == 0 {
            named(text, calendar)
        } else {
            let (count, unit) = amount(text)?;
            let first = match unit {
                Unit::Second | Unit::Minute | Unit::Hour => return None,
                Unit::Day => today + 1 - count,
                Unit::Week => today + 1 - count * 7,
                Unit::Month => calendar::moved(today + 1, -count)?,
                Unit::Year => calendar::moved(today + 1, -count * 12)?,
            };
            Some(first..today + 1)
        };
    }
    written(text, calendar)
}

/// Um período chamado pelo nome: `semana`, `mespassado`, `prev2weeks`, `segunda`, `junho/2024`.
fn named(text: &str, calendar: &Calendar) -> Option<Range<Day>> {
    let today = calendar.today;
    // Uma letra só é o começo de outra palavra, e `seg` sozinho é a segunda-feira.
    let is_period = |unit: &Unit| *unit >= Unit::Day && text.len() > 1;
    if let Some(unit) = Unit::named(text).filter(is_period) {
        return unit.period(0, calendar);
    }
    if let Some(unit) = after(text, "este esta this current", Unit::named) {
        return unit.period(0, calendar);
    }
    let before = text
        .strip_suffix("passado")
        .or(text.strip_suffix("passada"));
    if let Some(unit) = before.and_then(Unit::named) {
        return unit.period(-1, calendar);
    }
    if let Some((count, unit)) = after(text, "previous prev", counted) {
        let first = unit.period(-count, calendar)?.start;
        return Some(first..unit.period(0, calendar)?.start);
    }
    let plain = text.strip_suffix("feira").unwrap_or(text);
    let plain = plain.trim_end_matches('-');
    if let Some(at) = WEEKDAYS.iter().position(|names| is_one(plain, names)) {
        // 01/01/1970 foi uma quinta-feira.
        let ago = (today + 3 - at as Day).rem_euclid(7);
        return Some(today - ago..today - ago + 1);
    }
    let end = text.find(|c: char| !c.is_ascii_alphabetic());
    let (name, rest) = text.split_at(end.unwrap_or(text.len()));
    let month = MONTHS.iter().position(|names| is_one(name, names))? as i64 + 1;
    let (this_year, this_month, _) = calendar::date(today);
    let year = match rest.trim_start_matches(['/', '-', '.']) {
        // Sem o ano, é a última vez que ele passou.
        "" => this_year - (month > this_month) as i64,
        year => {
            let is_plain = year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit());
            year.parse().ok().filter(|_| is_plain)?
        }
    };
    calendar::month(year, month)
}

/// Uma data em algarismos.
fn written(text: &str, calendar: &Calendar) -> Option<Range<Day>> {
    let today = calendar.today;
    let one = |day: Option<Day>| day.map(|d| d..d + 1);
    if text.len() == 8 && text.bytes().all(|b| b.is_ascii_digit()) {
        let (all, _) = number(text)?;
        let all = all as i64;
        return one(calendar::day(all / 10_000, all / 100 % 100, all % 100));
    }
    let parts: Vec<&str> = text
        .trim_end_matches(['/', '-', '.'])
        .split(['/', '-', '.'])
        .collect();
    let mut numbers = [0i64; 3];
    for (at, part) in parts.iter().enumerate() {
        let is_plain = part.len() <= 4 && part.bytes().all(|b| b.is_ascii_digit());
        *numbers.get_mut(at)? = part.parse().ok().filter(|_| is_plain)?;
    }
    let [a, b, c] = numbers;
    let (day, month) = if calendar.habits.month_first {
        (b, a)
    } else {
        (a, b)
    };
    let lengths: Vec<usize> = parts.iter().map(|p| p.len()).collect();
    match lengths[..] {
        [4] => calendar::year(a),
        [4, 1 | 2] => calendar::month(a, b),
        [1 | 2, 4] => calendar::month(b, a),
        [4, 1 | 2, 1 | 2] => one(calendar::day(a, b, c)),
        [1 | 2, 1 | 2, 4] => one(calendar::day(c, month, day)),
        [1 | 2, 1 | 2, 2] => {
            // O índice não tem data anterior a 1970.
            let century = if c < 70 { 2000 } else { 1900 };
            one(calendar::day(century + c, month, day))
        }
        // Sem o ano, é a última vez que esse dia passou. Um 29 de fevereiro pode estar alguns anos atrás.
        [1 | 2, 1 | 2] => {
            let this_year = calendar::date(today).0;
            let years = (this_year - 8..=this_year).rev();
            let mut found = years.filter_map(|y| calendar::day(y, month, day));
            one(found.find(|d| *d <= today))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::Habits;

    const HOUR: u64 = 3600;

    fn at(year: i64, month: i64, day: i64) -> u64 {
        calendar::day(year, month, day).unwrap() as u64 * 86_400
    }

    /// Meio-dia de terça-feira, 29/12/2026, com a semana começando no domingo.
    fn read(text: &str) -> Option<Option<Limits>> {
        let habits = Habits {
            week_start: 6,
            ..Default::default()
        };
        let today = calendar::day(2026, 12, 29).unwrap();
        dates(text, &Calendar::fixed(today, habits))
    }

    fn check(cases: &[(&str, Range<u64>)]) {
        for (text, wanted) in cases {
            let found = read(text).flatten().unwrap_or_else(|| panic!("{text}"));
            assert!(
                found.has(wanted.start) && !found.has(wanted.start - 1),
                "{text}"
            );
            assert!(
                found.has(wanted.end - 1) && !found.has(wanted.end),
                "{text}"
            );
        }
    }

    #[test]
    fn hora_dentro_de_um_dia() {
        let day = at(2026, 12, 28);
        let half_past = day + 14 * HOUR + 1800;
        check(&[
            ("2026-12-28t14:30", half_past..half_past + 60),
            ("2026-12-28t14:30:15", half_past + 15..half_past + 16),
            ("2026-12-28t14", day + 14 * HOUR..day + 15 * HOUR),
            // Enquanto a pessoa ainda digita.
            ("2026-12-28t14:", day + 14 * HOUR..day + 15 * HOUR),
            ("28/12/2026t0:05", day + 300..day + 360),
            ("20261228t14:30", half_past..half_past + 60),
            ("ontemt14:30", half_past..half_past + 60),
            ("yesterdayt14:30", half_past..half_past + 60),
            ("9:00..10:30", day + 33 * HOUR..day + 34 * HOUR + 1860),
            (
                "2026-12-28t14:30..2026-12-29t08",
                half_past..day + 33 * HOUR,
            ),
        ]);
        let after = read(">2026-12-28t14:30").flatten().unwrap();
        assert!(after.has(half_past + 60) && !after.has(half_past + 59));
        for text in [
            "2026-12-28t24",
            "2026-12-28t14:60",
            "2026-12-28t1:2:3:4",
            "2026-12-28t",
            "2026-12t14",
            "t14",
            "14",
            "2026-12-28t014",
            "2026-12-28t+4",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
    }

    #[test]
    fn tempo_contado_a_partir_de_agora() {
        let (now, end) = (at(2026, 12, 29) + 12 * HOUR, at(2026, 12, 30));
        check(&[
            ("last2hours", now - 2 * HOUR..end),
            ("ultimas2horas", now - 2 * HOUR..end),
            ("2h", now - 2 * HOUR..end),
            ("past30mins", now - 1800..end),
            ("30min", now - 1800..end),
            ("45seg", now - 45..end),
            ("ultimahora", now - HOUR..end),
            ("last7days", now - 7 * 24 * HOUR..end),
            ("lastweek", now - 7 * 24 * HOUR..end),
            ("ultimasemana", now - 7 * 24 * HOUR..end),
            ("ultimomes", at(2026, 11, 29) + 12 * HOUR..end),
            ("last2years", at(2024, 12, 29) + 12 * HOUR..end),
            ("next2hours", now..now + 2 * HOUR),
            ("proximomes", now..at(2027, 1, 29) + 12 * HOUR),
        ]);
        let habits = Habits::default();
        for (text, wanted) in [("last2hours", true), ("hoje", false), ("t", false)] {
            let calendar = Calendar::fixed(20_000, habits);
            _ = dates(text, &calendar);
            assert_eq!(calendar.is_rolling(), wanted, "{text}");
        }
    }

    #[test]
    fn periodos_do_calendario() {
        let tomorrow = at(2026, 12, 30);
        check(&[
            ("estasemana", at(2026, 12, 27)..at(2027, 1, 3)),
            ("thismonth", at(2026, 12, 1)..at(2027, 1, 1)),
            ("currentyear", at(2026, 1, 1)..at(2027, 1, 1)),
            ("semanapassada", at(2026, 12, 20)..at(2026, 12, 27)),
            ("prevweek", at(2026, 12, 20)..at(2026, 12, 27)),
            ("prev2weeks", at(2026, 12, 13)..at(2026, 12, 27)),
            ("mespassado", at(2026, 11, 1)..at(2026, 12, 1)),
            ("prev12months", at(2025, 12, 1)..at(2026, 12, 1)),
            ("anopassado", at(2025, 1, 1)..at(2026, 1, 1)),
            ("mtd", at(2026, 12, 1)..tomorrow),
            ("ytd", at(2026, 1, 1)..tomorrow),
            ("2semanas", at(2026, 12, 16)..tomorrow),
            ("3meses", at(2026, 9, 30)..tomorrow),
            ("1ano", at(2025, 12, 30)..tomorrow),
            ("terca", at(2026, 12, 29)..tomorrow),
            ("segunda-feira", at(2026, 12, 28)..at(2026, 12, 29)),
            ("seg", at(2026, 12, 28)..at(2026, 12, 29)),
            ("wed", at(2026, 12, 23)..at(2026, 12, 24)),
            ("dezembro", at(2026, 12, 1)..at(2027, 1, 1)),
            ("fev/2024", at(2024, 2, 1)..at(2024, 3, 1)),
            ("june2024", at(2024, 6, 1)..at(2024, 7, 1)),
            ("20240615", at(2024, 6, 15)..at(2024, 6, 16)),
        ]);
        for text in [
            "20241315",
            "2024061",
            "junho/24",
            "junhos",
            "d",
            "passado",
            "prev",
            "prevhour",
            "last",
            "last0days",
            "este",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
    }

    #[test]
    fn sem_data_so_quando_se_pede() {
        let none = read("desconhecida").flatten().unwrap();
        assert!(none.has(0) && !none.has(1));
        let some = read("!unknown").flatten().unwrap();
        assert!(!some.has(0) && some.has(1));
        assert!(!read("..2026").flatten().unwrap().has(0));
    }
}
