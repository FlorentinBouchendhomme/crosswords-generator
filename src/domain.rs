//! Reversible sparse bitset: the candidate words of one slot during search.
//!
//! A plain [`Bitset`] over a length bucket has hundreds of `u64` blocks (about 40,000 words
//! for lengths 7 to 10), but after a few letters are placed most blocks of a domain are zero.
//! This type keeps the indices of the non-zero ("active") blocks in the first `limit` entries
//! of a permutation, so filtering, counting and probing only touch active blocks, and a block
//! that becomes zero is dropped by swapping it past `limit`.
//!
//! Undo is cheap for the same reason: [`Domain::save`] copies only the active blocks, and
//! [`Domain::restore`] writes them back and resets `limit`. Removals only ever swap entries
//! inside the active prefix, so the set of blocks in `index[..old_limit]` is unchanged and
//! restoring `limit` brings them all back.
//!
//! Invariant: blocks outside the active prefix are zero; blocks inside it may be zero only
//! transiently (they are dropped by the operation that zeroes them).

use crate::bitset::Bitset;

#[derive(Clone, Debug)]
pub struct Domain {
    blocks: Vec<u64>,
    /// Permutation of block indices; `index[..limit]` are the active blocks.
    index: Vec<u32>,
    /// Inverse permutation: `index[pos[b]] == b`.
    pos: Vec<u32>,
    limit: usize,
}

impl Domain {
    pub fn from_bitset(set: &Bitset) -> Self {
        let blocks = set.blocks().to_vec();
        let n = blocks.len();
        let mut d = Domain {
            blocks,
            index: (0..n as u32).collect(),
            pos: (0..n as u32).collect(),
            limit: n,
        };
        for i in (0..n).rev() {
            if d.blocks[d.index[i] as usize] == 0 {
                d.drop_at(i);
            }
        }
        d
    }

