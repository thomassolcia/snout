//! O processo que espera: mostra o ícone perto do relógio e ouve a tecla que abre o Snout.
//!
//! Ele só existe para quem ligou o ícone, ou escolheu uma tecla num ambiente que não a guarda por conta própria. Não tem janela, e quase nada do programa entra na memória com ele.

use super::bus::{Bus, Kind, Message, Value, options};
use super::combo::Combo;
use super::outside::{Outcome, Outside, Report};
use super::portal::{Heard, Portal};
use super::tray::{self, Asked, Choice};
use super::x11::Grab;
use super::{APP, APP_FACE, APP_PATH, HAS_ICON, QUIT, WAITER, sleep};
use snout::shelf;
use snout::text::text;
use std::collections::HashMap;
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Quem segura a tecla a manda várias vezes, e abrir uma janela leva um instante. Sem esta pausa abririam várias.
const PAUSE: Duration = Duration::from_millis(400);

/// Quem ouve a tecla.
enum Ears {
    None,
    X11(Grab),
    Portal(Portal),
}

struct Waiter {
    bus: Bus,
    wanted: Outside,
    ears: Ears,
    report: [Option<Outcome>; 2],
    /// A combinação que o ambiente disse que ficou.
    real: Option<Combo>,
    /// O pedido para entrar na barra do ambiente, e se ela o aceitou.
    asked: u32,
    is_shown: bool,
    /// Os pedidos para uma janela aberta aparecer, com a senha para o caso de não haver nenhuma.
    calls: HashMap<u32, Option<String>>,
    token: Option<String>,
    last: Option<Instant>,
    is_over: bool,
}

/// O aviso da barra de que tirou um ícone.
const GONE: &str = "StatusNotifierItemUnregistered";
/// O pedido para dar o lugar a outro.
const LEAVE: &str = "Leave";
const ICON: usize = 0;
const KEY: usize = 1;

/// Diz a quem espera que a tecla é outra.
pub const ANEW: &str = "anew";

/// Se a sessão é do X11, onde um programa pode ficar com uma tecla para si.
pub fn is_x11() -> bool {
    let has = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    has("DISPLAY") && !has("WAYLAND_DISPLAY")
}

impl Waiter {
    fn new(bus: Bus, wanted: Outside) -> Self {
        Self {
            bus,
            wanted,
            ears: Ears::None,
            report: [None; 2],
            real: None,
            asked: 0,
            is_shown: false,
            calls: HashMap::new(),
            token: None,
            last: None,
            is_over: false,
        }
    }

    fn start(&mut self, is_new: bool) -> io::Result<()> {
        // O mais novo fica com o nome, mesmo que o de antes não tenha respondido ao pedido de sair.
        const NEWEST: u32 = 1 | 2 | 4;
        self.bus.own(WAITER, NEWEST)?;
        self.report = [Some(Outcome::Off); 2];
        if self.wanted.has_icon {
            self.report[ICON] = None;
            // A barra pode nascer depois, ao entrar na sessão, ou cair e voltar.
            let name = tray::WATCHER.0;
            let rule = format!("type='signal',member='NameOwnerChanged',arg0='{name}'");
            self.bus.follow(&rule)?;
            self.bus.follow(&format!("type='signal',member='{GONE}'"))?;
            self.show()?;
        }
        let is_gnome = super::gnome::is_here();
        if is_new && !is_gnome && !is_x11() {
            super::portal::forget(&mut self.bus)?;
        }
        if !self.wanted.needs_waiter() {
            self.is_over = true;
            return Ok(());
        }
        if let Some(combo) = self.wanted.combo.filter(|_| !is_gnome) {
            if is_x11() {
                let (ears, outcome) = match Grab::open(combo) {
                    Ok(Some(grab)) => (Ears::X11(grab), Outcome::Done),
                    Ok(None) => (Ears::None, Outcome::Taken),
                    Err(_) => (Ears::None, Outcome::Lost),
                };
                (self.ears, self.report[KEY]) = (ears, Some(outcome));
            } else {
                self.report[KEY] = None;
                self.ears = Ears::Portal(Portal::open(&mut self.bus, combo)?);
            }
        }
        Ok(())
    }

