//! Números e datas no formato que a pessoa escolheu no Windows.

use crate::calendar::{Habits, local_time};
use crate::pipe::wide;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};
use windows_sys::Win32::Globalization::{
    DATE_SHORTDATE, GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, LOCALE_IFIRSTDAYOFWEEK,
    LOCALE_SDECIMAL, LOCALE_SLIST, LOCALE_SSHORTDATE, LOCALE_STHOUSAND, TIME_NOSECONDS,
};

/// Em que unidade a coluna do tamanho escreve. O rodapé, as dicas e os avisos ficam sempre na automática, porque ali o que importa é ler de relance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Units {
    Automatic,
    Bytes,
    Kilo,
    Mega,
}

impl Units {
    pub const ALL: [Self; 4] = [Self::Automatic, Self::Bytes, Self::Kilo, Self::Mega];
}

/// A que vale agora, a mesma para todas as janelas do processo.
static LISTED: AtomicU8 = AtomicU8::new(0);

pub fn list_in(units: Units) {
    LISTED.store(units as u8, Ordering::Relaxed);
}

pub struct Local {
    /// Nulo quer dizer a região configurada, com os ajustes que a pessoa tiver feito nela.
    region: Option<Vec<u16>>,
    thousand: String,
    decimal: String,
    /// O que separa um item do outro numa lista, e uma coluna da outra numa planilha.
    pub list: String,
    pub habits: Habits,
}

fn read(call: impl FnOnce(*mut u16, i32) -> i32) -> String {
    let mut out = [0u16; 80];
    let len = call(out.as_mut_ptr(), out.len() as i32);
    // O tamanho devolvido conta o zero do fim.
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
        // SAFETY: a região é nula ou termina em zero, e `read` informa o tamanho do buffer.
        let ask =
            |what| read(|out, len| unsafe { GetLocaleInfoEx(local.region(), what, out, len) });
        // O formato em que a data aparece na lista, como `dd/MM/yyyy`.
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
        CURRENT.get_or_init(|| Self::new(None))
    }

    fn region(&self) -> *const u16 {
        self.region
            .as_ref()
            .map_or(std::ptr::null(), |r| r.as_ptr())
    }

    /// `1234567` vira `1.234.567` no Brasil.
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

    /// Tamanho com três algarismos ou menos, na mesma conta de 1.024 do Explorer.
    pub fn size(&self, bytes: u64) -> String {
        if bytes < 1024 {
            return format!("{bytes} B");
        }
        let mut value = bytes as f64 / 1024.0;
        let mut units = ["KB", "MB", "GB", "TB", "PB", "EB"].into_iter();
        let mut unit = units.next().unwrap_or_default();
        // 999,5 em diante seria mostrado como 1000, com um algarismo a mais.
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

    /// O tamanho como a coluna da lista o mostra.
    pub fn listed(&self, bytes: u64) -> String {
        self.size_in(
            bytes,
            Units::ALL[LISTED.load(Ordering::Relaxed) as usize % Units::ALL.len()],
        )
    }

    /// Um arquivo que não está vazio nunca aparece com zero, por menor que seja perto da unidade.
    pub fn size_in(&self, bytes: u64, units: Units) -> String {
        match units {
            Units::Automatic => self.size(bytes),
            Units::Bytes => format!("{} B", self.count(bytes)),
            // Para cima, como no Explorer.
            Units::Kilo => format!("{} KB", self.count(bytes.div_ceil(1024))),
            Units::Mega => {
                let tenths = (bytes as f64 / 1024.0 / 1024.0 * 10.0).round() as u64;
                let tenths = tenths.max(u64::from(bytes > 0));
                let (whole, rest) = (self.count(tenths / 10), tenths % 10);
                format!("{whole}{}{rest} MB", self.decimal)
            }
        }
    }

    /// Data e hora deste computador. Zero quer dizer que o disco não tem essa data.
    pub fn date(&self, seconds: u32) -> String {
        self.written(seconds, TIME_NOSECONDS)
    }

    /// A mesma, com os segundos.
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
        // SAFETY: a região é nula ou termina em zero, a data é válida e `read` informa o tamanho do buffer.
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
    fn separa_os_milhares() {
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
    fn tamanho_nunca_passa_de_tres_algarismos() {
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
    fn data_escrita_na_regiao_e_lida_de_volta() {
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
    fn tamanho_numa_unidade_so_nunca_zera_o_que_nao_esta_vazio() {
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
    fn data_segue_a_regiao_e_o_fuso() {
        let brazil = Local::new(Some("pt-BR"));
        assert_eq!(brazil.date(0), "");
        // Meio-dia de 15/06/2024 em Greenwich cai no mesmo dia em quase todo fuso.
        let text = brazil.date(1_718_452_800);
        assert!(text.contains("/06/2024 "), "{text}");
        let text = Local::new(Some("en-US")).date(1_718_452_800);
        assert!(text.starts_with("6/1") && text.contains("/2024 "), "{text}");
        assert!(!brazil.date(u32::MAX).is_empty());
    }

    #[test]
    fn habitos_seguem_a_regiao() {
        let habits = |region| {
            let habits = Local::new(Some(region)).habits;
            (habits.month_first, habits.week_start)
        };
        assert_eq!(habits("pt-BR"), (false, 6));
        assert_eq!(habits("en-US"), (true, 6));
        assert_eq!(habits("de-DE"), (false, 0));
    }

    /// A data que a lista mostra, copiada para o campo de busca, tem que achar o próprio arquivo.
    #[test]
    fn data_mostrada_e_entendida_na_busca() {
        for region in ["pt-BR", "en-US", "de-DE", "en-GB", "sv-SE"] {
            let local = Local::new(Some(region));
            for seconds in [1_718_452_800, 1_704_164_400, 951_782_400] {
                let shown = local.date(seconds);
                let day = shown.split(' ').next().unwrap();
                let limits = dates(day, &Calendar::now(local.habits)).flatten().unwrap();
                assert!(limits.contains(&(seconds as u64)), "{region}: {shown}");
            }
        }
    }

    #[test]
    fn regiao_do_computador_tem_separadores() {
        let here = Local::current();
        assert!(!here.decimal.is_empty());
        assert!(here.count(1_000_000).len() >= 7);
        assert!(!here.list.is_empty());
        assert_eq!(Local::new(Some("pt-BR")).list, ";");
        assert_eq!(Local::new(Some("en-US")).list, ",");
    }
}
