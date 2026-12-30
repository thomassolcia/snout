//! The pages of the browser search, and the same list for other programs.
//!
//! There is no program inside them: what you see comes out ready from here, and each click is another page.

use super::http::encoded;
use crate::build::EPOCH;
use crate::format::Local;
use crate::how::{Manner, Manners};
use crate::kind::Kind;
use crate::palette::{DARK, LIGHT, Palette, rgb};
use crate::protocol::Row;
use crate::search::Order;
use crate::sheet::json;
use crate::slash::{IS_UNIX, SLASH};
use crate::text::{Text, plain};
use std::fmt::Write;

/// What the user asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub text: String,
    pub manners: Manners,
    /// Counting from 1, in the order of the window's filters. Zero is everything.
    pub filter: usize,
    pub order: Order,
    pub is_descending: bool,
    pub first: u32,
    pub count: u32,
}

/// What was found, or why there is no list.
pub struct List {
    pub total: u32,
    pub space: u64,
    pub rows: Vec<Row>,
}

pub fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            '\'' => out += "&#39;",
            // A name with characters that reverse the writing direction would pass for another.
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => out.push('\u{fffd}'),
            letter if letter.is_control() => out.push('\u{fffd}'),
            letter => out.push(letter),
        }
    }
    out
}

fn frame(t: &Text, title: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n\
        <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
        <title>{}</title>\n<link rel=\"stylesheet\" href=\"/style.css\">\n</head>\n\
        <body>\n{body}</body>\n</html>\n",
        t.web_language,
        escaped(title)
    )
}

/// A page that only says one thing.
pub fn note(t: &Text, line: &str) -> String {
    let line = escaped(line);
    let body = format!("<main class=\"aviso\"><h1>Snout</h1><p>{line}</p></main>\n");
    frame(t, "Snout", &body)
}

pub fn login(t: &Text, trouble: Option<&str>) -> String {
    let trouble = trouble.map_or_else(String::new, |line| {
        format!("<p role=\"alert\">{}</p>", escaped(line))
    });
    let body = format!(
        "<main class=\"aviso\"><h1>Snout</h1>\n<form method=\"post\" action=\"/entrar\">\n\
        <label for=\"senha\">{}</label>\n\
        <input id=\"senha\" name=\"senha\" type=\"password\" autocomplete=\"current-password\" required autofocus>\n\
        <button>{}</button>\n</form>{trouble}</main>\n",
        t.web_password, t.web_enter
    );
    frame(t, "Snout", &body)
}

/// The address of this search with something changed.
fn link(wish: &Wish) -> String {
    let mut out = format!("/?q={}", encoded(&wish.text));
    for manner in wish.manners.each() {
        _ = write!(out, "&{}=1", manner_name(manner)[0]);
    }
    if wish.filter > 0 {
        _ = write!(out, "&filter={}", wish.filter);
    }
    if (wish.order, wish.is_descending) != (Order::Name, false) {
        let way = !wish.is_descending as u8;
        _ = write!(out, "&sort={}&ascending={way}", order_name(wish.order));
    }
    if wish.first > 0 {
        _ = write!(out, "&offset={}", wish.first);
    }
    escaped(&out)
}

/// What turns on each way of comparing in the address, spelled out and with one letter. They are also those of Everything's server.
pub fn manner_name(manner: Manner) -> [&'static str; 2] {
    match manner {
        Manner::Case => ["case", "i"],
        Manner::Accents => ["diacritics", "m"],
        Manner::Words => ["wholeword", "w"],
        Manner::Path => ["path", "p"],
        Manner::Regex => ["regex", "r"],
    }
}

/// The names Everything's server uses.
fn order_name(order: Order) -> &'static str {
    match order {
        Order::Name => "name",
        Order::Path => "path",
        Order::Size => "size",
        Order::Modified => "date_modified",
        Order::Extension => "extension",
        Order::Kind => "type",
        Order::Created => "date_created",
        Order::Accessed => "date_accessed",
        Order::Attributes => "attributes",
        Order::Seen => "date_recently_changed",
    }
}

pub fn order_of(name: &str) -> Option<Order> {
    Order::ALL.into_iter().find(|o| order_name(*o) == name)
}

/// The heading of a column, which sorts by it. Clicking again reverses.
fn head(t: &Text, wish: &Wish, at: usize, order: Order) -> String {
    let is_this = wish.order == order;
    let usual = matches!(order, Order::Size | Order::Modified);
    let next = Wish {
        order,
        is_descending: if is_this { !wish.is_descending } else { usual },
        first: 0,
        ..wish.clone()
    };
    let (sort, sign) = match (is_this, wish.is_descending) {
        (false, _) => ("", ""),
        (_, false) => (" aria-sort=\"ascending\"", " ↑"),
        (_, true) => (" aria-sort=\"descending\"", " ↓"),
    };
    let class = ["nome", "pasta", "", "numero", "data"][at];
    let title = escaped(&plain(t.columns[at]));
    let link = link(&next);
    format!("<th class=\"{class}\"{sort}><a href=\"{link}\">{title}{sign}</a></th>")
}

