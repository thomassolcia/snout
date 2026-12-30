//! The slow computation of the password, which is PBKDF2 with SHA-256. Windows has its own, and on Linux it lives in libraries not every computer has.

use crate::property::hash::{BLOCK, START, sha256};

fn bytes(words: [u32; 8]) -> [u8; 32] {
    let mut out = [0; 32];
    for (to, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *to = word.to_be_bytes();
    }
    out
}

/// Finishes the computation of a text whose first `before` bytes have already been added into `state`.
fn finish(mut state: [u32; 8], before: usize, rest: &[u8]) -> [u32; 8] {
    let bits = (before + rest.len()) as u64 * 8;
    let mut text = [rest, &[0x80]].concat();
    text.resize((text.len() + 8).next_multiple_of(BLOCK) - 8, 0);
    text.extend(bits.to_be_bytes());
    for block in text.as_chunks::<BLOCK>().0 {
        sha256(&mut state, block);
    }
    state
}

pub fn stretch(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
    let mut key = [0; BLOCK];
    if password.len() > BLOCK {
        key[..32].copy_from_slice(&bytes(finish(START, 0, password)));
    } else {
        key[..password.len()].copy_from_slice(password);
    }
    // Each round adds two texts that start with a block made from the password, always the same ones. Computed just once, the round is left with half the work.
    let halves = [0x36, 0x5C].map(|mark| {
        let mut state = START;
        sha256(&mut state, &key.map(|byte| byte ^ mark));
        state
    });
    let first = finish(halves[0], BLOCK, &[salt, &1u32.to_be_bytes()].concat());
    let mut turn = finish(halves[1], BLOCK, &bytes(first));
    let mut out = turn;
    // From here on each text is the password block and 32 bytes, and its end is always the same.
    let mut block = [0; BLOCK];
    block[32] = 0x80;
    block[BLOCK - 8..].copy_from_slice(&((BLOCK as u64 + 32) * 8).to_be_bytes());
    for _ in 1..rounds {
        for half in halves {
            block[..32].copy_from_slice(&bytes(turn));
            turn = half;
            sha256(&mut turn, &block);
        }
        for (all, word) in out.iter_mut().zip(turn) {
            *all ^= word;
        }
    }
    bytes(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Results from OpenSSL, with passwords of sizes around one block, which is where the computation changes its way.
    #[test]
    fn password_computation_matches_another_programs() {
        for (len, wanted) in [
            (
                8,
                "227ee9ef69f7c9b89727e9dab9013022395addf797c1fc02105fd33e30b68548",
            ),
            (
                55,
                "da07d5b9db6cf3a441b5e29330cae2daa6a701e052298708dbf3855165472837",
            ),
            (
                64,
                "df799487007f8523958fd5f9f79586fb03d22de88cbc4db5078fa86cfc68abad",
            ),
            (
                65,
                "53d0dd50ada205b455478ae6b7f651e71969aee1ad24ddba7e43803a25b120aa",
            ),
            (
                128,
                "8705a25e8ea7f3bcfe5efd96e7a26c175414c38c919eca92921f50561026a9cf",
            ),
        ] {
            let hash = stretch("a".repeat(len).as_bytes(), b"0123456789abcdef", 1000);
            let text = hash.map(|byte| format!("{byte:02x}")).concat();
            assert_eq!(text, wanted, "{len}");
        }
    }

    /// A password created on one system has to open on the other.
    #[cfg(windows)]
    #[test]
    fn password_computation_is_the_same_as_windows() {
        let text: String = ('!'..='~').cycle().take(130).collect();
        for len in 0..text.len() {
            let (password, salt) = (&text[..len], &text.as_bytes()[len / 2..]);
            let rounds = 1 + len as u32 % 3;
            let theirs = super::super::system::stretch(password, salt, rounds).unwrap();
            assert_eq!(stretch(password.as_bytes(), salt, rounds), theirs, "{len}");
        }
    }
}
