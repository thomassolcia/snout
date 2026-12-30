//! Columns that spend only the bits needed and still have direct access to any position.

/// Bits per count sample. With 512, finding the position costs reading at most eight words.
const RANK_STEP: usize = 512;

/// Bit vector with a running count: answers how many bits are set before a position and where the nth one is.
#[derive(Clone, Copy)]
pub struct BitVec<'a> {
    pub words: &'a [u64],
    pub ranks: &'a [u32],
}

impl BitVec<'_> {
    pub fn get(&self, i: usize) -> bool {
        self.words[i >> 6] >> (i & 63) & 1 == 1
    }

    /// Bits set in `0..i`.
    pub fn rank(&self, i: usize) -> usize {
        let block = i / RANK_STEP;
        let mut count = self.ranks[block] as usize;
        for word in &self.words[block * (RANK_STEP / 64)..i >> 6] {
            count += word.count_ones() as usize;
        }
        if i & 63 != 0 {
            count += (self.words[i >> 6] & ((1 << (i & 63)) - 1)).count_ones() as usize;
        }
        count
    }

    /// Position of set bit number `k`, counting from zero. `k` must exist.
    pub fn select(&self, k: usize) -> usize {
        let block = self.ranks.partition_point(|r| *r as usize <= k) - 1;
        let mut left = k - self.ranks[block] as usize;
        let mut w = block * (RANK_STEP / 64);
        loop {
            let ones = self.words[w].count_ones() as usize;
            if left < ones {
                break;
            }
            left -= ones;
            w += 1;
        }
        let mut word = self.words[w];
        for _ in 0..left {
            word &= word - 1;
        }
        w * 64 + word.trailing_zeros() as usize
    }

    /// First set bit from `i` on, or `len` if there is none.
    pub fn next_one(&self, i: usize, len: usize) -> usize {
        if i >= len {
            return len;
        }
        let mut w = i >> 6;
        let mut word = self.words[w] & (!0 << (i & 63));
        while word == 0 {
            w += 1;
            if w >= self.words.len() {
                return len;
            }
            word = self.words[w];
        }
        (w * 64 + word.trailing_zeros() as usize).min(len)
    }
}

pub struct BitVecBuf {
    pub words: Vec<u64>,
    pub ranks: Vec<u32>,
}

impl BitVecBuf {
    pub fn new(len: usize, mut bit: impl FnMut(usize) -> bool) -> Self {
        let mut words = vec![0u64; len / 64 + 1];
        for i in 0..len {
            if bit(i) {
                words[i >> 6] |= 1 << (i & 63);
            }
        }
        Self::from_words(words)
    }

    pub fn from_words(words: Vec<u64>) -> Self {
        let mut ranks = Vec::with_capacity(words.len() / 8 + 1);
        let mut count = 0;
        for chunk in words.chunks(RANK_STEP / 64) {
            ranks.push(count);
            count += chunk.iter().map(|w| w.count_ones()).sum::<u32>();
        }
        Self { words, ranks }
    }

    pub fn view(&self) -> BitVec<'_> {
        BitVec {
            words: &self.words,
            ranks: &self.ranks,
        }
    }
}

/// Integers stored with a fixed width in bits. The few that don't fit go in a separate sorted list, and the column shows the value with all bits set.
#[derive(Clone, Copy)]
pub struct Packed<'a> {
    pub words: &'a [u64],
    pub width: u32,
    pub exc_at: &'a [u32],
    pub exc_value: &'a [u64],
}

impl Packed<'_> {
    pub fn get(&self, i: usize) -> u64 {
        let bit = i * self.width as usize;
        let (w, shift) = (bit >> 6, bit & 63);
        let mask = (1u64 << self.width) - 1;
        let mut value = self.words[w] >> shift;
        if shift + self.width as usize > 64 {
            value |= self.words[w + 1] << (64 - shift);
        }
        value &= mask;
        if value == mask
            && let Ok(at) = self.exc_at.binary_search(&(i as u32))
        {
            return self.exc_value[at];
        }
        value
    }
}

pub struct PackedBuf {
    pub words: Vec<u64>,
    pub width: u32,
    pub exc_at: Vec<u32>,
    pub exc_value: Vec<u64>,
}

