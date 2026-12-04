//! Grid filler: backtracking search with full arc consistency on bitset domains.
//!
//! State:
//! - each slot has a **domain**: a sparse [`Domain`] bitset over the dictionary words of its
//!   length, which skips all-zero blocks;
//! - each white cell has a **letter mask**: 26 bits, the letters it can still hold.
//!
//! Propagation ([`Search::revise`]) keeps both in sync until nothing changes:
//! 1. letters removed from a cell's mask remove the matching words from the slot's domain
//!    (one bitset AND-NOT per removed letter, or one AND with the union of the kept letters
//!    when fewer letters are kept than removed);
//! 2. the letters still used by the domain at each position narrow the cell masks (each
//!    probe first tries the block where that letter was last found);
//! 3. a narrowed cell queues the crossing slot for revision.
//!
//! An empty domain or mask is a dead end, detected before the search commits further.
//! Search picks the slot with the fewest candidates (MRV, exact popcount), tries its words in
//! random order, and undoes changes through a trail. Placing a word removes it from every other
//! slot of the same length, so no word appears twice.

use crate::dict::{Dictionary, LengthBucket, ALPHABET};
use crate::domain::Domain;
use crate::grid::Grid;
use crate::rng::Rng;
use crate::slots::SlotMap;
use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

const ALL_LETTERS: u32 = (1 << ALPHABET) - 1;

/// When to give up on one solve attempt. All limits are optional.
#[derive(Clone, Copy, Debug, Default)]
pub struct Limits<'s> {
    /// Maximum number of words tried (search nodes).
    pub max_nodes: Option<u64>,
    /// Wall-clock deadline, checked inside the search loop.
    pub deadline: Option<Instant>,
    /// Set by another thread to stop this search early.
    pub stop: Option<&'s AtomicBool>,
}

/// How a solve attempt ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Solved(Fill),
    /// The whole search space was explored: this grid cannot be filled with this dictionary.
    Unsatisfiable,
    NodeLimit,
    Timeout,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SolveResult {
    pub outcome: Outcome,
    /// Words tried during the search.
    pub nodes: u64,
}

/// A filled grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fill {
    pub width: usize,
    pub height: usize,
    /// `letters[row * width + col]`: `Some(b'A'..=b'Z')`, or `None` for a black square.
    pub letters: Vec<Option<u8>>,
    /// Word of each slot, in [`SlotMap`] order.
    pub words: Vec<String>,
}

impl Fill {
    pub fn letter(&self, row: usize, col: usize) -> Option<char> {
        self.letters[row * self.width + col].map(char::from)
    }
}

/// One row per line, letters separated by spaces, `#` for black squares.
impl fmt::Display for Fill {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for r in 0..self.height {
            let line: Vec<String> = (0..self.width)
                .map(|c| self.letter(r, c).unwrap_or('#').to_string())
                .collect();
            writeln!(f, "{}", line.join(" "))?;
        }
        Ok(())
    }
}

/// Try to fill `grid` with words from `dict`.
pub fn solve(dict: &Dictionary, grid: &Grid, limits: Limits<'_>, rng: Rng) -> SolveResult {
    let map = SlotMap::new(grid);
    let Some(mut search) = Search::new(dict, grid, &map, limits, rng) else {
        return SolveResult {
            outcome: Outcome::Unsatisfiable,
            nodes: 0,
        };
    };
    let outcome = if !search.propagate() {
        Outcome::Unsatisfiable
    } else {
        match search.search() {
            Ok(true) => Outcome::Solved(search.fill(grid)),
            Ok(false) => Outcome::Unsatisfiable,
            Err(Abort::NodeLimit) => Outcome::NodeLimit,
            Err(Abort::Timeout) => Outcome::Timeout,
            Err(Abort::Stopped) => Outcome::Stopped,
        }
    };
    SolveResult {
        outcome,
        nodes: search.nodes,
    }
}

/// Check a fill independently of the solver: every slot holds a dictionary word matching the
/// grid letters, black squares match, and no word is used twice.
pub fn verify(dict: &Dictionary, grid: &Grid, fill: &Fill) -> Result<(), String> {
    if (fill.width, fill.height) != (grid.width(), grid.height())
        || fill.letters.len() != grid.size()
    {
        return Err("fill and grid sizes differ".into());
    }
    for (i, letter) in fill.letters.iter().enumerate() {
        if grid.is_black_idx(i) != letter.is_none() {
            return Err(format!("cell {:?} does not match the grid", grid.pos(i)));
        }
    }
    let map = SlotMap::new(grid);
    if fill.words.len() != map.len() {
        return Err(format!(
            "{} words for {} slots",
            fill.words.len(),
            map.len()
        ));
    }
    let mut seen = HashSet::new();
    for (slot, word) in map.slots.iter().zip(&fill.words) {
        let from_grid: String = slot
            .cells
            .iter()
            .map(|&c| fill.letters[c].unwrap() as char)
            .collect();
        if &from_grid != word {
            return Err(format!(
                "slot word {word} does not match grid letters {from_grid}"
            ));
        }
        if !dict.contains(word) {
            return Err(format!("{word} is not in the dictionary"));
        }
        if !seen.insert(word) {
            return Err(format!("{word} is used twice"));
        }
    }
    Ok(())
}

