//! O que se escreve no campo de busca, dividido em termos, e a leitura dos que falam de tamanho, de data, de extensão, de ser arquivo ou pasta e de ter um igual.
//!
//! `:` não existe em nome de arquivo, então `tamanho:` nunca atrapalha a busca de um nome. As palavras valem em português e em inglês, com o Windows em qualquer idioma: quem vem do Everything já escreve `size:` e `dm:`.

use crate::calendar::{self, Calendar, Day};
use crate::fold::folded;
use crate::pattern::Pattern;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Size,
    Modified,
    Files,
    Folders,
    Extension,
    Repeated,
}

/// No que dois arquivos precisam ser iguais para um ser a repetição do outro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Same {
    Name,
    NameAndSize,
}

/// A palavra do Everything, que sozinha olha só o nome. Quem já a usa espera por isso.
const DUPE: &str = "dupe:";

const NAMES: [(&str, What); 15] = [
    ("tamanho:", What::Size),
    ("size:", What::Size),
    ("data:", What::Modified),
    ("date:", What::Modified),
    ("dm:", What::Modified),
    ("arquivo:", What::Files),
    ("file:", What::Files),
    ("pasta:", What::Folders),
    ("folder:", What::Folders),
    ("ext:", What::Extension),
    ("extensao:", What::Extension),
    ("extension:", What::Extension),
    ("repetidos:", What::Repeated),
    ("repeated:", What::Repeated),
    (DUPE, What::Repeated),
];

const UNITS: [(&str, u64); 10] = [
    ("", 1),
    ("b", 1),
    ("k", 1 << 10),
    ("kb", 1 << 10),
    ("m", 1 << 20),
    ("mb", 1 << 20),
    ("g", 1 << 30),
    ("gb", 1 << 30),
    ("t", 1 << 40),
    ("tb", 1 << 40),
];

#[derive(Debug, PartialEq)]
pub struct Term {
    /// Como a pessoa escreveu, sem as aspas e sem os espaços que ficaram no meio de um tamanho ou de uma data.
    pub text: String,
    pub what: Option<What>,
    /// Veio com um `!` antes, e vale o contrário do que ele diz.
    pub is_not: bool,
    /// Um `|` o liga ao anterior, e basta um dos dois.
    pub is_or: bool,
    /// Onde ele está no texto, contando o `!`.
    place: Range<usize>,
}

impl Term {
    /// O que vem depois do `:`, já em minúsculas e sem acento.
    pub fn value(&self) -> String {
        let text = simple(&self.text);
        let value = text.split_once(':').filter(|_| self.what.is_some());
        let value = value.map_or(text.clone(), |(_, value)| value.to_owned());
        match self.what {
            Some(What::Repeated) => one_way(&value, text.starts_with(DUPE)),
            _ => value,
        }
    }

    /// Se a palavra seguinte ainda faz parte deste termo, como em `tamanho:> 1 gb`.
    fn goes_on(&self, next: &str) -> bool {
        let is_open = self.text.ends_with([':', '>', '<', '=']) || self.text.ends_with("..");
        let is_unit = || {
            let next = simple(next);
            next.len() == 2 && UNITS.iter().any(|u| u.0 == next)
        };
        match self.what {
            Some(What::Size) => {
                is_open || (self.text.ends_with(|c: char| c.is_ascii_digit()) && is_unit())
            }
            Some(What::Modified) => is_open,
            Some(What::Extension) => self.text.ends_with([':', ';', ',']),
            Some(What::Repeated) => self.text.ends_with([';', ',']),
            _ => false,
        }
    }
}

fn simple(text: &str) -> String {
    String::from_utf8_lossy(&folded(text.as_bytes())).into_owned()
}

/// `nome` ou nada, que quer dizer nome e tamanho, para o menu reconhecer o termo escrito de qualquer jeito. O que não for nenhum dos dois fica como está.
fn one_way(value: &str, is_dupe: bool) -> String {
    let parts = value.split([';', ',']).filter(|part| !part.is_empty());
    let (mut name, mut size) = (false, false);
    for part in parts {
        match part {
            "nome" | "name" => name = true,
            "tamanho" | "size" => size = true,
            _ => return value.to_owned(),
        }
    }
    let way = match (name, size) {
        (true, false) => NAME,
        (false, false) if is_dupe => NAME,
        (false, true) => value,
        _ => "",
    };
    way.to_owned()
}

