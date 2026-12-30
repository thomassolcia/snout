//! A tecla que abre o Snout no GNOME.
//!
//! O GNOME abre qualquer programa com um atalho, e um atalho desses não custa memória nenhuma: não há processo do Snout esperando. Ele aparece nas Configurações, em Teclado, junto com os que a pessoa criou, e de lá também pode ser mudado.

use super::actions::find;
use super::combo::Combo;
use std::process::{Command, Stdio};

const KEYS: &str = "org.gnome.settings-daemon.plugins.media-keys";
const LIST: &str = "custom-keybindings";
const ONE: &str = "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";
const OURS: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/snout/";
/// Onde o próprio GNOME guarda as teclas dele.
const OTHERS: [&str; 5] = [
    "org.gnome.desktop.wm.keybindings",
    "org.gnome.mutter.keybindings",
    "org.gnome.mutter.wayland.keybindings",
    "org.gnome.shell.keybindings",
    KEYS,
];

/// Se esta sessão é do GNOME, ou de um derivado que guarda os atalhos no mesmo lugar, como o Ubuntu.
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

/// Os textos entre aspas de um valor, que é como ele escreve uma lista.
fn texts(value: &str) -> impl Iterator<Item = &str> {
    value.split('\'').skip(1).step_by(2)
}

/// Um texto como ele espera receber.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\\', r"\\").replace('\'', r"\'"))
}

/// A lista de atalhos com o nosso, ou sem ele.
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

/// Se a combinação já faz outra coisa.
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

/// Um argumento como o GNOME o lê: igual ao terminal.
fn argument(text: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
    if text.chars().all(is_plain) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// Passa a valer esta combinação, ou nenhuma. Diz se o GNOME aceitou.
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
    fn nosso_atalho_entra_e_sai_sem_mexer_nos_outros() {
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
    fn programa_em_pasta_com_espaco_ainda_abre() {
        assert_eq!(argument("/usr/bin/snout"), "/usr/bin/snout");
        assert_eq!(argument("/a b/d'água"), r"'/a b/d'\''água'");
        assert_eq!(quoted(r"'a'\"), r"'\'a\'\\'");
    }
}
