//! Minimal fixed-length bitset over `u64` words.
//!
//! Domains of crossword slots are bitsets over the word ids of one length, so every
//! filtering step is a word-wise AND and every candidate count is a popcount.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bitset {
    blocks: Vec<u64>,
    len: usize,
}

impl Bitset {
    /// All bits cleared.
    pub fn empty(len: usize) -> Self {
        Bitset {
            blocks: vec![0; len.div_ceil(64)],
            len,
        }
    }

    /// All `len` bits set.
    pub fn full(len: usize) -> Self {
        let mut b = Bitset {
            blocks: vec![u64::MAX; len.div_ceil(64)],
            len,
        };
        let rem = len % 64;
        if rem != 0 {
            *b.blocks.last_mut().unwrap() = (1u64 << rem) - 1;
        }
        b
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn blocks(&self) -> &[u64] {
        &self.blocks
    }

    #[inline]
    pub fn set(&mut self, i: usize) {
        debug_assert!(i < self.len);
        self.blocks[i / 64] |= 1 << (i % 64);
    }

    #[inline]
    pub fn clear(&mut self, i: usize) {
        debug_assert!(i < self.len);
        self.blocks[i / 64] &= !(1 << (i % 64));
    }

    #[inline]
    pub fn get(&self, i: usize) -> bool {
        (self.blocks[i / 64] >> (i % 64)) & 1 == 1
    }

    /// Number of set bits.
    pub fn count(&self) -> usize {
        self.blocks.iter().map(|b| b.count_ones() as usize).sum()
    }

    /// True if no bit is set.
    pub fn none(&self) -> bool {
        self.blocks.iter().all(|&b| b == 0)
    }

    /// `self &= other`.
    pub fn and_with(&mut self, other: &Bitset) {
        debug_assert_eq!(self.len, other.len);
        for (a, b) in self.blocks.iter_mut().zip(&other.blocks) {
            *a &= *b;
        }
    }

    /// `self &= !other`: remove every bit set in `other`.
    pub fn and_not_with(&mut self, other: &Bitset) {
        debug_assert_eq!(self.len, other.len);
        for (a, b) in self.blocks.iter_mut().zip(&other.blocks) {
            *a &= !*b;
        }
    }

    /// Clear every bit.
    pub fn clear_all(&mut self) {
        self.blocks.fill(0);
    }

    /// `self |= other`.
    pub fn or_with(&mut self, other: &Bitset) {
        debug_assert_eq!(self.len, other.len);
        for (a, b) in self.blocks.iter_mut().zip(&other.blocks) {
            *a |= *b;
        }
    }

    /// True if `self & other` has at least one bit, without allocating. Stops at the first hit.
    pub fn intersects(&self, other: &Bitset) -> bool {
        self.blocks
            .iter()
            .zip(&other.blocks)
            .any(|(a, b)| (a & b) != 0)
    }

    /// Popcount of `self & other`, without allocating.
    pub fn and_count(&self, other: &Bitset) -> usize {
        self.blocks
            .iter()
            .zip(&other.blocks)
            .map(|(a, b)| (a & b).count_ones() as usize)
            .sum()
    }

    /// Iterate over the indices of set bits in increasing order.
    pub fn iter_ones(&self) -> impl Iterator<Item = usize> + '_ {
        self.blocks.iter().enumerate().flat_map(|(bi, &block)| {
            let mut b = block;
            std::iter::from_fn(move || {
                if b == 0 {
                    return None;
                }
                let t = b.trailing_zeros() as usize;
                b &= b - 1;
                Some(bi * 64 + t)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_respects_length() {
        for len in [0, 1, 63, 64, 65, 130] {
            assert_eq!(Bitset::full(len).count(), len);
        }
    }

    #[test]
    fn set_clear_get() {
        let mut b = Bitset::empty(100);
        b.set(0);
        b.set(64);
        b.set(99);
        assert!(b.get(64) && !b.get(63));
        b.clear(64);
        assert_eq!(b.iter_ones().collect::<Vec<_>>(), vec![0, 99]);
    }

    #[test]
    fn and_or_intersects() {
        let mut a = Bitset::empty(70);
        let mut b = Bitset::empty(70);
        a.set(3);
        a.set(69);
        b.set(69);
        assert!(a.intersects(&b));
        assert_eq!(a.and_count(&b), 1);
        let mut c = a.clone();
        c.and_with(&b);
        assert_eq!(c.iter_ones().collect::<Vec<_>>(), vec![69]);
        b.set(5);
        a.or_with(&b);
        assert_eq!(a.count(), 3);
        assert!(!Bitset::empty(70).intersects(&a));
    }

    #[test]
    fn and_not_and_clear_all() {
        let mut a = Bitset::full(70);
        let mut b = Bitset::empty(70);
        b.set(0);
        b.set(65);
        a.and_not_with(&b);
        assert_eq!(a.count(), 68);
        assert!(!a.get(0) && !a.get(65) && a.get(1));
        a.clear_all();
        assert!(a.none());
    }
}
