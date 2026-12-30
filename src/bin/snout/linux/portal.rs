//! The shortcut that opens Snout on the Wayland desktops that have a portal for it, such as KDE and Hyprland.
//!
//! On Wayland a program cannot listen for a key that is not its own. It asks the desktop environment, which shows the request to the user and reports when the key is pressed. In the end the user is who chooses the shortcut, on a screen of the environment.

use super::APP;
use super::bus::{Bus, Kind, Message, Value, options};
use super::combo::Combo;
use super::outside::Outcome;
use snout::text::{plain, text};
use std::io;

const PLACE: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const KEYS: &str = "org.freedesktop.portal.GlobalShortcuts";
/// The names we give the requests. The answer to each one arrives at a place that ends with it.
const MEETING: &str = "snout_meeting";
const BINDING: &str = "snout_binding";
const OPEN: &str = "open";

pub struct Portal {
    combo: Combo,
    /// The request that has not been accepted yet.
    asked: u32,
    session: String,
}

#[derive(Debug, PartialEq)]
pub enum Heard {
    /// The outcome, and the shortcut that ended up in effect, if the environment tells it. The user may have changed the one we asked for.
    Settled(Outcome, Option<Combo>),
    /// The shortcut was pressed, with the token that lets the window come in front of the others.
    Pressed(Option<String>),
}

/// KDE keeps a program's shortcut forever, and the next one it asked for would be ignored. Whoever wants to change it has to remove the one there first.
pub fn forget(bus: &mut Bus) -> io::Result<()> {
    let place = (
        "org.kde.kglobalaccel",
        "/kglobalaccel",
        "org.kde.KGlobalAccel",
    );
    bus.ask(place, "unregister", vec![APP.into(), OPEN.into()])
        .map(drop)
}

/// The shortcut as the environment tells it, which may be in the user's language. In that case it cannot be read.
fn read_trigger(text: &str) -> Option<Combo> {
    Combo::read(&text.replace("Meta+", "Super+"))
}

impl Portal {
    pub fn open(bus: &mut Bus, combo: Combo) -> io::Result<Self> {
        // The environment has to know whose the shortcut is. One that does not know this request refuses it, and it is not missed.
        let place = (PLACE, PATH, "org.freedesktop.host.portal.Registry");
        bus.call(place, "Register", vec![APP.into(), options([])])?;
        let names = [
            ("handle_token", MEETING.into()),
            ("session_handle_token", "snout".into()),
        ];
        let asked = bus.call((PLACE, PATH, KEYS), "CreateSession", vec![options(names)])?;
        Ok(Self {
            combo,
            asked,
            session: String::new(),
        })
    }

    fn bind(&mut self, bus: &mut Bus) -> io::Result<()> {
        let about = options([
            ("description", plain(text().icon_open).into()),
            ("preferred_trigger", self.combo.for_portal().into()),
        ]);
        let ours = Value::Group(vec![OPEN.into(), about]);
        let body = vec![
            Value::Path(self.session.clone()),
            Value::List("(sa{sv})".to_owned(), vec![ours]),
            "".into(),
            options([("handle_token", BINDING.into())]),
        ];
        self.asked = bus.call((PLACE, PATH, KEYS), "BindShortcuts", body)?;
        Ok(())
    }