    /// True if no word is left.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.limit == 0
    }

    /// Number of non-zero blocks.
    #[inline]
    pub fn active_blocks(&self) -> usize {
        self.limit
    }

    pub fn count(&self) -> usize {
        self.active()
            .map(|b| self.blocks[b].count_ones() as usize)
            .sum()
    }

    #[inline]
    pub fn contains(&self, i: usize) -> bool {
        (self.blocks[i / 64] >> (i % 64)) & 1 == 1
    }

    /// Remove word `i`.
    pub fn remove(&mut self, i: usize) {
        let b = i / 64;
        if self.blocks[b] == 0 {
            return;
        }
        self.blocks[b] &= !(1 << (i % 64));
        if self.blocks[b] == 0 {
            self.drop_at(self.pos[b] as usize);
        }
    }

    /// Keep only word `i`, which must be in the domain.
    pub fn keep_only(&mut self, i: usize) {
        debug_assert!(self.contains(i));
        let b = i / 64;
        for k in 0..self.limit {
            let a = self.index[k] as usize;
            self.blocks[a] = 0;
        }
        self.blocks[b] = 1 << (i % 64);
        self.swap(0, self.pos[b] as usize);
        self.limit = 1;
    }

    /// `block &= keep(block_index)` for every active block. Returns true if anything changed.
    pub fn retain_blocks(&mut self, keep: impl Fn(usize) -> u64) -> bool {
        let mut changed = false;
        for k in (0..self.limit).rev() {
            let b = self.index[k] as usize;
            let old = self.blocks[b];
            let new = old & keep(b);
            if new != old {
                changed = true;
                self.blocks[b] = new;
                if new == 0 {
                    self.drop_at(k);
                }
            }
        }
        changed
    }

    /// `self &= !other`.
    pub fn and_not_with(&mut self, other: &Bitset) -> bool {
        let o = other.blocks();
        self.retain_blocks(|b| !o[b])
    }

    /// True if `self & other` is non-empty. `hint` is a block index tried first and updated to
    /// the block where an intersection was found (a "residue": usually still valid next time).
    pub fn intersects(&self, other: &Bitset, hint: &mut u32) -> bool {
        let o = other.blocks();
        let h = *hint as usize;
        if h < self.blocks.len() && self.blocks[h] & o[h] != 0 {
            return true;
        }
        for b in self.active() {
            if self.blocks[b] & o[b] != 0 {
                *hint = b as u32;
                return true;
            }
        }
        false
    }

    /// Popcount of `self & other`.
    pub fn and_count(&self, other: &Bitset) -> usize {
        let o = other.blocks();
        self.active()
            .map(|b| (self.blocks[b] & o[b]).count_ones() as usize)
            .sum()
    }

    /// Indices of the words in the domain (block order follows the internal permutation, so
    /// not necessarily increasing).
    pub fn iter_ones(&self) -> impl Iterator<Item = usize> + '_ {
        self.active().flat_map(move |bi| {
            let mut b = self.blocks[bi];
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

    /// Append the active blocks to `out` and return the current limit, for [`Domain::restore`].
    pub fn save(&self, out: &mut Vec<(u32, u64)>) -> usize {
        out.extend(
            self.index[..self.limit]
                .iter()
                .map(|&b| (b, self.blocks[b as usize])),
        );
        self.limit
    }

    /// Undo every change since the matching [`Domain::save`] (only removals may have happened).
    pub fn restore(&mut self, limit: usize, saved: &[(u32, u64)]) {
        debug_assert_eq!(saved.len(), limit);
        debug_assert!(self.limit <= limit);
        for &(b, value) in saved {
            self.blocks[b as usize] = value;
        }
        self.limit = limit;
    }

    fn active(&self) -> impl Iterator<Item = usize> + '_ {
        self.index[..self.limit].iter().map(|&b| b as usize)
    }

    /// Move the active entry at position `k` past the end of the active prefix.
    fn drop_at(&mut self, k: usize) {
        debug_assert!(k < self.limit);
        self.limit -= 1;
        self.swap(k, self.limit);
    }

    fn swap(&mut self, i: usize, j: usize) {
        self.index.swap(i, j);
        self.pos[self.index[i] as usize] = i as u32;
        self.pos[self.index[j] as usize] = j as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitset(len: usize, ones: &[usize]) -> Bitset {
        let mut b = Bitset::empty(len);
        for &i in ones {
            b.set(i);
        }
        b
    }

    fn sorted(d: &Domain) -> Vec<usize> {
        let mut v: Vec<usize> = d.iter_ones().collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn tracks_active_blocks() {
        let d = Domain::from_bitset(&bitset(300, &[1, 2, 130, 299]));
        assert_eq!(d.active_blocks(), 3);
        assert_eq!(d.count(), 4);
        assert_eq!(sorted(&d), vec![1, 2, 130, 299]);
        assert!(d.contains(130) && !d.contains(131));
        assert!(Domain::from_bitset(&Bitset::empty(100)).is_empty());
    }

    #[test]
    fn removals_drop_empty_blocks() {
        let mut d = Domain::from_bitset(&bitset(300, &[1, 2, 130, 299]));
        d.remove(130);
        d.remove(130); // already gone
        assert_eq!(d.active_blocks(), 2);
        assert!(d.and_not_with(&bitset(300, &[1, 2])));
        assert!(!d.and_not_with(&bitset(300, &[1, 2])));
        assert_eq!(sorted(&d), vec![299]);
        d.remove(299);
        assert!(d.is_empty());
    }

    #[test]
    fn keep_only_and_retain() {
        let mut d = Domain::from_bitset(&Bitset::full(200));
        d.keep_only(150);
        assert_eq!((sorted(&d), d.active_blocks()), (vec![150], 1));

        let mut d = Domain::from_bitset(&Bitset::full(200));
        let even = |_| 0x5555_5555_5555_5555u64;
        assert!(d.retain_blocks(even));
        assert_eq!(d.count(), 100);
    }

    #[test]
    fn intersects_uses_and_updates_the_hint() {
        let d = Domain::from_bitset(&bitset(300, &[5, 200]));
        let mut hint = 0;
        assert!(d.intersects(&bitset(300, &[200]), &mut hint));
        assert_eq!(hint, 3);
        assert!(d.intersects(&bitset(300, &[201, 200]), &mut hint));
        assert!(!d.intersects(&bitset(300, &[6, 199]), &mut hint));
        let mut stale = 299; // out-of-range or stale hints are harmless
        assert!(d.intersects(&bitset(300, &[5]), &mut stale));
    }

    #[test]
    fn save_and_restore_undo_nested_changes() {
        let start = bitset(500, &[0, 70, 140, 210, 280, 350, 420, 499]);
        let mut d = Domain::from_bitset(&start);
        let mut arena = Vec::new();

        let l1 = d.save(&mut arena);
        d.and_not_with(&bitset(500, &[70, 210]));
        d.remove(0);
        let mid = sorted(&d);

        let s2 = arena.len();
        let l2 = d.save(&mut arena);
        d.keep_only(420);
        assert_eq!(sorted(&d), vec![420]);

        d.restore(l2, &arena[s2..]);
        arena.truncate(s2);
        assert_eq!(sorted(&d), mid);

        d.restore(l1, &arena);
        assert_eq!(sorted(&d), vec![0, 70, 140, 210, 280, 350, 420, 499]);
        assert_eq!(d.active_blocks(), 8);
    }
}
