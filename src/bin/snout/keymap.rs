//! The keys in effect now: the default ones, with what the user changed on top.
//!
//! Only what they changed is saved and kept in memory, and someone who changed nothing only has the table, which is already part of the program. The commands and what a key is belong to each system, and the rest is the same.

use crate::lists;
use snout::fold::folded;
use snout::text::Text;
use std::fmt::Debug;
use std::io;

/// A command that can have keys.
pub trait Keyed: Copy + PartialEq + Debug + 'static {
    type Key: Copy + PartialEq + Debug + 'static;

    /// A command can have more than one, and the first is the one the menus show.
    const FACTORY: &'static [(Self, Self::Key)];

    /// The one that shares the key with this one, when two are the same gesture.
    fn main(self) -> Self;
    /// The command that has this name in the code.
    fn named(name: &str) -> Option<Self>;
    fn write(key: Self::Key) -> String;
    /// `None` if what is saved is not a key the window can assign.
    fn read(text: &str) -> Option<Self::Key>;
}

const NAME: &str = "Shortcuts";

#[derive(Clone, Debug, PartialEq)]
pub struct Keymap<C: Keyed> {
    /// The commands the user touched, each with all the keys it has now. None means it was left without one.
    changed: Vec<(C, Vec<C::Key>)>,
    /// What is saved and this version does not understand. Someone who goes back from a newer version does not lose what they chose in it.
    unknown: Vec<String>,
}

impl<C: Keyed> Default for Keymap<C> {
    fn default() -> Self {
        Self {
            changed: Vec::new(),
            unknown: Vec::new(),
        }
    }
}

impl<C: Keyed> Keymap<C> {
    pub fn load(key: &str) -> io::Result<Self> {
        let mut keys = Self::default();
        for line in lists::load(key, NAME)? {
            match read(&line) {
                Some((command, all)) => keys.set(command, all),
                None => keys.unknown.push(line),
            }
        }
        Ok(keys)
    }

    pub fn save(&self, key: &str) -> io::Result<()> {
        let changed = self.changed.iter().map(|(command, all)| {
            let codes: Vec<String> = all.iter().map(|key| C::write(*key)).collect();
            format!("{command:?}\t{}", codes.join(","))
        });
        let lines: Vec<String> = changed.chain(self.unknown.iter().cloned()).collect();
        lists::save(key, NAME, &lines)
    }

    /// All the keys of a command. The first is the one the menus show.
    pub fn of(&self, command: C) -> Vec<C::Key> {
        self.each(command).collect()
    }

    pub fn first(&self, command: C) -> Option<C::Key> {
        self.each(command).next()
    }

    fn each(&self, command: C) -> impl Iterator<Item = C::Key> {
        let command = command.main();
        let own = self.own(command);
        let factory = C::FACTORY
            .iter()
            .filter(move |row| row.0 == command && own.is_none())
            .map(|row| row.1)
            // A new version may bring as default a key the user has already given to another command.
            .filter(|key| !self.is_given(*key));
        own.into_iter().flatten().copied().chain(factory)
    }

    fn own(&self, command: C) -> Option<&Vec<C::Key>> {
        let mut changed = self.changed.iter();
        changed.find(|row| row.0 == command).map(|row| &row.1)
    }

    fn is_given(&self, key: C::Key) -> bool {
        self.changed.iter().any(|row| row.1.contains(&key))
    }

    pub fn command_of(&self, key: C::Key) -> Option<C> {
        let mut changed = self.changed.iter();
        if let Some(row) = changed.find(|row| row.1.contains(&key)) {
            return Some(row.0);
        }
        let row = C::FACTORY.iter().find(|row| row.1 == key)?;
        self.own(row.0).is_none().then_some(row.0)
    }

    pub fn is_changed(&self, command: C) -> bool {
        self.own(command.main()).is_some()
    }

    pub fn has_changed(&self) -> bool {
        !self.changed.is_empty()
    }

    /// The command now has these keys, and only these.
    pub fn set(&mut self, command: C, all: Vec<C::Key>) {
        let command = command.main();
        self.changed.retain(|row| row.0 != command);
        if all != factory(command) {
            self.changed.push((command, all));
        }
    }

