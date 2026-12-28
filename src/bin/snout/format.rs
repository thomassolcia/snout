//! Números e datas do jeito que se lê em português.

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

/// Segundos entre 1601, onde o Windows começa a contar, e 1970.
const EPOCH: u64 = 11_644_473_600;

/// `1234567` vira `1.234.567`.
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(digit);
    }
    out
}

/// Tamanho com três algarismos ou menos, na mesma conta de 1.024 do Explorer.
pub fn size(bytes: u64) -> String {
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
        format!("{value:.1} {unit}").replace('.', ",")
    } else {
        format!("{value:.0} {unit}")
    }
}

/// Data e hora locais. Zero quer dizer que o disco não tem essa data.
pub fn date(seconds: u32) -> String {
    if seconds == 0 {
        return String::new();
    }
    let ticks = (seconds as u64 + EPOCH) * 10_000_000;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: as funções só leem uma estrutura e preenchem a outra. Fuso nulo quer dizer o deste computador, com o horário de verão da época.
    let ok = unsafe {
        FileTimeToSystemTime(&file, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0
    };
    if !ok {
        return String::new();
    }
    format!(
        "{:02}/{:02}/{:04} {:02}:{:02}",
        local.wDay, local.wMonth, local.wYear, local.wHour, local.wMinute
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separa_os_milhares() {
        let all = [0, 7, 999, 1000, 709_942, 12_345_678].map(count);
        assert_eq!(all, ["0", "7", "999", "1.000", "709.942", "12.345.678"]);
    }

    #[test]
    fn tamanho_nunca_passa_de_tres_algarismos() {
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
            assert_eq!(size(bytes), text, "{bytes}");
        }
    }

    #[test]
    fn data_usa_o_fuso_do_computador() {
        assert_eq!(date(0), "");
        // Meio-dia de 15/06/2024 em Greenwich cai no mesmo dia em quase todo fuso.
        let text = date(1_718_452_800);
        assert_eq!(text.len(), 16);
        assert!(text.contains("/06/2024 "), "{text}");
        assert!(!date(u32::MAX).is_empty());
    }
}