const NAME: &str = "nome";

/// O que [`Term::value`] diz de um termo de repetidos. Só pelo tamanho não vale: quase todo arquivo pequeno tem outro do mesmo tamanho.
pub fn repeated(value: &str) -> Option<Same> {
    match value {
        "" => Some(Same::NameAndSize),
        NAME => Some(Same::Name),
        _ => None,
    }
}

/// Separa nos espaços e nos `|`, menos dentro das aspas. Um `|` ou um `!` que ainda não tem nada do outro lado não aparece no resultado: a pessoa está no meio da frase.
pub fn split(text: &str) -> Vec<Term> {
    let mut out: Vec<Term> = Vec::new();
    let place = |part: &str| {
        let start = part.as_ptr() as usize - text.as_ptr() as usize;
        start..start + part.len()
    };
    // O que já se sabe do próximo termo: o `|`, o `!` e onde este começou.
    let (mut is_or, mut is_not, mut from) = (false, false, None);
    for (i, piece) in text.split('"').enumerate() {
        if i % 2 == 1 {
            if !piece.is_empty() {
                let place = place(piece);
                out.push(Term {
                    text: piece.to_owned(),
                    what: None,
                    is_not: std::mem::take(&mut is_not),
                    is_or: std::mem::take(&mut is_or),
                    place: from.take().unwrap_or(place.start)..place.end,
                });
            }
            continue;
        }
        let first = out.len();
        for word in piece.split_whitespace() {
            for (at, part) in word.split('|').enumerate() {
                if at > 0 {
                    (is_or, is_not, from) = (!out.is_empty(), false, None);
                }
                let bare = part.trim_start_matches('!');
                let signs = part.len() - bare.len();
                if signs > 0 {
                    from.get_or_insert(place(part).start);
                    is_not ^= signs % 2 == 1;
                }
                if bare.is_empty() {
                    continue;
                }
                let place = place(bare);
                if !is_or
                    && from.is_none()
                    && let Some(last) = out[first..].last_mut()
                    && last.goes_on(bare)
                {
                    last.text.push_str(bare);
                    last.place.end = place.end;
                    continue;
                }
                let start = simple(bare);
                let name = NAMES.iter().find(|n| start.starts_with(n.0));
                out.push(Term {
                    text: bare.to_owned(),
                    what: name.map(|n| n.1),
                    is_not: std::mem::take(&mut is_not),
                    is_or: std::mem::take(&mut is_or),
                    place: from.take().unwrap_or(place.start)..place.end,
                });
            }
        }
    }
    out
}

/// Se é exatamente `term` o que o texto diz sobre `what`. Com `term` vazio, se ele não diz nada.
pub fn says(text: &str, what: What, term: &str) -> bool {
    let values = |text: &str| -> Vec<Option<String>> {
        let terms = split(text);
        let is_or = |at: usize| terms.get(at).is_some_and(|t| t.is_or);
        let found = terms.iter().enumerate().filter(|t| t.1.what == Some(what));
        // Ao contrário, ou com outra opção ao lado, ele já não limita o que a linha do menu limita.
        let is_plain = |at: usize, t: &Term| !t.is_not && !is_or(at) && !is_or(at + 1);
        found
            .map(|(at, t)| is_plain(at, t).then(|| t.value()))
            .collect()
    };
    values(text) == values(term)
}

/// O mesmo texto com `term` no lugar do que ele dizia sobre `what`. Vazio só tira.
pub fn replaced(text: &str, what: What, term: &str) -> String {
    let is_link = |c: char| c == '|' || c.is_whitespace();
    let mut out = String::new();
    let mut at = 0;
    let mut add = |part: &str| {
        let is_apart = out.is_empty() || out.ends_with(' ');
        out.push_str(if is_apart { part.trim_start() } else { part });
    };
    let terms = split(text);
    // Se já ficou algum termo da mesma exigência, os que um `|` liga.
    let mut is_joined = false;
    for (i, old) in terms.iter().enumerate() {
        is_joined &= old.is_or;
        if old.what != Some(what) {
            is_joined = true;
            continue;
        }
        // O `|` que o ligava a um vizinho sai junto com ele.
        let Range { mut start, mut end } = old.place;
        if is_joined {
            start = text[..start].trim_end_matches(is_link).len();
        } else if terms.get(i + 1).is_some_and(|next| next.is_or) {
            end = text.len() - text[end..].trim_start_matches(is_link).len();
        }
        add(&text[at..start]);
        at = end;
    }
    add(&text[at..]);
    let is_quoted = !text.matches('"').count().is_multiple_of(2);
    // Com uma aspa ainda aberta, o termo novo cairia dentro dela.
    if is_quoted && !term.is_empty() {
        out.push('"');
    }
    out.truncate(out.trim_end().len());
    if !is_quoted {
        drop_loose_end(&mut out);
    }
    if !term.is_empty() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(term);
    }
    out
}