/// What shows in place of a name or a folder. On Linux the one with no name is the root.
fn shown(raw: &[u8]) -> String {
    if IS_UNIX && raw.is_empty() {
        return SLASH.to_string();
    }
    String::from_utf8_lossy(raw).into_owned()
}

/// The address of what is inside a folder. `None` if a search can't say which one it is: on Linux the name may have quotes, which would end the stretch it is written in, an asterisk, which would stand for any other, or not even be a text.
fn inside(wish: &Wish, path: &[u8]) -> Option<String> {
    let is_plain = |path: &str| !path.contains(['"', '*', '?']);
    if IS_UNIX && !str::from_utf8(path).is_ok_and(is_plain) {
        return None;
    }
    let path = String::from_utf8_lossy(path);
    let wish = Wish {
        text: format!("\"{}{SLASH}\"", path.trim_end_matches(SLASH)),
        filter: 0,
        first: 0,
        ..wish.clone()
    };
    Some(link(&wish))
}

fn line(wish: &Wish, row: &Row) -> String {
    let local = Local::current();
    let (name, folder) = (escaped(&shown(&row.name)), escaped(&shown(&row.folder)));
    let mut out = String::from("<tr><td class=\"nome\">");
    // A folder shows what is inside it, and what isn't a folder doesn't open: no file goes out from here.
    match inside(wish, &row.path()).filter(|_| row.is_dir) {
        Some(link) => _ = write!(out, "<a href=\"{link}\">{name}</a>"),
        None => out += &name,
    }
    out += "</td><td class=\"pasta\">";
    if !folder.is_empty() {
        // The long path is cut off in the column, and whole only with the mouse over it.
        _ = match inside(wish, &row.folder) {
            Some(link) => write!(out, "<a href=\"{link}\" title=\"{folder}\">{folder}</a>"),
            None => write!(out, "<span title=\"{folder}\">{folder}</span>"),
        };
    }
    _ = writeln!(
        out,
        "</td><td class=\"numero\">{}</td><td class=\"data\">{}</td></tr>",
        local.size(row.size),
        local.date(row.modified)
    );
    out
}

/// The search and what it found, or the notice of why there is no list.
pub fn search(t: &Text, wish: &Wish, list: Result<&List, &str>, has_lock: bool) -> String {
    let mut body = String::from("<header><form action=\"/\" role=\"search\">\n");
    _ = write!(
        body,
        "<input name=\"q\" type=\"search\" value=\"{}\" placeholder=\"{}\" aria-label=\"{}\" autofocus>\n<select name=\"filter\" aria-label=\"{}\">",
        escaped(&wish.text),
        t.hint,
        t.hint,
        plain(t.filter)
    );
    for (at, name) in t.filters.iter().enumerate() {
        let chosen = if at == wish.filter { " selected" } else { "" };
        let name = escaped(&plain(name));
        _ = write!(body, "<option value=\"{at}\"{chosen}>{name}</option>");
    }
    body += "</select>\n";
    for manner in wish.manners.each() {
        let name = manner_name(manner)[0];
        _ = writeln!(body, "<input type=\"hidden\" name=\"{name}\" value=\"1\">");
    }
    _ = write!(body, "<button>{}</button>\n</form>", t.web_search);
    if has_lock {
        _ = write!(
            body,
            "<form method=\"post\" action=\"/sair\"><button class=\"fraco\">{}</button></form>",
            t.web_leave
        );
    }
    body += "</header>\n<main>\n";
    match list {
        Err(line) => _ = writeln!(body, "<p role=\"alert\">{}</p>", escaped(line)),
        Ok(list) if list.total == 0 => _ = writeln!(body, "<p>{}</p>", t.nothing),
        Ok(list) => {
            let local = Local::current();
            let items = if list.total == 1 { t.item } else { t.items };
            let count = local.count(list.total.into());
            _ = write!(
                body,
                "<p>{count} {items} · {}</p>\n<table>\n<thead><tr>",
                local.size(list.space)
            );
            for (at, order) in [
                (0, Order::Name),
                (1, Order::Path),
                (3, Order::Size),
                (4, Order::Modified),
            ] {
                body += &head(t, wish, at, order);
            }
            body += "</tr></thead>\n<tbody>\n";
            for row in &list.rows {
                body += &line(wish, row);
            }
            body += "</tbody>\n</table>\n<nav>";
            let mut turn = |first: u32, label: &str| {
                let place = Wish {
                    first,
                    ..wish.clone()
                };
                _ = write!(body, "<a href=\"{}\">{label}</a>", link(&place));
            };
            if wish.first > 0 {
                turn(wish.first.saturating_sub(wish.count), t.web_previous);
            }
            let next = wish.first.saturating_add(wish.count);
            if next < list.total {
                turn(next, t.web_next);
            }
            body += "</nav>\n";
        }
    }
    body += "</main>\n";
    let title = if wish.text.is_empty() {
        "Snout".to_owned()
    } else {
        format!("{} - Snout", wish.text)
    };
    frame(t, &title, &body)
}

