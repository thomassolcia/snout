//! O que se pede ao resto da área de trabalho da pessoa: mostrar um arquivo na pasta dele, dizer as propriedades e contar qual é o tema e se alguém lê a tela.
//!
//! Sem ninguém do outro lado, a janela continua funcionando, e cada pedido tem um jeito mais simples de ser atendido.

use super::bus::{Bus, Kind, Message, Value, options};
use super::line;
use super::screen::{link, path_in};
use super::wait::{Called, read_call};
use super::{APP, APP_FACE, QUIT, WAITER};
use snout::protocol::Row;
use snout::text::text;
use std::collections::HashMap;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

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
const READER: (&str, &str, &str) = (
    "org.a11y.Bus",
    "/org/a11y/bus",
    "org.freedesktop.DBus.Properties",
);
const STATUS: &str = "org.a11y.Status";
/// Quem mostra a tela de escolher uma pasta. A resposta chega depois, de um lugar que acaba com o nome que demos ao pedido.
const CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.portal.Request";
const LOOKS: &str = "org.freedesktop.appearance";
const SCHEME: &str = "color-scheme";
const DARK: u32 = 1;

/// Para que é a pasta que se pergunta.
#[derive(Clone, Debug, PartialEq)]
pub enum Errand {
    Carry {
        rows: Vec<Row>,
        is_move: bool,
    },
    /// Uma pasta que não aparece mais nas buscas.
    LeaveOut,
}

impl Errand {
    /// O título de quem pergunta e o que o botão dele diz.
    pub fn words(&self) -> (String, &'static str) {
        let t = text();
        match self {
            Self::Carry { rows, is_move } => {
                let word = if rows.len() == 1 { t.item } else { t.items };
                let many = format!("{} {word}", line::number(rows.len() as u64));
                let (title, label) = if *is_move {
                    (t.move_into, t.move_here)
                } else {
                    (t.copy_into, t.copy_here)
                };
                (title.replace('*', &many), label)
            }
            Self::LeaveOut => (t.without_pick.to_owned(), t.without_go),
        }
    }
}

/// O que ainda espera resposta.
enum Wait {
    Scheme,
    /// Se há quem pergunte a pasta. O número diz de qual pedido é.
    Chooser(u32),
    Reveal(Vec<Row>),
    About(Vec<Row>),
    /// Se há quem leia a tela, e onde.
    Status,
    Address,
    /// Se há alguém esperando a tecla ou mostrando o ícone.
    Waiter,
}

#[derive(Debug, PartialEq)]
pub enum Told {
    /// Se o sistema está no tema escuro.
    Dark(bool),
    /// Onde encontrar o leitor de tela, ou que ele foi desligado.
    Reader(Option<String>),
    /// Alguém pediu esta janela, ou o fim de todas.
    Called(Called),
    /// Ninguém espera a tecla nem mostra o ícone.
    Alone,
    /// Ninguém mostrou estes itens.
    Unrevealed(Vec<Row>),
    /// Ninguém disse as propriedades destes.
    Unexplained(Vec<Row>),
    /// A pasta que a pessoa escolheu, ou ninguém para perguntar a ela.
    Folder(Errand, PathBuf),
    Unasked(Errand),
}

pub struct Desk {
    bus: Bus,
    waits: HashMap<u32, Wait>,
    /// Se o sistema pede para falar com ele, e se há um leitor de tela. Basta um dos dois.
    ears: [bool; 2],
    /// As pastas que estão sendo escolhidas, e quantas já foram pedidas.
    errands: HashMap<u32, Errand>,
    asked: u32,
}

impl Desk {
    /// Pergunta o tema já na entrada, e fica ouvindo as mudanças dele.
    pub fn open() -> Option<Self> {
        Self::over(Bus::session().ok()?)
    }

    fn over(mut bus: Bus) -> Option<Self> {
        let mut waits = HashMap::new();
        let ask = vec![LOOKS.into(), SCHEME.into()];
        waits.insert(bus.call(PORTAL, "Read", ask).ok()?, Wait::Scheme);
        let rule = format!(
            "type='signal',interface='{}',member='SettingChanged',arg0='{LOOKS}'",
            PORTAL.2
        );
        bus.follow(&rule).ok()?;
        let rule = format!(
            "type='signal',path='{}',member='PropertiesChanged'",
            READER.1
        );
        bus.follow(&rule).ok()?;
        // Quem liga o leitor de tela com o Snout já aberto traz junto o serviço que responde isto.
        let rule = format!(
            "type='signal',member='NameOwnerChanged',arg0='{}'",
            READER.0
        );
        bus.follow(&rule).ok()?;
        // Quem pede uma janela fala com a mais antiga. Quando ela fecha, a seguinte da fila herda o nome.
        bus.own(APP, 0).ok()?;
        bus.follow(&format!(
            "type='signal',interface='{APP_FACE}',member='{QUIT}'"
        ))
        .ok()?;
        let mut this = Self {
            bus,
            waits,
            ears: [false; 2],
            errands: HashMap::new(),
            asked: 0,
        };
        this.ask_status();
        Some(this)
    }