/// Tira o `|` e o `!` do fim que não têm nada depois, porque eles passariam a valer para o que fosse escrito ali.
fn drop_loose_end(text: &mut String) {
    let is_edge = |c: char| c == '|' || c == '"' || c.is_whitespace();
    loop {
        text.truncate(
            text.trim_end_matches(|c: char| c == '|' || c.is_whitespace())
                .len(),
        );
        let last = text.rsplit(is_edge).next().unwrap_or_default();
        if last.is_empty() || !last.trim_start_matches('!').is_empty() {
            return;
        }
        text.truncate(text.len() - last.len());
    }
}
/// Um valor escrito, como `10mb` ou `06/2024`.
pub struct Point {
    /// Para comparar com `>` e `<` e para as pontas de uma faixa.
    pub exact: Range<u64>,
    /// Para o valor sozinho.
    pub shown: Range<u64>,
}

/// O que `value` aceita, do primeiro número até antes do segundo. O primeiro `None` quer dizer que não deu para entender, e o de dentro que a pessoa ainda não escreveu o valor.
pub fn between(value: &str, point: impl Fn(&str) -> Option<Point>) -> Option<Option<Range<u64>>> {
    if let Some((from, to)) = value.split_once("..") {
        let read = |text: &str| match text {
            "" => Some(None),
            text => point(text).map(|p| Some(p.exact)),
        };
        return Some(match (read(from)?, read(to)?) {
            (None, None) => None,
            (Some(from), None) => Some(from.start..u64::MAX),
            (None, Some(to)) => Some(0..to.end),
            (Some(a), Some(b)) => Some(a.start.min(b.start)..a.end.max(b.end)),
        });
    }
    let rest = value.trim_start_matches(['>', '<', '=']);
    let sign = &value[..value.len() - rest.len()];
    if !["", "=", ">", ">=", "<", "<="].contains(&sign) {
        return None;
    }
    if rest.is_empty() {
        return Some(None);
    }
    let Point { exact, shown } = point(rest)?;
    Some(Some(match sign {
        ">" => exact.end..u64::MAX,
        ">=" => exact.start..u64::MAX,
        "<" => 0..exact.start,
        "<=" => 0..exact.end,
        "=" => exact,
        _ => shown,
    }))
}

/// Os algarismos, e quantos deles vêm depois da vírgula. Um separador seguido de três algarismos é de milhar, como a lista mostra.
pub fn number(text: &str) -> Option<(u64, u32)> {
    let groups: Vec<&str> = text
        .trim_end_matches(['.', ','])
        .split(['.', ','])
        .collect();
    let is_plain = |g: &&str| !g.is_empty() && g.bytes().all(|b| b.is_ascii_digit());
    if !groups.iter().all(is_plain) {
        return None;
    }
    let has_thousands =
        groups[0] != "0" && groups[0].len() <= 3 && groups[1..].iter().all(|g| g.len() == 3);
    let decimals = match groups[..] {
        [_] => 0,
        _ if has_thousands => 0,
        [_, decimals] => decimals.len() as u32,
        _ => return None,
    };
    Some((groups.concat().parse().ok()?, decimals))
}

fn size(text: &str) -> Option<Point> {
    let at = text.find(|c: char| c.is_alphabetic());
    let (digits, unit) = text.split_at(at.unwrap_or(text.len()));
    let unit = UNITS.iter().find(|u| u.0 == unit)?.1 as u128;
    let (digits, decimals) = number(digits)?;
    let scale = 10u128.checked_pow(decimals)?;
    let short = |n: u128| u64::try_from(n).unwrap_or(u64::MAX);
    let value = digits as u128 * unit / scale;
    // Meia casa para cada lado: `10mb` acha tudo o que, arredondado, é 10 MB.
    let half = unit / scale / 2;
    let exact = short(value)..short(value + 1);
    Some(Point {
        shown: if half == 0 {
            exact.clone()
        } else {
            short(value.saturating_sub(half))..short(value + half)
        },
        exact,
    })
}