/// The list with the names and formats of Everything's server, for what already talks to it: size and date go as text, and the date counts in steps of 100 nanoseconds since 1601.
pub fn data(list: &List) -> String {
    let mut out = format!("{{\"totalResults\":{},\"results\":[", list.total);
    for (at, row) in list.rows.iter().enumerate() {
        let text = |raw: &[u8]| json(&String::from_utf8_lossy(raw), true);
        let kind = if row.is_dir { "folder" } else { "file" };
        let date = match row.modified {
            0 => String::new(),
            at => ((at as u64 + EPOCH) * 10_000_000).to_string(),
        };
        let comma = if at > 0 { "," } else { "" };
        _ = write!(
            out,
            "{comma}{{\"type\":\"{kind}\",\"name\":{},\"path\":{},\"size\":\"{}\",\"date_modified\":\"{date}\"}}",
            text(&row.name),
            text(&row.folder),
            row.size
        );
    }
    out + "]}"
}

pub fn trouble(line: &str) -> String {
    format!("{{\"error\":{}}}", json(line, true))
}

/// The filter with this number. `None` if it doesn't exist.
pub fn kind(filter: usize) -> Option<Option<Kind>> {
    match filter {
        0 => Some(None),
        at => Kind::ALL.get(at - 1).map(|kind| Some(*kind)),
    }
}

/// The window's colors, in light and dark.
fn colors(p: &Palette) -> String {
    let all = [
        ("fundo", p.back),
        ("campo", p.field),
        ("texto", p.text),
        ("fraco", p.muted),
        ("linha", p.line),
        ("destaque", p.accent),
        ("botao", p.button),
        ("no-botao", p.on_button),
        ("sobre", p.hover),
    ];
    // Swapping the order again undoes it, and the page writes red first on any system.
    let hex = |color: u32| format!("#{:06x}", rgb(color));
    let all = all.map(|(name, color)| format!("--{name}:{};", hex(color)));
    all.concat()
}

