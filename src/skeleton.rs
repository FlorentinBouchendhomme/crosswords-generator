//! Random black-square layout generator.
//!
//! Randomized greedy, in two phases per attempt:
//! 1. while some white run is longer than `max_word_len`, blacken a cell inside it (preferring
//!    cells that leave both pieces short enough);
//! 2. visit the remaining cells in random order and blacken each one if the grid still
//!    satisfies every rule afterwards, until the target number of black squares is reached.
//!
//! If an attempt ends short of the target, start over with a new order. Grids are at most a few
//! hundred cells, so re-checking the rules after each placement costs microseconds.

use crate::grid::Grid;
use crate::rng::Rng;
use std::fmt;

/// Default word-length cap on grids larger than 13 (see [`SkeletonParams::max_word_len`]).
pub const DEFAULT_MAX_WORD_LEN: usize = 11;

/// Parameters of [`generate_skeleton`].
#[derive(Clone, Debug, PartialEq)]
pub struct SkeletonParams {
    pub width: usize,
    pub height: usize,
    /// Fraction of cells to make black, e.g. `0.12`.
    pub black_ratio: f64,
    /// Allowed pairs of side-by-side black squares (0 = none).
    pub max_adjacent_pairs: usize,
    /// Cap on 2-letter slots. French has few 2-letter words, so too many of them makes
    /// filling much harder; they are allowed, just limited.
    pub max_two_letter_slots: usize,
    /// Cap on black squares in one row / one column, so they spread over the grid instead
    /// of clustering (`None` = as even as possible: `ceil(target / rows)` per row and
    /// `ceil(target / columns)` per column).
    pub max_blacks_per_row: Option<usize>,
    pub max_blacks_per_col: Option<usize>,
    /// Longest word allowed (`None` = no limit). Long French words rarely interlock, so on
    /// large grids a few 12- to 15-letter slots make filling far slower.
    pub max_word_len: Option<usize>,
    /// Greedy passes to try before giving up.
    pub attempts: usize,
}

impl SkeletonParams {
    /// Defaults for a `width` x `height` grid: 12% black, no adjacent blacks, about one
    /// 2-letter slot per 20 cells, black squares spread evenly over rows and columns, and
    /// words of at most [`DEFAULT_MAX_WORD_LEN`] letters on grids larger than 13.
    pub fn new(width: usize, height: usize) -> Self {
        SkeletonParams {
            width,
            height,
            black_ratio: 0.12,
            max_adjacent_pairs: 0,
            max_two_letter_slots: (width * height) / 20,
            max_blacks_per_row: None,
            max_blacks_per_col: None,
            max_word_len: (width.max(height) > 13).then_some(DEFAULT_MAX_WORD_LEN),
            attempts: 200,
        }
    }

    /// Number of black squares the ratio asks for.
    pub fn target_blacks(&self) -> usize {
        (self.black_ratio * (self.width * self.height) as f64).round() as usize
    }

    /// Effective per-row cap.
    pub fn row_cap(&self) -> usize {
        self.max_blacks_per_row
            .unwrap_or_else(|| self.target_blacks().div_ceil(self.height).max(1))
    }

    /// Effective per-column cap.
    pub fn col_cap(&self) -> usize {
        self.max_blacks_per_col
            .unwrap_or_else(|| self.target_blacks().div_ceil(self.width).max(1))
    }
}

/// [`generate_skeleton`] could not reach the target within the allowed attempts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkeletonError {
    pub target: usize,
    pub best: usize,
}

impl fmt::Display for SkeletonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "could not place {} black squares under the rules (best attempt: {})",
            self.target, self.best
        )
    }
}

impl std::error::Error for SkeletonError {}