fn days(text: &str, calendar: &Calendar) -> Option<Range<Day>> {
    let today = calendar.today;
    let (this_year, this_month, _) = calendar::date(today);
    match text {
        "hoje" | "today" => return Some(today..today + 1),
        "ontem" | "yesterday" => return Some(today - 1..today),
        "semana" | "week" => return Some(calendar.week(today)),
        "mes" | "month" => return calendar::month(this_year, this_month),
        "ano" | "year" => return calendar::year(this_year),
        _ => {}
    }
    if let Some(at) = text.find(|c: char| c.is_ascii_alphabetic()) {
        let (count, unit) = text.split_at(at);
        let count: Day = count.parse::<u16>().ok().filter(|n| *n > 0)?.into();
        let is_days = ["d", "dia", "dias", "day", "days"].contains(&unit);
        return is_days.then_some(today + 1 - count..today + 1);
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
    let one = |day: Option<Day>| day.map(|d| d..d + 1);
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
            let years = (this_year - 8..=this_year).rev();
            let mut found = years.filter_map(|y| calendar::day(y, month, day));
            one(found.find(|d| *d <= today))
        }
        _ => None,
    }
}

/// As extensões pedidas, separadas por `;` ou por vírgula. A resposta segue a de [`sizes`].
pub fn extensions(value: &str) -> Option<Option<Vec<Pattern>>> {
    let bare = |text| {
        let after = ["*.", "."]
            .iter()
            .find_map(|dot| str::strip_prefix(text, dot));
        after.unwrap_or(text)
    };
    let parts = value.split([';', ',']).map(bare).filter(|e| !e.is_empty());
    let parts: Vec<&str> = parts.collect();
    // Extensão é só o que vem depois do último ponto: `tar.gz` nunca acharia nada.
    if parts
        .iter()
        .any(|e| e.contains(['.', '\\', '/', ':', '<', '>', '=']))
    {
        return None;
    }
    let found = parts.into_iter().map(Pattern::new).collect();
    Some(Some(found).filter(|found: &Vec<Pattern>| !found.is_empty()))
}

/// Os limites de tamanho, em bytes. `None` se não deu para entender, e `Some(None)` se ainda falta o valor.
pub fn sizes(value: &str) -> Option<Option<Range<u64>>> {
    between(value, size)
}

