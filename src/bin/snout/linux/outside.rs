//! O que o Snout deixa fora da janela dele: o ícone perto do relógio e a tecla que o abre de qualquer lugar.
//!
//! Fica num arquivo à parte das preferências da janela. Aquelas são guardadas quando cada janela fecha, e uma que já estava aberta desfaria o que foi escolhido em outra.

use super::combo::Combo;
use super::screen::{News, Post};
use super::wait::{ANEW, is_x11};
use super::{APP, WAIT, gnome};
use snout::shelf;
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

const NAME: &str = "Outside";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outside {
    pub has_icon: bool,
    pub combo: Option<Combo>,
}

/// O que aconteceu com uma das duas coisas.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Outcome {
    /// Ninguém pediu.
    #[default]
    Off,
    Done,
    /// A combinação já é de outro.
    Taken,
    /// O ambiente aceitou, mas é nele que se escolhe a tecla.
    Unset,
    /// Este ambiente não tem como.
    Lost,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Report {
    pub icon: Outcome,
    pub key: Outcome,
    /// A combinação que ficou, quando não é a pedida.
    pub real: Option<Combo>,
}

impl Outcome {
    const NAMES: [(Self, &str); 5] = [
        (Self::Off, "off"),
        (Self::Done, "done"),
        (Self::Taken, "taken"),
        (Self::Unset, "unset"),
        (Self::Lost, "lost"),
    ];

    fn name(self) -> &'static str {
        Self::NAMES.iter().find(|one| one.0 == self).unwrap().1
    }

    fn read(name: &str) -> Self {
        let found = Self::NAMES.iter().find(|one| one.1 == name);
        found.map_or(Self::Lost, |one| one.0)
    }
}

impl Report {
    /// Uma linha, que é o que quem espera diz para quem o abriu.
    pub fn line(self) -> String {
        let real = self.real.map(|combo| combo.short("Space"));
        let real = real.unwrap_or_default();
        format!("{} {} {real}", self.icon.name(), self.key.name())
    }

    /// Quem morreu sem dizer nada não conseguiu nada.
    fn read(line: &str) -> Self {
        let mut words = line.split_whitespace();
        let mut next = || words.next().map_or(Outcome::Lost, Outcome::read);
        Self {
            icon: next(),
            key: next(),
            real: words.next().and_then(Combo::read),
        }
    }
}

impl Outside {
    pub fn load(home: &str) -> Self {
        let mut out = Self::default();
        for line in shelf::load(home, NAME).unwrap_or_default() {
            match line.split_once('=') {
                Some(("Icon", value)) => out.has_icon = value == "1",
                Some(("Key", value)) => out.combo = Combo::read(value),
                _ => {}
            }
        }
        out
    }

    pub fn save(&self, home: &str) {
        let mut lines = vec![format!("Icon={}", u32::from(self.has_icon))];
        lines.extend(self.combo.map(|key| format!("Key={}", key.short("Space"))));
        _ = shelf::save(home, NAME, &lines);
    }

    /// Se é preciso alguém parado esperando. No GNOME a tecla é do sistema.
    pub fn needs_waiter(&self) -> bool {
        self.has_icon || self.combo.is_some() && !gnome::is_here()
    }
}

