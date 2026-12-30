//! As somas de verificação, que dizem se dois arquivos são iguais por dentro.

use super::system::Hash;
use super::*;
use crate::content::open;
use std::io::{self, Read};
use std::path::Path;

/// As somas de um arquivo, todas numa leitura só.
#[derive(Default)]
pub struct Sums {
    crc: Option<u32>,
    others: Vec<(&'static str, Hash)>,
    is_done: bool,
}

impl Sums {
    pub fn of(path: &Path, fields: &[String], is_dir: bool) -> io::Result<Self> {
        let mut sums = Self::default();
        let wants = |field| fields.iter().any(|f| f == field);
        if is_dir || !fields.iter().any(|field| is_sum(field)) {
            return Ok(sums);
        }
        sums.crc = wants(CRC32).then_some(!0);
        for field in [MD5, SHA1, SHA256] {
            if wants(field) {
                sums.others.push((field, Hash::new(field)?));
            }
        }
        let mut file = open(path)?;
        let mut piece = vec![0; 1 << 20];
        loop {
            let len = file.read(&mut piece)?;
            if len == 0 {
                break;
            }
            let piece = &piece[..len];
            sums.crc = sums.crc.map(|crc| crc32(crc, piece));
            for (_, hash) in &mut sums.others {
                hash.add(piece)?;
            }
        }
        sums.is_done = true;
        Ok(sums)
    }

    pub fn get(&self, field: &str) -> Option<String> {
        if !self.is_done {
            return None;
        }
        if field == CRC32 {
            return self.crc.map(|crc| format!("{:08x}", !crc));
        }
        let hash = self.others.iter().find(|other| other.0 == field)?;
        hash.1.end()
    }
}

/// Oito tabelas, para andar oito bytes por vez.
const TABLES: [[u32; 256]; 8] = {
    let mut out = [[0; 256]; 8];
    let mut n = 0;
    while n < 256 {
        let (mut crc, mut bit) = (n as u32, 0);
        while bit < 8 {
            crc = crc >> 1 ^ if crc & 1 == 1 { 0xEDB8_8320 } else { 0 };
            bit += 1;
        }
        out[0][n] = crc;
        n += 1;
    }
    let mut table = 1;
    while table < 8 {
        let mut n = 0;
        while n < 256 {
            let before = out[table - 1][n];
            out[table][n] = before >> 8 ^ out[0][(before & 0xFF) as usize];
            n += 1;
        }
        table += 1;
    }
    out
};

fn crc32(mut crc: u32, data: &[u8]) -> u32 {
    let (eights, rest) = data.as_chunks::<8>();
    for eight in eights {
        let mixed = u64::from_le_bytes(*eight) ^ crc as u64;
        let bytes = mixed.to_le_bytes();
        crc = (0..8).fold(0, |sum, at| sum ^ TABLES[7 - at][bytes[at] as usize]);
    }
    for byte in rest {
        crc = crc >> 8 ^ TABLES[0][(crc as u8 ^ byte) as usize];
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn somas_batem_com_as_conhecidas() {
        let folder = std::env::temp_dir().join(format!("snout-somas-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("a.txt");
        let fields = [CRC32, MD5, SHA1, SHA256].map(str::to_owned);
        let sums = |data: &[u8]| {
            std::fs::write(&file, data).unwrap();
            let sums = Sums::of(&file, &fields, false).unwrap();
            fields.each_ref().map(|field| sums.get(field).unwrap())
        };
        assert_eq!(
            sums(b"The quick brown fox jumps over the lazy dog"),
            [
                "414fa339",
                "9e107d9d372bb6826bd81d3542a419d6",
                "2fd4e1c67a2d28fced849ee1bb76e7391b93eb12",
                "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592",
            ]
        );
        let empty = sums(b"");
        assert_eq!(empty[..2], ["00000000", "d41d8cd98f00b204e9800998ecf8427e"]);
        // Num arquivo maior do que um pedaço, a conta tem de ser a mesma feita de uma vez.
        let big: Vec<u8> = (0..3_000_001u32).map(|n| ((n * 7) >> 3) as u8).collect();
        let slow = big.iter().fold(!0u32, |mut crc, byte| {
            crc ^= *byte as u32;
            for _ in 0..8 {
                crc = crc >> 1 ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            }
            crc
        });
        assert_eq!(sums(&big)[0], format!("{:08x}", !slow));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
