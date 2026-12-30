//! Os itens escolhidos numa lista, guardados como trechos de posições.
//!
//! "Do 10 ao 500" ocupa o mesmo que "só o 10", então escolher a lista inteira não pesa. Posição só faz sentido junto do número da lista a que ela pertence: quando a lista muda, quem diz para onde cada item foi é o serviço.

use std::ops::Range;

/// Mais trechos que isto não atravessam o canal. Só se chega perto com dezenas de milhares de escolhas alternadas.
pub const MAX_RANGES: usize = 1 << 16;

/// Trechos em ordem, sem se encostar nem se cruzar.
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
    /// `None` se os trechos não estiverem na forma que os outros métodos esperam.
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

    /// A posição, quando há uma só.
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
            // Os que só encostam também entram, para virar um trecho só.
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

    /// Acrescenta uma posição depois de todas as outras.
    pub fn push(&mut self, at: u32) {
        match self.0.last_mut() {
            Some(last) if last.end == at => last.end += 1,
            _ => self.0.push(at..at + 1),
        }
    }

    /// O que está aqui e não em `other`.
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

/// O que está escolhido na janela, com as posições de onde partem as setas e o clique com Shift.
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
    fn escolhas_ao_acaso_batem_com_uma_lista_simples() {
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
            // De vez em quando compara com uma escolha bem diferente, e não com a vizinha.
            if random(4) == 0 {
                old = (chosen, wanted);
            }
        }
    }

    #[test]
    fn trechos_fora_de_forma_sao_recusados() {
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