const EXCEPTION_BYTES: usize = 12;
const MAX_WIDTH: u32 = 48;

impl PackedBuf {
    pub fn new(len: usize, value: impl Fn(usize) -> u64) -> Self {
        let mut by_width = [0usize; 65];
        for i in 0..len {
            // The all-ones value is reserved, so `v` needs the width of `v + 1`.
            by_width[64 - value(i).saturating_add(1).leading_zeros() as usize] += 1;
        }
        let mut over = len;
        let mut best = (usize::MAX, 1);
        over -= by_width[0];
        for width in 1..=MAX_WIDTH {
            over -= by_width[width as usize];
            let cost = (len * width as usize).div_ceil(8) + over * EXCEPTION_BYTES;
            if cost < best.0 {
                best = (cost, width);
            }
        }
        let width = best.1;
        let mask = (1u64 << width) - 1;
        let mut out = Self {
            words: vec![0; (len * width as usize) / 64 + 2],
            width,
            exc_at: Vec::new(),
            exc_value: Vec::new(),
        };
        for i in 0..len {
            let mut v = value(i);
            if v >= mask {
                out.exc_at.push(i as u32);
                out.exc_value.push(v);
                v = mask;
            }
            let bit = i * width as usize;
            let (w, shift) = (bit >> 6, bit & 63);
            out.words[w] |= v << shift;
            if shift + width as usize > 64 {
                out.words[w + 1] |= v >> (64 - shift);
            }
        }
        out
    }

    pub fn view(&self) -> Packed<'_> {
        Packed {
            words: &self.words,
            width: self.width,
            exc_at: &self.exc_at,
            exc_value: &self.exc_value,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fixed, well-spread sequence, so the tests don't depend on luck.
    fn mix(i: usize) -> u64 {
        (i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)
    }

    #[test]
    fn rank_and_select_match_plain_counting() {
        for len in [1, 63, 64, 65, 511, 512, 513, 5000] {
            let bit = |i: usize| mix(i) >> 61 == 0 || i == len - 1;
            let buf = BitVecBuf::new(len, bit);
            let v = buf.view();
            let mut count = 0;
            for i in 0..len {
                assert_eq!(v.rank(i), count, "rank {i} of {len}");
                assert_eq!(v.get(i), bit(i));
                if bit(i) {
                    assert_eq!(v.select(count), i);
                    count += 1;
                }
            }
            assert_eq!(v.rank(len), count);
        }
    }

    #[test]
    fn next_set_bit() {
        let buf = BitVecBuf::new(300, |i| i == 5 || i == 200);
        let v = buf.view();
        assert_eq!(v.next_one(0, 300), 5);
        assert_eq!(v.next_one(5, 300), 5);
        assert_eq!(v.next_one(6, 300), 200);
        assert_eq!(v.next_one(201, 300), 300);
        assert_eq!(v.next_one(300, 300), 300);
    }

    #[test]
    fn column_returns_what_it_received() {
        for bits in [1, 7, 17, 31, 33, 47, 63] {
            let value = |i: usize| mix(i) >> (64 - bits);
            let buf = PackedBuf::new(3000, value);
            for i in 0..3000 {
                assert_eq!(buf.view().get(i), value(i), "{bits} bits, item {i}");
            }
        }
    }

    #[test]
    fn rare_large_value_does_not_widen_the_column() {
        let value = |i: usize| if i == 700 { u64::MAX } else { i as u64 % 100 };
        let buf = PackedBuf::new(10_000, value);
        assert_eq!(buf.width, 7);
        assert_eq!(buf.exc_at, [700]);
        for i in 0..10_000 {
            assert_eq!(buf.view().get(i), value(i));
        }
    }

    #[test]
    fn value_equal_to_the_marker_stays_correct() {
        let value = |i: usize| [0, 1, 2, 3, 3, 3, 7][i % 7];
        let buf = PackedBuf::new(70, value);
        for i in 0..70 {
            assert_eq!(buf.view().get(i), value(i));
        }
    }

    #[test]
    fn empty_column() {
        assert_eq!(PackedBuf::new(0, |_| 0).exc_at.len(), 0);
    }
}
