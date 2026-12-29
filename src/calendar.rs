//! Dias, semanas, meses e anos no fuso deste computador.
//!
//! O índice guarda segundos em UTC, e quem busca por "hoje" pensa no próprio relógio. A conta de um para o outro usa a mesma função que mostra a data na lista, para um arquivo que aparece como de ontem nunca ser achado como de hoje.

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

#[cfg(windows)]
pub use here::local_time;

#[cfg(windows)]
mod here {
    use crate::build::EPOCH;
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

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

fn local_clock(seconds: u64) -> i64 {
    #[cfg(windows)]
    if let Some(at) = local_time(seconds) {
        let day = count(at.wYear as i64, at.wMonth as i64, at.wDay as i64);
        let time = (at.wHour as i64 * 60 + at.wMinute as i64) * 60 + at.wSecond as i64;
        return day * DAY + time;
    }
    seconds as i64
}

#[cfg(test)]
mod tests {
    use super::*;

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
