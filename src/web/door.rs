//! A senha da busca pelo navegador, e quem já entrou com ela.
//!
//! No registro fica só uma conta demorada feita com a senha e um número sorteado, de onde ela não volta. Quem acerta recebe um código sorteado que vale até o Snout parar de atender ou o prazo acabar.

use std::collections::HashMap;
use std::io;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::NTSTATUS;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_HMAC_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptDeriveKeyPBKDF2,
    BCryptGenRandom,
};

pub const SHORTEST: usize = 8;
pub const LONGEST: usize = 128;
/// Uns décimos de segundo por tentativa, que não incomodam quem sabe a senha.
const ROUNDS: u32 = 600_000;
/// Um registro estragado não pode deixar o processo horas fazendo contas.
const SANE: std::ops::RangeInclusive<u32> = 1000..=5_000_000;
/// O nome do código no navegador.
const COOKIE: &str = "snout";
const LASTS: Duration = Duration::from_secs(12 * 3600);
const MOST_INSIDE: usize = 50;
/// Quanto uma senha errada espera. Só uma é conferida por vez, então isto também é o ritmo de quem tenta adivinhar.
const PENALTY: Duration = Duration::from_secs(1);

fn check(status: NTSTATUS) -> io::Result<()> {
    if status < 0 {
        return Err(io::Error::other(format!("0x{status:08X}")));
    }
    Ok(())
}

fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut out = [0; N];
    let how = BCRYPT_USE_SYSTEM_PREFERRED_RNG;
    // SAFETY: o destino tem o tamanho informado.
    check(unsafe { BCryptGenRandom(std::ptr::null_mut(), out.as_mut_ptr(), N as u32, how) })?;
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Secret {
    salt: [u8; 16],
    rounds: u32,
    hash: [u8; 32],
}

fn stretch(password: &str, salt: &[u8], rounds: u32) -> io::Result<[u8; 32]> {
    let mut out = [0; 32];
    // SAFETY: cada espaço vai com o próprio tamanho.
    check(unsafe {
        BCryptDeriveKeyPBKDF2(
            BCRYPT_HMAC_SHA256_ALG_HANDLE,
            password.as_ptr(),
            password.len() as u32,
            salt.as_ptr(),
            salt.len() as u32,
            rounds.into(),
            out.as_mut_ptr(),
            out.len() as u32,
            0,
        )
    })?;
    Ok(out)
}

impl Secret {
    pub const SIZE: usize = 52;

    pub fn new(password: &str) -> io::Result<Self> {
        let salt = random()?;
        Ok(Self {
            salt,
            rounds: ROUNDS,
            hash: stretch(password, &salt, ROUNDS)?,
        })
    }

    pub fn opens(&self, password: &str) -> bool {
        let Ok(hash) = stretch(password, &self.salt, self.rounds) else {
            return false;
        };
        // Compara tudo mesmo depois da primeira diferença, para o tempo não dizer onde ela está.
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
    /// O que o navegador passa a mandar.
    Open(String),
    Wrong,
    /// Outra senha está sendo conferida.
    Busy,
}

/// Quem pode ver a busca. Sem senha, todo mundo que chega até aqui.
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
        // Quem espera a vez seguraria uma conexão, e com poucas delas ninguém mais entraria.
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

    /// Se quem mandou estes cookies pode ver a busca.
    pub fn knows(&self, cookies: &str) -> bool {
        let is_known = |code: &str| {
            let inside = self.inside.lock().unwrap();
            inside
                .get(code)
                .is_some_and(|since| since.elapsed() < LASTS)
        };
        self.secret.is_none() || code(cookies).is_some_and(is_known)
    }

    /// Esquece quem está saindo, e devolve o que apaga o código no navegador.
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
    fn senha_abre_e_nao_fica_guardada() {
        let secret = Secret::new("praia-2024").unwrap();
        assert!(secret.opens("praia-2024"));
        assert!(!secret.opens("praia-2025") && !secret.opens(""));
        let raw = secret.encode();
        assert_eq!(raw.len(), Secret::SIZE);
        assert!(memchr::memmem::find(&raw, b"praia").is_none());
        assert_eq!(Secret::decode(&raw), Some(secret.clone()));
        // A mesma senha dá outra conta, senão quem visse duas iguais saberia que são.
        assert_ne!(Secret::new("praia-2024").unwrap(), secret);
        assert_eq!(Secret::decode(&raw[1..]), None);
        let mut endless = raw;
        endless[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Secret::decode(&endless), None);
    }

    /// O exemplo publicado na RFC 7914. A conta tem de ser a mesma em qualquer versão, senão a senha de hoje deixaria de abrir.
    #[test]
    fn conta_da_senha_e_a_do_padrao() {
        let hash = stretch("passwd", b"salt", 1).unwrap();
        let text: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            text,
            "55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc"
        );
    }

    #[test]
    fn so_entra_quem_tem_o_codigo() {
        let door = Door::new(Some(Secret::new("praia-2024").unwrap()));
        assert!(door.has_lock() && !door.knows("") && !door.knows("snout="));
        assert_eq!(door.enter("errada"), Entry::Wrong);
        let Entry::Open(cookie) = door.enter("praia-2024") else {
            panic!("a senha certa não abriu");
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
    fn uma_senha_por_vez() {
        let door = Door::new(Some(Secret::new("praia-2024").unwrap()));
        let _turn = door.trying.lock().unwrap();
        assert_eq!(door.enter("praia-2024"), Entry::Busy);
    }
}