/// Generate a grid with exactly `params.target_blacks()` black squares that passes
/// [`Grid::validate`], has at most `params.max_two_letter_slots` 2-letter slots and no word
/// longer than `params.max_word_len`.
pub fn generate_skeleton(params: &SkeletonParams, rng: &mut Rng) -> Result<Grid, SkeletonError> {
    let target = params.target_blacks();
    let (row_cap, col_cap) = (params.row_cap(), params.col_cap());
    let mut best = 0;
    let mut order: Vec<usize> = (0..params.width * params.height).collect();
    for _ in 0..params.attempts.max(1) {
        let mut grid = Grid::new(params.width, params.height);
        let mut row_blacks = vec![0; params.height];
        let mut col_blacks = vec![0; params.width];
        let mut pairs = 0;
        let mut placed = 0;
        let mut place = |grid: &mut Grid, cell: usize| {
            let (r, c) = grid.pos(cell);
            if placed == target || row_blacks[r] >= row_cap || col_blacks[c] >= col_cap {
                return false;
            }
            match try_place(grid, cell, pairs, params) {
                Some(new_pairs) => {
                    pairs = new_pairs;
                    placed += 1;
                    row_blacks[r] += 1;
                    col_blacks[c] += 1;
                    true
                }
                None => false,
            }
        };

        // Phase 1: break the runs that are too long.
        let mut long_ok = true;
        if let Some(cap) = params.max_word_len {
            while let Some(run) = runs(&grid).into_iter().find(|run| run.len() > cap) {
                let mut cells = run.clone();
                rng.shuffle(&mut cells);
                // Cells that leave both pieces within the cap first.
                let fits = |cell: &usize| {
                    let i = run.iter().position(|x| x == cell).unwrap();
                    i.max(run.len() - 1 - i) <= cap
                };
                cells.sort_by_key(|cell| !fits(cell));
                if !cells.into_iter().any(|cell| place(&mut grid, cell)) {
                    long_ok = false;
                    break;
                }
            }
        }

        // Phase 2: random placements up to the target.
        if long_ok {
            rng.shuffle(&mut order);
            for &cell in &order {
                place(&mut grid, cell);
            }
        }
        if long_ok && placed == target {
            debug_assert!(grid.validate(params.max_adjacent_pairs).is_ok());
            debug_assert!(params
                .max_word_len
                .is_none_or(|cap| runs(&grid).iter().all(|r| r.len() <= cap)));
            return Ok(grid);
        }
        best = best.max(placed);
    }
    Err(SkeletonError { target, best })
}

/// Blacken `cell` if every rule still holds; returns the new adjacent-pair count on success
/// and leaves the grid unchanged on failure.
fn try_place(grid: &mut Grid, cell: usize, pairs: usize, p: &SkeletonParams) -> Option<usize> {
    if grid.is_black_idx(cell) {
        return None;
    }
    let new_pairs = pairs + grid.black_neighbors(cell);
    if new_pairs > p.max_adjacent_pairs {
        return None;
    }
    let (r, c) = grid.pos(cell);
    grid.set_black(r, c, true);
    // Only the neighbours' runs changed, so only they can have lost their last word.
    let ok = grid
        .neighbors(cell)
        .all(|n| grid.is_black_idx(n) || grid.is_covered(n))
        && count_runs_of_len(grid, 2) <= p.max_two_letter_slots
        && grid.is_white_connected();
    if ok {
        Some(new_pairs)
    } else {
        grid.set_black(r, c, false);
        None
    }
}

/// Every across and down run of 2+ white cells, as flat cell indices.
fn runs(grid: &Grid) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    let lines = (0..grid.height())
        .map(|r| {
            (0..grid.width())
                .map(|c| grid.idx(r, c))
                .collect::<Vec<_>>()
        })
        .chain((0..grid.width()).map(|c| (0..grid.height()).map(|r| grid.idx(r, c)).collect()));
    for line in lines {
        for run in line.split(|&cell| grid.is_black_idx(cell)) {
            if run.len() >= 2 {
                out.push(run.to_vec());
            }
        }
    }
    out
}

