//! The computations of MD5, SHA-1 and SHA-256. Windows has its own, and on Linux they live in libraries not every computer has.

use super::*;
use std::io;

pub const BLOCK: usize = 64;

/// Where SHA-256 starts from.
pub const START: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// The constants of SHA-256, and those of MD5, which are the integer part of the sine of each number.
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const SINES: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

const TURNS: [[u32; 4]; 4] = [
    [7, 12, 17, 22],
    [5, 9, 14, 20],
    [4, 11, 16, 23],
    [6, 10, 15, 21],
];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Md5,
    Sha1,
    Sha256,
}

#[derive(Clone)]
pub struct Hash {
    kind: Kind,
    state: [u32; 8],
    /// The start of a block that is not complete yet.
    held: Vec<u8>,
    len: u64,
}

impl Hash {
    pub fn new(field: &str) -> io::Result<Self> {
        let kind = match field {
            MD5 => Kind::Md5,
            SHA1 => Kind::Sha1,
            _ => Kind::Sha256,
        };
        let state = if kind == Kind::Sha256 {
            START
        } else {
            [
                0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0, 0, 0, 0,
            ]
        };
        Ok(Self {
            kind,
            state,
            held: Vec::new(),
            len: 0,
        })
    }

    pub fn add(&mut self, mut piece: &[u8]) -> io::Result<()> {
        self.len += piece.len() as u64;
        if !self.held.is_empty() {
            let room = (BLOCK - self.held.len()).min(piece.len());
            self.held.extend(&piece[..room]);
            piece = &piece[room..];
            if self.held.len() < BLOCK {
                return Ok(());
            }
            let held = std::mem::take(&mut self.held);
            self.blocks(&held);
        }
        let whole = piece.len() / BLOCK * BLOCK;
        self.blocks(&piece[..whole]);
        self.held.extend(&piece[whole..]);
        Ok(())
    }

    fn blocks(&mut self, raw: &[u8]) {
        let turn = match self.kind {
            Kind::Md5 => md5,
            Kind::Sha1 => sha1,
            Kind::Sha256 => sha256,
        };
        for block in raw.as_chunks::<BLOCK>().0 {
            turn(&mut self.state, block);
        }
    }

    pub fn end(&self) -> Option<String> {
        let mut last = self.clone();
        let bits = self.len.wrapping_mul(8);
        let mut tail = vec![0x80];
        tail.resize(1 + (BLOCK + 55 - self.held.len()) % BLOCK, 0);
        let is_md5 = self.kind == Kind::Md5;
        tail.extend(if is_md5 {
            bits.to_le_bytes()
        } else {
            bits.to_be_bytes()
        });
        last.add(&tail).ok()?;
        let count = match self.kind {
            Kind::Md5 => 4,
            Kind::Sha1 => 5,
            Kind::Sha256 => 8,
        };
        let words = last.state[..count].iter();
        let words = words.map(|word| if is_md5 { word.swap_bytes() } else { *word });
        Some(words.map(|word| format!("{word:08x}")).collect())
    }
}

fn md5(state: &mut [u32; 8], block: &[u8; BLOCK]) {
    let words = block.as_chunks::<4>().0;
    let [mut a, mut b, mut c, mut d] = [state[0], state[1], state[2], state[3]];
    for at in 0..64 {
        let (mixed, which) = match at / 16 {
            0 => (b & c | !b & d, at),
            1 => (d & b | !d & c, (5 * at + 1) % 16),
            2 => (b ^ c ^ d, (3 * at + 5) % 16),
            _ => (c ^ (b | !d), 7 * at % 16),
        };
        let sum = a
            .wrapping_add(mixed)
            .wrapping_add(SINES[at])
            .wrapping_add(u32::from_le_bytes(words[which]));
        let next = b.wrapping_add(sum.rotate_left(TURNS[at / 16][at % 4]));
        (a, d, c, b) = (d, c, b, next);
    }
    for (old, new) in state.iter_mut().zip([a, b, c, d]) {
        *old = old.wrapping_add(new);
    }
}