enum Abort {
    NodeLimit,
    Timeout,
    Stopped,
}

/// One saved value, restored when backtracking.
enum Undo {
    /// Slot, active block count, start of its saved blocks in `Search::saved`.
    Domain(usize, usize, usize),
    Mask(usize, u32),
    Applied(usize, u32),
    Assigned(usize),
}

struct Search<'a, 's> {
    map: &'a SlotMap,
    /// Dictionary bucket of each slot's length.
    buckets: Vec<&'a LengthBucket>,
    /// Slots grouped by length, for duplicate removal.
    same_len: Vec<Vec<usize>>,
    domains: Vec<Domain>,
    /// Letter mask of each cell (0 for black squares).
    masks: Vec<u32>,
    /// `applied[applied_at[s] + p]`: the cell mask the domain of slot `s` was last filtered
    /// with at position `p`. The domain only contains words whose letter is in that mask, so
    /// when the cell mask shrinks only the removed letters need filtering.
    applied: Vec<u32>,
    applied_at: Vec<usize>,
    assigned: Vec<bool>,

    trail: Vec<Undo>,
    /// Saved domain blocks, referenced by `Undo::Domain` (a stack, like the trail).
    saved: Vec<(u32, u64)>,
    /// `(trail length, parent level)` of each open level.
    levels: Vec<(usize, u64)>,
    level: u64,
    next_level: u64,
    /// Level at which each domain / mask was last saved, so each is saved once per level.
    domain_saved: Vec<u64>,
    mask_saved: Vec<u64>,

    queue: VecDeque<usize>,
    queued: Vec<bool>,
    support: Vec<u32>,
    /// `residues[(applied_at[s] + p) * 26 + letter]`: block of slot `s`'s domain where that
    /// letter was last found at position `p`. Only a hint, so it is never undone.
    residues: Vec<u32>,

    /// Failure count of each slot (dom/wdeg): how often its revision hit a dead end. Learned
    /// during the search and never undone.
    weights: Vec<u32>,

    rng: Rng,
    limits: Limits<'s>,
    nodes: u64,
}

impl<'a, 's> Search<'a, 's> {
    /// `None` if some slot length has no word at all.
    fn new(
        dict: &'a Dictionary,
        grid: &Grid,
        map: &'a SlotMap,
        limits: Limits<'s>,
        rng: Rng,
    ) -> Option<Self> {
        let buckets: Vec<&LengthBucket> = map
            .slots
            .iter()
            .map(|s| dict.bucket(s.len()))
            .collect::<Option<_>>()?;
        let n = map.len();
        let max_len = map.max_len();
        let mut same_len = vec![Vec::new(); max_len + 1];
        let mut applied_at = Vec::with_capacity(n);
        let mut total = 0;
        for (s, slot) in map.slots.iter().enumerate() {
            same_len[slot.len()].push(s);
            applied_at.push(total);
            total += slot.len();
        }
        let masks = (0..grid.size())
            .map(|i| if grid.is_black_idx(i) { 0 } else { ALL_LETTERS })
            .collect();
        let mut search = Search {
            map,
            domains: buckets
                .iter()
                .map(|b| Domain::from_bitset(&b.all()))
                .collect(),
            buckets,
            same_len,
            masks,
            applied: vec![ALL_LETTERS; total],
            applied_at,
            assigned: vec![false; n],
            trail: Vec::new(),
            saved: Vec::new(),
            levels: Vec::new(),
            level: 0,
            next_level: 0,
            domain_saved: vec![u64::MAX; n],
            mask_saved: vec![u64::MAX; grid.size()],
            queue: VecDeque::with_capacity(n),
            queued: vec![false; n],
            support: vec![0; max_len],
            residues: vec![0; total * ALPHABET],
            weights: vec![1; n],
            rng,
            limits,
            nodes: 0,
        };
        for s in 0..n {
            search.enqueue(s);
        }
        Some(search)
    }