/// Number of across + down white runs of exactly `len` cells.
pub fn count_runs_of_len(grid: &Grid, len: usize) -> usize {
    let mut count = 0;
    for r in 0..grid.height() {
        let mut run = 0;
        for c in 0..=grid.width() {
            if c < grid.width() && !grid.is_black(r, c) {
                run += 1;
            } else {
                count += usize::from(run == len);
                run = 0;
            }
        }
    }
    for c in 0..grid.width() {
        let mut run = 0;
        for r in 0..=grid.height() {
            if r < grid.height() && !grid.is_black(r, c) {
                run += 1;
            } else {
                count += usize::from(run == len);
                run = 0;
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::EXAMPLE_9X13;
    use crate::slots::SlotMap;

    #[test]
    fn run_count_matches_slot_map() {
        let g = Grid::from_pattern(EXAMPLE_9X13).unwrap();
        let m = SlotMap::new(&g);
        for len in 2..=11 {
            assert_eq!(count_runs_of_len(&g, len), m.count_len(len), "len {len}");
        }
    }

    #[test]
    fn generated_grids_follow_the_rules() {
        let sizes = [(5, 5), (7, 7), (9, 9), (9, 13), (13, 13), (15, 15)];
        for (seed, &(w, h)) in sizes.iter().enumerate() {
            let p = SkeletonParams::new(w, h);
            let mut rng = Rng::new(seed as u64);
            for _ in 0..20 {
                let g = generate_skeleton(&p, &mut rng).expect("default params should succeed");
                assert_eq!(g.black_count(), p.target_blacks(), "{w}x{h}");
                assert_eq!(g.validate(0), Ok(()), "{w}x{h}\n{g}");
                assert!(SlotMap::new(&g).count_len(2) <= p.max_two_letter_slots);
            }
        }
    }

    #[test]
    fn adjacency_tolerance_is_respected() {
        let mut p = SkeletonParams::new(9, 13);
        p.black_ratio = 0.2;
        p.max_adjacent_pairs = 3;
        let mut rng = Rng::new(11);
        for _ in 0..20 {
            let g = generate_skeleton(&p, &mut rng).unwrap();
            assert!(g.adjacent_black_pairs() <= 3);
            assert_eq!(g.validate(3), Ok(()));
        }
    }

    #[test]
    fn blacks_are_spread_over_rows_and_columns() {
        let p = SkeletonParams::new(9, 13);
        assert_eq!((p.row_cap(), p.col_cap()), (2, 2)); // 14 blacks over 13 rows / 9 columns
        let mut rng = Rng::new(21);
        for _ in 0..50 {
            let g = generate_skeleton(&p, &mut rng).unwrap();
            for r in 0..g.height() {
                assert!((0..g.width()).filter(|&c| g.is_black(r, c)).count() <= 2);
            }
            for c in 0..g.width() {
                assert!((0..g.height()).filter(|&r| g.is_black(r, c)).count() <= 2);
            }
        }
    }

    #[test]
    fn word_length_cap_is_respected() {
        let p = SkeletonParams::new(15, 15);
        assert_eq!(p.max_word_len, Some(DEFAULT_MAX_WORD_LEN));
        assert_eq!(SkeletonParams::new(9, 13).max_word_len, None);
        let mut rng = Rng::new(3);
        for cap in [11, 10] {
            let mut p = p.clone();
            p.max_word_len = Some(cap);
            for _ in 0..20 {
                let g = generate_skeleton(&p, &mut rng).unwrap();
                assert!(
                    SlotMap::new(&g).max_len() <= cap,
                    "cap {cap}
{g}"
                );
                assert_eq!(g.validate(0), Ok(()));
            }
        }
    }

    #[test]
    fn same_seed_same_grid() {
        let p = SkeletonParams::new(9, 13);
        let a = generate_skeleton(&p, &mut Rng::new(5)).unwrap();
        let b = generate_skeleton(&p, &mut Rng::new(5)).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn impossible_target_reports_best_attempt() {
        // 3x3 with 8 blacks cannot keep white cells connected and covered.
        let mut p = SkeletonParams::new(3, 3);
        p.black_ratio = 0.9;
        p.attempts = 5;
        let err = generate_skeleton(&p, &mut Rng::new(0)).unwrap_err();
        assert_eq!(err.target, 8);
        assert!(err.best < 8);
    }
}