fn sha1(state: &mut [u32; 8], block: &[u8; BLOCK]) {
    let mut words = [0u32; 80];
    for (word, raw) in words.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_be_bytes(*raw);
    }
    for at in 16..80 {
        words[at] =
            (words[at - 3] ^ words[at - 8] ^ words[at - 14] ^ words[at - 16]).rotate_left(1);
    }
    let [mut a, mut b, mut c, mut d, mut e] = [state[0], state[1], state[2], state[3], state[4]];
    for (at, word) in words.iter().enumerate() {
        let (mixed, extra) = match at / 20 {
            0 => (b & c | !b & d, 0x5a827999),
            1 => (b ^ c ^ d, 0x6ed9eba1),
            2 => (b & c | b & d | c & d, 0x8f1bbcdc),
            _ => (b ^ c ^ d, 0xca62c1d6u32),
        };
        let next = a
            .rotate_left(5)
            .wrapping_add(mixed)
            .wrapping_add(e)
            .wrapping_add(extra)
            .wrapping_add(*word);
        (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
    }
    for (old, new) in state.iter_mut().zip([a, b, c, d, e]) {
        *old = old.wrapping_add(new);
    }
}

/// Adds a block to what has already gone into the computation.
pub fn sha256(state: &mut [u32; 8], block: &[u8; BLOCK]) {
    let mut words = [0u32; 64];
    for (word, raw) in words.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_be_bytes(*raw);
    }
    for at in 16..64 {
        let (old, new) = (words[at - 15], words[at - 2]);
        let old = old.rotate_right(7) ^ old.rotate_right(18) ^ old >> 3;
        let new = new.rotate_right(17) ^ new.rotate_right(19) ^ new >> 10;
        words[at] = words[at - 16]
            .wrapping_add(old)
            .wrapping_add(words[at - 7])
            .wrapping_add(new);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (word, extra) in words.iter().zip(K) {
        let high = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let first = h
            .wrapping_add(high)
            .wrapping_add(e & f ^ !e & g)
            .wrapping_add(extra)
            .wrapping_add(*word);
        let low = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let second = low.wrapping_add(a & b ^ a & c ^ b & c);
        (h, g, f, e, d, c, b, a) = (
            g,
            f,
            e,
            d.wrapping_add(first),
            c,
            b,
            a,
            first.wrapping_add(second),
        );
    }
    for (old, new) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *old = old.wrapping_add(new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(field: &str, pieces: &[&[u8]]) -> String {
        let mut hash = Hash::new(field).unwrap();
        pieces.iter().for_each(|piece| hash.add(piece).unwrap());
        hash.end().unwrap()
    }

    #[test]
    fn results_match_the_published_ones() {
        let text = b"The quick brown fox jumps over the lazy dog";
        for (field, empty, wanted) in [
            (
                MD5,
                "d41d8cd98f00b204e9800998ecf8427e",
                "9e107d9d372bb6826bd81d3542a419d6",
            ),
            (
                SHA1,
                "da39a3ee5e6b4b0d3255bfef95601890afd80709",
                "2fd4e1c67a2d28fced849ee1bb76e7391b93eb12",
            ),
            (
                SHA256,
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592",
            ),
        ] {
            assert_eq!(sum(field, &[]), empty);
            assert_eq!(sum(field, &[text]), wanted);
        }
    }

    /// A file arrives in chunks of any size, and its end may fall anywhere in a block.
    #[test]
    fn chunks_do_not_change_the_result() {
        let raw: Vec<u8> = (0..300u32).map(|n| (n * 7) as u8).collect();
        for field in [MD5, SHA1, SHA256] {
            for len in 50..140 {
                let whole = sum(field, &[&raw[..len]]);
                assert_eq!(sum(field, &[&raw[..len / 3], &raw[len / 3..len]]), whole);
                // On Windows, its computation is the one that checks ours.
                #[cfg(windows)]
                {
                    let mut theirs = system::Hash::new(field).unwrap();
                    theirs.add(&raw[..len]).unwrap();
                    assert_eq!(theirs.end().unwrap(), whole, "{field} with {len}");
                }
            }
        }
    }
}
