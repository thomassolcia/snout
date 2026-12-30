//! A conta demorada da senha, que é o PBKDF2 com o SHA-256. O Windows tem a dele, e no Linux ela mora em bibliotecas que nem todo computador traz.

use crate::property::hash::{BLOCK, START, sha256};

fn bytes(words: [u32; 8]) -> [u8; 32] {
    let mut out = [0; 32];
    for (to, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *to = word.to_be_bytes();
    }
    out
}

/// Termina a conta de um texto que já teve os primeiros `before` bytes somados em `state`.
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
    // Cada volta soma dois textos que começam por um bloco feito da senha, sempre os mesmos. Calculados uma vez só, a volta fica com a metade do trabalho.
    let halves = [0x36, 0x5C].map(|mark| {
        let mut state = START;
        sha256(&mut state, &key.map(|byte| byte ^ mark));
        state
    });
    let first = finish(halves[0], BLOCK, &[salt, &1u32.to_be_bytes()].concat());
    let mut turn = finish(halves[1], BLOCK, &bytes(first));
    let mut out = turn;
    // Daqui em diante cada texto é o bloco da senha e 32 bytes, e o fim dele é sempre igual.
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

    /// Resultados do OpenSSL, com senhas de tamanhos em volta de um bloco, que é onde a conta muda de jeito.
    #[test]
    fn conta_da_senha_bate_com_a_de_outro_programa() {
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

    /// Uma senha criada num sistema tem de abrir no outro.
    #[cfg(windows)]
    #[test]
    fn conta_da_senha_e_a_mesma_do_windows() {
        let text: String = ('!'..='~').cycle().take(130).collect();
        for len in 0..text.len() {
            let (password, salt) = (&text[..len], &text.as_bytes()[len / 2..]);
            let rounds = 1 + len as u32 % 3;
            let theirs = super::super::system::stretch(password, salt, rounds).unwrap();
            assert_eq!(stretch(password.as_bytes(), salt, rounds), theirs, "{len}");
        }
    }
}
