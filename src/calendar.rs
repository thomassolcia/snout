//! Dias, semanas, meses e anos no fuso deste computador.
//!
//! O índice guarda segundos em UTC, e quem busca por "hoje" pensa no próprio relógio. A conta de um para o outro usa a mesma função que mostra a data na lista, para um arquivo que aparece como de ontem nunca ser achado como de hoje.

use std::ops::Range;
use std::time::SystemTime;

/// Dias desde 01/01/1970.
pub type Day = i64;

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
    /// Em que dia do relógio daqui cai um instante, em segundos desde 1970.
    day_of: fn(u64) -> Day,
}

impl Calendar {
    pub fn now(habits: Habits) -> Self {
        Self {
            today: today(),
            habits,
            day_of: local_day,
        }
    }

    #[cfg(test)]
    pub fn fixed(today: Day, habits: Habits, day_of: fn(u64) -> Day) -> Self {
        Self {
            today,
            habits,
            day_of,
        }
    }

    /// O primeiro segundo do dia. No horário de verão a meia-noite pode nem existir, então ele é procurado em vez de calculado.
    fn start(&self, day: Day) -> u64 {
        const HOURS: i64 = 15 * 3600;
        let guess = day.saturating_mul(86_400);
        let mut low = guess.saturating_sub(HOURS).max(0) as u64;
        let mut high = guess.saturating_add(HOURS).max(0) as u64;
        while low < high {
            let middle = low + (high - low) / 2;
            if (self.day_of)(middle) < day {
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

    /// Os sete dias da semana em que `day` está.
    pub fn week(&self, day: Day) -> Range<Day> {
        // 01/01/1970 foi uma quinta-feira.
        let weekday = (day + 3).rem_euclid(7);
        let first = day - (weekday - self.habits.week_start as Day).rem_euclid(7);
        first..first + 7
    }
}

pub fn today() -> Day {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    local_day(now.map_or(0, |t| t.as_secs()))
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

/// Um instante na hora deste computador, no formato que qualquer programa entende, seja qual for a região. Zero quer dizer que o disco não tem essa data.
#[cfg(windows)]
pub fn moment(seconds: u64) -> String {
    let at = local_time(seconds).filter(|_| seconds > 0);
    at.map_or_else(String::new, |at| {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            at.wYear, at.wMonth, at.wDay, at.wHour, at.wMinute, at.wSecond
        )
    })
}

fn local_day(seconds: u64) -> Day {
    #[cfg(windows)]
    if let Some(at) = local_time(seconds) {
        return count(at.wYear as i64, at.wMonth as i64, at.wDay as i64);
    }
    (seconds / 86_400) as Day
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
    fn semana_comeca_no_dia_da_regiao() {
        // 28/12/2026 é uma segunda-feira.
        let monday = day(2026, 12, 28).unwrap();
        let week = |week_start, day| {
            let habits = Habits {
                week_start,
                ..Default::default()
            };
            Calendar::fixed(0, habits, local_day).week(day)
        };
        assert_eq!(week(0, monday), monday..monday + 7);
        assert_eq!(week(0, monday - 1), monday - 7..monday);
        assert_eq!(week(6, monday), monday - 1..monday + 6);
        assert_eq!(week(6, monday - 1), monday - 1..monday + 6);
    }

    #[test]
    fn dia_comeca_quando_o_relogio_vira() {
        let brazil = |t: u64| (t as i64 - 3 * 3600).div_euclid(86_400);
        let there = Calendar::fixed(0, Habits::default(), brazil);
        assert_eq!(there.seconds(1..2), 86_400 + 10_800..2 * 86_400 + 10_800);
        assert_eq!(there.start(-5), 0);

        // À meia-noite do dia 10 o relógio pula para uma da manhã, e a partir dali está uma hora adiantado.
        let summer = |t: u64| {
            let ahead = if t >= 10 * 86_400 { 3600 } else { 0 };
            (t as i64 + ahead).div_euclid(86_400)
        };
        let there = Calendar::fixed(0, Habits::default(), summer);
        assert_eq!(there.seconds(10..11), 10 * 86_400..11 * 86_400 - 3600);
    }

    /// Com o fuso de verdade, o que quer que ele seja: cada dia começa num segundo que o Windows mostra como desse dia, e o anterior ainda é da véspera.
    #[test]
    fn dia_do_computador_bate_com_o_que_a_lista_mostra() {
        let here = Calendar::now(Habits::default());
        for at in (day(1995, 1, 1).unwrap()..day(2038, 1, 1).unwrap()).step_by(3) {
            let start = here.start(at);
            assert_eq!(local_day(start), at);
            assert_eq!(local_day(start - 1), at - 1, "{:?}", date(at));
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