/// Os limites de data, em segundos desde 1970. Zero fica sempre de fora, porque quer dizer que o disco não tem a data.
pub fn dates(value: &str, calendar: &Calendar) -> Option<Option<Range<u64>>> {
    let point = |text: &str| {
        let exact = calendar.seconds(days(text, calendar)?);
        Some(Point {
            shown: exact.clone(),
            exact,
        })
    };
    let limits = between(value, point)?;
    Some(limits.map(|l| l.start.max(1)..l.end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::Habits;

    const KB: u64 = 1 << 10;
    const MB: u64 = 1 << 20;
    const GB: u64 = 1 << 30;
    const MAX: u64 = u64::MAX;

    #[test]
    fn tamanhos_escritos_de_varios_jeitos() {
        let cases = [
            (">1gb", GB + 1..MAX),
            (">=1gb", GB..MAX),
            ("<1mb", 0..MB),
            ("<=1mb", 0..MB + 1),
            ("=1mb", MB..MB + 1),
            ("0", 0..1),
            ("500", 500..501),
            ("500b", 500..501),
            (">1,5g", GB * 3 / 2 + 1..MAX),
            (">1.5gb", GB * 3 / 2 + 1..MAX),
            (">0.125kb", 129..MAX),
            (">1.000kb", 1000 * KB + 1..MAX),
            (">1,048,576", MB + 1..MAX),
            ("1mb..5mb", MB..5 * MB + 1),
            ("5mb..1mb", MB..5 * MB + 1),
            ("1.5mb..2mb", MB * 3 / 2..2 * MB + 1),
            ("1mb..", MB..MAX),
            ("..5kb", 0..5 * KB + 1),
            (">9999999999tb", MAX..MAX),
            // Sozinho, vale o que a coluna mostraria.
            ("10mb", 10 * MB - MB / 2..10 * MB + MB / 2),
            ("0kb", 0..KB / 2),
            // Enquanto a pessoa ainda digita o número.
            (">1.", 2..MAX),
        ];
        for (text, wanted) in cases {
            assert_eq!(sizes(text), Some(Some(wanted)), "{text}");
        }
        for text in ["", ">", "<=", ".."] {
            assert_eq!(sizes(text), Some(None), "{text}");
        }
        for text in [
            "abc",
            ">1xb",
            "1mbb",
            "><1",
            "=>1",
            "-1",
            "1..x",
            "1,2,3",
            ">1mb..2mb",
            "mb",
            "1 0",
        ] {
            assert_eq!(sizes(text), None, "{text}");
        }
    }

    /// Segunda-feira, 28/12/2026, em Greenwich.
    fn calendar(month_first: bool) -> Calendar {
        let habits = Habits {
            month_first,
            week_start: 6,
        };
        let today = calendar::day(2026, 12, 28).unwrap();
        Calendar::fixed(today, habits, |t| (t / 86_400) as Day)
    }

    fn at(year: i64, month: i64, day: i64) -> u64 {
        calendar::day(year, month, day).unwrap() as u64 * 86_400
    }

    #[test]
    fn datas_escritas_de_varios_jeitos() {
        let tomorrow = at(2026, 12, 29);
        let june = at(2024, 6, 1)..at(2024, 7, 1);
        let one = at(2024, 6, 15)..at(2024, 6, 16);
        let cases = [
            ("hoje", at(2026, 12, 28)..tomorrow),
            ("yesterday", at(2026, 12, 27)..at(2026, 12, 28)),
            ("semana", at(2026, 12, 27)..at(2027, 1, 3)),
            ("mes", at(2026, 12, 1)..at(2027, 1, 1)),
            ("year", at(2026, 1, 1)..at(2027, 1, 1)),
            ("1dia", at(2026, 12, 28)..tomorrow),
            ("7dias", at(2026, 12, 22)..tomorrow),
            ("30d", at(2026, 11, 29)..tomorrow),
            ("<30days", 1..at(2026, 11, 29)),
            ("2024", at(2024, 1, 1)..at(2025, 1, 1)),
            ("06/2024", june.clone()),
            ("6/2024", june.clone()),
            ("2024-06", june.clone()),
            ("2024-06-15", one.clone()),
            ("15/06/2024", one.clone()),
            ("15.6.2024", one.clone()),
            ("15/06/24", one.clone()),
            ("15/06/99", at(1999, 6, 15)..at(1999, 6, 16)),
            ("15/06/", at(2026, 6, 15)..at(2026, 6, 16)),
            ("28/12", at(2026, 12, 28)..tomorrow),
            ("29/12", at(2025, 12, 29)..at(2025, 12, 30)),
            ("29/02", at(2024, 2, 29)..at(2024, 3, 1)),
            (">2024", at(2025, 1, 1)..MAX),
            (">=2024", at(2024, 1, 1)..MAX),
            ("<2024", 1..at(2024, 1, 1)),
            ("<=06/2024", 1..at(2024, 7, 1)),
            ("2024..2025", at(2024, 1, 1)..at(2026, 1, 1)),
            ("06/2024..", at(2024, 6, 1)..MAX),
            ("..15.06.2024", 1..at(2024, 6, 16)),
        ];
        for (text, wanted) in cases {
            let found = dates(text, &calendar(false));
            assert_eq!(found, Some(Some(wanted)), "{text}");
        }
        // Antes de 1970 o índice não tem data nenhuma.
        let old = dates("1960", &calendar(false)).flatten();
        assert!(old.unwrap().is_empty());
        for text in ["", ">=", ".."] {
            assert_eq!(dates(text, &calendar(false)), Some(None), "{text}");
        }
        for text in [
            "amanha",
            "5",
            "31/02/2024",
            "13/2024",
            "2024-13",
            "20245",
            "1/2/3/4",
            "0dias",
            "7x",
            "06/15/2024",
            "//",
            "+5/06/2024",
            "2024/6/2024",
            "15/06/202",
        ] {
            assert_eq!(dates(text, &calendar(false)), None, "{text}");
        }
    }

    #[test]
    fn dia_e_mes_seguem_a_regiao() {
        let first = |text, month_first| {
            let found = dates(text, &calendar(month_first));
            found.unwrap().unwrap().start
        };
        assert_eq!(first("06/07/2024", false), at(2024, 7, 6));
        assert_eq!(first("06/07/2024", true), at(2024, 6, 7));
        assert_eq!(first("06/07", true), at(2026, 6, 7));
        // Com o ano na frente não há dúvida.
        assert_eq!(first("2024-07-06", true), at(2024, 7, 6));
    }

    fn texts(text: &str) -> Vec<(String, Option<What>)> {
        split(text).into_iter().map(|t| (t.text, t.what)).collect()
    }

    #[test]
    fn termos_se_juntam_ate_o_valor_acabar() {
        let one = |text: &str, what| vec![(text.to_owned(), what)];
        let size = Some(What::Size);
        for text in [
            "tamanho:>1gb",
            "tamanho: >1gb",
            "tamanho:> 1gb",
            "tamanho: > 1 gb",
        ] {
            assert_eq!(texts(text), one("tamanho:>1gb", size), "{text}");
        }
        assert_eq!(texts("SIZE:1 MB"), one("SIZE:1MB", size));
        assert_eq!(texts("data: hoje"), one("data:hoje", Some(What::Modified)));
        let two = |a: &str, what, b: &str| vec![(a.to_owned(), what), (b.to_owned(), None)];
        assert_eq!(texts("tamanho:>1 a"), two("tamanho:>1", size, "a"));
        assert_eq!(texts("tamanho:>1gb gb"), two("tamanho:>1gb", size, "gb"));
        assert_eq!(texts("tamanho: \"mb\""), two("tamanho:", size, "mb"));
        assert_eq!(
            texts("arquivo: contrato"),
            two("arquivo:", Some(What::Files), "contrato")
        );
        // Entre aspas é nome, e um disco continua sendo um disco.
        assert_eq!(texts("\"data:hoje  x\""), one("data:hoje  x", None));
        assert_eq!(texts("d: a"), two("d:", None, "a"));
        assert_eq!(split("Data:Mês")[0].value(), "mes");
        assert_eq!(texts("  "), []);
        let list = Some(What::Extension);
        assert_eq!(texts("ext: jpg; png"), one("ext:jpg;png", list));
        assert_eq!(texts("Extensão:PDF a"), two("Extensão:PDF", list, "a"));
        assert_eq!(texts("tamanho: !a"), two("tamanho:", size, "a"));
        assert_eq!(texts("tamanho:|1"), two("tamanho:", size, "1"));
    }

    /// Os termos como ficariam escritos do jeito mais simples, com tudo separado por espaços.
    fn read(text: &str) -> String {
        let show = |t: Term| {
            let (or, not) = (
                if t.is_or { "| " } else { "" },
                if t.is_not { "!" } else { "" },
            );
            format!("{or}{not}{}", t.text)
        };
        split(text)
            .into_iter()
            .map(show)
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn opcoes_e_negacao_em_qualquer_espacamento() {
        for (text, wanted) in [
            ("a|b", "a | b"),
            ("a |b| c", "a | b | c"),
            ("a b|\"c d\" e", "a b | c d e"),
            ("\"a|b\" !c", "a|b !c"),
            ("!a|!b", "!a | !b"),
            ("!\"a b\"", "!a b"),
            ("! a", "!a"),
            ("!!a", "a"),
            ("!!!a", "!a"),
            // No meio do nome ele é só uma letra.
            ("oi! a!b", "oi! a!b"),
            ("\"!a\"", "!a"),
            // A pessoa ainda não terminou de escrever.
            ("a|", "a"),
            ("a !", "a"),
            ("a | !", "a"),
            ("|a", "a"),
            ("a||b", "a | b"),
            ("! | a", "a"),
            ("|", ""),
        ] {
            assert_eq!(read(text), wanted, "{text}");
        }
        assert!(!split("\"!a\"")[0].is_not);
        assert_eq!(split("!Tamanho:>1GB|x")[0].value(), ">1gb");
    }

    #[test]
    fn extensoes_escritas_de_varios_jeitos() {
        let found = |text: &str| -> Option<Vec<Pattern>> { extensions(text).unwrap() };
        let made = |list: &[&str]| Some(list.iter().map(|e| Pattern::new(e)).collect());
        assert_eq!(found("jpg"), made(&["jpg"]));
        assert_eq!(found(".jpg;png,*.gif;"), made(&["jpg", "png", "gif"]));
        assert_eq!(found("doc*"), made(&["doc*"]));
        for text in ["", ";", ".", "*."] {
            assert_eq!(extensions(text), Some(None), "{text}");
        }
        for text in ["tar.gz", "a\\b", "jpg;c:", ">1"] {
            assert_eq!(extensions(text), None, "{text}");
        }
    }

    #[test]
    fn repetidos_escritos_de_varios_jeitos() {
        let read = |text: &str| {
            let terms = split(text);
            assert_eq!(terms.len(), 1, "{text}");
            assert_eq!(terms[0].what, Some(What::Repeated), "{text}");
            repeated(&terms[0].value())
        };
        for text in [
            "repetidos:",
            "Repeated:",
            "repetidos:nome;tamanho",
            "repetidos:nome; tamanho",
            "dupe:name;size",
            "dupe:SIZE,name",
        ] {
            assert_eq!(read(text), Some(Same::NameAndSize), "{text}");
        }
        for text in ["dupe:", "dupe:name", "repetidos:nome", "repetidos:nome;"] {
            assert_eq!(read(text), Some(Same::Name), "{text}");
        }
        for text in ["repetidos:foto", "dupe:size", "repetidos:data;nome"] {
            assert_eq!(read(text), None, "{text}");
        }
        // O nome procurado vem depois do espaço, sem se juntar a ele.
        let what = Some(What::Repeated);
        assert_eq!(
            texts("repetidos: foto"),
            [("repetidos:".to_owned(), what), ("foto".to_owned(), None)]
        );
        assert!(says(
            "a dupe:name;size",
            What::Repeated,
            "repetidos:nome;tamanho"
        ));
        assert!(!says("a dupe:", What::Repeated, "repetidos:"));
        assert_eq!(replaced("a repetidos: b", What::Repeated, ""), "a b");
    }

    #[test]
    fn o_que_o_texto_ja_diz() {
        let size = |text, term| says(text, What::Size, term);
        assert!(size("a SIZE: > 1 GB", "tamanho:>1gb"));
        assert!(size("a data:hoje", ""));
        assert!(!size("a", "tamanho:0"));
        assert!(!size("tamanho:0", ""));
        assert!(!size("tamanho:>1gb tamanho:<2gb", "tamanho:>1gb"));
        assert!(!size("\"tamanho:0\"", "tamanho:0"));
        assert!(says("data:mes", What::Modified, "data:mês"));
        for text in ["!tamanho:0", "tamanho:0|a", "a | tamanho:0"] {
            assert!(!size(text, "tamanho:0") && !size(text, ""), "{text}");
        }
        assert!(size("a|b tamanho:0 !c", "tamanho:0"));
    }

    #[test]
    fn trocar_um_termo_preserva_o_resto() {
        let size = |text, term| replaced(text, What::Size, term);
        assert_eq!(size("", "tamanho:0"), "tamanho:0");
        assert_eq!(size("foto", "tamanho:0"), "foto tamanho:0");
        assert_eq!(size("a tamanho:> 1 gb b", "size:0"), "a b size:0");
        assert_eq!(size("size:1mb a tamanho:2mb", ""), "a");
        assert_eq!(size("a data:hoje", "tamanho:0"), "a data:hoje tamanho:0");
        assert_eq!(size("\"x  y\" size:1", ""), "\"x  y\"");
        assert_eq!(size("\"nota fis", "size:0"), "\"nota fis\" size:0");
        assert_eq!(size("ação size:1 é", "size:2"), "ação é size:2");
        // O termo do menu sempre limita a busca, sem herdar um `!` ou um `|` que era do antigo.
        assert_eq!(size("a !size:1 b", "size:2"), "a b size:2");
        assert_eq!(size("a | size:1", "size:2"), "a size:2");
        assert_eq!(size("size:1|a", "size:2"), "a size:2");
        assert_eq!(size("a|size:1|b c", "size:2"), "a|b c size:2");
        assert_eq!(size("size:1 | size:3 | b", ""), "b");
        assert_eq!(size("a size:1 | size:3 | b", ""), "a b");
        assert_eq!(size("a | size:1 | size:3 b", ""), "a b");
        assert_eq!(size("a | ! size:1", ""), "a");
        // Nem um que ficou solto no fim.
        assert_eq!(size("a |", "size:2"), "a size:2");
        assert_eq!(size("\"a\" !", "size:2"), "\"a\" size:2");
        assert_eq!(size("oi!", "size:2"), "oi! size:2");
        assert_eq!(size("\"a |", "size:2"), "\"a |\" size:2");
    }
}
