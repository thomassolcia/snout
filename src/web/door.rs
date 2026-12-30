//! The password of the browser search, and who has already logged in with it.
//!
//! All that is stored is a slow computation made from the password and a random number, from which it doesn't come back. Whoever gets it right receives a random code that holds until Snout stops serving or the time runs out.

use super::system::{random, stretch};
use std::collections::HashMap;
use std::io;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const SHORTEST: usize = 8;
pub const LONGEST: usize = 128;
/// A few tenths of a second per attempt, which don't bother whoever knows the password.
const ROUNDS: u32 = 600_000;
/// A damaged record can't leave the process doing math for hours.
const SANE: std::ops::RangeInclusive<u32> = 1000..=5_000_000;
/// The name of the code in the browser.
const COOKIE: &str = "snout";
const LASTS: Duration = Duration::from_secs(12 * 3600);
const MOST_INSIDE: usize = 50;
/// How long a wrong password waits. Only one is checked at a time, so this is also the pace of whoever tries to guess.
const PENALTY: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq)]
pub struct Secret {
    salt: [u8; 16],
    rounds: u32,
    hash: [u8; 32],
}

impl Secret {
    pub const SIZE: usize = 52;

    pub fn new(password: &str) -> io::Result<Self> {
        Self::with(password, ROUNDS)
    }

    /// With few rounds, for the tests that aren't about the computation. Without optimization, the full one takes seconds on Linux.
    #[cfg(test)]
    pub fn quick(password: &str) -> Self {
        Self::with(password, *SANE.start()).unwrap()
    }

    fn with(password: &str, rounds: u32) -> io::Result<Self> {
        let salt = random()?;
        Ok(Self {
            salt,
            rounds,
            hash: stretch(password, &salt, rounds)?,
        })
    }

    pub fn opens(&self, password: &str) -> bool {
        let Ok(hash) = stretch(password, &self.salt, self.rounds) else {
            return false;
        };
        // Compares everything even after the first difference, so the time doesn't say where it is.
        let pairs = hash.iter().zip(&self.hash);
        pairs.fold(0, |all, (a, b)| all | (a ^ b)) == 0
    }

    pub fn encode(&self) -> Vec<u8> {
        [&self.salt[..], &self.rounds.to_le_bytes(), &self.hash].concat()
    }

    pub fn decode(raw: &[u8]) -> Option<Self> {
        let (salt, rest) = raw.split_first_chunk()?;
        let (rounds, hash) = rest.split_first_chunk()?;
        let rounds = u32::from_le_bytes(*rounds);
        SANE.contains(&rounds).then_some(Self {
            salt: *salt,
            rounds,
            hash: hash.try_into().ok()?,
        })
    }
}

#[derive(Debug, PartialEq)]
pub enum Entry {
    /// What the browser starts sending.
    Open(String),
    Wrong,
    /// Another password is being checked.
    Busy,
}

/// Who can see the search. Without a password, everyone who gets this far.
#[derive(Default)]
pub struct Door {
    secret: Option<Secret>,
    inside: Mutex<HashMap<String, Instant>>,
    trying: Mutex<()>,
}

impl Door {
    pub fn new(secret: Option<Secret>) -> Self {
        Self {
            secret,
            ..Default::default()
        }
    }

    pub fn has_lock(&self) -> bool {
        self.secret.is_some()
    }

    pub fn enter(&self, password: &str) -> Entry {
        let Some(secret) = &self.secret else {
            return Entry::Wrong;
        };
        // Whoever waits their turn would hold a connection, and with few of them nobody else would get in.
        let Ok(_turn) = self.trying.try_lock() else {
            return Entry::Busy;
        };
        if password.len() > LONGEST || !secret.opens(password) {
            std::thread::sleep(PENALTY);
            return Entry::Wrong;
        }
        let Ok(code) = random::<32>() else {
            return Entry::Busy;
        };
        let code: String = code.iter().map(|b| format!("{b:02x}")).collect();
        let mut inside = self.inside.lock().unwrap();
        inside.retain(|_, since| since.elapsed() < LASTS);
        if inside.len() >= MOST_INSIDE
            && let Some(oldest) = inside.iter().min_by_key(|(_, since)| **since)
        {
            let oldest = oldest.0.clone();
            inside.remove(&oldest);
        }
        inside.insert(code.clone(), Instant::now());
        Entry::Open(format!(
            "{COOKIE}={code}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}",
            LASTS.as_secs()
        ))
    }

    /// Whether whoever sent these cookies can see the search.
    pub fn knows(&self, cookies: &str) -> bool {
        let is_known = |code: &str| {
            let inside = self.inside.lock().unwrap();
            inside
                .get(code)
                .is_some_and(|since| since.elapsed() < LASTS)
        };
        self.secret.is_none() || code(cookies).is_some_and(is_known)
    }

    /// Forgets whoever is leaving, and returns what erases the code in the browser.
    pub fn leave(&self, cookies: &str) -> String {
        if let Some(code) = code(cookies) {
            self.inside.lock().unwrap().remove(code);
        }
        format!("{COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0")
    }
}

fn code(cookies: &str) -> Option<&str> {
    let mut pairs = cookies
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='));
    pairs.find(|(name, _)| *name == COOKIE).map(|pair| pair.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_opens_and_is_not_stored() {
        let secret = Secret::new("praia-2024").unwrap();
        assert!(secret.opens("praia-2024"));
        let raw = secret.encode();
        assert_eq!(raw.len(), Secret::SIZE);
        assert!(memchr::memmem::find(&raw, b"praia").is_none());
        assert_eq!(Secret::decode(&raw), Some(secret.clone()));
        let quick = Secret::quick("praia-2024");
        assert!(!quick.opens("praia-2025") && !quick.opens(""));
        // The same password gives another computation, or whoever saw two equal ones would know they are the same.
        assert_ne!(Secret::quick("praia-2024"), quick);
        assert_eq!(Secret::decode(&raw[1..]), None);
        let mut endless = raw;
        endless[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Secret::decode(&endless), None);
    }

    /// The example published in RFC 7914. The computation has to be the same in any version, or today's password would stop opening.
    #[test]
    fn password_computation_is_the_standard_one() {
        let hash = stretch("passwd", b"salt", 1).unwrap();
        let text: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            text,
            "55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc"
        );
    }

    #[test]
    fn only_whoever_has_the_code_gets_in() {
        let door = Door::new(Some(Secret::quick("praia-2024")));
        assert!(door.has_lock() && !door.knows("") && !door.knows("snout="));
        assert_eq!(door.enter("errada"), Entry::Wrong);
        let Entry::Open(cookie) = door.enter("praia-2024") else {
            panic!("the right password did not open it");
        };
        assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
        let sent = format!("outro=1; {}", cookie.split(';').next().unwrap());
        assert!(door.knows(&sent));
        assert!(!door.knows(&sent[..sent.len() - 1]));
        door.leave(&sent);
        assert!(!door.knows(&sent));
        assert!(Door::new(None).knows(""));
    }

    #[test]
    fn one_password_at_a_time() {
        let door = Door::new(Some(Secret::quick("praia-2024")));
        let _turn = door.trying.lock().unwrap();
        assert_eq!(door.enter("praia-2024"), Entry::Busy);
    }
}