    /// Entra na barra do ambiente, se houver uma.
    fn show(&mut self) -> io::Result<()> {
        // Só o lugar do ícone, e não um nome: a barra completa com o endereço desta conexão. Um nome passaria de um processo para o outro, e a barra tiraria o ícone do novo ao dar pela falta do antigo.
        let body = vec![tray::ITEM.into()];
        self.asked = self
            .bus
            .ask(tray::WATCHER, "RegisterStatusNotifierItem", body)?;
        Ok(())
    }

    /// O que já se sabe, quando se sabe tudo.
    fn settled(&mut self) -> Option<Report> {
        let [Some(icon), Some(key)] = self.report else {
            return None;
        };
        // Sem a tecla e sem o ícone não há por que ficar. Uma barra que falta ainda pode aparecer.
        let is_bound = matches!(key, Outcome::Done | Outcome::Unset);
        self.is_over |= !self.wanted.has_icon && !is_bound;
        let real = self.real;
        Some(Report { icon, key, real })
    }

    /// Pede à janela aberta que apareça. Se não houver nenhuma, o pedido volta como erro.
    fn call(&mut self) -> io::Result<()> {
        let now = Instant::now();
        if self.last.is_some_and(|last| now - last < PAUSE) {
            return Ok(());
        }
        self.last = Some(now);
        let token = self.token.take();
        let asked = activate(&mut self.bus, APP, token.as_deref())?;
        self.calls.insert(asked, token);
        Ok(())
    }

    fn hear(&mut self, message: &Message) -> io::Result<()> {
        let t = text();
        let is_error = message.kind == Kind::Error;
        if matches!(message.kind, Kind::Reply | Kind::Error) {
            if let Some(token) = self.calls.remove(&message.to) {
                if is_error {
                    // Quem removeu o Snout com ele no ar não quer mais o ícone.
                    self.is_over = !open(token);
                }
                return Ok(());
            }
            if message.to == self.asked {
                self.is_shown = !is_error;
                let outcome = if is_error {
                    Outcome::Lost
                } else {
                    Outcome::Done
                };
                self.report[ICON].get_or_insert(outcome);
            }
        }
        match (message.kind, message.member.as_str()) {
            (Kind::Signal, "NameLost") if message.text(0) == WAITER => self.is_over = true,
            (Kind::Signal, "NameOwnerChanged") if message.text(0) == tray::WATCHER.0 => {
                self.is_shown = false;
                if !message.text(2).is_empty() {
                    self.show()?;
                }
            }
            // Se quem saiu fomos nós, foi engano: há barra que confunde um endereço com outro que começa igual.
            (Kind::Signal, GONE) => {
                let item = message.text(0).strip_suffix(tray::ITEM);
                if item.is_some_and(|item| item == self.bus.address) {
                    self.show()?;
                }
            }
            (Kind::Call, LEAVE) if message.interface == APP_FACE => {
                // O próximo pede a mesma tecla e o mesmo lugar na barra assim que receber a resposta, e até lá os dois têm de estar livres.
                if let Ears::X11(grab) = &mut self.ears {
                    grab.leave()?;
                }
                self.ears = Ears::None;
                self.bus.disown(WAITER)?;
                self.bus.reply(message, vec![])?;
                self.is_over = true;
            }
            (Kind::Call, HAS_ICON) if message.interface == APP_FACE => {
                self.bus.reply(message, vec![Value::Bool(self.is_shown)])?;
            }
            (Kind::Call, _) => {
                let tip = match self.wanted.combo {
                    Some(combo) => format!("Snout ({})", combo.short(t.space_bar)),
                    None => "Snout".to_owned(),
                };
                let Some((body, asked)) = tray::answer(t, &tip, message) else {
                    return self.bus.refuse(message);
                };
                self.bus.reply(message, body)?;
                match asked {
                    Asked::Nothing => {}
                    Asked::Token(token) => self.token = Some(token),
                    Asked::Do(Choice::Open) => self.call()?,
                    Asked::Do(Choice::New) => self.is_over = !open(self.token.take()),
                    Asked::Do(Choice::Exit) => {
                        self.bus.signal(APP_PATH, APP_FACE, QUIT, vec![])?;
                        self.is_over = true;
                    }
                }
            }
            _ => {}
        }
        if let Ears::Portal(portal) = &mut self.ears {
            match portal.hear(&mut self.bus, message)? {
                Some(Heard::Settled(outcome, real)) => {
                    (self.report[KEY], self.real) = (Some(outcome), real);
                    self.wanted.combo = real.or(self.wanted.combo);
                }
                Some(Heard::Pressed(token)) => {
                    self.token = token;
                    self.call()?;
                }
                None => {}
            }
        }
        Ok(())
    }
}

