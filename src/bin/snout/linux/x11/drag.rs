//! Dragging files with the mouse to another program on X11. The server doesn't help with this: the programs agreed among themselves on a conversation, XDND, in which the one dragging looks for who is under the mouse, tells what it has and waits to know whether they want it.

use super::super::canvas::Area;
use super::super::screen::{ASIDE, Clip, Tag};
use super::{ATOM, Ask, BUTTONS, MOVES, X11, signed, word};
use std::io;

/// The version of the conversation we speak, and the oldest one that can still be understood.
const VERSION: u8 = 5;
const LEAST: u8 = 3;
/// The key that gives up, in the number the server gives it.
const ESC: u8 = 9;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// The button is still down.
    Held,
    /// The button went up before the program said whether it wants it.
    Asked,
    /// It belongs to the other program, which may still be reading.
    Given,
}

/// What is being dragged.
pub struct Load {
    pub clip: Clip,
    step: Step,
    /// The drawing that follows the arrow.
    tag: u32,
    /// Who is under the mouse, and the version of its conversation.
    target: Option<(u32, u8)>,
    /// Whether it hasn't answered the last message yet, and whether after that the mouse has already gone elsewhere.
    is_waiting: bool,
    is_late: bool,
    is_welcome: bool,
}

impl X11 {
    /// A message from one program to another.
    fn tell(&mut self, to: u32, what: &str, data: [u32; 5]) {
        let ask = Ask::new(25, 0)
            .all(&[to, 0])
            .bytes(&[33, 32, 0, 0])
            .all(&[to, self.atom(what)])
            .all(&data);
        self.pipe.send(ask);
    }

    pub(super) fn load_up(&mut self, clip: Clip, tag: &Tag) -> io::Result<()> {
        self.give_up();
        let own = self.layers[0].id;
        let what = self.atom("XdndSelection");
        self.pipe.send(Ask::new(22, 0).all(&[own, what, self.time]));
        let forms: Vec<u32> = clip.forms().iter().map(|form| self.atom(form)).collect();
        self.write_words(own, self.atom("XdndTypeList"), ATOM, &forms);
        let ask = Ask::new(26, 0).u32(own);
        let ask = ask.u16((BUTTONS | MOVES) as u16).u8(1).u8(1);
        self.pipe.send(ask.all(&[0, 0, self.time]));
        self.load = Some(Load {
            clip,
            step: Step::Held,
            tag: self.tag(tag),
            target: None,
            is_waiting: false,
            is_late: false,
            is_welcome: false,
        });
        self.carry_on()
    }

    /// A window with no frame that the server paints on its own, with the drawing as background.
    fn tag(&mut self, tag: &Tag) -> u32 {
        let ((w, h), (x, y)) = (tag.size, self.beside());
        let window = self.window(Area::new(x, y, w, h), true).id;
        let image = self.new_id();
        let ask = Ask::new(53, 24).all(&[image, self.root]);
        self.pipe.send(ask.u16(w as u16).u16(h as u16));
        let ask = Ask::new(72, 2).all(&[image, self.pen]);
        let ask = ask.u16(w as u16).u16(h as u16).u16(0).u16(0);
        let mut ask = ask.bytes(&[0, 24, 0, 0]);
        // There is no transparency here, and the corners take the color of the outline.
        let line = tag.dots.get(w as usize / 2).copied().unwrap_or_default();
        let dots = tag.dots.iter();
        let dots = dots.map(|dot| if dot >> 24 == 0xFF { *dot } else { line });
        ask.0.extend(dots.flat_map(u32::to_ne_bytes));
        self.pipe.send(ask);
        self.pipe.send(Ask::new(2, 0).all(&[window, 1, image]));
        self.pipe.send(Ask::new(54, 0).u32(image));
        self.pipe.send(Ask::new(8, 0).u32(window));
        window
    }

    fn beside(&self) -> (i32, i32) {
        let aside = self.px(ASIDE);
        (self.place.0 + aside, self.place.1 + aside)
    }

    /// Who receives files under the mouse. Windows sit inside one another, and the one that receives may be deep inside the frame.
    fn receiver(&mut self) -> io::Result<Option<(u32, u8)>> {
        const DEEPEST: usize = 16;
        let ((x, y), aware) = (self.place, self.atom("XdndAware"));
        let mut window = self.root;
        for _ in 0..DEEPEST {
            let ask = Ask::new(40, 0).all(&[self.root, window]);
            let ask = ask.u16(x as u16).u16(y as u16);
            let Some(reply) = self.pipe.ask(ask)? else {
                break;
            };
            window = word(&reply, 8);
            if window == 0 {
                break;
            }
            let (kind, raw) = self.property(window, aware, false)?;
            if kind == ATOM && raw.len() >= 4 {
                let version = word(&raw, 0).min(VERSION.into()) as u8;
                return Ok((version >= LEAST).then_some((window, version)));
            }
        }
        Ok(None)
    }

