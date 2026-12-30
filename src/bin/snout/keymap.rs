//! As teclas que valem agora: as de fábrica, com o que a pessoa trocou por cima.
//!
//! Só o que ela mudou fica guardado e na memória, e quem não mudou nada só tem a tabela, que já faz parte do programa. Os comandos e o que é uma tecla são de cada sistema, e o resto é igual.

use crate::lists;
use snout::fold::folded;
use snout::text::Text;
use std::fmt::Debug;
use std::io;

/// Um comando que pode ter teclas.
pub trait Keyed: Copy + PartialEq + Debug + 'static {
    type Key: Copy + PartialEq + Debug + 'static;

    /// Um comando pode ter mais de uma, e a primeira é a que os menus mostram.
    const FACTORY: &'static [(Self, Self::Key)];

    /// O que divide a tecla com este, quando dois são o mesmo gesto.
    fn main(self) -> Self;
    /// O comando que se chama assim no código.
    fn named(name: &str) -> Option<Self>;
    fn write(key: Self::Key) -> String;
    /// `None` se o que está guardado não for de uma tecla que a janela possa dar.
    fn read(text: &str) -> Option<Self::Key>;
}

const NAME: &str = "Shortcuts";

#[derive(Clone, Debug, PartialEq)]
pub struct Keymap<C: Keyed> {
    /// Os comandos em que ela mexeu, cada um com todas as teclas que tem agora. Nenhuma quer dizer que ficou sem.
    changed: Vec<(C, Vec<C::Key>)>,
    /// O que está guardado e esta versão não entende. Quem volta de uma versão mais nova não perde o que escolheu nela.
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

    /// Todas as teclas de um comando. A primeira é a que os menus mostram.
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
            // Uma versão nova pode trazer de fábrica uma tecla que a pessoa já deu a outro comando.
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

    /// O comando passa a ter estas teclas, e só estas.
    pub fn set(&mut self, command: C, all: Vec<C::Key>) {
        let command = command.main();
        self.changed.retain(|row| row.0 != command);
        if all != factory(command) {
            self.changed.push((command, all));
        }
    }

    /// O comando passa a ter só esta tecla, que sai de quem a tinha.
    pub fn give(&mut self, command: C, key: C::Key) {
        self.free(key, command);
        self.set(command, vec![key]);
    }

    /// O comando volta a ter as de fábrica, mesmo as que estavam com outros. Devolve quais eram eles.
    pub fn restore(&mut self, command: C) -> Vec<C> {
        let command = command.main();
        self.set(command, factory(command));
        let losers = factory(command).into_iter();
        losers.filter_map(|key| self.free(key, command)).collect()
    }

    /// Tira a tecla de quem a tiver, menos deste.
    fn free(&mut self, key: C::Key, except: C) -> Option<C> {
        let owner = self.command_of(key)?;
        if owner == except.main() {
            return None;
        }
        let rest = self.each(owner).filter(|other| *other != key).collect();
        self.set(owner, rest);
        Some(owner)
    }

    /// O que se diz de um comando enquanto a pessoa não mexe nele: o de fábrica, se ela já o trocou, ou as outras teclas que ele tem.
    pub fn note(&self, t: &Text, command: C, name: impl Fn(C::Key) -> String) -> String {
        let names = |all: Vec<C::Key>| {
            let mut names: Vec<String> = Vec::new();
            for key in all {
                let name = name(key);
                // O + do teclado comum e o do numérico têm o mesmo nome.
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

/// Uma linha guardada: o nome do comando e os números das teclas. O nome é o que ele tem no código, e um teste impede que mude sem ninguém perceber.
pub fn read<C: Keyed>(line: &str) -> Option<(C, Vec<C::Key>)> {
    let (name, codes) = line.split_once('\t')?;
    let command = C::named(name)?;
    let codes = codes.split(',').filter(|code| !code.is_empty());
    let keys: Option<Vec<C::Key>> = codes.map(C::read).collect();
    Some((command, keys?))
}

/// Por que uma tecla não pode ser de um comando.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// Sem Ctrl nem Alt, ela serve para escrever.
    Plain,
    /// Já tem um uso na janela que não depende da pessoa: as setas, o Tab, colar.
    Fixed,
    /// Neste teclado ela escreve isto, porque no Windows o AltGr é o mesmo que Ctrl+Alt.
    #[cfg(windows)]
    Types(String),
}

impl Refusal {
    /// O mesmo, para mostrar abaixo do campo.
    pub fn reason(&self, t: &Text, name: &str) -> String {
        match self {
            Self::Plain => t.shortcuts_plain.replace('*', name),
            Self::Fixed => t.shortcuts_fixed.replace('*', name),
            #[cfg(windows)]
            Self::Types(typed) => t.key_types.replace('*', name).replace('#', typed),
        }
    }
}

/// Um comando com o nome dele e o caminho até lá pelos menus, sem as marcas do teclado.
pub struct Place<C> {
    pub command: C,
    pub name: String,
    pub path: String,
}

/// Os lugares de `all` que têm todas as palavras de `typed`: primeiro os que as têm no nome, depois os que precisam do caminho.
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