/// Pede à janela mais antiga das que atendem por `name` que apareça. O `token` é a senha do ambiente para ela passar à frente das outras.
pub fn activate(bus: &mut Bus, name: &str, token: Option<&str>) -> io::Result<u32> {
    let data = match token {
        Some(token) => options([("activation-token", token.into())]),
        None => options([]),
    };
    let place = (name, APP_PATH, "org.freedesktop.Application");
    bus.ask(place, "Activate", vec![data])
}

/// Outra janela. Diz se o programa ainda existe.
fn open(token: Option<String>) -> bool {
    let Some(program) = super::myself() else {
        return false;
    };
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).stdout(Stdio::null());
    command.stderr(Stdio::null()).process_group(0);
    if let Some(token) = token {
        command.env("XDG_ACTIVATION_TOKEN", token);
    }
    _ = command.spawn();
    true
}

/// Tira da lista do sistema as janelas que já fecharam.
fn bury() {
    // SAFETY: a chamada só recolhe filhos que já acabaram, e ninguém aqui espera por um deles.
    while unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) } > 0 {}
}

/// Espera a resposta a um pedido, até o fim da paciência. O que chegar antes dela se perde.
fn answer(bus: &mut Bus, asked: u32) -> io::Result<Option<Message>> {
    const PATIENCE: Duration = Duration::from_secs(1);
    let end = Instant::now() + PATIENCE;
    while let Some(rest) = end.checked_duration_since(Instant::now()) {
        if !sleep(&[bus.fd()], Some(rest))[0] {
            break;
        }
        let mut all = bus.read()?.into_iter();
        if let Some(answer) = all.find(|one| one.to == asked) {
            return Ok(Some(answer));
        }
    }
    Ok(None)
}

pub fn run() -> io::Result<()> {
    snout::memory::share_one_heap();
    let mut bus = Bus::session()?;
    let asked = bus.ask((WAITER, APP_PATH, APP_FACE), LEAVE, vec![])?;
    answer(&mut bus, asked)?;
    let wanted = Outside::load(&shelf::home());
    let mut waiter = Waiter::new(bus, wanted);
    waiter.start(std::env::args().nth(2).as_deref() == Some(ANEW))?;
    let mut has_told = false;
    loop {
        if !has_told && let Some(report) = waiter.settled() {
            has_told = true;
            // Quem o abriu pode não querer saber.
            _ = writeln!(io::stdout(), "{}", report.line());
            snout::memory::give_back();
        }
        if waiter.is_over {
            return Ok(());
        }
        let ears = match &waiter.ears {
            Ears::X11(grab) => grab.fd(),
            _ => -1,
        };
        let woken = sleep(&[waiter.bus.fd(), ears], None);
        bury();
        if woken[0] {
            for message in waiter.bus.read()? {
                waiter.hear(&message)?;
            }
        }
        if woken[1]
            && let Ears::X11(grab) = &mut waiter.ears
            && grab.read()?
        {
            waiter.call()?;
        }
    }
}

