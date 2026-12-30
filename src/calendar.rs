//! Dias, semanas, meses e anos no fuso deste computador.
//!
//! O índice guarda segundos em UTC, e quem busca por "hoje" pensa no próprio relógio. A conta de um para o outro usa a mesma função que mostra a data na lista, para um arquivo que aparece como de ontem nunca ser achado como de hoje.

use crate::build::EPOCH;
use std::cell::Cell;
use std::ops::Range;
use std::time::SystemTime;

/// Dias desde 01/01/1970.
pub type Day = i64;

/// Segundos num dia comum.
const DAY: i64 = 86_400;

/// O que muda de uma região para outra na hora de ler uma data.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Habits {
    /// `06/07` é 7 de junho.
    pub month_first: bool,
    /// O dia em que a semana começa, de 0, segunda, a 6, domingo.
    pub week_start: u8,
}

impl Habits {
    /// Os de um valor como `pt_BR.UTF-8`, que é como o Linux guarda a região. Sem país, ficam os do resto do mundo: o dia antes do mês e a semana a partir da segunda.
    #[cfg(any(unix, test))]
    fn named(region: &str) -> Self {
        const MONTH_FIRST: &str = "US PR PA PH GU AS UM VI";
        const SUNDAY: &str = "AG AS BD BR BS BT BW BZ CA CO DM DO ET GT GU HK HN ID IL IN JM JP KE KH KR LA MH MM MO MT MX MZ NI NP PA PE PH PK PR PY SA SG SV TH TT TW UM US VE VI WS YE ZA ZW";
        const SATURDAY: &str = "AE AF BH DJ DZ EG IQ IR JO KW LY OM QA SD SY";
        let country = region.split(['.', '@']).next().unwrap_or_default();
        let country = country.split_once('_').map_or("", |parts| parts.1);
        let is_in = |all: &str| all.split(' ').any(|one| one == country);
        Self {
            month_first: is_in(MONTH_FIRST),
            week_start: match () {
                () if is_in(SUNDAY) => 6,
                () if is_in(SATURDAY) => 5,
                () => 0,
            },
        }
    }

    /// Os desta pessoa. A primeira destas variáveis que tiver um valor é a que vale para as datas.
    #[cfg(unix)]
    pub fn current() -> Self {
        let mut all = ["LC_ALL", "LC_TIME", "LANG"].iter();
        let value = all.find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()));
        Self::named(&value.unwrap_or_default())
    }

    pub fn encode(self) -> u8 {
        self.week_start | (self.month_first as u8) << 7
    }

    pub fn decode(raw: u8) -> Option<Self> {
        let week_start = raw & 0x7F;
        (week_start < 7).then_some(Self {
            month_first: raw >> 7 == 1,
            week_start,
        })
    }
}

pub struct Calendar {
    pub today: Day,
    pub habits: Habits,
    /// Agora, em segundos desde 1970.
    now: u64,
    /// O que o relógio daqui mostra num instante, em segundos desde a meia-noite dele de 01/01/1970.
    clock: fn(u64) -> i64,
    /// Alguém pediu uma data contada a partir de agora.
    is_rolling: Cell<bool>,
}

impl Calendar {
    pub fn now(habits: Habits) -> Self {
        Self::at(now(), habits, local_clock)
    }

    fn at(now: u64, habits: Habits, clock: fn(u64) -> i64) -> Self {
        Self {
            today: clock(now).div_euclid(DAY),
            habits,
            now,
            clock,
            is_rolling: Cell::new(false),
        }
    }

    /// Meio-dia de `today`, em Greenwich.
    #[cfg(test)]
    pub fn fixed(today: Day, habits: Habits) -> Self {
        Self::at((today * DAY + DAY / 2) as u64, habits, |t| t as i64)
    }

    /// Se uma data que ele deu depende da hora, e não só do dia.
    pub fn is_rolling(&self) -> bool {
        self.is_rolling.get()
    }