    pub fn hear(&mut self, bus: &mut Bus, message: &Message) -> io::Result<Option<Heard>> {
        let lost = Ok(Some(Heard::Settled(Outcome::Lost, None)));
        match (message.kind, message.member.as_str()) {
            (Kind::Error, _) if message.to == self.asked => return lost,
            (Kind::Signal, "Response") => {
                let is_ok = message.body.first().and_then(Value::uint) == Some(0);
                let found = message.body.get(1);
                if message.path.ends_with(MEETING) {
                    let session = found.and_then(|found| found.get("session_handle"));
                    let Some(session) = session.and_then(Value::text).filter(|_| is_ok) else {
                        return lost;
                    };
                    session.clone_into(&mut self.session);
                    self.bind(bus)?;
                } else if message.path.ends_with(BINDING) {
                    let all = found.and_then(|found| found.get("shortcuts"));
                    let ours = all.and_then(|all| all.list().first());
                    let Some(ours) = ours.filter(|_| is_ok) else {
                        // Someone who closed the screen without confirming is left without a shortcut.
                        return Ok(Some(Heard::Settled(Outcome::Off, None)));
                    };
                    let about = ours.list().get(1);
                    let trigger = about.and_then(|about| about.get("trigger_description"));
                    let trigger = trigger.and_then(Value::text).unwrap_or_default();
                    let outcome = if trigger.is_empty() {
                        Outcome::Unset
                    } else {
                        Outcome::Done
                    };
                    return Ok(Some(Heard::Settled(outcome, read_trigger(trigger))));
                }
            }
            (Kind::Signal, "Activated") if message.interface == KEYS => {
                let is_ours = message.text(0) == self.session && message.text(1) == OPEN;
                let token = message
                    .body
                    .get(3)
                    .and_then(|all| all.get("activation_token"));
                let token = token.and_then(Value::text).map(str::to_owned);
                return Ok(is_ours.then_some(Heard::Pressed(token)));
            }
            _ => {}
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::super::combo::tests::of;
    use super::*;

    const SESSION: &str = "/org/freedesktop/portal/desktop/session/1_2/snout";

    fn response(name: &str, code: u32, found: Value) -> Message {
        Message {
            kind: Kind::Signal,
            path: format!("/org/freedesktop/portal/desktop/request/1_2/{name}"),
            member: "Response".to_owned(),
            body: vec![Value::Uint(code), found],
            ..Message::default()
        }
    }

    #[test]
    fn shortcut_is_requested_confirmed_and_heard() {
        let (mut bus, other) = Bus::pipe();
        let mut system = Bus::over(other);
        let mut portal = Portal::open(&mut bus, of("Ctrl+Alt+S")).unwrap();
        let asked = system.read().unwrap();
        assert_eq!(asked[0].member, "Register");
        assert_eq!(asked[1].member, "CreateSession");
        // An environment that does not know the registry refuses it, and the conversation goes on.
        let refused = |to: u32| Message {
            kind: Kind::Error,
            to,
            ..Message::default()
        };
        assert_eq!(
            portal.hear(&mut bus, &refused(asked[0].serial)).unwrap(),
            None
        );
        let found = options([("session_handle", SESSION.into())]);
        let heard = portal.hear(&mut bus, &response(MEETING, 0, found)).unwrap();
        assert_eq!(heard, None);
        let bind = system.read().unwrap().remove(0);
        assert_eq!(
            (bind.member.as_str(), bind.text(0)),
            ("BindShortcuts", SESSION)
        );
        let ours = &bind.body[1].list()[0].list()[1];
        let key = ours.get("preferred_trigger").and_then(Value::text);
        assert_eq!(key, Some("CTRL+ALT+s"));
        // The user may have changed the shortcut on the environment's screen, and some environments accept without giving any.
        for (trigger, outcome, combo) in [
            ("Meta+S", Outcome::Done, Some(of("Super+S"))),
            ("Strg+Alt+S", Outcome::Done, None),
            ("", Outcome::Unset, None),
        ] {
            let about = options([("trigger_description", trigger.into())]);
            let one = Value::Group(vec![OPEN.into(), about]);
            let all = Value::List("(sa{sv})".to_owned(), vec![one]);
            let done = response(BINDING, 0, options([("shortcuts", all)]));
            let heard = portal.hear(&mut bus, &done).unwrap();
            assert_eq!(heard, Some(Heard::Settled(outcome, combo)));
        }
        let press = |session: &str| Message {
            kind: Kind::Signal,
            interface: KEYS.to_owned(),
            member: "Activated".to_owned(),
            body: vec![
                Value::Path(session.to_owned()),
                OPEN.into(),
                Value::Wide(5),
                options([("activation_token", "abc".into())]),
            ],
            ..Message::default()
        };
        let heard = portal.hear(&mut bus, &press(SESSION)).unwrap();
        assert_eq!(heard, Some(Heard::Pressed(Some("abc".to_owned()))));
        assert_eq!(portal.hear(&mut bus, &press("/outra")).unwrap(), None);
    }

    #[test]
    fn no_portal_or_a_user_who_gives_up_means_no_shortcut() {
        let (mut bus, other) = Bus::pipe();
        let mut system = Bus::over(other);
        let mut portal = Portal::open(&mut bus, of("Ctrl+Alt+S")).unwrap();
        let asked = system.read().unwrap();
        let none = Message {
            kind: Kind::Error,
            to: asked[1].serial,
            ..Message::default()
        };
        let lost = Some(Heard::Settled(Outcome::Lost, None));
        assert_eq!(portal.hear(&mut bus, &none).unwrap(), lost);
        let quit = response(BINDING, 1, options([]));
        let off = Some(Heard::Settled(Outcome::Off, None));
        assert_eq!(portal.hear(&mut bus, &quit).unwrap(), off);
    }
}