pub fn style() -> String {
    format!(
        ":root{{color-scheme:light dark;{}}}\n@media(prefers-color-scheme:dark){{:root{{{}}}}}\n{}",
        colors(&LIGHT),
        colors(&DARK),
        include_str!("style.css")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slash::test::way;
    use crate::text::BOTH;

    fn wish(text: &str) -> Wish {
        Wish {
            text: text.into(),
            manners: Manners::NONE,
            filter: 0,
            order: Order::Name,
            is_descending: false,
            first: 0,
            count: 2,
        }
    }

    fn list() -> List {
        let row = |name: &str, folder: &str, is_dir| Row {
            is_dir,
            name: name.into(),
            folder: way(folder).into(),
            size: 1536,
            modified: 1_718_452_800,
            ..Default::default()
        };
        List {
            total: 5,
            space: 9,
            rows: vec![
                row("<b>\"a\"&.txt", r"C:\x", false),
                row("fotos", r"C:\x", true),
            ],
        }
    }

    #[test]
    fn file_name_does_not_become_page() {
        for t in BOTH {
            let evil = "\"><script>alert(1)</script>";
            let page = search(t, &wish(evil), Ok(&list()), true);
            assert!(!page.contains("<script") && !page.contains("<b>"), "{page}");
            assert!(page.contains("&lt;b&gt;&quot;a&quot;&amp;.txt"));
            let page = search(t, &wish("a"), Err(evil), false) + &note(t, evil);
            assert!(!page.contains("<script"));
            assert!(!login(t, Some(evil)).contains("<script"));
        }
        assert_eq!(escaped("a\u{202e}gpj.exe\n"), "a\u{fffd}gpj.exe\u{fffd}");
    }

    #[test]
    fn only_folders_lead_somewhere() {
        let page = search(BOTH[0], &wish("x"), Ok(&list()), false);
        // The folder name, and the place of each of the two.
        assert_eq!(page.matches("<td class=\"nome\"><a ").count(), 1);
        let inside = format!("\"/?q={}\"", encoded(&way(r#""C:\x\fotos\""#)));
        assert!(page.contains(&inside), "{page}");
        assert!(!page.contains("/sair") && !page.contains("offset=0"));
    }

    /// On Linux a name accepts almost everything, and the root has no name at all.
    #[cfg(any(unix, snout_unix))]
    #[test]
    fn linux_folder_is_a_link_only_if_search_understands_it() {
        let row = |name: &[u8], folder: &str| Row {
            is_dir: true,
            name: name.into(),
            folder: folder.into(),
            ..Default::default()
        };
        let line = |row| line(&wish("x"), &row);
        let to = |text: &str| format!("<a href=\"/?q={}\"", encoded(&format!("\"{text}\"")));
        let etc = line(row(b"etc", ""));
        assert!(etc.contains(&to("/etc/")), "{etc}");
        assert!(etc.contains(&format!("{} title=\"/\">/</a>", to("/"))));
        assert!(line(row(b"", "")).contains(&format!("{}>/</a>", to("/"))));
        let odd = line(row(br"C:\x (1)", "/a"));
        assert!(odd.contains(&to(r"/a/C:\x (1)/")), "{odd}");
        for name in [&b"a\"b"[..], b"a*b", b"a?b", b"latin-\xE9"] {
            let line = line(row(name, "/a"));
            assert_eq!(line.matches("<a ").count(), 1, "{line}");
        }
        let inside = line(row(b"b", "/a\"<i>"));
        assert!(
            !inside.contains("<a ") && !inside.contains("<i>"),
            "{inside}"
        );
    }

    #[test]
    fn pages_go_back_and_forth_with_the_same_search() {
        let at = |first| {
            let wish = Wish {
                first,
                filter: 3,
                order: Order::Size,
                is_descending: true,
                ..wish("x")
            };
            search(BOTH[0], &wish, Ok(&list()), false)
        };
        let same = "/?q=x&amp;filter=3&amp;sort=size&amp;ascending=0";
        let (first, middle, last) = (at(0), at(2), at(4));
        assert!(first.contains(&format!("{same}&amp;offset=2\"")));
        assert!(!first.contains(BOTH[0].web_previous));
        assert!(middle.contains(&format!("\"{same}\"")));
        assert!(middle.contains(&format!("{same}&amp;offset=4\"")));
        assert!(!last.contains(BOTH[0].web_next));
        // The column in use reverses, and the others start the usual way.
        assert!(first.contains("sort=size&amp;ascending=1\">"), "{first}");
        assert!(first.contains("sort=date_modified&amp;ascending=0"));
    }

    #[test]
    fn way_of_comparing_carries_to_links_and_next_search() {
        let manners = Manners::NONE.toggled(Manner::Case).toggled(Manner::Path);
        let wish = Wish {
            manners,
            ..wish("x")
        };
        let page = search(BOTH[0], &wish, Ok(&list()), false);
        assert!(page.contains("/?q=x&amp;case=1&amp;path=1&amp;offset=2\""));
        for name in ["case", "path"] {
            let kept = format!("<input type=\"hidden\" name=\"{name}\" value=\"1\">");
            assert!(page.contains(&kept), "{page}");
        }
        assert!(!page.contains("regex"));
    }

    #[test]
    fn data_comes_out_like_everythings() {
        let text = data(&list());
        assert!(text.starts_with("{\"totalResults\":5,\"results\":[{\"type\":\"file\","));
        let path = json(&way(r"C:\x"), true);
        let about =
            format!(r#""path":{path},"size":"1536","date_modified":"133629264000000000"}}"#);
        assert!(text.contains(&about), "{text}");
        assert!(text.contains(",{\"type\":\"folder\",\"name\":\"fotos\""));
        assert_eq!(trouble("a\"b"), "{\"error\":\"a\\\"b\"}");
    }

    #[test]
    fn filters_and_orders_have_number_and_name() {
        assert_eq!(kind(0), Some(None));
        assert_eq!(kind(1), Some(Some(Kind::Folder)));
        assert_eq!(kind(99), None);
        for order in Order::ALL {
            assert_eq!(order_of(order_name(order)), Some(order));
        }
        assert_eq!(order_of("nada"), None);
    }

    #[test]
    fn colors_come_from_the_theme() {
        let style = style();
        assert!(style.contains("--fundo:#fbf9f5;") && style.contains("--fundo:#1b1a18;"));
        // Sizes and colors written in the style sheet would be another program's.
        assert!(!include_str!("style.css").contains('#'));
    }
}