    // trail
    fn push_level(&mut self) {
        self.levels.push((self.trail.len(), self.level));
        self.next_level += 1;
        self.level = self.next_level;
    }

    fn pop_level(&mut self) {
        let (len, parent) = self.levels.pop().expect("pop without push");
        while self.trail.len() > len {
            match self.trail.pop().unwrap() {
                Undo::Domain(s, limit, start) => {
                    self.domains[s].restore(limit, &self.saved[start..]);
                    self.saved.truncate(start);
                }
                Undo::Mask(c, m) => self.masks[c] = m,
                Undo::Applied(i, m) => self.applied[i] = m,
                Undo::Assigned(s) => self.assigned[s] = false,
            }
        }
        self.level = parent;
    }

    fn save_domain(&mut self, s: usize) {
        if self.domain_saved[s] != self.level {
            self.domain_saved[s] = self.level;
            let start = self.saved.len();
            let limit = self.domains[s].save(&mut self.saved);
            self.trail.push(Undo::Domain(s, limit, start));
        }
    }

    fn set_mask(&mut self, cell: usize, mask: u32) {
        if self.mask_saved[cell] != self.level {
            self.mask_saved[cell] = self.level;
            self.trail.push(Undo::Mask(cell, self.masks[cell]));
        }
        self.masks[cell] = mask;
    }

    fn set_applied(&mut self, i: usize, mask: u32) {
        if self.applied[i] != mask {
            self.trail.push(Undo::Applied(i, self.applied[i]));
            self.applied[i] = mask;
        }
    }

    // propagation

    fn enqueue(&mut self, s: usize) {
        if !self.queued[s] {
            self.queued[s] = true;
            self.queue.push_back(s);
        }
    }

    /// Revise queued slots until a fixed point; false on a dead end (queue is then emptied).
    fn propagate(&mut self) -> bool {
        while let Some(s) = self.queue.pop_front() {
            self.queued[s] = false;
            if !self.revise(s) {
                self.weights[s] += 1;
                for s in self.queue.drain(..) {
                    self.queued[s] = false;
                }
                return false;
            }
        }
        true
    }

    /// Make slot `s` consistent with its cells' masks and vice versa. False on a dead end.
    fn revise(&mut self, s: usize) -> bool {
        let map = self.map;
        let cells = &map.slots[s].cells;
        let bucket = self.buckets[s];
        let base = self.applied_at[s];

        // 1. Filter the domain by letters removed from the cells since the last revision.
        for (p, &cell) in cells.iter().enumerate() {
            let current = self.masks[cell];
            let mut removed = self.applied[base + p] & !current;
            if removed == 0 {
                continue;
            }
            self.save_domain(s);
            let domain = &mut self.domains[s];
            if removed.count_ones() <= current.count_ones() {
                while removed != 0 {
                    let letter = removed.trailing_zeros() as u8;
                    removed &= removed - 1;
                    domain.and_not_with(bucket.with_letter(p, letter));
                }
            } else {
                let mut kept: [&[u64]; ALPHABET] = [&[]; ALPHABET];
                let mut n = 0;
                let mut letters = current;
                while letters != 0 {
                    kept[n] = bucket
                        .with_letter(p, letters.trailing_zeros() as u8)
                        .blocks();
                    letters &= letters - 1;
                    n += 1;
                }
                let kept = &kept[..n];
                domain.retain_blocks(|b| kept.iter().fold(0, |acc, set| acc | set[b]));
            }
            self.set_applied(base + p, current);
        }
        let domain = &self.domains[s];
        if domain.is_empty() {
            return false;
        }

        // 2. Letters each position still uses. Scan the words when there are few of them,
        //    otherwise probe each (position, letter) bitset.
        let len = cells.len();
        let mut support = std::mem::take(&mut self.support);
        support[..len].fill(0);
        if domain.count() * len <= ALPHABET * domain.active_blocks() {
            for id in domain.iter_ones() {
                for (p, &letter) in bucket.word(id).iter().enumerate() {
                    support[p] |= 1 << letter;
                }
            }
        } else {
            for (p, &cell) in cells.iter().enumerate() {
                let mut candidates = self.masks[cell];
                while candidates != 0 {
                    let letter = candidates.trailing_zeros();
                    candidates &= candidates - 1;
                    let hint = &mut self.residues[(base + p) * ALPHABET + letter as usize];
                    if domain.intersects(bucket.with_letter(p, letter as u8), hint) {
                        support[p] |= 1 << letter;
                    }
                }
            }
        }

        // 3. Narrow the cells, and queue the crossing slots of the cells that changed.
        let mut ok = true;
        for (p, &cell) in cells.iter().enumerate() {
            let old = self.masks[cell];
            let new = old & support[p];
            if new == old {
                continue;
            }
            if new == 0 {
                ok = false;
                break;
            }
            self.set_mask(cell, new);
            // The domain already only uses `new` letters here, no need to refilter it.
            self.set_applied(base + p, new);
            for &(other, _) in map.cell_slots[cell].iter().flatten() {
                if other != s {
                    self.enqueue(other);
                }
            }
        }
        self.support = support;
        ok
    }