    /// O primeiro segundo do dia. No horário de verão a meia-noite pode nem existir, então ele é procurado em vez de calculado.
    fn start(&self, day: Day) -> u64 {
        const HOURS: i64 = 15 * 3600;
        let guess = day.saturating_mul(DAY);
        let mut low = guess.saturating_sub(HOURS).max(0) as u64;
        let mut high = guess.saturating_add(HOURS).max(0) as u64;
        while low < high {
            let middle = low + (high - low) / 2;
            if (self.clock)(middle) < guess {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        low
    }

    pub fn seconds(&self, days: Range<Day>) -> Range<u64> {
        self.start(days.start)..self.start(days.end)
    }

    /// O instante em que o relógio daqui marca esta hora, em segundos desde o começo do dia.
    pub fn instant(&self, day: Day, time: u64) -> u64 {
        let guess = self.start(day) + time;
        // Num dia em que o relógio é adiantado ou atrasado, a conta feita a partir da meia-noite erra por essa diferença.
        let wrong = day * DAY + time as i64 - (self.clock)(guess);
        guess.saturating_add_signed(wrong)
    }

    /// De `seconds` atrás até o fim do dia de hoje. O que mudar daqui a pouco também conta, porque a busca só é refeita de tempos em tempos.
    pub fn last(&self, seconds: u64) -> Range<u64> {
        self.is_rolling.set(true);
        self.now.saturating_sub(seconds)..self.start(self.today + 1)
    }

    /// De agora até daqui a `seconds`.
    pub fn next(&self, seconds: u64) -> Range<u64> {
        self.is_rolling.set(true);
        self.now..self.now.saturating_add(seconds)
    }

    /// Quantos segundos separam agora desta mesma hora em outro dia.
    pub fn since(&self, day: Day) -> u64 {
        let time = self.now - self.start(self.today);
        self.now.abs_diff(self.start(day) + time)
    }

    /// Os sete dias da semana em que `day` está.
    pub fn week(&self, day: Day) -> Range<Day> {
        // 01/01/1970 foi uma quinta-feira.
        let weekday = (day + 3).rem_euclid(7);
        let first = day - (weekday - self.habits.week_start as Day).rem_euclid(7);
        first..first + 7
    }
}

/// Segundos desde 1970.
pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.map_or(0, |t| t.as_secs())
}

pub fn today() -> Day {
    local_clock(now()).div_euclid(DAY)
}

/// O mesmo dia, tantos meses depois ou antes. Se o mês for mais curto, o último dele.
pub fn moved(from: Day, months: i64) -> Option<Day> {
    let (year, month, this) = date(from);
    let count = year * 12 + month - 1 + months;
    let whole = self::month(count.div_euclid(12), count.rem_euclid(12) + 1)?;
    Some((whole.start + this - 1).min(whole.end - 1))
}

pub fn year(year: i64) -> Option<Range<Day>> {
    Some(day(year, 1, 1)?..day(year + 1, 1, 1)?)
}

pub fn month(year: i64, month: i64) -> Option<Range<Day>> {
    let next = if month == 12 {
        day(year + 1, 1, 1)
    } else {
        day(year, month + 1, 1)
    };
    Some(day(year, month, 1)?..next?)
}

/// `None` se a data não existe.
pub fn day(year: i64, month: i64, day: i64) -> Option<Day> {
    if !(1..=12).contains(&month) || !(0..=9999).contains(&year) {
        return None;
    }
    let out = count(year, month, day);
    (date(out) == (year, month, day)).then_some(out)
}

/// O ano contado a partir de março põe o dia 29 de fevereiro no fim, e aí os meses têm uma fórmula só.
fn count(year: i64, month: i64, day: i64) -> Day {
    let year = year - (month <= 2) as i64;
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// Ano, mês e dia.
pub fn date(day: Day) -> (i64, i64, i64) {
    let days = day + 719_468;
    let (era, of_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let from_march = (5 * of_year + 2) / 153;
    let month = (from_march + 2) % 12 + 1;
    (
        era * 400 + year + (month <= 2) as i64,
        month,
        of_year - (153 * from_march + 2) / 5 + 1,
    )
}

/// Um relógio de parede: ano, mês, dia, hora, minuto e segundo.
pub type Clock = [u16; 6];

/// Lê uma data com a hora do jeito que ela aparece na região da pessoa, ou com o ano na frente em qualquer uma. Sem hora, é o começo do dia. Fora dos anos que a lista sabe mostrar, não vale.
pub fn read_clock(text: &str, habits: Habits) -> Option<Clock> {
    let text = text.trim().to_lowercase();
    let (mut numbers, mut half) = (Vec::new(), None);
    for word in text.split(|c: char| c.is_whitespace() || "/-.:,".contains(c)) {
        // O `T` que o formato internacional põe entre a data e a hora.
        for word in word.split('t').filter(|word| !word.is_empty()) {
            match word {
                "am" | "a" if half.is_none() => half = Some(0),
                "pm" | "p" if half.is_none() => half = Some(12),
                "m" if half.is_some() => {}
                word if word.len() <= 4 && half.is_none() => {
                    let is_number = word.bytes().all(|b| b.is_ascii_digit());
                    numbers.push((is_number.then(|| word.parse::<u16>().ok())??, word.len()));
                }
                _ => return None,
            }
        }
    }
    let ([a, b, c], rest) = numbers.split_first_chunk()?;
    let [year, month, day_at] = match (a.1, habits.month_first) {
        (4, _) => [a, b, c],
        (_, true) => [c, a, b],
        (_, false) => [c, b, a],
    };
    if year.1 != 4 || !(1970..2106).contains(&year.0) {
        return None;
    }
    day(year.0 as i64, month.0 as i64, day_at.0 as i64)?;
    let mut hour = [0; 3];
    if rest.len() > hour.len() || (rest.len() < 2 && (!rest.is_empty() || half.is_some())) {
        return None;
    }
    for (place, number) in hour.iter_mut().zip(rest) {
        *place = number.0;
    }
    if let Some(half) = half {
        if !(1..=12).contains(&hour[0]) {
            return None;
        }
        hour[0] = hour[0] % 12 + half;
    }
    let is_real = hour[0] < 24 && hour[1] < 60 && hour[2] < 60;
    is_real.then_some([year.0, month.0, day_at.0, hour[0], hour[1], hour[2]])
}

/// A hora deste computador num instante do disco, que conta de 100 em 100 nanossegundos desde 1601.
pub fn clock_of(ticks: u64) -> Option<Clock> {
    clock((ticks / 10_000_000).checked_sub(EPOCH)?)
}

#[cfg(unix)]
use here::clock;
#[cfg(unix)]
pub use here::ticks_of;
#[cfg(windows)]
pub use here::{local_time, ticks_of};

#[cfg(windows)]
fn clock(seconds: u64) -> Option<Clock> {
    let at = local_time(seconds)?;
    Some([
        at.wYear, at.wMonth, at.wDay, at.wHour, at.wMinute, at.wSecond,
    ])
}

#[cfg(unix)]
mod here {
    use super::Clock;
    use crate::build::EPOCH;

    /// O relógio deste computador num instante, contado desde 1970, com o horário de verão da época.
    pub fn clock(seconds: u64) -> Option<Clock> {
        let seconds = libc::time_t::try_from(seconds).ok()?;
        // SAFETY: a estrutura só tem números e um ponteiro, e zero serve para todos.
        let mut at: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: a função lê o instante e preenche a estrutura.
        if unsafe { libc::localtime_r(&seconds, &mut at) }.is_null() {
            return None;
        }
        let year = u16::try_from(at.tm_year as i64 + 1900).ok()?;
        // O segundo a mais que alguns relógios contam não existe nas nossas contas.
        let rest = [at.tm_mon + 1, at.tm_mday, at.tm_hour, at.tm_min];
        let [month, day, hour, minute] = rest.map(|n| n as u16);
        Some([year, month, day, hour, minute, at.tm_sec.min(59) as u16])
    }

    /// O instante do disco em que o relógio deste computador marcava isto, na mesma conta do Windows, que é a das listas de arquivos.
    pub fn ticks_of(wanted: Clock) -> Option<u64> {
        let [year, month, day, hour, minute, second] = wanted.map(libc::c_int::from);
        // SAFETY: a estrutura só tem números e um ponteiro, e zero serve para todos.
        let mut at: libc::tm = unsafe { std::mem::zeroed() };
        (at.tm_year, at.tm_mon, at.tm_mday) = (year - 1900, month - 1, day);
        (at.tm_hour, at.tm_min, at.tm_sec) = (hour, minute, second);
        // Negativo quer dizer que o sistema descobre sozinho se era horário de verão.
        at.tm_isdst = -1;
        // SAFETY: a função lê e acerta a estrutura.
        let seconds = u64::try_from(unsafe { libc::mktime(&mut at) }).ok()?;
        // Um dia que não existe, como 30 de fevereiro, a função transforma em outro.
        let is_same = at.tm_mday == day && at.tm_mon + 1 == month;
        is_same.then_some(seconds.checked_add(EPOCH)?.checked_mul(10_000_000)?)
    }
}

#[cfg(windows)]
mod here {
    use super::Clock;
    use crate::build::EPOCH;
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
        TzSpecificLocalTimeToSystemTime,
    };

    /// O instante do disco em que o relógio deste computador marcava isto, com o horário de verão da época.
    pub fn ticks_of([year, month, day, hour, minute, second]: Clock) -> Option<u64> {
        let at = SYSTEMTIME {
            wYear: year,
            wMonth: month,
            wDay: day,
            wHour: hour,
            wMinute: minute,
            wSecond: second,
            ..Default::default()
        };
        let (mut utc, mut file) = (SYSTEMTIME::default(), FILETIME::default());
        // SAFETY: as funções só leem uma estrutura e preenchem a outra, e fuso nulo quer dizer o deste computador.
        let ok = unsafe {
            TzSpecificLocalTimeToSystemTime(std::ptr::null(), &at, &mut utc) != 0
                && SystemTimeToFileTime(&utc, &mut file) != 0
        };
        ok.then_some((file.dwHighDateTime as u64) << 32 | file.dwLowDateTime as u64)
    }

    /// O relógio deste computador num instante, em segundos desde 1970.
    pub fn local_time(seconds: u64) -> Option<SYSTEMTIME> {
        let ticks = seconds.checked_add(EPOCH)?.checked_mul(10_000_000)?;
        let file = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let (mut utc, mut at) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        // SAFETY: as funções só leem uma estrutura e preenchem a outra. Fuso nulo quer dizer o deste computador, com o horário de verão da época.
        let ok = unsafe {
            FileTimeToSystemTime(&file, &mut utc) != 0
                && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut at) != 0
        };
        ok.then_some(at)
    }
}

/// Um instante na hora deste computador, no formato que qualquer programa entende, seja qual for a região. Zero quer dizer que o disco não tem essa data.
pub fn moment(seconds: u64) -> String {
    let at = clock(seconds).filter(|_| seconds > 0);
    at.map_or_else(String::new, |[year, month, day, hour, minute, second]| {
        format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
    })
}

fn local_clock(seconds: u64) -> i64 {
    let Some(at) = clock(seconds) else {
        return seconds as i64;
    };
    let [year, month, day, hour, minute, second] = at.map(i64::from);
    count(year, month, day) * DAY + (hour * 60 + minute) * 60 + second
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regiao_do_linux_vem_pelo_nome() {
        for (name, month_first, week_start) in [
            ("pt_BR.UTF-8", false, 6),
            ("en_US.UTF-8", true, 6),
            ("en_GB.UTF-8", false, 0),
            ("de_DE@euro", false, 0),
            ("ar_EG", false, 5),
            ("pt", false, 0),
            ("C.UTF-8", false, 0),
            ("", false, 0),
        ] {
            let wanted = Habits {
                month_first,
                week_start,
            };
            assert_eq!(Habits::named(name), wanted, "{name}");
        }
    }

    #[test]
    fn data_com_hora_e_lida_como_a_regiao_escreve() {
        let month_first = Habits {
            month_first: true,
            ..Default::default()
        };
        let here = Habits::default();
        for (text, habits, wanted) in [
            ("15/06/2024 14:30:05", here, Some([2024, 6, 15, 14, 30, 5])),
            (" 5.6.2024  9:07 ", here, Some([2024, 6, 5, 9, 7, 0])),
            ("15/06/2024", here, Some([2024, 6, 15, 0, 0, 0])),
            (
                "6/15/2024 2:30 PM",
                month_first,
                Some([2024, 6, 15, 14, 30, 0]),
            ),
            (
                "6/15/2024 12:05 a. m.",
                month_first,
                Some([2024, 6, 15, 0, 5, 0]),
            ),
            (
                "2024-06-15T14:30:05",
                month_first,
                Some([2024, 6, 15, 14, 30, 5]),
            ),
            ("29/02/2023", here, None),
            ("31/12/1969", here, None),
            ("01/01/2106", here, None),
            ("15/06/24", here, None),
            ("15/06", here, None),
            ("15/06/2024 14", here, None),
            ("15/06/2024 24:00", here, None),
            ("15/06/2024 14:30 pm", here, None),
            ("15/06/2024 pm", here, None),
            ("15/06/2024 14:60", here, None),
            ("15/06/2024 1:2:3:4", here, None),
            ("15/06/99999", here, None),
            ("amanhã", here, None),
            ("", here, None),
        ] {
            assert_eq!(read_clock(text, habits), wanted, "{text}");
        }
    }

    #[test]
    fn hora_daqui_vira_instante_e_volta() {
        for clock in [
            [1970, 1, 3, 0, 0, 0],
            [2024, 6, 15, 14, 30, 5],
            [2105, 12, 30, 23, 59, 59],
        ] {
            assert_eq!(clock_of(ticks_of(clock).unwrap()), Some(clock));
        }
    }

    #[test]
    fn dias_vao_e_voltam() {
        assert_eq!(day(1970, 1, 1), Some(0));
        assert_eq!(day(2024, 2, 29), Some(19_782));
        assert_eq!(date(19_782), (2024, 2, 29));
        for bad in [
            (2023, 2, 29),
            (2024, 4, 31),
            (2024, 13, 1),
            (2024, 0, 1),
            (2024, 1, 0),
        ] {
            assert_eq!(day(bad.0, bad.1, bad.2), None, "{bad:?}");
        }
        let mut last = date(-150_000);
        for at in -149_999..150_000 {
            let now = date(at);
            assert!(now > last, "{last:?} antes de {now:?}");
            assert_eq!(day(now.0, now.1, now.2), Some(at));
            last = now;
        }
    }

    #[test]
    fn meses_e_anos_tem_o_tamanho_certo() {
        let len = |r: Option<Range<Day>>| r.map(|r| r.end - r.start);
        assert_eq!(len(month(2024, 2)), Some(29));
        assert_eq!(len(month(2100, 2)), Some(28));
        assert_eq!(len(month(2024, 12)), Some(31));
        assert_eq!(len(month(2024, 13)), None);
        assert_eq!((len(year(2024)), len(year(2025))), (Some(366), Some(365)));
    }

    #[test]
    fn mesmo_dia_em_outro_mes() {
        let on = |year, month, at| day(year, month, at).unwrap();
        for (from, months, to) in [
            (on(2026, 12, 28), -1, on(2026, 11, 28)),
            (on(2026, 12, 28), -12, on(2025, 12, 28)),
            (on(2026, 1, 15), -1, on(2025, 12, 15)),
            (on(2026, 12, 1), 1, on(2027, 1, 1)),
            (on(2026, 3, 31), -1, on(2026, 2, 28)),
            (on(2024, 2, 29), 12, on(2025, 2, 28)),
        ] {
            assert_eq!(moved(from, months), Some(to), "{:?}", date(from));
        }
        assert_eq!(moved(on(2026, 1, 1), -12 * 3000), None);
    }

    #[test]
    fn semana_comeca_no_dia_da_regiao() {
        // 28/12/2026 é uma segunda-feira.
        let monday = day(2026, 12, 28).unwrap();
        let week = |week_start, day| {
            let habits = Habits {
                week_start,
                ..Default::default()
            };
            Calendar::fixed(0, habits).week(day)
        };
        assert_eq!(week(0, monday), monday..monday + 7);
        assert_eq!(week(0, monday - 1), monday - 7..monday);
        assert_eq!(week(6, monday), monday - 1..monday + 6);
        assert_eq!(week(6, monday - 1), monday - 1..monday + 6);
    }

    #[test]
    fn dia_comeca_quando_o_relogio_vira() {
        let brazil = |t: u64| t as i64 - 3 * 3600;
        let there = Calendar::at(0, Habits::default(), brazil);
        assert_eq!(there.seconds(1..2), 86_400 + 10_800..2 * 86_400 + 10_800);
        assert_eq!(there.start(-5), 0);

        // À meia-noite do dia 10 o relógio pula para uma da manhã, e a partir dali está uma hora adiantado.
        let summer = |t: u64| {
            let ahead = if t >= 10 * 86_400 { 3600 } else { 0 };
            t as i64 + ahead
        };
        let there = Calendar::at(0, Habits::default(), summer);
        assert_eq!(there.seconds(10..11), 10 * 86_400..11 * 86_400 - 3600);
        assert_eq!(there.instant(9, 3600), 9 * 86_400 + 3600);
        assert_eq!(there.instant(10, 7200), 10 * 86_400 + 3600);
    }

    /// Com o fuso de verdade, o que quer que ele seja: cada dia começa num segundo que o Windows mostra como desse dia, e o anterior ainda é da véspera.
    #[test]
    fn dia_do_computador_bate_com_o_que_a_lista_mostra() {
        let here = Calendar::now(Habits::default());
        let local_day = |t| local_clock(t).div_euclid(DAY);
        for at in (day(1995, 1, 1).unwrap()..day(2038, 1, 1).unwrap()).step_by(3) {
            let start = here.start(at);
            assert_eq!(local_day(start), at);
            assert_eq!(local_day(start - 1), at - 1, "{:?}", date(at));
            let noon = here.instant(at, 12 * 3600);
            assert_eq!(local_clock(noon), at * DAY + 12 * 3600);
        }
    }

    #[test]
    fn habitos_cabem_em_um_byte() {
        for week_start in 0..7 {
            for month_first in [false, true] {
                let habits = Habits {
                    month_first,
                    week_start,
                };
                assert_eq!(Habits::decode(habits.encode()), Some(habits));
            }
        }
        assert_eq!(Habits::decode(7), None);
        assert_eq!(Habits::decode(0xFF), None);
    }
}
