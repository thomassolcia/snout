//! O que se pede ao resto da área de trabalho da pessoa: mostrar um arquivo na pasta dele, dizer as propriedades e contar qual é o tema.
//!
//! Sem ninguém do outro lado, a janela continua funcionando, e cada pedido tem um jeito mais simples de ser atendido.

use super::bus::{Bus, Kind, Message, Value};
use super::screen::link;
use snout::protocol::Row;
use std::collections::HashMap;
use std::os::fd::RawFd;

const PORTAL: (&str, &str, &str) = (
    "org.freedesktop.portal.Desktop",
    "/org/freedesktop/portal/desktop",
    "org.freedesktop.portal.Settings",
);
const FILES: (&str, &str, &str) = (
    "org.freedesktop.FileManager1",
    "/org/freedesktop/FileManager1",
    "org.freedesktop.FileManager1",
);
const LOOKS: &str = "org.freedesktop.appearance";
const SCHEME: &str = "color-scheme";
const DARK: u32 = 1;

/// O que ainda espera resposta.
enum Wait {
    Scheme,
    Reveal(Vec<Row>),
    About(Vec<Row>),
}

#[derive(Debug, PartialEq)]
pub enum Told {
    /// Se o sistema está no tema escuro.
    Dark(bool),
    /// Ninguém mostrou estes itens.
    Unrevealed(Vec<Row>),
    /// Ninguém disse as propriedades destes.
    Unexplained(Vec<Row>),
}

pub struct Desk {
    bus: Bus,
    waits: HashMap<u32, Wait>,
}

impl Desk {
    /// Pergunta o tema já na entrada, e fica ouvindo as mudanças dele.
    pub fn open() -> Option<Self> {
        let mut bus = Bus::session().ok()?;
        let mut waits = HashMap::new();
        let ask = vec![LOOKS.into(), SCHEME.into()];
        waits.insert(bus.call(PORTAL, "Read", ask).ok()?, Wait::Scheme);
        let rule = format!(
            "type='signal',interface='{}',member='SettingChanged',arg0='{LOOKS}'",
            PORTAL.2
        );
        bus.follow(&rule).ok()?;
        Some(Self { bus, waits })
    }

    pub fn fd(&self) -> RawFd {
        self.bus.fd()
    }

    fn files(&mut self, member: &str, rows: Vec<Row>, wait: fn(Vec<Row>) -> Wait) -> Option<Told> {
        let links = rows.iter().map(|row| link(&row.path()).into());
        let links = Value::List("s".to_owned(), links.collect());
        let made = self.bus.call(FILES, member, vec![links, "".into()]);
        let wait = wait(rows);
        match made {
            Ok(serial) => {
                self.waits.insert(serial, wait);
                None
            }
            Err(_) => refused(wait),
        }
    }

    /// Mostra os itens nas pastas deles, já escolhidos. Devolve os que ninguém vai mostrar.
    pub fn reveal(&mut self, rows: Vec<Row>) -> Option<Told> {
        self.files("ShowItems", rows, Wait::Reveal)
    }

    pub fn explain(&mut self, rows: Vec<Row>) -> Option<Told> {
        self.files("ShowItemProperties", rows, Wait::About)
    }

    /// Lê o que chegou. Um erro quer dizer que não há mais ninguém do outro lado.
    pub fn read(&mut self) -> std::io::Result<Vec<Told>> {
        let all = self.bus.read()?;
        Ok(all
            .iter()
            .filter_map(|message| self.hear(message))
            .collect())
    }

    fn hear(&mut self, message: &Message) -> Option<Told> {
        match message.kind {
            Kind::Reply => match self.waits.remove(&message.to)? {
                Wait::Scheme => dark(message.body.first()?),
                _ => None,
            },
            Kind::Error => refused(self.waits.remove(&message.to)?),
            Kind::Signal if message.member == "SettingChanged" => {
                let is_ours = message.text(0) == LOOKS && message.text(1) == SCHEME;
                is_ours.then(|| dark(message.body.get(2)?)).flatten()
            }
            _ => None,
        }
    }

    /// Todos os pedidos que ficaram sem resposta, para quando a conversa cai.
    pub fn leftovers(&mut self) -> Vec<Told> {
        let waits = std::mem::take(&mut self.waits);
        waits.into_values().filter_map(refused).collect()
    }
}

/// Quem não escolheu nenhum fica com o claro, que é o que esses sistemas mostram.
fn dark(value: &Value) -> Option<Told> {
    value.uint().map(|scheme| Told::Dark(scheme == DARK))
}

fn refused(wait: Wait) -> Option<Told> {
    match wait {
        Wait::Scheme => None,
        Wait::Reveal(rows) => Some(Told::Unrevealed(rows)),
        Wait::About(rows) => Some(Told::Unexplained(rows)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::bus::any;
    use super::*;

    #[test]
    fn tema_chega_dentro_de_quantas_caixas_vierem() {
        let one = |n| Value::Uint(n);
        assert_eq!(dark(&any(any(one(1)))), Some(Told::Dark(true)));
        assert_eq!(dark(&any(one(2))), Some(Told::Dark(false)));
        assert_eq!(dark(&one(0)), Some(Told::Dark(false)));
        assert_eq!(dark(&any("x")), None);
    }
}
