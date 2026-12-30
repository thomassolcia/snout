//! What the desktop environment opens on its own when the user logs in: one file for each part of Snout that waits for something.

use std::fs;
use std::io;
use std::path::PathBuf;

fn place(name: &str) -> Option<PathBuf> {
    let folder = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let base = folder("XDG_CONFIG_HOME").map(PathBuf::from);
    let base = base.or_else(|| Some(PathBuf::from(folder("HOME")?).join(".config")))?;
    Some(base.join("autostart").join(format!("{name}.desktop")))
}

/// An argument as that file writes it.
fn argument(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        // The backslash disappears twice: once when the file is read and again when the arguments are split.
        match c {
            '"' | '`' | '$' => out.extend(['\\', '\\', c]),
            '\\' => out.push_str(r"\\\\"),
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out + "\""
}

/// With `TryExec`, someone who removed Snout does not get an error when logging in.
fn text(program: &str, word: &str) -> String {
    let path = program.replace('\\', r"\\");
    let program = argument(program);
    format!(
        "[Desktop Entry]\nType=Application\nName=Snout\nTryExec={path}\nExec={program} {word}\nNoDisplay=true\n"
    )
}

/// Makes the desktop environment open `program` with the word `word` from now on or, without a program, stop opening it. `name` is the file's name.
pub fn save(name: &str, program: Option<&str>, word: &str) -> io::Result<()> {
    let path = place(name).ok_or(io::ErrorKind::NotFound)?;
    let Some(program) = program else {
        return match fs::remove_file(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
    };
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(path, text(program, word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_file_accepts_any_folder() {
        let text = text(r#"/a b/50%/d"$\x"#, "--wait");
        assert!(text.contains(r#"Exec="/a b/50%%/d\\"\\$\\\\x" --wait"#));
        assert!(text.contains(r#"TryExec=/a b/50%/d"$\\x"#));
        assert!(text.starts_with("[Desktop Entry]\n") && text.ends_with('\n'));
    }
}