    /// Pergunta se há alguém esperando. Só vem resposta se não houver.
    pub fn seek_waiter(&mut self) {
        const BUS: (&str, &str, &str) = (
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        );
        let asked = self.bus.call(BUS, "NameHasOwner", vec![WAITER.into()]);
        self.waits
            .extend(asked.ok().map(|serial| (serial, Wait::Waiter)));
    }

    fn ask_status(&mut self) {
        let asked = self.bus.ask(READER, "GetAll", vec![STATUS.into()]);
        self.waits
            .extend(asked.ok().map(|serial| (serial, Wait::Status)));
    }

    /// Junta o que mudou. Quando alguém começa a ler a tela, falta ainda saber onde ele atende.
    fn listen(&mut self, status: &Value) -> Option<Told> {
        let was = self.ears.contains(&true);
        for (ear, name) in self
            .ears
            .iter_mut()
            .zip(["IsEnabled", "ScreenReaderEnabled"])
        {
            if let Some(is_on) = status.get(name).and_then(Value::uint) {
                *ear = is_on != 0;
            }
        }
        let is = self.ears.contains(&true);
        if is && !was {
            let place = (READER.0, READER.1, READER.0);
            let asked = self.bus.ask(place, "GetAddress", vec![]);
            self.waits
                .extend(asked.ok().map(|serial| (serial, Wait::Address)));
        }
        (was && !is).then_some(Told::Reader(None))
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

    /// Pede a pasta na tela que o sistema tem para isso, a mesma dos outros programas. Devolve o pedido se não há quem o ouça.
    pub fn seek_folder(
        &mut self,
        [title, label]: [&str; 2],
        start: &Path,
        errand: Errand,
    ) -> Option<Told> {
        self.asked += 1;
        let number = self.asked;
        if number == 1 {
            let rule = format!("type='signal',interface='{REQUEST}',member='Response'");
            _ = self.bus.follow(&rule);
        }
        // Um caminho não precisa ser texto, e vai em bytes, com um zero no fim.
        let start = start.as_os_str().as_bytes().iter().chain(&[0]);
        let start = start.map(|byte| Value::Byte(*byte)).collect();
        let how = options([
            ("handle_token", folder_token(number).as_str().into()),
            ("accept_label", label.into()),
            ("directory", Value::Bool(true)),
            ("current_folder", Value::List("y".to_owned(), start)),
        ]);
        let place = (PORTAL.0, PORTAL.1, CHOOSER);
        let body = vec!["".into(), title.into(), how];
        match self.bus.call(place, "OpenFile", body) {
            Ok(serial) => {
                self.waits.insert(serial, Wait::Chooser(number));
                self.errands.insert(number, errand);
                None
            }
            Err(_) => Some(Told::Unasked(errand)),
        }
    }

    /// A pessoa escolheu a pasta, ou desistiu.
    fn hear_folder(&mut self, message: &Message) -> Option<Told> {
        let is_it = |number: &&u32| message.path.ends_with(&folder_token(**number));
        let number = *self.errands.keys().find(is_it)?;
        let errand = self.errands.remove(&number)?;
        match message.body.first()?.uint()? {
            0 => {
                let found = message.body.get(1)?.get("uris")?.list().first()?;
                Some(Told::Folder(errand, path_in(found.text()?)?))
            }
            // Fechou sem escolher.
            1 => None,
            _ => Some(Told::Unasked(errand)),
        }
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
        let called = read_call(message);
        if message.kind == Kind::Call {
            _ = match called {
                Some(_) => self.bus.reply(message, vec![]),
                None => self.bus.refuse(message),
            };
        }
        if let Some(called) = called {
            return Some(Told::Called(called));
        }
        match message.kind {
            Kind::Reply => match self.waits.remove(&message.to)? {
                Wait::Scheme => dark(message.body.first()?),
                Wait::Status => self.listen(message.body.first()?),
                Wait::Waiter => (message.body.first()?.uint() == Some(0)).then_some(Told::Alone),
                // Podem ter desligado o leitor enquanto a resposta vinha.
                Wait::Address => self
                    .ears
                    .contains(&true)
                    .then(|| Told::Reader(Some(message.text(0).to_owned()))),
                _ => None,
            },
            Kind::Error => match self.waits.remove(&message.to)? {
                Wait::Chooser(number) => self.errands.remove(&number).map(Told::Unasked),
                wait => refused(wait),
            },
            Kind::Signal if message.member == "Response" => self.hear_folder(message),
            Kind::Signal if message.member == "SettingChanged" => {
                let is_ours = message.text(0) == LOOKS && message.text(1) == SCHEME;
                is_ours.then(|| dark(message.body.get(2)?)).flatten()
            }
            Kind::Signal if message.member == "PropertiesChanged" => {
                let is_ours = message.text(0) == STATUS;
                is_ours.then(|| self.listen(message.body.get(1)?)).flatten()
            }
            Kind::Signal if message.member == "NameOwnerChanged" => {
                if message.text(2).is_empty() {
                    self.ears = [false; 2];
                    return Some(Told::Reader(None));
                }
                self.ask_status();
                None
            }
            _ => None,
        }
    }

    /// Todos os pedidos que ficaram sem resposta, para quando a conversa cai.
    pub fn leftovers(&mut self) -> Vec<Told> {
        let waits = std::mem::take(&mut self.waits);
        let errands = std::mem::take(&mut self.errands);
        let errands = errands.into_values().map(Told::Unasked);
        let waits = waits.into_values().filter_map(refused);
        waits.chain(errands).collect()
    }
}

fn folder_token(number: u32) -> String {
    format!("snout_folder_{number}")
}

/// Quem não escolheu nenhum fica com o claro, que é o que esses sistemas mostram.
fn dark(value: &Value) -> Option<Told> {
    value.uint().map(|scheme| Told::Dark(scheme == DARK))
}

fn refused(wait: Wait) -> Option<Told> {
    match wait {
        Wait::Scheme | Wait::Status | Wait::Address | Wait::Waiter | Wait::Chooser(_) => None,
        Wait::Reveal(rows) => Some(Told::Unrevealed(rows)),
        Wait::About(rows) => Some(Told::Unexplained(rows)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::bus::{any, options};
    use super::*;

    #[test]
    fn tema_chega_dentro_de_quantas_caixas_vierem() {
        let one = |n| Value::Uint(n);
        assert_eq!(dark(&any(any(one(1)))), Some(Told::Dark(true)));
        assert_eq!(dark(&any(one(2))), Some(Told::Dark(false)));
        assert_eq!(dark(&one(0)), Some(Told::Dark(false)));
        assert_eq!(dark(&any("x")), None);
    }

    #[test]
    fn janela_atende_quem_a_chama_e_recusa_o_resto() {
        let (bus, other) = Bus::pipe();
        let mut desk = Desk::over(bus).unwrap();
        let mut system = Bus::over(other);
        system.read().unwrap();
        let place = (APP, super::super::APP_PATH, "org.freedesktop.Application");
        let data = || vec![options([("activation-token", "abc".into())])];
        system.call(place, "Activate", data()).unwrap();
        system.call(place, "Open", vec![]).unwrap();
        system.signal("/x", APP_FACE, QUIT, vec![]).unwrap();
        let told = desk.read().unwrap();
        let rise = Told::Called(Called::Rise(Some("abc".to_owned())));
        assert_eq!(told, [rise, Told::Called(Called::Quit)]);
        let kinds: Vec<_> = system.read().unwrap().iter().map(|one| one.kind).collect();
        assert_eq!(kinds, [Kind::Reply, Kind::Error]);
    }

    #[test]
    fn pasta_e_pedida_ao_sistema_e_volta_como_caminho() {
        let (bus, other) = Bus::pipe();
        let mut desk = Desk::over(bus).unwrap();
        let mut system = Bus::over(other);
        system.read().unwrap();
        let errand = |is_move| Errand::Carry {
            rows: vec![Row::default()],
            is_move,
        };
        let mut ask = |desk: &mut Desk, is_move| {
            let start = Path::new("/casa/é");
            let told = desk.seek_folder(["Título", "Botão"], start, errand(is_move));
            assert_eq!(told, None);
            let mut asked = system.read().unwrap();
            asked.pop().unwrap()
        };
        let first = ask(&mut desk, false);
        assert_eq!(first.member, "OpenFile");
        assert_eq!((first.text(0), first.text(1)), ("", "Título"));
        let how = &first.body[2];
        assert_eq!(how.get("directory").and_then(Value::uint), Some(1));
        assert_eq!(how.get("accept_label").and_then(Value::text), Some("Botão"));
        assert_eq!(how.get("current_folder").unwrap().list().len(), 9);
        let second = ask(&mut desk, true);
        let token = |asked: &Message| {
            let token = asked.body[2].get("handle_token").and_then(Value::text);
            token.unwrap().to_owned()
        };
        assert_ne!(token(&first), token(&second));
        let response = |asked: &Message, code: u32, found: &[&str]| {
            let found = found.iter().map(|one| (*one).into()).collect();
            Message {
                kind: Kind::Signal,
                path: format!("{}/request/1_2/{}", PORTAL.1, token(asked)),
                member: "Response".to_owned(),
                body: vec![
                    Value::Uint(code),
                    options([("uris", Value::List("s".to_owned(), found))]),
                ],
                ..Message::default()
            }
        };
        // As respostas podem vir fora de ordem.
        let told = desk.hear(&response(&second, 0, &["file:///a%20b/%C3%A7"]));
        assert_eq!(told, Some(Told::Folder(errand(true), "/a b/ç".into())));
        assert_eq!(desk.hear(&response(&first, 1, &[])), None);
        assert_eq!(desk.hear(&response(&first, 0, &["file:///x"])), None);
        // Um sistema sem essa tela responde com um erro, ou aceita o pedido e depois diz que não deu.
        let asked = ask(&mut desk, false);
        let told = desk.hear(&response(&asked, 2, &[]));
        assert_eq!(told, Some(Told::Unasked(errand(false))));
        let asked = ask(&mut desk, true);
        let refused = Message {
            kind: Kind::Error,
            to: asked.serial,
            ..Message::default()
        };
        assert_eq!(desk.hear(&refused), Some(Told::Unasked(errand(true))));
        ask(&mut desk, true);
        assert!(desk.leftovers().contains(&Told::Unasked(errand(true))));
    }

    fn status(is_on: bool) -> Value {
        options([
            ("IsEnabled", Value::Bool(false)),
            ("ScreenReaderEnabled", Value::Bool(is_on)),
        ])
    }

    /// Ligar um leitor de tela com a janela aberta precisa bastar, e desligar também.
    #[test]
    fn leitor_de_tela_pode_chegar_e_ir_embora_a_qualquer_hora() {
        let (bus, other) = Bus::pipe();
        let mut desk = Desk::over(bus).unwrap();
        let mut system = Bus::over(other);
        let asked = system.read().unwrap();
        let find = |all: &[Message], member: &str| {
            let one = all.iter().find(|one| one.member == member);
            one.map(|one| one.serial).unwrap()
        };
        let reply = |to: u32, body: Value| Message {
            kind: Kind::Reply,
            to,
            body: vec![body],
            ..Message::default()
        };
        let signal = |member: &str, body: Vec<Value>| Message {
            kind: Kind::Signal,
            member: member.to_owned(),
            body,
            ..Message::default()
        };
        let changed = |is_on| signal("PropertiesChanged", vec![STATUS.into(), status(is_on)]);
        // Ninguém lê a tela ao abrir, e então nem se pergunta onde.
        let first = reply(find(&asked, "GetAll"), status(false));
        assert_eq!(desk.hear(&first), None);
        assert_eq!(desk.hear(&changed(true)), None);
        let asked = system.read().unwrap();
        let place = reply(find(&asked, "GetAddress"), "unix:path=/x".into());
        let found = Told::Reader(Some("unix:path=/x".to_owned()));
        assert_eq!(desk.hear(&place), Some(found));
        // Dizer de novo o que já se sabe não abre outra conversa.
        assert_eq!(desk.hear(&changed(true)), None);
        assert_eq!(desk.hear(&changed(false)), Some(Told::Reader(None)));
        // Desligado antes de a resposta chegar.
        assert_eq!(desk.hear(&changed(true)), None);
        let asked = system.read().unwrap();
        assert_eq!(desk.hear(&changed(false)), Some(Told::Reader(None)));
        let late = reply(find(&asked, "GetAddress"), "unix:path=/x".into());
        assert_eq!(desk.hear(&late), None);
        // O serviço que sabe disso pode nem existir ainda quando a janela abre.
        let name = |new: &str| vec![READER.0.into(), "".into(), new.into()];
        assert_eq!(desk.hear(&signal("NameOwnerChanged", name(":1.9"))), None);
        let asked = system.read().unwrap();
        let on = reply(find(&asked, "GetAll"), status(true));
        assert_eq!(desk.hear(&on), None);
        let gone = desk.hear(&signal("NameOwnerChanged", name("")));
        assert_eq!(gone, Some(Told::Reader(None)));
    }
}
