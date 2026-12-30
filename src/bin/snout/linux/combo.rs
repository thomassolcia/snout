//! A combinação de teclas que abre o Snout de qualquer lugar, e como cada ambiente a escreve.

const SPACE: u32 = 0x20;
const F1: u32 = 0xFFBE;
const F24: u32 = F1 + 23;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// A tecla do Windows, que no Linux se chama Super.
    pub logo: bool,
    /// O número do que está escrito na tecla, na conta do X e do Wayland. As letras são as minúsculas.
    pub key: u32,
}

/// Por que uma combinação não serve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flaw {
    /// Não é letra, número, F1 a F24 nem espaço.
    Key,
    /// Teclas de menos: tomaria o lugar de um atalho que todo programa usa, como Ctrl+C.
    Few,
}

impl Combo {
    /// A mesma conta do Windows, mais a tecla Super, que nenhum programa usa para si.
    pub fn check(self) -> Result<(), Flaw> {
        let is_plain = char::from_u32(self.key).is_some_and(|key| key.is_ascii_alphanumeric());
        if !is_plain && self.key != SPACE && !(F1..=F24).contains(&self.key) {
            return Err(Flaw::Key);
        }
        let marks = [self.ctrl, self.alt, self.shift];
        let many = marks.into_iter().filter(|is_on| *is_on).count();
        let enough = if self.key == SPACE { 1 } else { 2 };
        if self.logo || (self.ctrl || self.alt) && many >= enough {
            Ok(())
        } else {
            Err(Flaw::Few)
        }
    }

    fn marks(self) -> [(bool, &'static str); 4] {
        [
            (self.logo, "Super"),
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
        ]
    }

    fn key_name(self, space: &str) -> String {
        match self.key {
            SPACE => space.to_owned(),
            F1..=F24 => format!("F{}", self.key - F1 + 1),
            key => char::from_u32(key).map_or_else(String::new, |key| key.to_uppercase().collect()),
        }
    }

    fn joined(self, space: &str, between: &str) -> String {
        let marks = self.marks().into_iter().filter(|mark| mark.0);
        let marks = marks.map(|mark| mark.1.to_owned());
        let all: Vec<_> = marks.chain([self.key_name(space)]).collect();
        all.join(between)
    }

    /// Como ela aparece na tela. `space` é o nome da barra de espaço.
    pub fn name(self, space: &str) -> String {
        self.joined(space, " + ")
    }

    /// Como ela fica guardada, e como aparece onde o espaço é pouco.
    pub fn short(self, space: &str) -> String {
        self.joined(space, "+")
    }

    /// `None` se o texto não for de uma combinação que a tela aceitaria.
    pub fn read(text: &str) -> Option<Self> {
        let mut out = Self::default();
        let (marks, key) = text.rsplit_once('+')?;
        for mark in marks.split('+') {
            *match mark {
                "Super" => &mut out.logo,
                "Ctrl" => &mut out.ctrl,
                "Alt" => &mut out.alt,
                "Shift" => &mut out.shift,
                _ => return None,
            } = true;
        }
        out.key = key_of(key)?;
        out.check().is_ok().then_some(out)
    }

    /// Como o GNOME e os derivados dele escrevem: `<Control><Alt>s`.
    pub fn for_gnome(self) -> String {
        let marks = self.marks().into_iter().filter(|mark| mark.0);
        let marks = marks.map(|(_, name)| match name {
            "Ctrl" => "<Control>".to_owned(),
            name => format!("<{name}>"),
        });
        marks.collect::<String>() + &self.system_key()
    }

    /// Lê o que o GNOME escreve. Uma que não poderia ser nossa, como a de uma tecla de volume, volta como nada.
    pub fn from_gnome(text: &str) -> Option<Self> {
        let mut out = Self::default();
        let mut rest = text;
        while let Some(inside) = rest.strip_prefix('<') {
            let (mark, after) = inside.split_once('>')?;
            *match mark.to_ascii_lowercase().as_str() {
                "control" | "ctrl" | "primary" => &mut out.ctrl,
                "alt" | "mod1" => &mut out.alt,
                "shift" => &mut out.shift,
                "super" | "mod4" => &mut out.logo,
                _ => return None,
            } = true;
            rest = after;
        }
        out.key = key_of(rest)?;
        Some(out)
    }

    /// Como os outros ambientes escrevem: `CTRL+ALT+s`.
    pub fn for_portal(self) -> String {
        let marks = self.marks().into_iter().filter(|mark| mark.0);
        let marks = marks.map(|(_, name)| match name {
            "Super" => "LOGO+".to_owned(),
            name => name.to_uppercase() + "+",
        });
        marks.collect::<String>() + &self.system_key()
    }

    /// O nome da tecla para o sistema, em que as letras são minúsculas.
    fn system_key(self) -> String {
        match self.key {
            F1..=F24 => self.key_name(""),
            _ => self.key_name("space").to_lowercase(),
        }
    }
}

fn key_of(name: &str) -> Option<u32> {
    let mut letters = name.chars();
    match (letters.next()?, letters.as_str()) {
        (key, "") if key.is_ascii_alphanumeric() => Some(key.to_ascii_lowercase().into()),
        ('F' | 'f', number) => {
            let number: u32 = number.parse().ok()?;
            (1..=24).contains(&number).then(|| F1 + number - 1)
        }
        _ => name.eq_ignore_ascii_case("space").then_some(SPACE),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn of(text: &str) -> Combo {
        Combo::read(text).unwrap()
    }

    #[test]
    fn cada_ambiente_escreve_do_seu_jeito() {
        for (text, gnome, portal) in [
            ("Ctrl+Alt+S", "<Control><Alt>s", "CTRL+ALT+s"),
            ("Super+Shift+7", "<Super><Shift>7", "LOGO+SHIFT+7"),
            ("Alt+Space", "<Alt>space", "ALT+space"),
            ("Ctrl+Shift+F12", "<Control><Shift>F12", "CTRL+SHIFT+F12"),
        ] {
            let combo = of(text);
            assert_eq!(combo.short("Space"), text);
            assert_eq!(combo.for_gnome(), gnome);
            assert_eq!(Combo::from_gnome(gnome), Some(combo));
            assert_eq!(combo.for_portal(), portal);
        }
        assert_eq!(of("Alt+Space").name("Espaço"), "Alt + Espaço");
        let old = Combo::from_gnome("<Primary><Alt>T");
        assert_eq!(old, Some(of("Ctrl+Alt+T")));
        assert_eq!(Combo::from_gnome("XF86AudioMute"), None);
        assert_eq!(Combo::from_gnome(""), None);
    }

    #[test]
    fn combinacao_que_atrapalharia_outros_programas_e_recusada() {
        for text in [
            "Ctrl+C",
            "Alt+F4",
            "Shift+A",
            "Shift+Space",
            "S",
            "",
            "+",
            "Meta+S",
        ] {
            assert_eq!(Combo::read(text), None, "{text}");
        }
        for text in ["Super+S", "Ctrl+Space", "Ctrl+Shift+F2", "Alt+Shift+7"] {
            assert!(Combo::read(text).is_some(), "{text}");
        }
        let tab = Combo {
            key: 0xFF09,
            ..of("Ctrl+Alt+S")
        };
        assert_eq!(tab.check(), Err(Flaw::Key));
    }
}
