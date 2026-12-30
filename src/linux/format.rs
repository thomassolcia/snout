//! Números e datas no jeito do idioma da pessoa. No Windows quem sabe isso é o próprio sistema.

use crate::build::EPOCH;
use crate::calendar::{Clock, Habits, clock_of};
use crate::text::text;
use crate::units::Units;

/// O mesmo que existe no Windows, para o que serve aos dois sistemas.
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

/// O número com o separador de milhar do idioma.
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

/// Três algarismos, como a lista do Windows mostra.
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

/// O mesmo numa unidade só. Um arquivo que não está vazio nunca aparece com zero, por menor que seja perto dela.
pub fn size_in(bytes: u64, units: Units) -> String {
    match units {
        Units::Automatic => size(bytes),
        Units::Bytes => format!("{} bytes", number(bytes)),
        // Para cima, como nos gerenciadores de arquivos.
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
    // O motor guarda as datas como o Windows, em décimos de microssegundo desde 1601.
    let ticks = (u64::from(seconds) + EPOCH) * 10_000_000;
    let mut out = clock_of(ticks).map_or_else(String::new, exact);
    // A lista não mostra os segundos.
    out.truncate(out.rfind(':').unwrap_or(0));
    out
}

/// Uma data com os segundos, que é como ela se escreve para mudar.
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
    fn numeros_do_tamanho_da_lista() {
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

    /// Sem data o lugar fica vazio. O sistema de arquivos pode não guardar a de criação.
    #[test]
    fn data_que_nao_existe_fica_vazia() {
        assert_eq!(date(0), "");
        assert!(date(1_700_000_000).contains("2023"));
    }

    #[test]
    fn tamanho_numa_unidade_so_nunca_zera_o_que_nao_esta_vazio() {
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