    /// The mouse is somewhere else.
    fn carry_on(&mut self) -> io::Result<()> {
        let (own, (x, y)) = (self.layers[0].id, self.beside());
        let Some(tag) = self.load.as_ref().map(|load| load.tag) else {
            return Ok(());
        };
        let ask = Ask::new(12, 0).u32(tag).u16(3).u16(0);
        self.pipe.send(ask.all(&[x as u32, y as u32]));
        let target = self.receiver()?;
        let Some(load) = &mut self.load else {
            return Ok(());
        };
        if load.target != target {
            let old = std::mem::replace(&mut load.target, target);
            (load.is_waiting, load.is_late, load.is_welcome) = (false, false, false);
            let forms: Vec<&str> = load.clip.forms();
            if let Some((old, _)) = old {
                self.tell(old, "XdndLeave", [own, 0, 0, 0, 0]);
            }
            if let Some((new, version)) = target {
                let form = |at: usize| forms.get(at).map_or(0, |form| self.atom(form));
                let has_more = u32::from(forms.len() > 3);
                let head = u32::from(version) << 24 | has_more;
                self.tell(new, "XdndEnter", [own, head, form(0), form(1), form(2)]);
            }
        }
        self.point_there();
        Ok(())
    }

    /// Says where the mouse is to whoever is under it. The next message only goes out after this one is answered.
    fn point_there(&mut self) {
        let (own, (x, y)) = (self.layers[0].id, self.place);
        let copy = self.atom("XdndActionCopy");
        let Some(load) = &mut self.load else { return };
        let Some((to, _)) = load.target else { return };
        if std::mem::replace(&mut load.is_waiting, true) {
            load.is_late = true;
            return;
        }
        load.is_late = false;
        let place = (x as u32) << 16 | (y as u32 & 0xFFFF);
        self.tell(to, "XdndPosition", [own, 0, place, self.time, copy]);
    }

