//! The items selected in a list, kept as ranges of positions.
//!
//! "From 10 to 500" takes the same room as "only 10", so selecting the whole list costs nothing. A position only makes sense together with the number of the list it belongs to: when the list changes, it is the service that says where each item went.

use std::ops::Range;

/// More ranges than this don't fit through the channel. One only gets close with tens of thousands of alternating selections.
pub const MAX_RANGES: usize = 1 << 16;

/// Ranges in order, neither touching nor crossing each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chosen(Vec<Range<u32>>);

impl From<Range<u32>> for Chosen {
    fn from(range: Range<u32>) -> Self {
        let mut out = Self::default();
        out.set(range, true);
        out
    }
}

impl Chosen {
    /// `None` if the ranges are not in the form the other methods expect.
    pub fn new(ranges: Vec<Range<u32>>) -> Option<Self> {
        let is_apart = ranges.windows(2).all(|pair| pair[0].end < pair[1].start);
        let has_items = ranges.iter().all(|r| r.start < r.end);
        (is_apart && has_items).then_some(Self(ranges))
    }

    pub fn ranges(&self) -> &[Range<u32>] {
        &self.0
    }

    pub fn len(&self) -> u32 {
        self.0.iter().map(|r| r.end - r.start).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn has(&self, at: u32) -> bool {
        let next = self.0.partition_point(|r| r.end <= at);
        self.0.get(next).is_some_and(|r| r.start <= at)
    }

    /// The position, when there is only one.
    pub fn only(&self) -> Option<u32> {
        match self.0[..] {
            [Range { start, end }] if end - start == 1 => Some(start),
            _ => None,
        }
    }

    pub fn set(&mut self, range: Range<u32>, is_on: bool) {
        if range.is_empty() {
            return;
        }
        if is_on {
            // Those that only touch also go in, to become a single range.
            let first = self.0.partition_point(|r| r.end < range.start);
            let last = self.0.partition_point(|r| r.start <= range.end);
            let whole = match self.0.get(first..last) {
                Some([]) | None => range,
                Some(touched) => {
                    let end = touched[touched.len() - 1].end;
                    range.start.min(touched[0].start)..range.end.max(end)
                }
            };
            self.0.splice(first..last, [whole]);
        } else {
            let first = self.0.partition_point(|r| r.end <= range.start);
            let last = self.0.partition_point(|r| r.start < range.end);
            if first < last {
                let before = self.0[first].start..range.start;
                let after = range.end..self.0[last - 1].end;
                let left = [before, after].into_iter().filter(|r| !r.is_empty());
                self.0.splice(first..last, left);
            }
        }
    }

    /// Adds a position after all the others.
    pub fn push(&mut self, at: u32) {
        match self.0.last_mut() {
            Some(last) if last.end == at => last.end += 1,
            _ => self.0.push(at..at + 1),
        }
    }

    /// What is here and not in `other`.
    pub fn without(&self, other: &Self) -> Self {
        let mut out = Vec::new();
        let mut next = 0;
        for range in &self.0 {
            let mut start = range.start;
            while let Some(hole) = other.0.get(next).filter(|hole| hole.start < range.end) {
                if hole.start > start {
                    out.push(start..hole.start);
                }
                start = start.max(hole.end);
                if hole.end > range.end {
                    break;
                }
                next += 1;
            }
            if start < range.end {
                out.push(start..range.end);
            }
        }
        Self(out)
    }
}

/// What is selected in the window, with the positions where the arrows and the Shift click start from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pub items: Chosen,
    pub focus: Option<u32>,
    pub anchor: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: u32 = 40;

    fn plain(chosen: &Chosen) -> Vec<bool> {
        (0..SIZE).map(|at| chosen.has(at)).collect()
    }

    #[test]
    fn random_selections_match_a_plain_list() {
        let mut seed = 7u64;
        let mut random = |limit: u32| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            ((seed >> 33) % limit as u64) as u32
        };
        let mut old = (Chosen::default(), vec![false; SIZE as usize]);
        for _ in 0..5000 {
            let (mut chosen, mut wanted) = old.clone();
            let start = random(SIZE);
            let range = start..(start + random(9)).min(SIZE);
            let is_on = random(2) == 0;
            wanted[range.start as usize..range.end as usize].fill(is_on);
            chosen.set(range, is_on);

            assert_eq!(plain(&chosen), wanted);
            assert_eq!(chosen.len() as usize, wanted.iter().filter(|w| **w).count());
            assert_eq!(Chosen::new(chosen.0.clone()), Some(chosen.clone()));
            let mut pushed = Chosen::default();
            let places = (0..SIZE).filter(|at| wanted[*at as usize]);
            places.for_each(|at| pushed.push(at));
            assert_eq!(pushed, chosen);
            let only: Vec<bool> = wanted.iter().zip(&old.1).map(|(a, b)| *a && !b).collect();
            let without = chosen.without(&old.0);
            assert_eq!(plain(&without), only);
            assert!(Chosen::new(without.0).is_some());
            // From time to time it compares with a very different selection, and not with the neighboring one.
            if random(4) == 0 {
                old = (chosen, wanted);
            }
        }
    }

    #[test]
    fn malformed_ranges_are_refused() {
        assert!(Chosen::new(vec![0..2, 5..6]).is_some());
        for bad in [
            vec![3..3, 7..8],
            vec![5..6, 0..2],
            vec![0..3, 3..4],
            vec![0..5, 2..9],
        ] {
            assert_eq!(Chosen::new(bad.clone()), None, "{bad:?}");
        }
        assert_eq!(Chosen::from(4..5).only(), Some(4));
        assert_eq!(Chosen::from(4..6).only(), None);
        assert_eq!(Chosen::default().only(), None);
    }
}