    // search

    fn assign(&mut self, s: usize, word: usize) {
        self.trail.push(Undo::Assigned(s));
        self.assigned[s] = true;
        self.save_domain(s);
        self.domains[s].keep_only(word);
        self.enqueue(s);
        let len = self.map.slots[s].len();
        for i in 0..self.same_len[len].len() {
            let other = self.same_len[len][i];
            if other != s && !self.assigned[other] && self.domains[other].contains(word) {
                self.save_domain(other);
                self.domains[other].remove(word);
                self.enqueue(other);
            }
        }
    }

    /// Unassigned slot with the fewest candidates; ties go to the slot with more crossings.
    fn pick_slot(&self) -> Option<usize> {
        (0..self.map.len())
            .filter(|&s| !self.assigned[s])
            .min_by_key(|&s| {
                let ratio = self.domains[s].count() as u64 * 1024 / u64::from(self.weights[s]);
                (ratio, std::cmp::Reverse(self.map.crossings[s].len()))
            })
    }

    fn tick(&mut self) -> Result<(), Abort> {
        self.nodes += 1;
        if self.limits.max_nodes.is_some_and(|max| self.nodes > max) {
            return Err(Abort::NodeLimit);
        }
        // Polled on nodes 1, 65, 129...: cheap, and a stop is noticed from the first node.
        if self.nodes % 64 == 1 {
            if self.limits.stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
                return Err(Abort::Stopped);
            }
            if self.limits.deadline.is_some_and(|d| Instant::now() >= d) {
                return Err(Abort::Timeout);
            }
        }
        Ok(())
    }

    /// Depth-first search. `Ok(true)` leaves the solved state in place.
    fn search(&mut self) -> Result<bool, Abort> {
        let Some(s) = self.pick_slot() else {
            return Ok(true);
        };
        let candidates = self.ordered_candidates(s);
        for word in candidates {
            self.tick()?;
            self.push_level();
            self.assign(s, word);
            if self.propagate() && self.search()? {
                return Ok(true);
            }
            self.pop_level();
        }
        Ok(false)
    }

    /// Words of slot `s`, best first: a word scores the sum over its open crossings of
    /// ln(words left in the crossing slot with that letter), so words that keep their
    /// neighbours flexible are tried first. Ties keep a random order.
    fn ordered_candidates(&mut self, s: usize) -> Vec<usize> {
        let mut candidates: Vec<usize> = self.domains[s].iter_ones().collect();
        self.rng.shuffle(&mut candidates);
        if candidates.len() < 2 {
            return candidates;
        }
        let map = self.map;
        let cells = &map.slots[s].cells;
        // weight[p * 26 + letter], 0 for positions without an open crossing.
        let mut weight = vec![0f32; cells.len() * ALPHABET];
        for x in &map.crossings[s] {
            if self.assigned[x.other] {
                continue;
            }
            let other = &self.domains[x.other];
            let bucket = self.buckets[x.other];
            let mut letters = self.masks[cells[x.pos]];
            while letters != 0 {
                let l = letters.trailing_zeros() as usize;
                letters &= letters - 1;
                let n = other.and_count(bucket.with_letter(x.other_pos, l as u8));
                weight[x.pos * ALPHABET + l] = (n as f32).max(0.5).ln();
            }
        }
        let bucket = self.buckets[s];
        let mut scored: Vec<(f32, usize)> = candidates
            .into_iter()
            .map(|id| {
                let w = bucket.word(id);
                let score = (0..w.len())
                    .map(|p| weight[p * ALPHABET + w[p] as usize])
                    .sum();
                (score, id)
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.into_iter().map(|(_, id)| id).collect()
    }

    fn fill(&self, grid: &Grid) -> Fill {
        let mut letters = vec![None; grid.size()];
        let mut words = Vec::with_capacity(self.map.len());
        for (s, slot) in self.map.slots.iter().enumerate() {
            let id = self.domains[s]
                .iter_ones()
                .next()
                .expect("solved slot has a word");
            for (&cell, &l) in slot.cells.iter().zip(self.buckets[s].word(id)) {
                letters[cell] = Some(b'A' + l);
            }
            words.push(self.buckets[s].word_string(id));
        }
        Fill {
            width: grid.width(),
            height: grid.height(),
            letters,
            words,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solve_once(words: &[&str], pattern: &str, seed: u64) -> (Grid, Dictionary, SolveResult) {
        let dict = Dictionary::from_words(words);
        let grid = Grid::from_pattern(pattern).unwrap();
        let result = solve(&dict, &grid, Limits::default(), Rng::new(seed));
        (grid, dict, result)
    }

    const RING: &str = "...\n.#.\n...";

    #[test]
    fn fills_a_ring() {
        // Top ABC, left AXD, right CYF, bottom DEF (or its mirror image).
        for seed in 0..10 {
            let (grid, dict, r) = solve_once(&["ABC", "DEF", "AXD", "CYF"], RING, seed);
            let Outcome::Solved(fill) = r.outcome else {
                panic!("seed {seed}: {:?}", r.outcome)
            };
            assert_eq!(verify(&dict, &grid, &fill), Ok(()));
            assert_eq!(fill.letter(1, 1), None);
            assert_eq!(fill.letter(0, 0), Some('A'));
        }
    }

    #[test]
    fn detects_unsatisfiable_grid() {
        let (_, _, r) = solve_once(&["ABC", "DEF"], RING, 0);
        assert_eq!(r.outcome, Outcome::Unsatisfiable);
    }

    #[test]
    fn missing_length_is_unsatisfiable() {
        let (_, _, r) = solve_once(&["ABCD"], RING, 0);
        assert_eq!(r.outcome, Outcome::Unsatisfiable);
        assert_eq!(r.nodes, 0);
    }

    #[test]
    fn never_uses_a_word_twice() {
        // CAT/ARE/TEN is a symmetric word square: its only fill reuses every word.
        let (_, _, r) = solve_once(&["CAT", "ARE", "TEN"], "...\n...\n...", 0);
        assert_eq!(r.outcome, Outcome::Unsatisfiable);
    }

    /// Rows BOW / ARE / TEN, columns BAT / ORE / WEN: six distinct words. The transposed
    /// square (rows BAT / ORE / WEN) is the only other fill.
    const SQUARE_WORDS: [&str; 6] = ["BOW", "ARE", "TEN", "BAT", "ORE", "WEN"];
    const SQUARE: &str = "...\n...\n...";

    #[test]
    fn fills_a_full_square_with_distinct_words() {
        for seed in 0..10 {
            let (grid, dict, r) = solve_once(&SQUARE_WORDS, SQUARE, seed);
            let Outcome::Solved(fill) = r.outcome else {
                panic!("seed {seed}: {:?}", r.outcome)
            };
            assert_eq!(verify(&dict, &grid, &fill), Ok(()));
            let text = fill.to_string();
            assert!(text == "B O W\nA R E\nT E N\n" || text == "B A T\nO R E\nW E N\n");
        }
    }

    #[test]
    fn limits_abort_the_search() {
        let dict = Dictionary::from_words(SQUARE_WORDS);
        let grid = Grid::from_pattern(SQUARE).unwrap();

        let limits = Limits {
            max_nodes: Some(2),
            ..Limits::default()
        };
        let r = solve(&dict, &grid, limits, Rng::new(0));
        assert_eq!((r.outcome, r.nodes), (Outcome::NodeLimit, 3));

        let stop = AtomicBool::new(true);
        let limits = Limits {
            stop: Some(&stop),
            ..Limits::default()
        };
        let r = solve(&dict, &grid, limits, Rng::new(0));
        assert_eq!((r.outcome, r.nodes), (Outcome::Stopped, 1));

        let limits = Limits {
            deadline: Some(Instant::now()),
            ..Limits::default()
        };
        let r = solve(&dict, &grid, limits, Rng::new(0));
        assert_eq!((r.outcome, r.nodes), (Outcome::Timeout, 1));
    }

    #[test]
    fn verify_catches_bad_fills() {
        let (grid, dict, r) = solve_once(&SQUARE_WORDS, SQUARE, 0);
        let Outcome::Solved(fill) = r.outcome else {
            panic!("{:?}", r.outcome)
        };
        let mut wrong_letter = fill.clone();
        wrong_letter.letters[0] = Some(b'Z');
        assert!(verify(&dict, &grid, &wrong_letter).is_err());
        let mut duplicate = fill.clone();
        duplicate.words[1] = duplicate.words[0].clone();
        assert!(verify(&dict, &grid, &duplicate).is_err());
    }
}