/// O arquivo que faz o ambiente abrir um programa quando a pessoa entra.
fn start_file() -> Option<PathBuf> {
    let place = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let base = place("XDG_CONFIG_HOME").map(PathBuf::from);
    let base = base.or_else(|| Some(PathBuf::from(place("HOME")?).join(".config")))?;
    Some(base.join("autostart").join(format!("{APP}.desktop")))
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
fn start_text(program: &str) -> String {
    let path = program.replace('\\', r"\\");
    let program = argument(program);
    format!(
        "[Desktop Entry]\nType=Application\nName=Snout\nTryExec={path}\nExec={program} {WAIT}\nNoDisplay=true\n"
    )
}

fn save_start(is_wanted: bool, program: &str) {
    let Some(path) = start_file() else { return };
    if is_wanted {
        _ = path.parent().map(fs::create_dir_all);
        _ = fs::write(path, start_text(program));
    } else {
        _ = fs::remove_file(path);
    }
}

/// Abre quem espera. `is_new` diz que a tecla é outra, e que o ambiente precisa esquecer a de antes. Se já havia um, é ele que dá o lugar, e se não há nada por que esperar o novo também sai.
fn start(program: &str, is_new: bool) -> Option<Child> {
    let mut command = Command::new(program);
    command.arg(WAIT).args(is_new.then_some(ANEW));
    command.stdin(Stdio::null()).process_group(0);
    command
        .env_remove("XDG_ACTIVATION_TOKEN")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// Faz valer o que a pessoa quer, e espera para saber o que deu.
fn settle(
    home: &str,
    (old, wanted): (Outside, Outside),
    program: &str,
    children: &mut Vec<Child>,
) -> Report {
    wanted.save(home);
    let needs_waiter = wanted.needs_waiter();
    save_start(needs_waiter, program);
    let is_gnome = gnome::is_here();
    let is_bound = is_gnome && gnome::bind(wanted.combo, program);
    let mut line = String::new();
    if let Some(mut child) = start(program, old.combo != wanted.combo) {
        let said = child.stdout.take();
        _ = said.map(|said| BufReader::new(said).read_line(&mut line));
        children.push(child);
    }
    let mut report = Report::read(&line);
    if is_gnome && wanted.combo.is_some() {
        report.key = if is_bound {
            Outcome::Done
        } else {
            Outcome::Lost
        };
    }
    if let Some(combo) = report.real.filter(|combo| wanted.combo != Some(*combo)) {
        // A próxima vez parte da tecla que está valendo.
        let combo = Some(combo);
        Outside { combo, ..wanted }.save(home);
    }
    report
}

/// O que trocar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Swap {
    Icon(bool),
    Key(Option<Combo>),
}

/// O que fica depois de uma troca que não deu certo: o que já funcionava antes dela. Onde quem guarda a tecla é um portal, a de antes já foi esquecida (`has_old` falso), e pedi-la de novo abriria outra tela para confirmar.
fn fallen(old: Outside, new: Outside, report: Report, has_old: bool) -> Outside {
    let mut out = new;
    let is_bound = matches!(report.key, Outcome::Done | Outcome::Unset);
    if new.combo != old.combo && new.combo.is_some() && !is_bound {
        out.combo = old.combo.filter(|_| has_old);
    }
    // Um ícone que não aparece deixaria um processo parado à toa.
    if new.has_icon && !old.has_icon && report.icon != Outcome::Done {
        out.has_icon = false;
    }
    out
}

/// Troca o que há fora da janela. A resposta chega depois como notícia, porque pode depender de a pessoa confirmar a tecla numa tela do ambiente.
pub fn change(home: String, change: Swap, post: &Post) {
    // Duas trocas seguidas não podem correr juntas: a segunda parte do que a primeira deixou.
    static TURN: Mutex<()> = Mutex::new(());
    let post = post.clone();
    std::thread::spawn(move || {
        let Some(program) = super::myself() else {
            return;
        };
        let program = program.to_string_lossy();
        let mut children = Vec::new();
        let turn = TURN.lock();
        let old = Outside::load(&home);
        let mut new = old;
        match change {
            Swap::Icon(has_icon) => new.has_icon = has_icon,
            Swap::Key(combo) => new.combo = combo,
        }
        let is_new = new.combo != old.combo;
        let report = if is_new && gnome::is_here() && new.combo.is_some_and(gnome::is_taken) {
            Report {
                key: Outcome::Taken,
                ..Report::default()
            }
        } else {
            let report = settle(&home, (old, new), &program, &mut children);
            let left = fallen(old, new, report, gnome::is_here() || is_x11());
            if left != new {
                settle(&home, (new, left), &program, &mut children);
            }
            report
        };
        drop(turn);
        post.send(News::Outside(change, report));
        // Alguém precisa esperar por eles, senão o processo morto fica na lista do sistema.
        for mut child in children {
            _ = child.wait();
        }
    });
}

/// Abre quem espera, para quem abriu o Snout sem ter ninguém esperando.
pub fn wake() {
    std::thread::spawn(|| {
        let program = super::myself();
        if let Some(mut child) =
            program.and_then(|program| start(&program.to_string_lossy(), false))
        {
            drop(child.stdout.take());
            _ = child.wait();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::combo::tests::of;
    use super::*;

    #[test]
    fn o_que_se_guarda_volta_igual() {
        let home = std::env::temp_dir().join(format!("snout-fora-{}", std::process::id()));
        let home = home.to_str().unwrap();
        assert_eq!(Outside::load(home), Outside::default());
        for wanted in [
            Outside {
                has_icon: true,
                combo: Some(of("Super+Space")),
            },
            Outside {
                has_icon: false,
                combo: Some(of("Ctrl+Alt+S")),
            },
            Outside::default(),
        ] {
            wanted.save(home);
            assert_eq!(Outside::load(home), wanted);
        }
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn resposta_de_quem_espera_vai_e_volta() {
        for icon in Outcome::NAMES.map(|one| one.0) {
            for real in [None, Some(of("Super+Space"))] {
                let key = Outcome::Taken;
                let report = Report { icon, key, real };
                assert_eq!(Report::read(&(report.line() + "\n")), report);
            }
        }
        let none = Report {
            icon: Outcome::Lost,
            key: Outcome::Lost,
            real: None,
        };
        assert_eq!(Report::read(""), none);
    }

    #[test]
    fn troca_que_nao_deu_certo_deixa_o_que_funcionava() {
        let old = Outside {
            has_icon: false,
            combo: Some(of("Ctrl+Alt+S")),
        };
        let new = Outside {
            has_icon: true,
            combo: Some(of("Ctrl+Alt+K")),
        };
        let real = None;
        let report = |icon, key| Report { icon, key, real };
        let done = Outcome::Done;
        for good in [done, Outcome::Unset] {
            assert_eq!(fallen(old, new, report(done, good), true), new);
        }
        for bad in [Outcome::Taken, Outcome::Lost, Outcome::Off] {
            assert_eq!(fallen(old, new, report(bad, bad), true), old);
            let none = fallen(old, new, report(bad, bad), false);
            assert_eq!(none, Outside::default());
        }
        // Uma tecla que já valia não some porque a barra dos ícones caiu.
        let icon = Outside {
            has_icon: true,
            ..old
        };
        let none = Outside {
            combo: None,
            ..icon
        };
        let lost = report(Outcome::Lost, Outcome::Off);
        assert_eq!(fallen(icon, none, lost, true), none);
    }

    #[test]
    fn arquivo_de_inicio_aceita_qualquer_pasta() {
        let text = start_text(r#"/a b/50%/d"$\x"#);
        assert!(text.contains(&format!(r#"Exec="/a b/50%%/d\\"\\$\\\\x" {WAIT}"#)));
        assert!(text.contains(r#"TryExec=/a b/50%/d"$\\x"#));
        assert!(text.starts_with("[Desktop Entry]\n") && text.ends_with('\n'));
    }
}
