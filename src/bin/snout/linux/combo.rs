//! The shortcut that opens Snout from anywhere, and how each desktop environment writes it.

const SPACE: u32 = 0x20;
const F1: u32 = 0xFFBE;
const F24: u32 = F1 + 23;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Windows key, which on Linux is called Super.
    pub logo: bool,
    /// The number of what is written on the key, in the X and Wayland numbering. Letters are the lowercase ones.
    pub key: u32,
}

/// Why a shortcut will not do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flaw {
    /// It is not a letter, a number, F1 to F24 or space.
    Key,
    /// Too few keys: it would take the place of a shortcut every program uses, such as Ctrl+C.
    Few,
}

impl Combo {
    /// The same rule as on Windows, plus the Super key, which no program uses for itself.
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

    /// How it appears on screen. `space` is the name of the space bar.
    pub fn name(self, space: &str) -> String {
        self.joined(space, " + ")
    }

    /// How it is saved, and how it appears where space is tight.
    pub fn short(self, space: &str) -> String {
        self.joined(space, "+")
    }

    /// `None` if the text is not a shortcut the screen would accept.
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

    /// As GNOME and its derivatives write it: `<Control><Alt>s`.
    pub fn for_gnome(self) -> String {
        let marks = self.marks().into_iter().filter(|mark| mark.0);
        let marks = marks.map(|(_, name)| match name {
            "Ctrl" => "<Control>".to_owned(),
            name => format!("<{name}>"),
        });
        marks.collect::<String>() + &self.system_key()
    }

    /// Reads what GNOME writes. One that could not be ours, such as that of a volume key, comes back as nothing.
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

    /// As the other environments write it: `CTRL+ALT+s`.
    pub fn for_portal(self) -> String {
        let marks = self.marks().into_iter().filter(|mark| mark.0);
        let marks = marks.map(|(_, name)| match name {
            "Super" => "LOGO+".to_owned(),
            name => name.to_uppercase() + "+",
        });
        marks.collect::<String>() + &self.system_key()
    }

    /// The name of the key for the system, in which letters are lowercase.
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
    fn each_environment_writes_it_its_own_way() {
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
    fn shortcut_that_would_disrupt_other_programs_is_refused() {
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