/// Traz a janela que já atende por `name`. Diz se havia uma.
pub fn call(name: &str) -> bool {
    let token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
    let ask = || -> io::Result<bool> {
        let mut bus = Bus::session()?;
        let asked = activate(&mut bus, name, token.as_deref())?;
        let answer = answer(&mut bus, asked)?;
        Ok(answer.is_some_and(|answer| answer.kind == Kind::Reply))
    };
    ask().unwrap_or(false)
}

/// O que uma janela faz com os pedidos que chegam para ela.
#[derive(Debug, PartialEq)]
pub enum Called {
    /// Aparecer, com a senha para isso.
    Rise(Option<String>),
    Quit,
}

/// Lê um pedido feito a uma janela. `None` se for outra coisa.
pub fn read_call(message: &Message) -> Option<Called> {
    match (message.kind, message.member.as_str()) {
        (Kind::Call, "Activate") if message.path == APP_PATH => {
            let token = message
                .body
                .first()
                .and_then(|all| all.get("activation-token"));
            let token = token.and_then(Value::text).map(str::to_owned);
            Some(Called::Rise(token))
        }
        (Kind::Signal, QUIT) if message.interface == APP_FACE => Some(Called::Quit),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiter(wanted: Outside) -> (Waiter, Bus) {
        let (bus, other) = Bus::pipe();
        (Waiter::new(bus, wanted), Bus::over(other))
    }

    fn signal(member: &str, body: Vec<Value>) -> Message {
        Message {
            kind: Kind::Signal,
            member: member.to_owned(),
            body,
            ..Message::default()
        }
    }

    const WITH_ICON: Outside = Outside {
        has_icon: true,
        combo: None,
    };

    #[test]
    fn sem_nada_para_fazer_ele_toma_o_nome_e_sai() {
        let (mut waiter, mut system) = waiter(Outside::default());
        waiter.start(false).unwrap();
        let asked = system.read().unwrap();
        assert_eq!((asked.len(), asked[0].member.as_str()), (1, "RequestName"));
        assert!(waiter.is_over);
        assert_eq!(waiter.settled(), Some(Report::default()));
    }

    #[test]
    fn icone_entra_na_barra_que_nasce_depois() {
        let (mut waiter, mut system) = waiter(WITH_ICON);
        waiter.start(false).unwrap();
        let asked = system.read().unwrap();
        let register = |all: &[Message]| {
            let is_it = |one: &&Message| one.member == "RegisterStatusNotifierItem";
            all.iter().find(is_it).cloned()
        };
        let first = register(&asked).unwrap();
        assert_eq!(first.text(0), tray::ITEM);
        assert_eq!(waiter.settled(), None);
        let none = Message {
            kind: Kind::Error,
            to: first.serial,
            ..Message::default()
        };
        waiter.hear(&none).unwrap();
        assert_eq!(waiter.settled().unwrap().icon, Outcome::Lost);
        assert!(!waiter.is_over && !waiter.is_shown);
        let reply = |asked: &Message| Message {
            kind: Kind::Reply,
            to: asked.serial,
            ..Message::default()
        };
        let owner = |new: &str| {
            let name = tray::WATCHER.0;
            signal("NameOwnerChanged", vec![name.into(), "".into(), new.into()])
        };
        waiter.hear(&owner(":1.7")).unwrap();
        let again = register(&system.read().unwrap()).unwrap();
        waiter.hear(&reply(&again)).unwrap();
        // É o que a janela pergunta antes de se guardar nele.
        let has_icon = Message {
            path: APP_PATH.to_owned(),
            interface: APP_FACE.to_owned(),
            member: HAS_ICON.to_owned(),
            sender: ":1.9".to_owned(),
            ..Message::default()
        };
        waiter.hear(&has_icon).unwrap();
        waiter.hear(&owner("")).unwrap();
        waiter.hear(&has_icon).unwrap();
        let told = system.read().unwrap();
        let told: Vec<_> = told.iter().map(|one| one.body[0].uint()).collect();
        assert_eq!(told, [Some(1), Some(0)]);
        waiter
            .hear(&signal("NameLost", vec!["outro".into()]))
            .unwrap();
        assert!(!waiter.is_over);
        waiter
            .hear(&signal("NameLost", vec![WAITER.into()]))
            .unwrap();
        assert!(waiter.is_over);
    }

    /// A do sway compara os endereços só pelo começo, e ao fechar a janela `:1.2` tira o ícone de `:1.20`.
    #[test]
    fn icone_volta_quando_a_barra_o_tira_por_engano() {
        let (mut waiter, mut system) = waiter(WITH_ICON);
        let name = vec![":1.20".into()];
        system.signal("/", "x.y", "NameAcquired", name).unwrap();
        waiter.bus.read().unwrap();
        waiter.start(false).unwrap();
        system.read().unwrap();
        let mut gone = |name: &str| {
            let item = format!("{name}{}", tray::ITEM);
            let gone = signal("StatusNotifierItemUnregistered", vec![item.into()]);
            waiter.hear(&gone).unwrap();
            _ = waiter.bus.call((WAITER, "/", "x.y"), "Fim", vec![]);
            system.read().unwrap()[0].member.clone()
        };
        assert_eq!(gone(":1.2"), "Fim");
        assert_eq!(gone(":1.20"), "RegisterStatusNotifierItem");
    }

    #[test]
    fn quem_da_o_lugar_solta_o_nome_antes_de_responder() {
        let (mut waiter, mut system) = waiter(WITH_ICON);
        waiter.start(false).unwrap();
        system.read().unwrap();
        let leave = Message {
            path: APP_PATH.to_owned(),
            interface: APP_FACE.to_owned(),
            member: LEAVE.to_owned(),
            sender: ":1.9".to_owned(),
            serial: 7,
            ..Message::default()
        };
        waiter.hear(&leave).unwrap();
        assert!(waiter.is_over);
        let sent = system.read().unwrap();
        assert_eq!(sent[0].member, "ReleaseName");
        assert_eq!((sent[1].kind, sent[1].to), (Kind::Reply, 7));
    }

    #[test]
    fn clique_chama_a_janela_uma_vez_so_e_sair_fecha_todas() {
        let (mut waiter, mut system) = waiter(WITH_ICON);
        waiter.start(false).unwrap();
        system.read().unwrap();
        let ask = |member: &str, body| Message {
            path: "/StatusNotifierItem".to_owned(),
            interface: "org.kde.StatusNotifierItem".to_owned(),
            member: member.to_owned(),
            sender: ":1.5".to_owned(),
            serial: 9,
            body,
            ..Message::default()
        };
        let token = ask("ProvideXdgActivationToken", vec!["abc".into()]);
        waiter.hear(&token).unwrap();
        let click = ask("Activate", vec![Value::Int(0), Value::Int(0)]);
        waiter.hear(&click).unwrap();
        waiter.hear(&click).unwrap();
        let sent = system.read().unwrap();
        let calls: Vec<_> = sent.iter().filter_map(read_call).collect();
        assert_eq!(calls, [Called::Rise(Some("abc".to_owned()))]);
        let body = vec![Value::Int(4), "clicked".into(), "".into(), Value::Uint(0)];
        let exit = Message {
            path: "/Menu".to_owned(),
            interface: "com.canonical.dbusmenu".to_owned(),
            ..ask("Event", body)
        };
        waiter.hear(&exit).unwrap();
        let sent = system.read().unwrap();
        assert_eq!(sent.iter().find_map(read_call), Some(Called::Quit));
        assert!(waiter.is_over);
    }
}
