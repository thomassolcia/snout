//! O que o ambiente abre sozinho quando a pessoa entra na sessão: um arquivo para cada parte do Snout que espera por alguma coisa.

use std::fs;
use std::io;
use std::path::PathBuf;

fn place(name: &str) -> Option<PathBuf> {
    let folder = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let base = folder("XDG_CONFIG_HOME").map(PathBuf::from);
    let base = base.or_else(|| Some(PathBuf::from(folder("HOME")?).join(".config")))?;
    Some(base.join("autostart").join(format!("{name}.desktop")))
}

/// Um argumento como esse arquivo o escreve.
fn argument(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        // A barra some duas vezes: uma ao ler o arquivo e outra ao separar os argumentos.
        match c {
            '"' | '`' | '$' => out.extend(['\\', '\\', c]),
            '\\' => out.push_str(r"\\\\"),
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out + "\""
}

/// Com `TryExec`, quem removeu o Snout não ganha um erro ao entrar na sessão.
fn text(program: &str, word: &str) -> String {
    let path = program.replace('\\', r"\\");
    let program = argument(program);
    format!(
        "[Desktop Entry]\nType=Application\nName=Snout\nTryExec={path}\nExec={program} {word}\nNoDisplay=true\n"
    )
}

/// Faz o ambiente abrir `program` com a palavra `word` nas próximas vezes ou, sem programa, deixar de abrir. `name` é o do arquivo.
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
    fn arquivo_de_inicio_aceita_qualquer_pasta() {
        let text = text(r#"/a b/50%/d"$\x"#, "--wait");
        assert!(text.contains(r#"Exec="/a b/50%%/d\\"\\$\\\\x" --wait"#));
        assert!(text.contains(r#"TryExec=/a b/50%/d"$\\x"#));
        assert!(text.starts_with("[Desktop Entry]\n") && text.ends_with('\n'));
    }
}
