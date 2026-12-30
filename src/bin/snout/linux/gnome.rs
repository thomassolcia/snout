//! The shortcut that opens Snout on GNOME.
//!
//! GNOME opens any program with a shortcut, and such a shortcut costs no memory at all: there is no Snout process waiting. It shows up in Settings, under Keyboard, along with the ones the user created, and can be changed from there too.

use super::actions::find;
use super::combo::Combo;
use std::process::{Command, Stdio};

const KEYS: &str = "org.gnome.settings-daemon.plugins.media-keys";
const LIST: &str = "custom-keybindings";
const ONE: &str = "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";
const OURS: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/snout/";
/// Where GNOME itself keeps its shortcuts.
const OTHERS: [&str; 5] = [
    "org.gnome.desktop.wm.keybindings",
    "org.gnome.mutter.keybindings",
    "org.gnome.mutter.wayland.keybindings",
    "org.gnome.shell.keybindings",
    KEYS,
];

/// Whether this session is GNOME, or a derivative that keeps shortcuts in the same place, such as Ubuntu.
pub fn is_here() -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    desktop.split(':').any(|name| name == "GNOME") && find("gsettings").is_some()
}

fn ask(words: &[&str]) -> Option<String> {
    let mut command = Command::new("gsettings");
    let command = command.args(words).stdin(Stdio::null());
    let out = command.stderr(Stdio::null()).output().ok()?;
    let is_done = out.status.success();
    is_done.then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// The quoted texts of a value, which is how it writes a list.
fn texts(value: &str) -> impl Iterator<Item = &str> {
    value.split('\'').skip(1).step_by(2)
}

/// A text as it expects to receive it.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\\', r"\\").replace('\'', r"\'"))
}

/// The list of shortcuts with ours, or without it.
fn listed(old: &str, is_in: bool) -> String {
    let all = texts(old).filter(|path| *path != OURS);
    let all = all.chain(is_in.then_some(OURS)).map(quoted);
    let all: Vec<_> = all.collect();
    if all.is_empty() {
        "@as []".to_owned()
    } else {
        format!("[{}]", all.join(", "))
    }
}

/// Whether the shortcut already does something else.
pub fn is_taken(combo: Combo) -> bool {
    let has = |value: &str| texts(value).any(|text| Combo::from_gnome(text) == Some(combo));
    let all = ask(&["get", KEYS, LIST]).unwrap_or_default();
    let mut paths = texts(&all).filter(|path| *path != OURS);
    OTHERS
        .iter()
        .filter_map(|schema| ask(&["list-recursively", schema]))
        .any(|all| has(&all))
        || paths.any(|path| {
            ask(&["get", &format!("{ONE}:{path}"), "binding"]).is_some_and(|value| has(&value))
        })
}

/// An argument as GNOME reads it: the same as the terminal.
fn argument(text: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
    if text.chars().all(is_plain) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// This shortcut, or none, takes effect. Says whether GNOME accepted.
pub fn bind(combo: Option<Combo>, program: &str) -> bool {
    let place = format!("{ONE}:{OURS}");
    let Some(old) = ask(&["get", KEYS, LIST]) else {
        return combo.is_none();
    };
    if let Some(combo) = combo {
        let command = format!("{} {}", argument(program), super::CALL);
        for (name, value) in [
            ("name", "Snout"),
            ("command", &command),
            ("binding", &combo.for_gnome()),
        ] {
            if ask(&["set", &place, name, &quoted(value)]).is_none() {
                return false;
            }
        }
    }
    let new = listed(&old, combo.is_some());
    let is_same = texts(&new).eq(texts(&old));
    let is_done = is_same || ask(&["set", KEYS, LIST, &new]).is_some();
    if combo.is_none() && !is_same {
        ask(&["reset-recursively", &place]);
    }
    is_done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_shortcut_comes_and_goes_without_touching_others() {
        let other = "/org/gnome/x/custom0/";
        assert_eq!(listed("@as []", true), format!("['{OURS}']"));
        let one = format!("['{other}']");
        let both = format!("['{other}', '{OURS}']");
        assert_eq!(listed(&one, true), both);
        assert_eq!(listed(&both, true), both);
        assert_eq!(listed(&both, false), one);
        assert_eq!(listed(&format!("['{OURS}']"), false), "@as []");
    }

    #[test]
    fn program_in_a_folder_with_a_space_still_opens() {
        assert_eq!(argument("/usr/bin/snout"), "/usr/bin/snout");
        assert_eq!(argument("/a b/d'água"), r"'/a b/d'\''água'");
        assert_eq!(quoted(r"'a'\"), r"'\'a\'\\'");
    }
}