    /// While something is dragged, what the mouse and the key that gives up do belongs here. Returns whether the event did.
    pub(super) fn drag_on(&mut self, raw: &[u8]) -> io::Result<bool> {
        if self.load.as_ref().is_none_or(|l| l.step != Step::Held) {
            return Ok(false);
        }
        let code = raw[0] & 0x7F;
        if matches!(code, 4..=6) {
            self.time = word(raw, 4);
            self.place = (signed(raw, 20), signed(raw, 22));
        }
        match code {
            2 if raw[1] == ESC => self.give_up(),
            5 if raw[1] == 1 => self.let_go(),
            6 => self.carry_on()?,
            4..=8 => {}
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Releases the mouse and removes the drawing from the screen.
    fn release(&mut self) {
        if let Some(load) = &self.load {
            let tag = load.tag;
            self.pipe.send(Ask::new(27, 0).u32(0));
            self.pipe.send(Ask::new(4, 0).u32(tag));
            self.cursor = None;
        }
    }

    fn give_up(&mut self) {
        if self.load.as_ref().is_some_and(|l| l.step == Step::Held) {
            self.release();
        }
        let Some(load) = self.load.take() else { return };
        if let (Some((to, _)), true) = (load.target, load.step != Step::Given) {
            self.tell(to, "XdndLeave", [self.layers[0].id, 0, 0, 0, 0]);
        }
    }

    fn let_go(&mut self) {
        self.release();
        if let Some(load) = &mut self.load {
            load.step = Step::Asked;
        }
        self.hand_over();
    }

    /// Delivers, if the program has already said it wants it. If it hasn't answered yet, it waits for when it does.
    fn hand_over(&mut self) {
        let own = self.layers[0].id;
        let Some(load) = &mut self.load else { return };
        if load.step != Step::Asked || load.is_waiting && load.target.is_some() {
            return;
        }
        match load.target.filter(|_| load.is_welcome) {
            Some((to, _)) => {
                load.step = Step::Given;
                self.tell(to, "XdndDrop", [own, 0, self.time, 0, 0]);
            }
            None => self.give_up(),
        }
    }

    /// What the other program answered. Returns whether the message belonged to this conversation.
    pub(super) fn answered(&mut self, raw: &[u8]) -> bool {
        let (what, from, says) = (word(raw, 8), word(raw, 12), word(raw, 16));
        let is_status = what == self.atom("XdndStatus");
        if !is_status && what != self.atom("XdndFinished") {
            return false;
        }
        let Some(load) = &mut self.load else {
            return true;
        };
        // A late answer from one already left behind doesn't count.
        if load.target.is_none_or(|(to, _)| to != from) {
            return true;
        }
        if !is_status {
            self.load = None;
            return true;
        }
        if load.step == Step::Given {
            return true;
        }
        (load.is_waiting, load.is_welcome) = (false, says & 1 != 0);
        if std::mem::take(&mut load.is_late) {
            self.point_there();
        } else {
            self.hand_over();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::screen::{News, Post, Screen, form};
    use super::super::{NAMES, Pipe, half};
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc::{Receiver, channel};

    const ROOT: u32 = 1;
    const FRAME: u32 = 2;
    const TAKER: u32 = 3;
    const OWN: u32 = 9;

    /// Plays the server: to the right of x = 100 there is a program that receives files, inside its frame. What has no reply goes into the list.
    fn serve(mut socket: UnixStream, version: u32) -> Receiver<Vec<u8>> {
        let (out, asked) = channel();
        std::thread::spawn(move || {
            let mut count = 0u16;
            let mut head = [0; 4];
            while socket.read_exact(&mut head).is_ok() {
                count += 1;
                let mut raw = head.to_vec();
                raw.resize(usize::from(half(&head, 2)) * 4, 0);
                socket.read_exact(&mut raw[4..]).unwrap();
                let mut reply = vec![0u8; 32];
                reply[0] = 1;
                reply[2..4].copy_from_slice(&count.to_ne_bytes());
                match raw[0] {
                    40 => {
                        let child = match word(&raw, 8) {
                            ROOT if signed(&raw, 12) >= 100 => FRAME,
                            FRAME => TAKER,
                            _ => 0,
                        };
                        reply[8..12].copy_from_slice(&child.to_ne_bytes());
                    }
                    20 if word(&raw, 4) == TAKER => {
                        (reply[1], reply[4]) = (32, 1);
                        reply[8..12].copy_from_slice(&ATOM.to_ne_bytes());
                        reply[16] = 1;
                        reply.extend(version.to_ne_bytes());
                    }
                    20 => {}
                    _ => {
                        _ = out.send(raw);
                        continue;
                    }
                }
                socket.write_all(&reply).unwrap();
            }
        });
        asked
    }

    struct Talk {
        screen: X11,
        asked: Receiver<Vec<u8>>,
    }

    impl Talk {
        fn new(version: u32) -> Self {
            let (one, other) = UnixStream::pair().unwrap();
            let asked = serve(other, version);
            let (post, _) = Post::new().unwrap();
            let mut screen = X11::new(Pipe::over(one.into()), post, 0x100);
            screen.root = ROOT;
            screen.atoms = std::array::from_fn(|at| 1000 + at as u32);
            screen.layers.push(super::super::Window {
                id: OWN,
                ..Default::default()
            });
            (screen.time, screen.place) = (50, (10, 10));
            let mut this = Self { screen, asked };
            let clip = Clip {
                text: "/a".to_owned(),
                files: vec![b"/a".to_vec()],
                is_cut: false,
            };
            let tag = Tag {
                dots: vec![0xFFFF_FFFF; 6],
                size: (3, 2),
            };
            this.screen.drag(clip, tag);
            this
        }

        /// The requests without a reply that have gone out.
        fn sent(&mut self) -> Vec<Vec<u8>> {
            // A request with a reply at the end guarantees the earlier ones have been read.
            let ask = Ask::new(20, 0).all(&[ROOT, 0, 0, 0, 0]);
            self.screen.pipe.ask(ask).unwrap();
            self.asked.try_iter().collect()
        }

        /// The messages that went to the other program: the name and the five numbers.
        fn said(&mut self) -> Vec<(&'static str, [u32; 5])> {
            let sent = self.sent().into_iter().filter(|raw| raw[0] == 25);
            let read = sent.map(|raw| {
                let what = NAMES[(word(&raw, 20) - 1000) as usize];
                (what, std::array::from_fn(|at| word(&raw, 24 + at * 4)))
            });
            read.collect()
        }

        fn names(&mut self) -> Vec<&'static str> {
            self.said().into_iter().map(|(name, _)| name).collect()
        }

        fn mouse(&mut self, code: u8, x: u16) {
            let mut raw = vec![0u8; 32];
            (raw[0], raw[1], raw[4]) = (code, 1, 60);
            raw[20..22].copy_from_slice(&x.to_ne_bytes());
            raw[22..24].copy_from_slice(&7u16.to_ne_bytes());
            self.event(raw);
        }

        fn event(&mut self, raw: Vec<u8>) {
            let mut news: Vec<News> = Vec::new();
            self.screen.handle(raw, &mut news).unwrap();
            let is_quiet = self.screen.load.is_none() || news.is_empty();
            assert!(
                is_quiet,
                "the window cannot know about this mouse: {news:?}"
            );
        }

        fn answer(&mut self, what: &str, says: u32) {
            let mut raw = vec![33, 32, 0, 0];
            for part in [OWN, self.screen.atom(what), TAKER, says, 0, 0, 0] {
                raw.extend(part.to_ne_bytes());
            }
            self.event(raw);
        }
    }

    #[test]
    fn file_reaches_whoever_says_they_want_it() {
        let mut talk = Talk::new(5);
        assert!(talk.said().is_empty(), "there is nobody under the mouse");
        talk.mouse(6, 150);
        let said = talk.said();
        let forms = [form::FILES, form::GNOME, form::TEXTS[0]].map(|f| talk.screen.atom(f));
        let head = 5 << 24 | 1;
        assert_eq!(
            said[0],
            ("XdndEnter", [OWN, head, forms[0], forms[1], forms[2]])
        );
        let copy = talk.screen.atom("XdndActionCopy");
        assert_eq!(said[1], ("XdndPosition", [OWN, 0, 150 << 16 | 7, 60, copy]));
        // It hasn't answered yet, and the places in the middle of the way don't matter.
        talk.mouse(6, 160);
        talk.mouse(6, 170);
        assert!(talk.said().is_empty());
        talk.answer("XdndStatus", 1);
        assert_eq!(talk.said()[0].1[2], 170 << 16 | 7);
        // The button goes up before the answer, and the delivery waits for it.
        talk.mouse(5, 170);
        assert!(talk.said().is_empty());
        talk.answer("XdndStatus", 1);
        assert_eq!(talk.names(), ["XdndDrop"]);
        assert!(talk.screen.load.is_some(), "it has yet to read");
        talk.answer("XdndFinished", 1);
        assert!(talk.screen.load.is_none());
    }

    #[test]
    fn whoever_does_not_want_it_does_not_get_it() {
        let mut talk = Talk::new(5);
        talk.mouse(6, 150);
        talk.answer("XdndStatus", 0);
        talk.mouse(5, 150);
        assert_eq!(talk.names(), ["XdndEnter", "XdndPosition", "XdndLeave"]);
        assert!(talk.screen.load.is_none());
        // A version that is too old is as if there were nobody.
        let mut talk = Talk::new(2);
        talk.mouse(6, 150);
        talk.mouse(5, 150);
        assert!(talk.said().is_empty());
        assert!(talk.screen.load.is_none());
    }

    #[test]
    fn leaving_and_giving_up_tell_whoever_was_waiting() {
        let mut talk = Talk::new(4);
        talk.mouse(6, 150);
        talk.answer("XdndStatus", 1);
        assert_eq!(
            talk.said()[0].1[1] >> 24,
            4,
            "it speaks the version of the other one"
        );
        talk.mouse(6, 20);
        assert_eq!(talk.names(), ["XdndLeave"]);
        // The answer from one left behind doesn't count for the current place.
        talk.answer("XdndStatus", 1);
        talk.mouse(6, 150);
        let mut esc = vec![0u8; 32];
        (esc[0], esc[1]) = (2, ESC);
        talk.event(esc);
        assert_eq!(talk.names(), ["XdndEnter", "XdndPosition", "XdndLeave"]);
        assert!(talk.screen.load.is_none());
    }

    /// What is dragged and what was copied are separate things, and each one gets what it asked for.
    #[test]
    fn each_one_gets_what_it_asked_for() {
        let mut talk = Talk::new(5);
        talk.screen.clip.text = "copiado".to_owned();
        let given = |talk: &mut Talk, selection: &str| {
            let mut raw = vec![30, 0, 0, 0];
            let text = talk.screen.atom("UTF8_STRING");
            for part in [1, OWN, TAKER, talk.screen.atom(selection), text, 77, 0] {
                raw.extend(part.to_ne_bytes());
            }
            talk.sent();
            talk.event(raw);
            let sent = talk.sent();
            let written = sent.iter().find(|raw| raw[0] == 18)?;
            let len = word(written, 20) as usize;
            Some(String::from_utf8(written[24..24 + len].to_vec()).unwrap())
        };
        assert_eq!(given(&mut talk, "XdndSelection").unwrap(), "/a");
        assert_eq!(given(&mut talk, "CLIPBOARD").unwrap(), "copiado");
        talk.screen.load = None;
        assert_eq!(given(&mut talk, "XdndSelection").unwrap(), "");
    }
}