    /// The command now has only this key, which is taken from whoever had it.
    pub fn give(&mut self, command: C, key: C::Key) {
        self.free(key, command);
        self.set(command, vec![key]);
    }

    /// The command goes back to its default keys, even those that were with others. Returns which ones those were.
    pub fn restore(&mut self, command: C) -> Vec<C> {
        let command = command.main();
        self.set(command, factory(command));
        let losers = factory(command).into_iter();
        losers.filter_map(|key| self.free(key, command)).collect()
    }

    /// Takes the key from whoever has it, except this one.
    fn free(&mut self, key: C::Key, except: C) -> Option<C> {
        let owner = self.command_of(key)?;
        if owner == except.main() {
            return None;
        }
        let rest = self.each(owner).filter(|other| *other != key).collect();
        self.set(owner, rest);
        Some(owner)
    }

    /// What is said about a command while the user is not changing it: the default key, if they have already replaced it, or the other keys it has.
    pub fn note(&self, t: &Text, command: C, name: impl Fn(C::Key) -> String) -> String {
        let names = |all: Vec<C::Key>| {
            let mut names: Vec<String> = Vec::new();
            for key in all {
                let name = name(key);
                // The + of the main keyboard and that of the numeric keypad have the same name.
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            names
        };
        if self.is_changed(command) {
            let factory = names(factory(command.main()));
            return match factory.first() {
                Some(first) => t.shortcuts_factory.replace('*', first),
                None => t.shortcuts_factory_none.to_owned(),
            };
        }
        match names(self.of(command)).get(1..) {
            Some(others) if !others.is_empty() => t.shortcuts_also.replace('*', &others.join(", ")),
            _ => t.shortcuts_hint.to_owned(),
        }
    }
}

pub fn factory<C: Keyed>(command: C) -> Vec<C::Key> {
    let all = C::FACTORY.iter().filter(|row| row.0 == command);
    all.map(|row| row.1).collect()
}

/// A saved line: the name of the command and the numbers of the keys. The name is the one it has in the code, and a test keeps it from changing without anyone noticing.
pub fn read<C: Keyed>(line: &str) -> Option<(C, Vec<C::Key>)> {
    let (name, codes) = line.split_once('\t')?;
    let command = C::named(name)?;
    let codes = codes.split(',').filter(|code| !code.is_empty());
    let keys: Option<Vec<C::Key>> = codes.map(C::read).collect();
    Some((command, keys?))
}

/// Why a key cannot belong to a command.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// Without Ctrl or Alt, it is for typing.
    Plain,
    /// It already has a use in the window that does not depend on the user: the arrows, Tab, paste.
    Fixed,
    /// On this keyboard it types this, because on Windows AltGr is the same as Ctrl+Alt.
    #[cfg(windows)]
    Types(String),
}

impl Refusal {
    /// The same, to show below the field.
    pub fn reason(&self, t: &Text, name: &str) -> String {
        match self {
            Self::Plain => t.shortcuts_plain.replace('*', name),
            Self::Fixed => t.shortcuts_fixed.replace('*', name),
            #[cfg(windows)]
            Self::Types(typed) => t.key_types.replace('*', name).replace('#', typed),
        }
    }
}

/// A command with its name and the way to it through the menus, without the keyboard marks.
pub struct Place<C> {
    pub command: C,
    pub name: String,
    pub path: String,
}

/// The places in `all` that have all the words of `typed`: first those that have them in the name, then those that need the path.
pub fn matching<C>(all: &[Place<C>], typed: &str) -> Vec<usize> {
    let typed = folded(typed.as_bytes());
    let words = typed.split(|b| *b == b' ').filter(|word| !word.is_empty());
    let words: Vec<_> = words.collect();
    let has_all = |line: &str| {
        let line = folded(line.as_bytes());
        let mut words = words.iter();
        words.all(|word| memchr::memmem::find(&line, word).is_some())
    };
    let (mut found, mut rest) = (Vec::new(), Vec::new());
    for (at, place) in all.iter().enumerate() {
        if has_all(&place.name) {
            found.push(at);
        } else if has_all(&format!("{} {}", place.name, place.path)) {
            rest.push(at);
        }
    }
    found.append(&mut rest);
    found
}
